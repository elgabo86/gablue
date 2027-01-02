/*
 * gremote — lecture de SPA_META_Cursor dans le pipeline d'encodage (TK-24).
 *
 * KWin n'accepte qu'un seul consommateur utile de son nœud de screencast :
 * un second flux PipeWire (Rust ou GStreamer) affame le pipeline vidéo après
 * la première image. `pipewiresrc` (pipewire GStreamer) demande déjà
 * SPA_META_Cursor dans ses paramètres de format : cette bibliothèque
 * préchargée (LD_PRELOAD dans le processus gst_helper) intercepte
 * `pw_stream_dequeue_buffer`, lit la métadonnée du buffer et écrit chaque
 * changement de forme sur le descripteur `GREMOTE_CURSOR_FD` (JSON : bitmap
 * RGBA prémultiplié en base64 + géométrie + hotspot, ou {"hidden":true}).
 *
 * La déduplication serveur (`CursorTracker`) et le dés-prémultipliage sont
 * faits côté Rust (`cursor.rs`) ; ce crochet ne fait que lire et transmettre.
 */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include <pipewire/pipewire.h>
#include <spa/buffer/buffer.h>
#include <spa/buffer/meta.h>
#include <spa/param/video/raw.h>

#define MAX_CURSOR_DIM 384

static struct pw_buffer *(*real_dequeue)(struct pw_stream *);
static int cursor_fd = -2; /* -2 = non initialisé, -1 = désactivé */
static int last_hidden = -1;
static uint8_t *cached;
static size_t cached_len;
static uint32_t cached_w, cached_h;
static int32_t cached_hotx, cached_hoty;

/* Attention : ce n'est pas le tableau symbolique ci-dessus, l'ordre est
 * l'alphabet Base64 standard. */
static const char b64_table[] =
    "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

static size_t b64_encode(const uint8_t *in, size_t len, char *out) {
    size_t i = 0, o = 0;
    while (i + 3 <= len) {
        uint32_t v = ((uint32_t)in[i] << 16) | ((uint32_t)in[i + 1] << 8) | in[i + 2];
        out[o++] = b64_table[(v >> 18) & 63];
        out[o++] = b64_table[(v >> 12) & 63];
        out[o++] = b64_table[(v >> 6) & 63];
        out[o++] = b64_table[v & 63];
        i += 3;
    }
    if (i < len) {
        uint32_t v = (uint32_t)in[i] << 16;
        int rem = (int)(len - i);
        if (rem == 2)
            v |= (uint32_t)in[i + 1] << 8;
        out[o++] = b64_table[(v >> 18) & 63];
        out[o++] = b64_table[(v >> 12) & 63];
        out[o++] = rem == 2 ? b64_table[(v >> 6) & 63] : '=';
        out[o++] = '=';
    }
    return o;
}

static void write_all(int fd, const char *buf, size_t len) {
    size_t off = 0;
    while (off < len) {
        ssize_t n = write(fd, buf + off, len - off);
        if (n < 0) {
            if (errno == EINTR)
                continue;
            cursor_fd = -1;
            return;
        }
        off += (size_t)n;
    }
}

static int get_cursor_fd(void) {
    if (cursor_fd != -2)
        return cursor_fd;
    const char *v = getenv("GREMOTE_CURSOR_FD");
    if (v && *v) {
        char *end = NULL;
        long fd = strtol(v, &end, 10);
        if (end && *end == '\0' && fd >= 0 && fd < 1024)
            cursor_fd = (int)fd;
        else
            cursor_fd = -1;
    } else {
        cursor_fd = -1;
    }
    return cursor_fd;
}

static void emit_hidden(void) {
    static const char line[] = "{\"hidden\":true}\n";
    int fd = get_cursor_fd();
    if (fd < 0)
        return;
    write_all(fd, line, sizeof(line) - 1);
}

static void emit_visible(void) {
    int fd = get_cursor_fd();
    if (fd < 0 || !cached || cached_len == 0)
        return;
    size_t b64len = ((cached_len + 2) / 3) * 4;
    char header[160];
    int hlen = snprintf(header, sizeof(header),
                        "{\"width\":%u,\"height\":%u,\"hotx\":%d,\"hoty\":%d,\"rgba\":\"",
                        cached_w, cached_h, cached_hotx, cached_hoty);
    if (hlen <= 0 || (size_t)hlen >= sizeof(header))
        return;
    size_t total = (size_t)hlen + b64len + 3;
    char *line = malloc(total);
    if (!line)
        return;
    memcpy(line, header, (size_t)hlen);
    b64_encode(cached, cached_len, line + hlen);
    size_t o = (size_t)hlen + b64len;
    line[o++] = '"';
    line[o++] = '}';
    line[o++] = '\n';
    write_all(fd, line, o);
    free(line);
}

static void handle_buffer(struct pw_buffer *b) {
    if (!b || !b->buffer)
        return;
    struct spa_meta *m = spa_buffer_find_meta(b->buffer, SPA_META_Cursor);
    if (!m || m->size < sizeof(struct spa_meta_cursor) || !m->data)
        return;
    struct spa_meta_cursor *c = (struct spa_meta_cursor *)m->data;
    if (c->id == 0) {
        if (last_hidden != 1) {
            last_hidden = 1;
            emit_hidden();
        }
        return;
    }
    if (c->bitmap_offset >= sizeof(*c) &&
        (size_t)c->bitmap_offset + sizeof(struct spa_meta_bitmap) <= m->size) {
        struct spa_meta_bitmap *bm =
            SPA_MEMBER(c, c->bitmap_offset, struct spa_meta_bitmap);
        uint32_t w = bm->size.width, h = bm->size.height;
        int32_t stride = bm->stride;
        if (w > 0 && h > 0 && w <= MAX_CURSOR_DIM && h <= MAX_CURSOR_DIM &&
            stride >= (int32_t)(w * 4) &&
            bm->offset >= sizeof(struct spa_meta_bitmap)) {
            size_t bm_end = (size_t)c->bitmap_offset + bm->offset +
                            (size_t)stride * (h - 1) + (size_t)w * 4;
            if (bm_end <= m->size) {
                const uint8_t *src = (const uint8_t *)SPA_MEMBER(bm, bm->offset, uint8_t);
                int ok_format = 0, swap_rb = 0;
                if (bm->format == SPA_VIDEO_FORMAT_RGBA)
                    ok_format = 1;
                else if (bm->format == SPA_VIDEO_FORMAT_BGRA) {
                    ok_format = 1;
                    swap_rb = 1;
                }
                if (ok_format) {
                    size_t len = (size_t)w * h * 4;
                    if (len != cached_len) {
                        uint8_t *n = realloc(cached, len);
                        if (!n)
                            return;
                        cached = n;
                        cached_len = len;
                    }
                    for (uint32_t y = 0; y < h; y++) {
                        const uint8_t *srow = src + (size_t)y * (size_t)stride;
                        uint8_t *drow = cached + (size_t)y * w * 4;
                        if (!swap_rb) {
                            memcpy(drow, srow, (size_t)w * 4);
                        } else {
                            for (uint32_t x = 0; x < w; x++) {
                                drow[x * 4 + 0] = srow[x * 4 + 2];
                                drow[x * 4 + 1] = srow[x * 4 + 1];
                                drow[x * 4 + 2] = srow[x * 4 + 0];
                                drow[x * 4 + 3] = srow[x * 4 + 3];
                            }
                        }
                    }
                    cached_w = w;
                    cached_h = h;
                    cached_hotx = c->hotspot.x;
                    cached_hoty = c->hotspot.y;
                    last_hidden = 0;
                    emit_visible();
                }
            }
        }
    } else if (last_hidden == 1) {
        /* Retour visible sans nouvelle bitmap (KWin ne réémet le bitmap
         * qu'au changement de forme) : renvoyer la dernière forme en cache. */
        last_hidden = 0;
        emit_visible();
    }
}

static void resolve_real(void) {
    if (real_dequeue)
        return;
    real_dequeue = (struct pw_buffer *(*)(struct pw_stream *))dlsym(
        RTLD_NEXT, "pw_stream_dequeue_buffer");
    if (!real_dequeue) {
        /* libgstpipewire est chargé en RTLD_LOCAL par GStreamer : RTLD_NEXT
         * ne voit pas toujours libpipewire-0.3 chargée plus tard. */
        void *h = dlopen("libpipewire-0.3.so.0", RTLD_NOW | RTLD_LOCAL);
        if (h)
            real_dequeue = (struct pw_buffer *(*)(struct pw_stream *))dlsym(
                h, "pw_stream_dequeue_buffer");
    }
}

struct pw_buffer *pw_stream_dequeue_buffer(struct pw_stream *stream) {
    resolve_real();
    if (!real_dequeue)
        return NULL;
    struct pw_buffer *b = real_dequeue(stream);
    if (b)
        handle_buffer(b);
    return b;
}

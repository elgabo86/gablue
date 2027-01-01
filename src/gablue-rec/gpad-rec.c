// gpad-rec.c — enregistreur / buffer de replay de gablue-pad (v1).
//
// Capture KMS (drmModeGetFB2 -> dmabuf) -> import VAAPI -> conversion GPU ->
// hevc_vaapi/h264_vaapi -> mp4 (enregistrement) et/ou anneau de segments TS
// (replay). Une socket de contrôle remplace pgrep/killall/fichiers d'état.
//
// Contrat complet (config, protocole, pièges) : src/gablue-rec/AGENTS.md.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <inttypes.h>
#include <limits.h>
#include <pthread.h>
#include <signal.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#include <poll.h>
#include <signal.h>
#include <sys/wait.h>

#include <pulse/error.h>
#include <pulse/simple.h>
#include <sys/mman.h>
#include <va/va.h>
#include <libavutil/hwcontext_vaapi.h>
#include <sys/capability.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>

#include <xf86drm.h>
#include <xf86drmMode.h>
#include <drm_fourcc.h>

/* Conversion du scanout AB30 (ABGR2101010) : import EGL -> passe GL ->
 * XRGB2101010 linéaire (voir § « Scanout AB30 » dans AGENTS.md).
 * GL de BUREAU, pas GLES : en GLES 3, un rendu 10 bits n'est pas un format de
 * couleur « renderable » (FBO incomplet, mesuré 06/12/2026) ; en core 3.3 il
 * l'est. */
#include <gbm.h>
#include <EGL/egl.h>
#include <EGL/eglext.h>
#define GL_GLEXT_PROTOTYPES 1
#include <GL/gl.h>
#include <GL/glext.h>

#include <libavcodec/avcodec.h>
#include <libavdevice/avdevice.h>
#include <libavfilter/avfilter.h>
#include <libavfilter/buffersink.h>
#include <libavfilter/buffersrc.h>
#include <libavformat/avformat.h>
#include <libavutil/hwcontext.h>
#include <libavutil/audio_fifo.h>
#include <libavutil/hwcontext_drm.h>
#include <libavutil/opt.h>
#include <libswresample/swresample.h>

#define MAX_SEG 512
/* Durée d'un segment de l'anneau, en secondes de CONTENU. Le muxeur `segment`
 * ne coupe qu'à une image clé : la même valeur sert donc aussi de période
 * d'IDR forcé (cf. boucle d'encodage). */
#define RING_SEGMENT_SEC 1

static void logx(const char *fmt, ...)
{
    va_list ap;
    va_start(ap, fmt);
    fprintf(stderr, "[gpad-rec] ");
    vfprintf(stderr, fmt, ap);
    fputc('\n', stderr);
    va_end(ap);
}

static int64_t maintenant_us(void)
{
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return ts.tv_sec * 1000000LL + ts.tv_nsec / 1000;
}

/* ------------------------------------------------------------------- config */

struct config {
    char codec[8];
    int qualite;
    int plafond;              /* 0 = flips (VFR réel), sinon plafond d'émission */
    int replay_sec;
    int curseur;              /* mélange de la plane curseur (recorder.conf) */
    int dix_bits;
    int res_w, res_h;         /* 0 = résolution source */
    int audio;
    int auto_replay;          /* démarrer le replay seul avec un jeu LGP/WGP */
    int quitter_apres;        /* s de repos avant sortie propre (0 = jamais) */
    char dossier[512];
    char socket[512];
};

static void config_defaut(struct config *c)
{
    memset(c, 0, sizeof *c);
    /* défaut = ce qui se partage sans explication : H.264, résolution de
     * l'écran (0x0 = source, le barème de débit suit alors la taille réelle) */
    snprintf(c->codec, sizeof c->codec, "h264");
    c->res_w = 0;
    c->res_h = 0;
    c->qualite = 3;
    c->plafond = 0;           /* 0 = flips (AUTO) : cadence réelle de l'écran */
    c->replay_sec = 30;
    c->audio = 1;
    /* Repos : un démon qui ne sert que la socket garde ~68 Mo de RSS, dont
     * ~56 Mo de pages de libav simplement mappées (mesuré le 02/12/2026).
     * Il sort donc seul après 10 min sans rien à faire — sortie PROPRE (code
     * 0), donc `Restart=on-failure` ne le relance pas ; `recorder.sh` et
     * `replay.sh` le redémarrent à la première demande, `status` répond
     * « inactif (démon arrêté) » entre-temps. Le replay AUTOMATIQUE, lui,
     * suppose un démon vivant (il surveille l'apparition d'un jeu) : il est
     * exempté dans `thread_auto`. */
    c->quitter_apres = 600;
    snprintf(c->dossier, sizeof c->dossier, "%s/Vidéos/Captures", getenv("HOME") ?: ".");
    const char *rt = getenv("XDG_RUNTIME_DIR");
    snprintf(c->socket, sizeof c->socket, "%s/gablue/gpad-rec.sock", rt ? rt : "/run/user/1000");
}

static void config_lit_fichier(struct config *c)
{
    char chemin[700];
    snprintf(chemin, sizeof chemin, "%s/.config/gablue/recorder.conf", getenv("HOME") ?: "");
    FILE *f = fopen(chemin, "r");
    if (!f) return;
    char ligne[600];
    while (fgets(ligne, sizeof ligne, f)) {
        if (ligne[0] == '#' || ligne[0] == '\n') continue;
        char *p = strchr(ligne, '=');
        if (!p) continue;
        *p = 0;
        char *k = ligne, *v = p + 1;
        v[strcspn(v, "\r\n")] = 0;
        if (!strcmp(k, "codec")) snprintf(c->codec, sizeof c->codec, "%s", v);
        else if (!strcmp(k, "qualite")) c->qualite = atoi(v);
        else if (!strcmp(k, "fps")) c->plafond = !strcmp(v, "flips") ? 0 : atoi(v);
        else if (!strcmp(k, "replay_sec")) c->replay_sec = atoi(v);
        else if (!strcmp(k, "curseur")) c->curseur = !strcmp(v, "affiche");
        else if (!strcmp(k, "dix_bits")) c->dix_bits = atoi(v);
        else if (!strcmp(k, "resolution")) {
            if (sscanf(v, "%dx%d", &c->res_w, &c->res_h) != 2) c->res_w = c->res_h = 0;
        }
        else if (!strcmp(k, "audio")) c->audio = strcmp(v, "none") != 0;
        else if (!strcmp(k, "auto_replay")) c->auto_replay = atoi(v);
        else if (!strcmp(k, "quitter_apres")) c->quitter_apres = atoi(v);
        /* `dossier=` vide = dossier par défaut : un outil qui « remet par
         * défaut » n'a pas à connaître notre chemin, et une valeur vide ne doit
         * jamais faire écrire à la racine (mkdir("") échoue, puis "/Video_…") */
        else if (!strcmp(k, "dossier") && *v)
            snprintf(c->dossier, sizeof c->dossier, "%s", v);
    }
    fclose(f);
}

static void config_finalise(struct config *c)
{
    if (getenv("RECORD_DIR")) snprintf(c->dossier, sizeof c->dossier, "%s", getenv("RECORD_DIR"));
    if (getenv("RECORD_RES") && sscanf(getenv("RECORD_RES"), "%dx%d", &c->res_w, &c->res_h) != 2)
        c->res_w = c->res_h = 0;
    if (getenv("RECORD_FPS")) c->plafond = atoi(getenv("RECORD_FPS"));
    if (getenv("RECORD_AUDIO")) c->audio = *getenv("RECORD_AUDIO") != 0;
    if (getenv("REPLAY_SEC")) c->replay_sec = atoi(getenv("REPLAY_SEC"));
    /* Banc : mesurer la sortie au repos sans attendre 10 min. */
    if (getenv("QUITTER_APRES")) c->quitter_apres = atoi(getenv("QUITTER_APRES"));
    if (c->quitter_apres < 0) c->quitter_apres = 0;
    if (c->qualite < 1) c->qualite = 1;
    if (c->qualite > 5) c->qualite = 5;
    if (c->replay_sec < 5) c->replay_sec = 5;
}

/* -------------------------------------------- conversion EGL (scanout AB30)
 *
 * Le scanout AB30 (ABGR2101010) n'est pas importable par VAAPI (aucun fourcc
 * 10 bits BGR dans `vaapi_drm_format_map`), et Mesa refuse d'en faire une
 * surface VAAPI. Mais OpenGL/EGL l'importe très bien — modificateur DCC
 * compris, à condition de passer les attributs de TOUS les plans du framebuffer
 * (base + DCC + retile : 3 plans ici). On rend donc ce buffer dans une passe
 * GL plein écran vers un GBM BO **linéaire** en XRGB2101010, format que VAAPI
 * sait importer, et le reste du pipeline (hwmap derive -> scale_vaapi ->
 * encodeur) ne change pas.
 *
 * Contraintes mesurées le 06/12/2026 (banc), chacune donnant une image NOIRE ou
 * un échec silencieux :
 *   - GL de BUREAU : en GLES 3, un FBO 10 bits est incomplet (format non
 *     « renderable ») ;
 *   - les attributs du dma-buf sont ceux de CHAQUE plan (un modificateur DCC en
 *     déclare 3 ; n'en donner qu'un -> EGL_BAD_MATCH, le bug identique de
 *     Sunshine #5663 et de GPU Screen Recorder) ;
 *   - la destination doit être **linéaire** : le même BO en DCC (2 plans) est
 *     accepté par EGL puis refusé par VAAPI (« Failed to map DRM object ») ;
 *   - l'EGLImage source ne duplique pas le fd et la texture source a besoin de
 *     filtres explicites (sinon texture incomplète) : voir `egl_convertit`.
 */
#define EGL_DEST 4

struct egl_conv {
    int card_fd;              /* gbm ne prend PAS possession du fd : il doit
                               * rester ouvert tant que le device vit (fermé
                               * trop tôt, eglInitialize échoue en 0x3000) */
    struct gbm_device *gbm;
    EGLDisplay dpy;
    EGLContext ctx;
    GLuint prog, vbo, vao, tex_src;
    GLuint tex_dst[EGL_DEST], fbo[EGL_DEST];
    struct gbm_bo *bo[EGL_DEST];
    int fd[EGL_DEST];
    int cur;
    /* L'EGLImage source référence le fd du dma-buf : Mesa ne le duplique PAS,
     * il doit rester ouvert tant que la texture vit (fermés trop tôt, toutes
     * les frames sortaient noires, mesuré 06/12/2026). On garde donc l'image
     * et ses fds jusqu'au frame suivant. */
    EGLImage src_img;
    int src_fd[4];
    int src_n;
    int w, h;
    PFNEGLCREATEIMAGEKHRPROC create_image;
    PFNEGLDESTROYIMAGEKHRPROC destroy_image;
    PFNGLEGLIMAGETARGETTEXTURE2DOESPROC target_texture;
};

static void libere_desc(void *opaque, uint8_t *data);
static int cap_effective(cap_t caps, int monter);

/* Attributs EGL_DMA_BUF pour tous les plans d'un buffer. */
static void egl_attrs_plans(EGLint *a, uint32_t fourcc, int w, int h,
                            const int *fds, const uint32_t *offs,
                            const uint32_t *pitches, uint64_t mod, int np)
{
    static const EGLint pfd[] = { EGL_DMA_BUF_PLANE0_FD_EXT, EGL_DMA_BUF_PLANE1_FD_EXT,
                                  EGL_DMA_BUF_PLANE2_FD_EXT, EGL_DMA_BUF_PLANE3_FD_EXT };
    static const EGLint poff[] = { EGL_DMA_BUF_PLANE0_OFFSET_EXT, EGL_DMA_BUF_PLANE1_OFFSET_EXT,
                                   EGL_DMA_BUF_PLANE2_OFFSET_EXT, EGL_DMA_BUF_PLANE3_OFFSET_EXT };
    static const EGLint ppit[] = { EGL_DMA_BUF_PLANE0_PITCH_EXT, EGL_DMA_BUF_PLANE1_PITCH_EXT,
                                   EGL_DMA_BUF_PLANE2_PITCH_EXT, EGL_DMA_BUF_PLANE3_PITCH_EXT };
    static const EGLint pmlo[] = { EGL_DMA_BUF_PLANE0_MODIFIER_LO_EXT, EGL_DMA_BUF_PLANE1_MODIFIER_LO_EXT,
                                   EGL_DMA_BUF_PLANE2_MODIFIER_LO_EXT, EGL_DMA_BUF_PLANE3_MODIFIER_LO_EXT };
    static const EGLint pmhi[] = { EGL_DMA_BUF_PLANE0_MODIFIER_HI_EXT, EGL_DMA_BUF_PLANE1_MODIFIER_HI_EXT,
                                   EGL_DMA_BUF_PLANE2_MODIFIER_HI_EXT, EGL_DMA_BUF_PLANE3_MODIFIER_HI_EXT };
    int i = 0;
    a[i++] = EGL_LINUX_DRM_FOURCC_EXT; a[i++] = (EGLint)fourcc;
    a[i++] = EGL_WIDTH;  a[i++] = w;
    a[i++] = EGL_HEIGHT; a[i++] = h;
    for (int k = 0; k < np && k < 4; k++) {
        a[i++] = pfd[k];  a[i++] = fds[k];
        a[i++] = poff[k]; a[i++] = (EGLint)offs[k];
        a[i++] = ppit[k]; a[i++] = (EGLint)pitches[k];
        if (mod != DRM_FORMAT_MOD_INVALID && mod) {
            a[i++] = pmlo[k]; a[i++] = (EGLint)(mod & 0xffffffffu);
            a[i++] = pmhi[k]; a[i++] = (EGLint)(mod >> 32);
        }
    }
    a[i++] = EGL_NONE;
}

static void egl_ferme(struct egl_conv *g)
{
    if (!g) return;
    if (g->ctx != EGL_NO_CONTEXT && g->dpy != EGL_NO_DISPLAY)
        eglMakeCurrent(g->dpy, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT);
    if (g->prog) glDeleteProgram(g->prog);
    for (int i = 0; i < EGL_DEST; i++) {
        if (g->bo[i] && g->fd[i] >= 0) close(g->fd[i]);
        if (g->bo[i]) gbm_bo_destroy(g->bo[i]);
    }
    if (g->ctx != EGL_NO_CONTEXT) eglDestroyContext(g->dpy, g->ctx);
    if (g->dpy != EGL_NO_DISPLAY) eglTerminate(g->dpy);
    if (g->gbm) gbm_device_destroy(g->gbm);
    if (g->card_fd >= 0) close(g->card_fd);
    free(g);
}

/* Prépare EGL + les buffers de destination. Rend NULL si le matériel ou le
 * pilote ne s'y prête pas : l'appelant retombe alors sur le refus propre. */
static struct egl_conv *egl_ouvre(const char *carte, int w, int h, cap_t caps)
{
    struct egl_conv *g = calloc(1, sizeof *g);
    if (!g) return NULL;
    g->w = w; g->h = h;
    g->dpy = EGL_NO_DISPLAY;
    g->ctx = EGL_NO_CONTEXT;
    g->card_fd = -1;
    for (int i = 0; i < 4; i++) g->src_fd[i] = -1;
    for (int i = 0; i < EGL_DEST; i++) g->fd[i] = -1;

    /* gbm/EGL interroge la carte (amdgpu_query_info(ACCEL_WORKING)) : sans
     * CAP_SYS_ADMIN EFFECTIVE l'appel rend EACCES et eglInitialize échoue
     * (0x3001, mesuré 06/12/2026). Le drapeau est reposé après l'init. */
    if (caps) cap_effective(caps, 1);
    g->card_fd = open(carte, O_RDWR | O_CLOEXEC);
    if (g->card_fd < 0) { logx("EGL: open %s: %s", carte, strerror(errno)); goto echec; }
    g->gbm = gbm_create_device(g->card_fd);
    if (!g->gbm) { logx("EGL: gbm_create_device: échec"); goto echec; }

    PFNEGLGETPLATFORMDISPLAYEXTPROC getPD =
        (PFNEGLGETPLATFORMDISPLAYEXTPROC)eglGetProcAddress("eglGetPlatformDisplayEXT");
    if (!getPD) { logx("EGL: eglGetPlatformDisplayEXT absent"); goto echec; }
    logx("EGL: gbm ok, XRGB2101010 planes=%d", gbm_device_get_format_modifier_plane_count(g->gbm,
         DRM_FORMAT_XRGB2101010, DRM_FORMAT_MOD_LINEAR));
    g->dpy = getPD(EGL_PLATFORM_GBM_KHR, g->gbm, NULL);
    if (g->dpy == EGL_NO_DISPLAY) { logx("EGL: display refusé (0x%04x)", eglGetError()); goto echec; }
    EGLint maj, min;
    if (!eglInitialize(g->dpy, &maj, &min)) {
        logx("EGL: initialize (0x%04x), client=%s, vendor=%s", eglGetError(),
             eglQueryString(EGL_NO_DISPLAY, EGL_EXTENSIONS) ? "ok" : "non",
             eglQueryString(g->dpy, EGL_VENDOR) ? eglQueryString(g->dpy, EGL_VENDOR) : "?");
        goto echec;
    }
    if (!eglBindAPI(EGL_OPENGL_API)) { logx("EGL: bindAPI GL"); goto echec; }

    EGLint cfgattr[] = { EGL_SURFACE_TYPE, EGL_DONT_CARE,
                         EGL_RENDERABLE_TYPE, EGL_OPENGL_BIT, EGL_NONE, EGL_NONE };
    EGLint ncfg = 0;
    EGLConfig cfg;
    if (!eglChooseConfig(g->dpy, cfgattr, &cfg, 1, &ncfg) || !ncfg) {
        logx("EGL: chooseConfig (0x%04x)", eglGetError());
        goto echec;
    }
    EGLint ctxattr[] = { EGL_CONTEXT_MAJOR_VERSION, 3, EGL_CONTEXT_MINOR_VERSION, 3,
                         EGL_CONTEXT_OPENGL_PROFILE_MASK, EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT,
                         EGL_NONE };
    g->ctx = eglCreateContext(g->dpy, cfg, EGL_NO_CONTEXT, ctxattr);
    if (g->ctx == EGL_NO_CONTEXT) { logx("EGL: createContext (0x%04x)", eglGetError()); goto echec; }
    if (!eglMakeCurrent(g->dpy, EGL_NO_SURFACE, EGL_NO_SURFACE, g->ctx)) {
        logx("EGL: makeCurrent (0x%04x)", eglGetError());
        goto echec;
    }

    g->create_image = (PFNEGLCREATEIMAGEKHRPROC)eglGetProcAddress("eglCreateImageKHR");
    g->destroy_image = (PFNEGLDESTROYIMAGEKHRPROC)eglGetProcAddress("eglDestroyImageKHR");
    g->target_texture =
        (PFNGLEGLIMAGETARGETTEXTURE2DOESPROC)eglGetProcAddress("glEGLImageTargetTexture2DOES");
    if (!g->create_image || !g->target_texture) { logx("EGL: extensions dma-buf absentes"); goto echec; }

    static const char *vs_src =
        "#version 330 core\n"
        "in vec2 p; out vec2 uv;\n"
        "void main(){ uv = p * 0.5 + 0.5; gl_Position = vec4(p, 0.0, 1.0); }\n";
    /* Passe-même : le scanout est TOP-DOWN, le framebuffer GL aussi (sa ligne 0
     * est la première en mémoire) ; uv = p*0.5+0.5 conserve l'orientation et
     * les canaux (ABGR -> XRGB est l'affaire du pilote, pas du shader). */
    static const char *fs_src =
        "#version 330 core\n"
        "in vec2 uv; uniform sampler2D src; out vec4 o;\n"
        "void main(){ o = texture(src, uv); }\n";
    GLuint vs = glCreateShader(GL_VERTEX_SHADER), fs = glCreateShader(GL_FRAGMENT_SHADER);
    glShaderSource(vs, 1, &vs_src, NULL); glCompileShader(vs);
    glShaderSource(fs, 1, &fs_src, NULL); glCompileShader(fs);
    GLint ok = 0;
    glGetShaderiv(vs, GL_COMPILE_STATUS, &ok); if (!ok) { logx("EGL: shader vertex"); goto echec; }
    glGetShaderiv(fs, GL_COMPILE_STATUS, &ok); if (!ok) { logx("EGL: shader fragment"); goto echec; }
    g->prog = glCreateProgram();
    glAttachShader(g->prog, vs); glAttachShader(g->prog, fs);
    glLinkProgram(g->prog);
    glGetProgramiv(g->prog, GL_LINK_STATUS, &ok); if (!ok) { logx("EGL: link"); goto echec; }
    glUseProgram(g->prog);
    glUniform1i(glGetUniformLocation(g->prog, "src"), 0);

    static const float quad[] = { -1, -1, 1, -1, -1, 1, 1, 1 };
    glGenBuffers(1, &g->vbo);
    glBindBuffer(GL_ARRAY_BUFFER, g->vbo);
    glBufferData(GL_ARRAY_BUFFER, sizeof quad, quad, GL_STATIC_DRAW);
    glGenVertexArrays(1, &g->vao);
    glBindVertexArray(g->vao);
    GLint loc = glGetAttribLocation(g->prog, "p");
    glEnableVertexAttribArray((GLuint)loc);
    glVertexAttribPointer((GLuint)loc, 2, GL_FLOAT, GL_FALSE, 0, 0);
    glGenTextures(1, &g->tex_src);
    /* Sans filtre explicite la texture est INCOMPLÈTE (MIN_FILTER par défaut =
     * mipmap) et l'échantillonnage rend du noir — mesuré 06/12/2026. */
    glBindTexture(GL_TEXTURE_2D, g->tex_src);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST);

    /* destinations : GBM linéaire XRGB2101010 (le format que VAAPI importe) */
    uint64_t lin = DRM_FORMAT_MOD_LINEAR;
    for (int i = 0; i < EGL_DEST; i++) {
        g->bo[i] = gbm_bo_create_with_modifiers(g->gbm, w, h, DRM_FORMAT_XRGB2101010, &lin, 1);
        if (!g->bo[i]) { logx("EGL: gbm_bo_create destination: %s", strerror(errno)); goto echec; }
        g->fd[i] = gbm_bo_get_fd(g->bo[i]);
        if (g->fd[i] < 0) { logx("EGL: gbm_bo_get_fd: %s", strerror(errno)); goto echec; }
        int fds[1] = { g->fd[i] };
        uint32_t off[1] = { gbm_bo_get_offset(g->bo[i], 0) };
        uint32_t pit[1] = { gbm_bo_get_stride(g->bo[i]) };
        EGLint da[24];
        egl_attrs_plans(da, DRM_FORMAT_XRGB2101010, w, h, fds, off, pit, 0, 1);
        EGLImage img = g->create_image(g->dpy, EGL_NO_CONTEXT, EGL_LINUX_DMA_BUF_EXT, NULL, da);
        if (img == EGL_NO_IMAGE_KHR) { logx("EGL: import destination (0x%04x)", eglGetError()); goto echec; }
        glGenTextures(1, &g->tex_dst[i]);
        glBindTexture(GL_TEXTURE_2D, g->tex_dst[i]);
        while (glGetError()) {}
        g->target_texture(GL_TEXTURE_2D, img);
        g->destroy_image(g->dpy, img);   /* la texture garde la référence */
        if (glGetError()) { logx("EGL: texture destination"); goto echec; }
        glGenFramebuffers(1, &g->fbo[i]);
        glBindFramebuffer(GL_FRAMEBUFFER, g->fbo[i]);
        glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, g->tex_dst[i], 0);
        if (glCheckFramebufferStatus(GL_FRAMEBUFFER) != GL_FRAMEBUFFER_COMPLETE) {
            logx("EGL: FBO destination incomplet");
            goto echec;
        }
    }
    if (caps) cap_effective(caps, 0);
    /* Le contexte sera utilisé par le THREAD VIDÉO : le détacher ici, sinon
     * eglMakeCurrent y répond EGL_BAD_ACCESS (0x3002, mesuré 06/12/2026). */
    eglMakeCurrent(g->dpy, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT);
    logx("conversion EGL armée : %dx%d, XRGB2101010 linéaire, %d buffers", w, h, EGL_DEST);
    return g;

echec:
    if (caps) cap_effective(caps, 0);
    egl_ferme(g);
    return NULL;
}

/* Importe le framebuffer de scanout et rend son contenu dans le prochain buffer
 * de destination. Rend un AVFrame DRM_PRIME (X2RGB10LE) ou NULL. */
static AVFrame *egl_convertit(struct egl_conv *g, drmModeFB2 *fb, int card,
                              AVBufferRef *frames)
{
    /* Le contexte est créé par `capture_ouvre` (thread principal) et utilisé
     * ici dans le thread vidéo : EGL est « current » par thread, on le repose. */
    if (eglGetCurrentContext() != g->ctx &&
        !eglMakeCurrent(g->dpy, EGL_NO_SURFACE, EGL_NO_SURFACE, g->ctx)) {
        logx("EGL: makeCurrent dans le thread vidéo (0x%04x)", eglGetError());
        return NULL;
    }
    /* la frame précédente est finie : on relâche son image et ses fds */
    if (g->src_img) { g->destroy_image(g->dpy, g->src_img); g->src_img = EGL_NO_IMAGE_KHR; }
    for (int i = 0; i < g->src_n; i++) { if (g->src_fd[i] >= 0) close(g->src_fd[i]); g->src_fd[i] = -1; }
    g->src_n = 0;

    uint32_t off[4], pit[4];
    for (int i = 0; i < 4 && fb->handles[i]; i++) {
        if (drmPrimeHandleToFD(card, fb->handles[i], DRM_CLOEXEC | DRM_RDWR, &g->src_fd[i]) < 0) {
            for (int k = 0; k < g->src_n; k++) { close(g->src_fd[k]); g->src_fd[k] = -1; }
            g->src_n = 0;
            return NULL;
        }
        off[i] = fb->offsets[i];
        pit[i] = fb->pitches[i];
        g->src_n++;
    }
    if (!g->src_n) return NULL;
    uint64_t mod = (fb->flags & DRM_MODE_FB_MODIFIERS) ? fb->modifier : DRM_FORMAT_MOD_INVALID;

    EGLint sa[40];
    egl_attrs_plans(sa, fb->pixel_format, fb->width, fb->height, g->src_fd, off, pit, mod, g->src_n);
    while (eglGetError() != EGL_SUCCESS) {}
    g->src_img = g->create_image(g->dpy, EGL_NO_CONTEXT, EGL_LINUX_DMA_BUF_EXT, NULL, sa);
    if (g->src_img == EGL_NO_IMAGE_KHR) {
        logx("EGL: import du scanout refusé (0x%04x, %.4s mod=0x%016llx, %d plans)",
             eglGetError(), (const char *)&fb->pixel_format, (unsigned long long)mod, g->src_n);
        for (int k = 0; k < g->src_n; k++) { close(g->src_fd[k]); g->src_fd[k] = -1; }
        g->src_n = 0;
        return NULL;
    }
    glBindTexture(GL_TEXTURE_2D, g->tex_src);
    while (glGetError()) {}
    g->target_texture(GL_TEXTURE_2D, g->src_img);
    if (glGetError()) { logx("EGL: texture du scanout refusée"); return NULL; }
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST);

    int i = g->cur;
    g->cur = (g->cur + 1) % EGL_DEST;
    glBindFramebuffer(GL_FRAMEBUFFER, g->fbo[i]);
    glActiveTexture(GL_TEXTURE0);
    glBindTexture(GL_TEXTURE_2D, g->tex_src);
    glViewport(0, 0, g->w, g->h);
    glDrawArrays(GL_TRIANGLE_STRIP, 0, 4);
    /* Sans barrière, VAAPI lirait le BO pendant que le GPU écrit encore. */
    glFinish();

    AVDRMFrameDescriptor *d = av_mallocz(sizeof(*d));
    if (!d) return NULL;
    d->nb_objects = 1;
    d->objects[0].fd = dup(g->fd[i]);
    d->objects[0].size = (size_t)g->h * gbm_bo_get_stride(g->bo[i]);
    d->objects[0].format_modifier = DRM_FORMAT_MOD_LINEAR;
    d->nb_layers = 1;
    d->layers[0].format = DRM_FORMAT_XRGB2101010;
    d->layers[0].nb_planes = 1;
    d->layers[0].planes[0].pitch = gbm_bo_get_stride(g->bo[i]);
    d->layers[0].planes[0].offset = gbm_bo_get_offset(g->bo[i], 0);

    AVFrame *f = av_frame_alloc();
    if (!f || d->objects[0].fd < 0) {
        if (d) { if (d->objects[0].fd >= 0) close(d->objects[0].fd); av_free(d); }
        av_frame_free(&f);
        return NULL;
    }
    f->hw_frames_ctx = av_buffer_ref(frames);
    f->buf[0] = av_buffer_create((uint8_t *)d, sizeof(*d), libere_desc, NULL, 0);
    f->data[0] = (uint8_t *)d;
    f->format = AV_PIX_FMT_DRM_PRIME;
    f->width = g->w;
    f->height = g->h;
    return f;
}

/* ------------------------------------------------------------------ capture */

struct capture {
    int card;
    char carte[64];           /* chemin du nœud DRM, pour réouvrir après un
                               * changement de scanout (voir capture_reouvre) */
    uint32_t plane;
    uint32_t crtc;            /* CRTC de la plane capturée (cherche le curseur) */
    int w, h;
    uint32_t fourcc;
    uint64_t modifier;
    int refresh;              /* Hz du mode de l'écran capturé */
    int non_importable;       /* format de scanout que VAAPI n'importe pas */
    struct egl_conv *egl;     /* conversion EGL pour AB30 (NULL = chemin direct) */
    cap_t caps;
    AVBufferRef *dev, *frames;
};

/* Monte/retire CAP_SYS_ADMIN en EFFECTIVE (les capacités sont par thread). */
static int cap_effective(cap_t caps, int monter)
{
    cap_value_t cap = CAP_SYS_ADMIN;
    if (cap_set_flag(caps, CAP_EFFECTIVE, 1, &cap, monter ? CAP_SET : CAP_CLEAR))
        return -1;
    return cap_set_proc(caps);
}

static drmModeFB2 *fb2_privilegie(struct capture *c, uint32_t id)
{
    cap_value_t cap = CAP_SYS_ADMIN;
    drmModeFB2 *fb;
    if (cap_set_flag(c->caps, CAP_EFFECTIVE, 1, &cap, CAP_SET) || cap_set_proc(c->caps))
        return NULL;
    fb = drmModeGetFB2(c->card, id);
    if (cap_set_flag(c->caps, CAP_EFFECTIVE, 1, &cap, CAP_CLEAR) || cap_set_proc(c->caps)) {
        drmModeFreeFB2(fb);
        return NULL;
    }
    return fb;
}

static enum AVPixelFormat pix_du_fourcc(uint32_t f)
{
    switch (f) {
    case DRM_FORMAT_ARGB2101010: case DRM_FORMAT_XRGB2101010: return AV_PIX_FMT_X2RGB10LE;
    case DRM_FORMAT_ABGR2101010: case DRM_FORMAT_XBGR2101010: return AV_PIX_FMT_X2BGR10LE;
    case DRM_FORMAT_ARGB8888: return AV_PIX_FMT_BGRA;
    case DRM_FORMAT_XRGB8888: return AV_PIX_FMT_BGR0;
    case DRM_FORMAT_ABGR8888: return AV_PIX_FMT_RGBA;
    case DRM_FORMAT_XBGR8888: return AV_PIX_FMT_RGB0;
    case DRM_FORMAT_NV12:     return AV_PIX_FMT_NV12;
    default:                  return AV_PIX_FMT_NONE;
    }
}

/* Nom DRM d'un type de connecteur, tel que le kernel le nomme dans sysfs et
 * que KScreen/KWin l'affichent (DP-1, HDMI-A-1, eDP-1…). */
static const char *connecteur_type_nom(uint32_t t)
{
    switch (t) {
    case DRM_MODE_CONNECTOR_VGA: return "VGA";
    case DRM_MODE_CONNECTOR_DVII: return "DVI-I";
    case DRM_MODE_CONNECTOR_DVID: return "DVI-D";
    case DRM_MODE_CONNECTOR_DVIA: return "DVI-A";
    case DRM_MODE_CONNECTOR_Composite: return "Composite";
    case DRM_MODE_CONNECTOR_SVIDEO: return "SVIDEO";
    case DRM_MODE_CONNECTOR_LVDS: return "LVDS";
    case DRM_MODE_CONNECTOR_Component: return "Component";
    case DRM_MODE_CONNECTOR_9PinDIN: return "DIN";
    case DRM_MODE_CONNECTOR_DisplayPort: return "DP";
    case DRM_MODE_CONNECTOR_HDMIA: return "HDMI-A";
    case DRM_MODE_CONNECTOR_HDMIB: return "HDMI-B";
    case DRM_MODE_CONNECTOR_TV: return "TV";
    case DRM_MODE_CONNECTOR_eDP: return "eDP";
    case DRM_MODE_CONNECTOR_VIRTUAL: return "Virtual";
    case DRM_MODE_CONNECTOR_DSI: return "DSI";
    case DRM_MODE_CONNECTOR_DPI: return "DPI";
    case DRM_MODE_CONNECTOR_WRITEBACK: return "Writeback";
    case DRM_MODE_CONNECTOR_USB: return "USB";
    default: return "";
    }
}

/* Valeur entière d'une propriété atomique d'un objet DRM (CRTC_ID d'un
 * connecteur, type d'une plane). 1 = trouvée. */
static int prop_entier(int card, uint32_t objet, uint32_t type, const char *nom,
                       uint64_t *valeur)
{
    drmModeObjectProperties *pr = drmModeObjectGetProperties(card, objet, type);
    if (!pr)
        return 0;
    int ok = 0;
    for (uint32_t j = 0; j < pr->count_props && !ok; j++) {
        drmModePropertyRes *p = drmModeGetProperty(card, pr->props[j]);
        if (!p)
            continue;
        if (!strcmp(p->name, nom)) {
            *valeur = pr->prop_values[j];
            ok = 1;
        }
        drmModeFreeProperty(p);
    }
    drmModeFreeObjectProperties(pr);
    return ok;
}

/* Valeur de `"clé"` au PREMIER NIVEAU de l'objet [deb, fin) du JSON de
 * kscreen-doctor : les sous-objets et tableaux (modes…) sont sautés, car ils
 * portent eux-mêmes un « name » (celui du mode) avant celui de la sortie.
 * Pointeur sur le début de la valeur, NULL si absente. */
static const char *json_valeur(const char *deb, const char *fin, const char *cle)
{
    int prof = 0;
    const char *p = deb;
    size_t lcle = strlen(cle);
    if (p < fin && *p == '{')
        p++;
    while (p < fin) {
        char c = *p;
        if (c == '"') {
            const char *q = strchr(p + 1, '"');
            if (!q || q >= fin)
                return NULL;
            if (prof == 0 && (size_t)(q - (p + 1)) == lcle &&
                !strncmp(p + 1, cle, lcle)) {
                const char *v = q + 1;
                while (v < fin && (*v == ' ' || *v == '\t' || *v == '\n' || *v == '\r'))
                    v++;
                if (v < fin && *v == ':') {
                    v++;
                    while (v < fin && (*v == ' ' || *v == '\t' || *v == '\n' || *v == '\r'))
                        v++;
                    return v < fin ? v : NULL;
                }
            }
            p = q + 1;
            continue;
        }
        if (c == '{' || c == '[') {
            prof++;
        } else if (c == '}' || c == ']') {
            if (prof == 0)
                break;
            prof--;
        }
        p++;
    }
    return NULL;
}

static int json_entier(const char *deb, const char *fin, const char *cle, long *valeur)
{
    const char *v = json_valeur(deb, fin, cle);
    if (!v)
        return 0;
    char *e;
    long n = strtol(v, &e, 10);
    if (e == v || e > fin)
        return 0;
    *valeur = n;
    return 1;
}

static int json_chaine(const char *deb, const char *fin, const char *cle, char *sortie, size_t len)
{
    const char *v = json_valeur(deb, fin, cle);
    if (!v || *v != '"')
        return 0;
    v++;
    const char *q = strchr(v, '"');
    if (!q || q >= fin)
        return 0;
    size_t n = (size_t)(q - v);
    if (n >= len)
        return 0;
    memcpy(sortie, v, n);
    sortie[n] = 0;
    return 1;
}

/* Nom de la sortie primaire du bureau : `priority == 1` dans
 * `kscreen-doctor -j` parmi les sorties actives (un clone éventuel est
 * écarté). C'est le seul endroit où KDE expose le choix « écran principal ».
 * 0 si KScreen est indisponible (console, gamescope) : l'appelant garde son
 * repli. */
static int sortie_primaire(char *nom, size_t len)
{
    nom[0] = 0;
    /* `timeout` : kscreen-doctor ne doit jamais figer le démon si le compositeur
     * ne répond pas (même principe que les clients shell de la socket). */
    FILE *f = popen("timeout 2s kscreen-doctor -j 2>/dev/null", "r");
    if (!f)
        return 0;
    char *json = NULL;
    size_t taille = 0, cap = 0;
    char buf[4096];
    size_t n;
    while ((n = fread(buf, 1, sizeof buf, f)) > 0) {
        if (taille + n + 1 > cap) {
            cap = (taille + n + 1) * 2;
            char *p = realloc(json, cap);
            if (!p) {
                free(json);
                pclose(f);
                return 0;
            }
            json = p;
        }
        memcpy(json + taille, buf, n);
        taille += n;
    }
    int st = pclose(f);
    if (!json || st != 0) {
        free(json);
        return 0;
    }
    json[taille] = 0;

    int trouve_clone = 0;
    for (char *p = strstr(json, "\"priority\""); p;
         p = strstr(p + 1, "\"priority\"")) {
        char *q = p + strlen("\"priority\"");
        while (*q == ' ' || *q == '\t' || *q == '\n' || *q == '\r')
            q++;
        if (*q != ':')
            continue;
        q++;
        char *e;
        long prio = strtol(q, &e, 10);
        if (e == q || prio != 1)
            continue;
        /* Délimite l'objet { … } qui contient cette priorité. */
        int prof = 0;
        char *deb = NULL;
        for (char *r = p; r >= json; r--) {
            if (*r == '}') {
                prof++;
            } else if (*r == '{') {
                if (prof == 0) {
                    deb = r;
                    break;
                }
                prof--;
            }
        }
        if (!deb)
            continue;
        prof = 0;
        char *fin = NULL;
        for (char *r = p; *r; r++) {
            if (*r == '{') {
                prof++;
            } else if (*r == '}') {
                if (prof == 0) {
                    fin = r;
                    break;
                }
                prof--;
            }
        }
        if (!fin)
            continue;
        long actif = 1, clone = 0;
        json_entier(deb, fin, "enabled", &actif);
        json_entier(deb, fin, "replicationSource", &clone);
        if (!actif)
            continue;
        char candidat[64];
        if (!json_chaine(deb, fin, "name", candidat, sizeof candidat))
            continue;
        if (clone == 0) {
            snprintf(nom, len, "%s", candidat);
            free(json);
            return 1;
        }
        if (!trouve_clone) {
            snprintf(nom, len, "%s", candidat);
            trouve_clone = 1;
        }
    }
    free(json);
    return nom[0] != 0;
}

/* CRTC du connecteur `nom` (DP-1, HDMI-A-1…) tel que KScreen le nomme :
 * propriété atomique CRTC_ID (vérité sous KWin atomique), repli encoder_id
 * legacy. 0 si absent ou écran débranché. */
static uint32_t crtc_du_connecteur(int card, const char *nom)
{
    drmModeRes *res = drmModeGetResources(card);
    if (!res)
        return 0;
    uint32_t crtc = 0;
    for (int i = 0; i < res->count_connectors && !crtc; i++) {
        uint32_t id = res->connectors[i];
        drmModeConnector *co = drmModeGetConnector(card, id);
        if (!co)
            continue;
        char cn[64];
        snprintf(cn, sizeof cn, "%s-%u", connecteur_type_nom(co->connector_type),
                 co->connector_type_id);
        if (!strcmp(cn, nom) && co->connection == DRM_MODE_CONNECTED) {
            uint64_t v = 0;
            if (prop_entier(card, id, DRM_MODE_OBJECT_CONNECTOR, "CRTC_ID", &v) && v)
                crtc = (uint32_t)v;
            if (!crtc && co->encoder_id) {
                drmModeEncoder *enc = drmModeGetEncoder(card, co->encoder_id);
                if (enc) {
                    crtc = enc->crtc_id;
                    drmModeFreeEncoder(enc);
                }
            }
        }
        drmModeFreeConnector(co);
    }
    drmModeFreeResources(res);
    return crtc;
}

/* Plane PRIMAIRE active du CRTC donné : ce qui porte le bureau scanné. */
static uint32_t plane_primaire(int card, uint32_t crtc)
{
    if (!crtc)
        return 0;
    drmModePlaneRes *pr = drmModeGetPlaneResources(card);
    if (!pr)
        return 0;
    uint32_t trouve = 0;
    for (uint32_t i = 0; i < pr->count_planes && !trouve; i++) {
        drmModePlane *pl = drmModeGetPlane(card, pr->planes[i]);
        if (!pl)
            continue;
        uint32_t id = pl->plane_id;
        uint64_t type = 0;
        if (pl->crtc_id == crtc && pl->fb_id &&
            prop_entier(card, id, DRM_MODE_OBJECT_PLANE, "type", &type) &&
            type == DRM_PLANE_TYPE_PRIMARY)
            trouve = id;
        drmModeFreePlane(pl);
    }
    drmModeFreePlaneResources(pr);
    return trouve;
}

static int capture_ouvre(struct capture *c, const char *card)
{
    memset(c, 0, sizeof *c);
    c->card = -1;
    c->caps = cap_get_proc();
    if (!c->caps) return -1;
    cap_value_t cap = CAP_SYS_ADMIN;
    if (cap_set_flag(c->caps, CAP_EFFECTIVE, 1, &cap, CAP_SET) || cap_set_proc(c->caps)) {
        logx("CAP_SYS_ADMIN absent : setcap cap_sys_admin+p sur le binaire");
        return -1;
    }
    if (cap_set_flag(c->caps, CAP_EFFECTIVE, 1, &cap, CAP_CLEAR) || cap_set_proc(c->caps))
        return -1;

    c->card = open(card, O_RDWR | O_CLOEXEC);
    if (c->card < 0) { logx("open %s: %s", card, strerror(errno)); return -1; }
    snprintf(c->carte, sizeof c->carte, "%s", card);
    drmSetClientCap(c->card, DRM_CLIENT_CAP_UNIVERSAL_PLANES, 1);
    /* SANS le cap atomic, libdrm ne rend PAS les propriétés atomiques de plane
     * (FB_ID, CRTC_X/CRTC_Y, CRTC_W/H) : la position du curseur devient
     * illisible alors que la plane est bien active (constaté 21/11/2026). */
    drmSetClientCap(c->card, DRM_CLIENT_CAP_ATOMIC, 1);

    /* Choix de l'écran capturé : la sortie PRIMAIRE du bureau (KDE/KScreen)
     * quand elle est connue, pas la première plane active dans l'ordre du
     * registre DRM — avec deux écrans allumés cet ordre n'a rien à voir avec
     * l'écran principal. Repli : une plane PRIMAIRE active, puis l'ancien
     * comportement (première plane active). */
    char primaire[64];
    if (sortie_primaire(primaire, sizeof primaire)) {
        uint32_t crtc_prim = crtc_du_connecteur(c->card, primaire);
        if (crtc_prim)
            c->plane = plane_primaire(c->card, crtc_prim);
        if (c->plane)
            logx("écran primaire %s (crtc %u) → plane %u", primaire, crtc_prim, c->plane);
        else
            logx("écran primaire %s : plane primaire introuvable (crtc %u)", primaire,
                 crtc_prim);
    }
    if (!c->plane) {
        drmModePlaneRes *res = drmModeGetPlaneResources(c->card);
        if (!res) { logx("GetPlaneResources: %s", strerror(errno)); return -1; }
        uint32_t quelconque = 0;
        for (uint32_t i = 0; i < res->count_planes && !c->plane; i++) {
            drmModePlane *pl = drmModeGetPlane(c->card, res->planes[i]);
            if (!pl) continue;
            if (pl->fb_id) {
                uint64_t type = 0;
                if (!quelconque) quelconque = pl->plane_id;
                if (prop_entier(c->card, pl->plane_id, DRM_MODE_OBJECT_PLANE, "type", &type) &&
                    type == DRM_PLANE_TYPE_PRIMARY)
                    c->plane = pl->plane_id;
            }
            drmModeFreePlane(pl);
        }
        if (!c->plane) c->plane = quelconque;
        drmModeFreePlaneResources(res);
    }
    if (!c->plane) { logx("aucune plane active"); return -1; }

    drmModePlane *pl = drmModeGetPlane(c->card, c->plane);
    drmModeFB2 *fb = fb2_privilegie(c, pl->fb_id);
    if (pl && pl->crtc_id) {
        c->crtc = pl->crtc_id;
        drmModeCrtc *cr = drmModeGetCrtc(c->card, pl->crtc_id);
        if (cr) {
            c->refresh = cr->mode_valid ? cr->mode.vrefresh : 0;
            drmModeFreeCrtc(cr);
        }
    }
    drmModeFreePlane(pl);
    if (!fb) { logx("GetFB2 initial: échec"); return -1; }
    c->w = fb->width;
    c->h = fb->height;
    c->fourcc = fb->pixel_format;
    c->modifier = (fb->flags & DRM_MODE_FB_MODIFIERS) ? fb->modifier : DRM_FORMAT_MOD_INVALID;
    drmModeFreeFB2(fb);

    enum AVPixelFormat pix = pix_du_fourcc(c->fourcc);
    if (pix == AV_PIX_FMT_NONE) { logx("fourcc 0x%08x non géré", c->fourcc); return -1; }

    /* ABGR2101010 (AB30) : ni `vaapi_drm_format_map` (ffmpeg 9) ni libva n'ont
     * de fourcc 10 bits BGR, donc `hwmap` rejette chaque frame. On passe donc
     * par une conversion EGL (import du scanout, avec DCC et tous ses plans,
     * puis passe GL vers un XRGB2101010 linéaire que VAAPI importe). Si EGL
     * refuse, on retombe sur le refus PROPRE : le démon reste vivant, la
     * demande est retirée (thread_video, r == 2) et la capture repart seule si
     * le scanout change de format (AR30/XR24, fermeture d'un jeu, changement de
     * mode). Voir AGENTS.md § « Scanout AB30 ». */
    const char *force_egl = getenv("GPAD_EGL");   /* banc : forcer la voie EGL */
    if (c->fourcc == DRM_FORMAT_ABGR2101010 || (force_egl && *force_egl != '0')) {
        c->egl = egl_ouvre(card, c->w, c->h, c->caps);
        if (!c->egl) {
            if (c->fourcc == DRM_FORMAT_ABGR2101010) {
                c->non_importable = 1;
                logx("scanout ABGR2101010 : conversion EGL impossible, capture refusée");
                return 0;
            }
            logx("conversion EGL demandée (GPAD_EGL) mais indisponible : chemin direct");
        } else {
            pix = AV_PIX_FMT_X2RGB10LE;
        }
    }

    if (av_hwdevice_ctx_create(&c->dev, AV_HWDEVICE_TYPE_DRM, card, NULL, 0) < 0) {
        logx("hwdevice DRM: échec");
        return -1;
    }
    c->frames = av_hwframe_ctx_alloc(c->dev);
    AVHWFramesContext *fc = (AVHWFramesContext *)c->frames->data;
    fc->format = AV_PIX_FMT_DRM_PRIME;
    fc->sw_format = pix;
    fc->width = c->w;
    fc->height = c->h;
    if (av_hwframe_ctx_init(c->frames) < 0) { logx("frames ctx DRM: échec"); return -1; }
    logx("capture: plane %u %dx%d fourcc 0x%08x, écran %d Hz", c->plane, c->w, c->h, c->fourcc,
         c->refresh);
    return 0;
}

/* Réouvre la capture après un changement de scanout (résolution ou format) :
 * le jeu se ferme ou change de mode. Le device, le contexte VAAPI et les
 * frames appartiennent à l'ancienne taille — on les relâche avant de repartir,
 * `capture_ouvre` remettant la structure à zéro. Le chemin du nœud DRM est
 * conservé dans la structure exprès (la carte ne change pas). */
static int capture_reouvre(struct capture *c)
{
    char carte[64];
    snprintf(carte, sizeof carte, "%s", c->carte);
    if (c->egl) { egl_ferme(c->egl); c->egl = NULL; }
    if (c->frames) av_buffer_unref(&c->frames);
    if (c->dev) av_buffer_unref(&c->dev);
    if (c->card >= 0) close(c->card);
    if (c->caps) { cap_free(c->caps); c->caps = NULL; }
    return capture_ouvre(c, carte);
}

static void libere_desc(void *opaque, uint8_t *data)
{
    AVDRMFrameDescriptor *d = (AVDRMFrameDescriptor *)data;
    (void)opaque;
    for (int i = 0; i < d->nb_objects; i++)
        if (d->objects[i].fd >= 0) close(d->objects[i].fd);
    av_free(d);
}

static uint32_t capture_fb_courant(struct capture *c)
{
    drmModePlane *pl = drmModeGetPlane(c->card, c->plane);
    if (!pl) return 0;
    uint32_t fb = pl->fb_id;
    drmModeFreePlane(pl);
    return fb;
}

/* 0 = ok, 1 = rien à capturer (on retente), 2 = format non importable (on
 * n'insiste pas), <0 = le scanout a changé de taille/format : l'appelant
 * réouvre la capture (voir thread_video). */
static int capture_frame(struct capture *c, AVFrame **out)
{
    drmModePlane *pl = drmModeGetPlane(c->card, c->plane);
    if (!pl) return 1;
    uint32_t fb_id = pl->fb_id;
    drmModeFreePlane(pl);
    if (!fb_id) return 1;

    drmModeFB2 *fb = fb2_privilegie(c, fb_id);
    if (!fb) return 1;
    if (!fb->handles[0]) { drmModeFreeFB2(fb); return 1; }
    if ((int)fb->width != c->w || (int)fb->height != c->h || fb->pixel_format != c->fourcc) {
        logx("scanout changé (%ux%u 0x%08x, capture %dx%d 0x%08x)", fb->width, fb->height,
             fb->pixel_format, c->w, c->h, c->fourcc);
        drmModeFreeFB2(fb);
        return -1;
    }

    if (c->non_importable) { drmModeFreeFB2(fb); return 2; }

    /* AB30 : la frame ne vient pas du scanout mais de la conversion EGL */
    if (c->egl) {
        AVFrame *f = egl_convertit(c->egl, fb, c->card, c->frames);
        drmModeFreeFB2(fb);
        if (!f) return 1;
        *out = f;
        return 0;
    }

    int fd;
    if (drmPrimeHandleToFD(c->card, fb->handles[0], O_RDONLY, &fd) < 0) {
        drmModeFreeFB2(fb);
        return 1;
    }
    uint64_t mod = (fb->flags & DRM_MODE_FB_MODIFIERS) ? fb->modifier : c->modifier;

    /* ARGB2101010 -> XRGB2101010 : même layout, alpha 0b11 (scanout opaque) */
    uint32_t cour = fb->pixel_format;
    if (cour == DRM_FORMAT_ARGB2101010) cour = DRM_FORMAT_XRGB2101010;
    if (cour == DRM_FORMAT_ABGR2101010) cour = DRM_FORMAT_XBGR2101010;

    AVDRMFrameDescriptor *d = av_mallocz(sizeof(*d));
    d->nb_objects = 1;
    d->objects[0].fd = fd;
    d->objects[0].size = (size_t)fb->height * fb->pitches[0];
    d->objects[0].format_modifier = mod;
    d->nb_layers = 1;
    d->layers[0].format = cour;
    d->layers[0].nb_planes = 1;
    d->layers[0].planes[0].pitch = fb->pitches[0];

    AVFrame *f = av_frame_alloc();
    f->hw_frames_ctx = av_buffer_ref(c->frames);
    f->buf[0] = av_buffer_create((uint8_t *)d, sizeof(*d), libere_desc, NULL, 0);
    f->data[0] = (uint8_t *)d;
    f->format = AV_PIX_FMT_DRM_PRIME;
    f->width = fb->width;
    f->height = fb->height;
    drmModeFreeFB2(fb);
    *out = f;
    return 0;
}

/* -------------------------------------------------------------------- état */

/* Le curseur DRM vit sur une plane SÉPARÉE : il n'est jamais dans le
 * framebuffer capturé. « Afficher » = le relire et le mélanger dans la surface
 * NV12 que l'encodeur va consommer.
 *
 * Pourquoi pas `overlay_vaapi` (le plan initial) : ce filtre n'évalue `x`/`y`
 * qu'à la configuration de son entrée (FFmpeg 9), un curseur qui bouge ne suit
 * donc pas. `vaGetImage`+`vaPutImage` corrompait toute la frame (blit NV12 sur
 * surface tuilée), `vaDeriveImage` + écriture du seul rectangle fonctionne et
 * ne copie rien. */
struct curseur {
    uint32_t plane;          /* plane DRM de type CURSOR (0 = pas encore cherchée) */
    uint32_t fb;             /* dernier framebuffer d'image lu */
    uint8_t *pixels;         /* ARGB mappé (dumb buffer) */
    size_t pixels_len;
    int pitch, w, h;
    int opaque;              /* XRGB8888 : alpha implicite à 255 */
    /* ids des propriétés atomiques de la plane : en mode atomique,
     * `drmModeGetPlane` renvoie crtc_x/y = 0 (la position ne vit que dans les
     * propriétés CRTC_X/CRTC_Y) — mesuré le 21/11/2026, curseur collé en 0,0 */
    uint32_t prop_fb, prop_x, prop_y, prop_w, prop_h;
    int64_t dernier_essai;   /* recherche de la plane (1/s max) */
    int echec_logge;         /* VAAPI ou le mapping a refusé : on n'insiste plus */
};

struct etat {
    struct config cfg;
    struct capture cap;
    struct curseur cur;

    pthread_mutex_t verrou;
    volatile int arret;
    char tampon[256];

    int enc_ouvert;
    AVCodecContext *enc;
    AVFilterGraph *graphe;
    AVFilterContext *src, *sink;

    /* enregistrement */
    int rec_demande, rec_actif;
    /* PID du jeu qui tournait au démarrage de l'enregistrement (`pids=` de
     * `running.txt`, séparés par des virgules). Vide = enregistrement lancé
     * hors jeu : rien à surveiller, il ne s'arrête pas tout seul. */
    char rec_jeu[256];
    char rec_fichier[600], rec_part[640];
    int64_t rec_debut, t0;
    AVFormatContext *mux;
    int v_index, a_index_mux;
    int audio_actif;
    /* Paramètres du flux audio, copiés une fois. L'encodeur AAC lui-même est
     * RECRÉÉ À CHAQUE SESSION : le réutiliser après un drain n'est pas garanti
     * (ffmpeg-devel, « avcodec/nvenc: fix flushing for encoder-reuse » : après
     * `send_frame(NULL)` + flush, les paquets suivants sortent avec un état
     * incohérent — mesuré ici : pts invalides puis EOF définitif, donc plus
     * aucune piste audio dans les clips 2 et suivants). Un encodeur neuf par
     * session coûte quelques ms et supprime toute cette classe de bugs. */
    AVCodecParameters *audio_par;
    AVRational audio_tb;
    double rec_duree;
    /* Origine d'horodatage du mp4, en µs, relative à `t0` : un fichier ouvert
     * en cours de session doit démarrer à 0 (sinon sa piste commence à t0 :
     * mesuré 9,4 s de durée pour 5 s capturées). UNE seule origine pour les
     * deux flux — un recalage par flux décalait l'audio de la latence de son
     * tampon (~0,9 s constaté). */
    /* Curseur de la capture EN COURS seulement (`record.start` avec
     * `"curseur":"affiche"|"masque"`) : -1 = suit recorder.conf. Évite
     * d'écrire un réglage persistant pour une seule vidéo. */
    int curseur_session;
    int64_t rec_off_us;
    /* Correction d'origine de la piste audio (échelle t0), posée au premier
     * paquet de la session : l'encodeur garde une chronologie cumulative (ses
     * pts ne reculent jamais), le fichier repart de 0. */
    int64_t audio_off;
    int audio_off_pret;      /* origine audio connue pour cette session */

    /* replay */
    int replay_demande, replay_actif;
    AVFormatContext *seg;
    char seg_liste[600];
    double ring_sec;

    int64_t frames;
    int fps_enc;              /* cadence déclarée à l'encodeur */
    int forcer_idr;
    int attendre_idr;
    /* PTS de la dernière image clé (µs, échelle t0) : en VFR le GOP de
     * `fps_enc` IMAGES peut durer des dizaines de secondes, l'anneau restait
     * alors sans segment clos (sauvegarde refusée « anneau vide »). */
    int64_t dernier_idr;
    AVPacket *premiers[8];
    int nb_premiers;
    uint8_t *extradata;
    int extradata_size;
    int srv;             /* socket d'écoute (fermée à l'arrêt) */
    int sauvegarde;      /* sauvegarde en cours : la purge ne supprime rien */
    int redemarrer;      /* reload : fermer moteur + sorties, tout réouvrir */
    int reload_demande;  /* config relue : appliquée dès qu'aucun mp4 n'est ouvert */
    int auto_lance;      /* le replay tourne parce que l'automatisme l'a démarré */
    int capture_signalee;/* format non importable déjà signalé (une fois) */
    struct garde *garde; /* maintien de la sortie audio pendant une session */
    char erreur[256];
};

static void erreur(struct etat *e, const char *fmt, ...)
{
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(e->erreur, sizeof e->erreur, fmt, ap);
    va_end(ap);
    logx("%s", e->erreur);
}

static void horodate(char *dst, size_t n)
{
    time_t t = time(NULL);
    struct tm tm;
    localtime_r(&t, &tm);
    strftime(dst, n, "%Y-%m-%d_%H-%M-%S", &tm);
}

/* ------------------------------------------------------------------ curseur */

/* Plane DRM de type CURSOR pour notre CRTC (0 = aucune pour l'instant).
 *
 * Deux cas : la plane est active sur le CRTC (`crtc_id`) ou elle est libre
 * (`crtc_id` 0) — KWin la détache quand le pointeur sort/est masqué, et une
 * plane libre reste utilisable si `possible_crtcs` couvre notre CRTC. Chercher
 * seulement `crtc_id == crtc` ratait la plane au démarrage (constaté
 * 21/11/2026), et le cache la gardait « introuvable » pour toute la session. */
static uint32_t curseur_plane_trouve(int card, uint32_t crtc)
{
    drmModeRes *res = drmModeGetResources(card);
    int idx = -1;
    for (int i = 0; res && i < res->count_crtcs; i++)
        if (res->crtcs[i] == crtc)
            idx = i;
    drmModeFreeResources(res);

    drmModePlaneRes *pr = drmModeGetPlaneResources(card);
    if (!pr)
        return 0;
    uint32_t actif = 0, libre = 0;
    for (uint32_t i = 0; i < pr->count_planes && !actif; i++) {
        drmModePlane *pl = drmModeGetPlane(card, pr->planes[i]);
        if (!pl)
            continue;
        uint32_t id = pl->plane_id, cid = pl->crtc_id, possibles = pl->possible_crtcs;
        drmModeFreePlane(pl);
        drmModeObjectProperties *props =
            drmModeObjectGetProperties(card, id, DRM_MODE_OBJECT_PLANE);
        if (!props)
            continue;
        int type = -1;
        for (uint32_t j = 0; j < props->count_props; j++) {
            drmModePropertyRes *p = drmModeGetProperty(card, props->props[j]);
            if (p) {
                if (!strcmp(p->name, "type"))
                    type = (int)props->prop_values[j];
                drmModeFreeProperty(p);
            }
        }
        drmModeFreeObjectProperties(props);
        if (type != DRM_PLANE_TYPE_CURSOR)
            continue;
        if (cid == crtc)
            actif = id;
        else if (!libre && idx >= 0 && (possibles & (1u << idx)))
            libre = id;
    }
    drmModeFreePlaneResources(pr);
    return actif ? actif : libre;
}

/* Ids des propriétés utiles d'une plane (0 = absente). */
static void curseur_props(int card, struct curseur *cu, uint32_t plane)
{
    cu->prop_fb = cu->prop_x = cu->prop_y = cu->prop_w = cu->prop_h = 0;
    drmModeObjectProperties *pr = drmModeObjectGetProperties(card, plane, DRM_MODE_OBJECT_PLANE);
    if (!pr) {
        logx("curseur: propriétés de la plane %u illisibles", plane);
        return;
    }
    for (uint32_t j = 0; j < pr->count_props; j++) {
        drmModePropertyRes *p = drmModeGetProperty(card, pr->props[j]);
        if (!p)
            continue;
        if (!strcmp(p->name, "FB_ID")) cu->prop_fb = p->prop_id;
        else if (!strcmp(p->name, "CRTC_X")) cu->prop_x = p->prop_id;
        else if (!strcmp(p->name, "CRTC_Y")) cu->prop_y = p->prop_id;
        else if (!strcmp(p->name, "CRTC_W")) cu->prop_w = p->prop_id;
        else if (!strcmp(p->name, "CRTC_H")) cu->prop_h = p->prop_id;
        drmModeFreeProperty(p);
    }
    drmModeFreeObjectProperties(pr);
}

/* Pixels ARGB du curseur : relus seulement quand l'image change (le
 * framebuffer du curseur est réutilisé, seule son image et sa position
 * bougent). KWin le crée en dumb buffer, donc mappable ; un buffer GBM
 * renverrait une erreur, on le dit une fois et on laisse le curseur masqué. */
static void curseur_charge(struct capture *c, struct curseur *cu, uint32_t fb_id)
{
    if (cu->pixels) {
        munmap(cu->pixels, cu->pixels_len);
        cu->pixels = NULL;
        cu->pixels_len = 0;
    }
    cu->fb = fb_id;
    drmModeFB2 *fb = fb2_privilegie(c, fb_id);
    if (!fb)
        return;
    uint32_t format = fb->pixel_format;
    int argb = format == DRM_FORMAT_ARGB8888;
    int xrgb = format == DRM_FORMAT_XRGB8888;
    uint32_t handle = fb->handles[0];
    int w = (int)fb->width, h = (int)fb->height;
    uint64_t modif = (fb->flags & DRM_MODE_FB_MODIFIERS) ? fb->modifier : DRM_FORMAT_MOD_LINEAR;
    drmModeFreeFB2(fb);
    if (!argb && !xrgb) {
        logx("curseur: format 0x%08x non géré (ARGB8888 attendu)", format);
        cu->echec_logge = 1;
        return;
    }
    if (modif != DRM_FORMAT_MOD_LINEAR) {
        /* un buffer tuilé ne se lit pas comme un tableau de pixels */
        logx("curseur: framebuffer tuilé (modifier 0x%llx) : masqué", (unsigned long long)modif);
        cu->echec_logge = 1;
        return;
    }
    /* Dumb buffer : le noyau donne un offset pour mmap. Le pitch n'est pas
     * exposé pour un buffer déjà créé ; pour un curseur il vaut width*4
     * (largeurs 64/128/256, toutes alignées). */
    uint64_t offset = 0;
    if (drmModeMapDumbBuffer(c->card, handle, &offset) != 0) {
        logx("curseur: plane non mappable (pas un dumb buffer) : masqué");
        cu->echec_logge = 1;
        return;
    }
    size_t len = (size_t)w * 4 * (size_t)h;
    void *ptr = mmap(NULL, len, PROT_READ, MAP_SHARED, c->card, (off_t)offset);
    if (ptr == MAP_FAILED) {
        logx("curseur: mmap du dumb buffer: %s", strerror(errno));
        cu->echec_logge = 1;
        return;
    }
    cu->pixels = ptr;
    cu->pitch = w * 4;
    /* ARGB : px[3] = 0 veut dire TRANSPARENT (le curseur dessine sa forme) ;
     * XRGB n'a pas d'alpha du tout, tout est opaque. */
    cu->opaque = xrgb;
    cu->w = w;
    cu->h = h;
    cu->pixels_len = len;
}

/* RGB -> YUV BT.709 limité, l'espace de l'encodage HD. */
static inline void rgb_vers_yuv(int r, int g, int b, int *y, int *u, int *v)
{
    *y = (int)(16.0 + (219.0 / 255.0) * (0.2126 * r + 0.7152 * g + 0.0722 * b) + 0.5);
    *u = (int)(128.0 + (224.0 / 255.0) * (-0.1146 * r - 0.3854 * g + 0.5 * b) + 0.5);
    *v = (int)(128.0 + (224.0 / 255.0) * (0.5 * r - 0.4542 * g - 0.0458 * b) + 0.5);
}

/* Mélange le curseur dans la surface que l'encodeur va lire. Ne fait rien si
 * le réglage est « masqué », si le curseur n'est pas visible, ou si le pilote a
 * déjà refusé une fois (on ne spamme pas le journal à 60 Hz). */
static void curseur_melange(struct etat *e, AVFrame *vf)
{
    struct curseur *cu = &e->cur;
    int curseur_on = e->curseur_session >= 0 ? e->curseur_session : e->cfg.curseur;
    if (!curseur_on || cu->echec_logge || !vf->hw_frames_ctx)
        return;
    AVHWFramesContext *fc = (AVHWFramesContext *)vf->hw_frames_ctx->data;
    if (!fc || fc->format != AV_PIX_FMT_VAAPI || !fc->device_ctx)
        return;
    if (fc->sw_format != AV_PIX_FMT_NV12) {
        /* 10 bits (p010) : Layout différent, non traité — le dire une fois. */
        logx("curseur: surface %d non gérée (NV12 seulement)", (int)fc->sw_format);
        cu->echec_logge = 1;
        return;
    }
    if (!cu->plane) {
        /* une fois par seconde au plus : la plane peut apparaître/disparaître
         * (KWin détache le curseur), ce n'est pas une erreur définitive */
        int64_t t = maintenant_us();
        if (cu->dernier_essai && t - cu->dernier_essai < 250000)
            return;
        cu->dernier_essai = t;
        cu->plane = curseur_plane_trouve(e->cap.card, e->cap.crtc);
        if (!cu->plane)
            return;
        curseur_props(e->cap.card, cu, cu->plane);
        logx("curseur: plane %u (crtc %u)", cu->plane, e->cap.crtc);
    }
    if (!cu->prop_fb)
        curseur_props(e->cap.card, cu, cu->plane);
    drmModeObjectProperties *pr =
        drmModeObjectGetProperties(e->cap.card, cu->plane, DRM_MODE_OBJECT_PLANE);
    if (!pr)
        return;
    uint32_t fb = 0;
    int cx = 0, cy = 0, cw = 0, ch = 0;
    for (uint32_t j = 0; j < pr->count_props; j++) {
        uint32_t id = pr->props[j];
        uint64_t v = pr->prop_values[j];
        if (id == cu->prop_fb) fb = (uint32_t)v;
        else if (id == cu->prop_x) cx = (int)(int32_t)v;
        else if (id == cu->prop_y) cy = (int)(int32_t)v;
        else if (id == cu->prop_w) cw = (int)v;
        else if (id == cu->prop_h) ch = (int)v;
    }
    drmModeFreeObjectProperties(pr);
    if (!fb) {
        /* Plane inactive : KWin en change (il y en a quatre de type CURSOR) ou
         * détache le curseur. Garder l'ancienne en cache faisait lire la
         * position d'une frame périmée — curseur absent ou au mauvais endroit.
         * La re-résolution est bornée à 4 par seconde. */
        cu->plane = 0;
        return;
    }
    /* la taille du curseur est celle de son framebuffer : drmModePlane n'expose
     * pas crtc_w/h (API atomique seulement), et KWin ne met pas le curseur à
     * l'échelle par cette plane. */
    if (fb != cu->fb) {
        curseur_charge(&e->cap, cu, fb);
        if (!cu->pixels)
            return;
    }
    if (cw <= 0 || ch <= 0) {
        cw = cu->w;
        ch = cu->h;
    }
    if (cw <= 0 || ch <= 0)
        return;

    /* position dans la surface encodée (la capture peut être réduite) */
    double kx = (double)e->cfg.res_w / e->cap.w;
    double ky = (double)e->cfg.res_h / e->cap.h;
    int dx = (int)(cx * kx), dy = (int)(cy * ky);
    int dw = (int)(cw * kx + 0.5), dh = (int)(ch * ky + 0.5);
    if (dw <= 0 || dh <= 0)
        return;
    int x0 = dx < 0 ? 0 : dx;
    int y0 = dy < 0 ? 0 : dy;
    int x1 = dx + dw > e->cfg.res_w ? e->cfg.res_w : dx + dw;
    int y1 = dy + dh > e->cfg.res_h ? e->cfg.res_h : dy + dh;
    if (x1 <= x0 || y1 <= y0)
        return;
    int iw = x1 - x0, ih = y1 - y0;

    AVVAAPIDeviceContext *dev = fc->device_ctx->hwctx;
    VADisplay dpy = dev->display;
    /* AV_PIX_FMT_VAAPI : l'identifiant de surface vit dans data[3] */
    VASurfaceID sid = (VASurfaceID)(uintptr_t)vf->data[3];
    if (sid == VA_INVALID_SURFACE)
        return;

    /* `vaDeriveImage` donne la surface TELLE QUELLE (pitch et offsets réels) :
     * on n'écrit que le rectangle du curseur. `vaGetImage`+`vaPutImage`
     * corrompait toute la frame sur surface tuilée (mesuré 21/11/2026 : blit
     * NV12 mal recomposé, vert sur toute l'image). */
    VAImage img;
    if (vaDeriveImage(dpy, sid, &img) != VA_STATUS_SUCCESS) {
        logx("curseur: vaDeriveImage refusé : masqué");
        cu->echec_logge = 1;
        return;
    }
    if (img.format.fourcc != VA_FOURCC_NV12) {
        logx("curseur: image dérivée 0x%08x non gérée", img.format.fourcc);
        vaDestroyImage(dpy, img.image_id);
        cu->echec_logge = 1;
        return;
    }
    void *base = NULL;
    if (vaMapBuffer(dpy, img.buf, &base) != VA_STATUS_SUCCESS || !base) {
        vaDestroyImage(dpy, img.image_id);
        logx("curseur: vaMapBuffer refusé : masqué");
        cu->echec_logge = 1;
        return;
    }
    uint8_t *yp = (uint8_t *)base + img.offsets[0];
    uint8_t *uvp = (uint8_t *)base + img.offsets[1];
    int pitch_y = (int)img.pitches[0], pitch_uv = (int)img.pitches[1];
    /* coin haut-gauche du curseur visible, en coordonnées source */
    int sx0 = x0 - dx, sy0 = y0 - dy;
    for (int j = 0; j < ih; j++) {
        int sy = ((sy0 + j) * cu->h) / dh;
        const uint8_t *src = cu->pixels + (size_t)sy * cu->pitch;
        uint8_t *ligne = yp + (size_t)(y0 + j) * pitch_y + (size_t)x0;
        uint8_t *ligne_uv = uvp + (size_t)((y0 + j) / 2) * pitch_uv + (size_t)(x0 / 2) * 2;
        for (int i = 0; i < iw; i++) {
            int sx = ((sx0 + i) * cu->w) / dw;
            const uint8_t *px = src + (size_t)sx * 4;
            int b = px[0], g = px[1], r = px[2], a = cu->opaque ? 255 : px[3];
            if (a == 0)
                continue;
            int ys, us, vs;
            rgb_vers_yuv(r, g, b, &ys, &us, &vs);
            int oy = ligne[i];
            ligne[i] = (uint8_t)((ys * a + oy * (255 - a) + 127) / 255);
            if ((i & 1) == 0) {
                int o = (i / 2) * 2;
                ligne_uv[o] = (uint8_t)((us * a + ligne_uv[o] * (255 - a) + 127) / 255);
                ligne_uv[o + 1] = (uint8_t)((vs * a + ligne_uv[o + 1] * (255 - a) + 127) / 255);
            }
        }
    }
    vaUnmapBuffer(dpy, img.buf);
    vaDestroyImage(dpy, img.image_id);
}

/* ---------------------------------------------------------------- encodeur */

/* `resolution=source` laisse 0x0 dans la config : le barème de débit et le VPP
 * ont besoin de la taille RÉELLE, connue seulement après `capture_ouvre`. Un
 * `reload` relisait `recorder.conf`, remettait 0x0 et ne repassait jamais par la
 * taille de l'écran : le débit tombait au plancher (2 Mbit/s au lieu de 24 en
 * 1920x1080@144) et tout ce qui suivait était encodé dix fois trop léger —
 * constaté sur gen1 le 29/11/2026, replay sauvegardé à 0,86 Mbit/s. */
static void config_res_source(struct etat *e)
{
    if (!e->cfg.res_w || !e->cfg.res_h || e->cfg.res_w > e->cap.w || e->cfg.res_h > e->cap.h) {
        e->cfg.res_w = e->cap.w;
        e->cfg.res_h = e->cap.h;
    }
}

/* QP par niveau, en qualité CONSTANTE (CQP) : les quatre premiers crans sont
 * exactement les presets de gpu-screen-recorder sur VAAPI (35/30/25/22, lus
 * dans son source `recorder/video_codec.c`), le cinquième pousse un cran plus
 * loin (20).
 *
 * Pourquoi CQP et plus de VBR : sur AMD/VCN, un VBR à budget par image donnait
 * un QP qui ne descendait jamais vraiment (mesuré QP 30 sur tous les clips
 * « haute »), d'où du flou et des blocs dans les dégradés ; en plus le budget
 * était divisé par la cadence DÉCLARÉE (165 fps) alors que le jeu n'émet que
 * ~107 images/s, donc le débit réel restait ~2/3 de la cible. gsr ne plafonne
 * pas non plus : la qualité est fixée à l'image, la taille suit le contenu.
 * Conséquence assumée : plus de « cran poids léger » — les tailles varient. */
static int qp_du_niveau(int qualite)
{
    static const int qp[6] = { 0, 35, 30, 25, 22, 20 };
    if (qualite < 1) qualite = 1;
    if (qualite > 5) qualite = 5;
    return qp[qualite];
}

static int graphe_ouvre(struct etat *e)
{
    char chaine[256];
    /* Sans out_range/out_color_matrix, VAAPI VPP sort en FULL range BT.709
     * (mesuré : rouge (255,0,0) -> Y=55 U=98 V=255) alors que le flux n'était
     * pas tagué : les lecteurs supposent limited et écrasent les noirs/tons
     * sombres, saturent les blancs — vidéo plus sombre et fade. On force
     * limited BT.709, le standard H.264/HEVC, et on le tague à l'encodeur
     * (voir encodeur_ouvre) : le curseur (rgb_vers_yuv) est déjà dans cet
     * espace. */
    snprintf(chaine, sizeof chaine,
             "hwmap=mode=read:derive_device=vaapi,scale_vaapi=w=%d:h=%d:format=%s:out_range=limited:out_color_matrix=bt709",
             e->cfg.res_w, e->cfg.res_h,
             (e->cfg.dix_bits && !strcmp(e->cfg.codec, "h265")) ? "p010" : "nv12");

    e->graphe = avfilter_graph_alloc();
    if (!e->graphe) return -1;
    e->src = avfilter_graph_alloc_filter(e->graphe, avfilter_get_by_name("buffer"), "in");
    if (!e->src) return -1;
    AVBufferSrcParameters *par = av_buffersrc_parameters_alloc();
    par->format = AV_PIX_FMT_DRM_PRIME;
    par->width = e->cap.w;
    par->height = e->cap.h;
    par->time_base = (AVRational){ 1, 1000000 };
    par->frame_rate = (AVRational){ 60, 1 };
    par->hw_frames_ctx = av_buffer_ref(e->cap.frames);
    if (av_buffersrc_parameters_set(e->src, par) < 0) { av_freep(&par); return -1; }
    av_freep(&par);
    if (avfilter_init_dict(e->src, NULL) < 0) return -1;

    AVFilterInOut *in = NULL, *out = NULL;
    if (avfilter_graph_parse2(e->graphe, chaine, &in, &out) < 0) return -1;
    if (avfilter_link(e->src, 0, in->filter_ctx, in->pad_idx) < 0) return -1;
    if (avfilter_graph_create_filter(&e->sink, avfilter_get_by_name("buffersink"), "out", NULL, NULL, e->graphe) < 0)
        return -1;
    if (avfilter_link(out->filter_ctx, out->pad_idx, e->sink, 0) < 0) return -1;
    avfilter_inout_free(&in);
    avfilter_inout_free(&out);
    if (avfilter_graph_config(e->graphe, NULL) < 0) {
        erreur(e, "graphe: %s (VPP refuse le format source ?)", chaine);
        return -1;
    }
    return 0;
}

static int encodeur_ouvre(struct etat *e, AVFrame *vf)
{
    const AVCodec *c = avcodec_find_encoder_by_name(
        !strcmp(e->cfg.codec, "h264") ? "h264_vaapi" : "hevc_vaapi");
    if (!c) { erreur(e, "encodeur %s_vaapi absent", e->cfg.codec); return -1; }
    e->enc = avcodec_alloc_context3(c);
    e->enc->pix_fmt = AV_PIX_FMT_VAAPI;
    e->enc->width = vf->width;
    e->enc->height = vf->height;
    e->enc->time_base = (AVRational){ 1, 1000000 };
    /* En VFR le budget par image se calcule sur cette cadence : la déclarer au
     * maximum réel (plafond, sinon le rafraîchissement de l'écran), sinon le
     * débit réel dépasse la cible quand les flips vont plus vite. */
    e->fps_enc = e->cfg.plafond ? e->cfg.plafond : (e->cap.refresh ? e->cap.refresh : 60);
    if (e->fps_enc > 240) e->fps_enc = 240;
    e->enc->framerate = (AVRational){ e->fps_enc, 1 };
    e->enc->gop_size = e->fps_enc;
    e->enc->max_b_frames = 0;
    e->enc->hw_frames_ctx = av_buffer_ref(vf->hw_frames_ctx);
    /* mêmes paramètres que scale_vaapi : limited BT.709, écrits dans le VUI
     * et recopiés dans les codecpar mp4/TS par avcodec_parameters_from_context */
    e->enc->color_range = AVCOL_RANGE_MPEG;
    e->enc->colorspace = AVCOL_SPC_BT709;
    e->enc->color_primaries = AVCOL_PRI_BT709;
    e->enc->color_trc = AVCOL_TRC_BT709;
    if (!strcmp(e->cfg.codec, "h264"))
        e->enc->profile = AV_PROFILE_H264_HIGH;
    else
        e->enc->profile = e->cfg.dix_bits ? AV_PROFILE_HEVC_MAIN_10 : AV_PROFILE_HEVC_MAIN;

    int qp = qp_du_niveau(e->cfg.qualite);
    av_opt_set(e->enc->priv_data, "rc_mode", "CQP", 0);
    av_opt_set_int(e->enc->priv_data, "qp", qp, 0);
    /* un I-frame forcé doit être un vrai IDR, sinon le mp4 démarré en cours
     * de route référence des images absentes */
    av_opt_set(e->enc->priv_data, "forced_idr", "1", 0);
    if (avcodec_open2(e->enc, c, NULL) < 0) { erreur(e, "avcodec_open2 %s_vaapi", e->cfg.codec); return -1; }
    e->enc_ouvert = 1;
    logx("encodeur: %s_vaapi %dx%d CQP qp=%d %s", e->cfg.codec, e->enc->width, e->enc->height,
         qp, e->cfg.dix_bits ? "10 bits" : "8 bits");
    return 0;
}

/* ------------------------------------------------------- sorties (mp4/ring) */

/* Au moins un PID de la liste est-il vivant ? */
static int pids_vivants(const char *liste)
{
    char tampon[512];
    snprintf(tampon, sizeof tampon, "%s", liste);
    for (char *p = strtok(tampon, ","); p; p = strtok(NULL, ",")) {
        long pid = strtol(p, NULL, 10);
        if (pid > 1 && pid <= INT_MAX && kill((pid_t)pid, 0) == 0) return 1;
    }
    return 0;
}

/* Cache du launcher : `GLAUNCHER_CACHE`, puis `cache_dir` de sa config, puis
 * le défaut. Même ordre que `recorder.sh`/`replay.sh` (une seule vérité pour
 * les scripts comme pour le démon). */
static void cache_launcher(char *out, size_t n)
{
    const char *gl = getenv("GLAUNCHER_CACHE");
    const char *home = getenv("HOME") ?: "";
    out[0] = 0;
    if (gl && *gl) { snprintf(out, n, "%s", gl); return; }
    char conf[700];
    const char *xdg = getenv("XDG_CONFIG_HOME");
    if (xdg && *xdg) snprintf(conf, sizeof conf, "%s/glauncher/config.toml", xdg);
    else snprintf(conf, sizeof conf, "%s/.config/glauncher/config.toml", home);
    FILE *fp = fopen(conf, "r");
    if (fp) {
        char ligne[1200];
        while (fgets(ligne, sizeof ligne, fp)) {
            char *v = ligne;
            while (*v == ' ' || *v == '\t') v++;
            if (strncmp(v, "cache_dir", 9)) continue;
            char *p = v + 9;
            while (*p == ' ' || *p == '\t') p++;
            if (*p != '=') continue;
            p++;                                  /* après le '=' */
            while (*p == ' ' || *p == '\t') p++;
            p[strcspn(p, "\r\n")] = 0;
            size_t l = strlen(p);
            if (l >= 2 && ((p[0] == '"' && p[l - 1] == '"') ||
                           (p[0] == '\'' && p[l - 1] == '\''))) {
                p[l - 1] = 0;
                p++;
            }
            if (!strncmp(p, "~/", 2)) snprintf(out, n, "%s/%s", home, p + 2);
            else snprintf(out, n, "%s", p);
            break;
        }
        fclose(fp);
    }
    if (!out[0]) snprintf(out, n, "%s/.local/share/glauncher", home);
}

/* Nom du jeu et logo au moment d'écrire l'entête d'un mp4, lus dans le
 * `running.txt` du launcher puis dans celui de la session (gwine/lgplaunch,
 * champ `titre=`). Garde par les PID, comme la publication d'origine : un
 * fichier resté après un plantage n'étiquette rien.
 *
 * C'est la même étiquette que celle des captures d'écran (`Title`/`Logo`),
 * portée par le CONTENEUR : aucun sidecar `.jeu` n'est plus posé à côté d'un
 * clip (05/12/2026), et les tags doivent être connus AVANT
 * `avformat_write_header` (le moov est écrit là, `+faststart` le déplace
 * ensuite sans le modifier — l'ajouter après coup exigerait un remux complet). */
static int jeu_etiquette(char *nom, size_t n, char *logo, size_t ln)
{
    const char *rt = getenv("XDG_RUNTIME_DIR");
    char chemins[2][700];
    int nb = 0;
    nom[0] = 0;
    if (logo && ln) logo[0] = 0;
    char cache[600];
    cache_launcher(cache, sizeof cache);
    snprintf(chemins[nb++], 700, "%s/running.txt", cache);
    if (rt && *rt) snprintf(chemins[nb++], 700, "%s/gablue/running.txt", rt);
    for (int i = 0; i < nb; i++) {
        FILE *fp = fopen(chemins[i], "r");
        if (!fp) continue;
        char ligne[1200];
        char pids[512] = {0}, titre[512] = {0}, alt[512] = {0}, lg[700] = {0};
        while (fgets(ligne, sizeof ligne, fp)) {
            ligne[strcspn(ligne, "\r\n")] = 0;
            if (!strncmp(ligne, "pids=", 5)) snprintf(pids, sizeof pids, "%.*s", (int)sizeof pids - 1, ligne + 5);
            else if (!strncmp(ligne, "nom=", 4)) snprintf(titre, sizeof titre, "%.*s", (int)sizeof titre - 1, ligne + 4);
            else if (!strncmp(ligne, "titre=", 6)) snprintf(alt, sizeof alt, "%.*s", (int)sizeof alt - 1, ligne + 6);
            else if (!strncmp(ligne, "logo=", 5)) snprintf(lg, sizeof lg, "%.*s", (int)sizeof lg - 1, ligne + 5);
        }
        fclose(fp);
        if (!pids[0] || !pids_vivants(pids)) continue;
        const char *t = titre[0] ? titre : alt;
        if (!t[0]) continue;
        snprintf(nom, n, "%s", t);
        if (logo && ln && lg[0]) snprintf(logo, ln, "%s", lg);
        return 1;
    }
    return 0;
}

/* Étiquette de jeu posée sur un muxeur mp4 (`title`, et `logo=` en
 * commentaire) — même chose pour l'enregistrement et pour le remux du replay,
 * qui écrit lui aussi son entête au moment de la sauvegarde. */
static void mux_etiquette_jeu(AVFormatContext *mux)
{
    char nom[512], logo[700];
    if (!jeu_etiquette(nom, sizeof nom, logo, sizeof logo)) return;
    av_dict_set(&mux->metadata, "title", nom, 0);
    if (logo[0]) {
        char commentaire[760];
        snprintf(commentaire, sizeof commentaire, "logo=%s", logo);
        av_dict_set(&mux->metadata, "comment", commentaire, 0);
    }
}

static void mux_ouvre_mp4(struct etat *e)
{
    char horo[64];
    horodate(horo, sizeof horo);
    if (!e->rec_fichier[0])
        snprintf(e->rec_fichier, sizeof e->rec_fichier, "%s/Video_%s.mp4", e->cfg.dossier, horo);
    snprintf(e->rec_part, sizeof e->rec_part, "%s.part", e->rec_fichier);

    /* L'avcC/hvcC est tiré du premier IDR (l'encodeur VAAPI émet SPS/PPS
     * in-band). Ouvrir avant de l'avoir écrit une entête VIDE : le fichier
     * devient illisible (« missing picture in access unit », avcC de 8 octets).
     * On réessaie simplement à la frame suivante. */
    if (!e->extradata_size) return;
    if (avformat_alloc_output_context2(&e->mux, NULL, "mp4", e->rec_part) < 0) {
        erreur(e, "contexte mp4"); return;
    }
    AVStream *v = avformat_new_stream(e->mux, NULL);
    v->codecpar->codec_type = AVMEDIA_TYPE_VIDEO;
    avcodec_parameters_from_context(v->codecpar, e->enc);
    if (!v->codecpar->extradata && e->extradata) {
        v->codecpar->extradata = av_mallocz(e->extradata_size + AV_INPUT_BUFFER_PADDING_SIZE);
        memcpy(v->codecpar->extradata, e->extradata, e->extradata_size);
        v->codecpar->extradata_size = e->extradata_size;
    }
    v->time_base = e->enc->time_base;
    if (e->enc->codec_id == AV_CODEC_ID_HEVC) v->codecpar->codec_tag = MKTAG('h', 'v', 'c', '1');
    e->v_index = v->index;

    if (e->audio_actif && e->audio_par) {
        AVStream *a = avformat_new_stream(e->mux, NULL);
        avcodec_parameters_copy(a->codecpar, e->audio_par);
        a->time_base = e->audio_tb;
        e->a_index_mux = a->index;
    }
    AVDictionary *mo = NULL;
    /* moov en tête : lecture immédiate dans Discord/WhatsApp, sans attendre
     * la fin du téléchargement */
    av_dict_set(&mo, "movflags", "+faststart", 0);
    mux_etiquette_jeu(e->mux);
    if (avio_open(&e->mux->pb, e->rec_part, AVIO_FLAG_WRITE) < 0 ||
        avformat_write_header(e->mux, &mo) < 0) {
        erreur(e, "ouverture %s", e->rec_part);
        avformat_free_context(e->mux);
        e->mux = NULL;
        av_dict_free(&mo);
        return;
    }
    av_dict_free(&mo);
    e->rec_actif = 1;
    e->rec_off_us = e->t0 ? maintenant_us() - e->t0 : 0;
    e->forcer_idr = 1;
    e->attendre_idr = 1;
    e->rec_debut = maintenant_us();
    logx("enregistrement: %s", e->rec_fichier);
}

static void mux_ferme_mp4(struct etat *e, int garder)
{
    if (!e->mux) { e->rec_actif = 0; return; }
    av_write_trailer(e->mux);
    avio_closep(&e->mux->pb);
    avformat_free_context(e->mux);
    e->mux = NULL;
    e->rec_actif = 0;
    e->rec_duree = e->rec_debut ? (maintenant_us() - e->rec_debut) / 1e6 : 0;
    if (garder) {
        if (rename(e->rec_part, e->rec_fichier) == 0)
            logx("enregistré: %s (%.1f s)", e->rec_fichier, e->rec_duree);
        else
            erreur(e, "rename %s", e->rec_fichier);
    } else {
        unlink(e->rec_part);
    }
}

static void ring_ouvre(struct etat *e)
{
    char motif[700];
    snprintf(motif, sizeof motif, "%s/seg%%04d.ts", e->tampon);
    snprintf(e->seg_liste, sizeof e->seg_liste, "%s/liste.csv", e->tampon);
    unlink(e->seg_liste);

    if (avformat_alloc_output_context2(&e->seg, NULL, "segment", motif) < 0) {
        erreur(e, "contexte segment"); return;
    }
    AVDictionary *o = NULL;
    char seg_t[16];
    snprintf(seg_t, sizeof seg_t, "%d", RING_SEGMENT_SEC);
    av_dict_set(&o, "segment_time", seg_t, 0);
    av_dict_set(&o, "segment_format", "mpegts", 0);
    av_dict_set(&o, "segment_list", e->seg_liste, 0);
    av_dict_set(&o, "segment_list_type", "csv", 0);
    av_dict_set(&o, "reset_timestamps", "1", 0);

    AVStream *v = avformat_new_stream(e->seg, NULL);
    v->codecpar->codec_type = AVMEDIA_TYPE_VIDEO;
    avcodec_parameters_from_context(v->codecpar, e->enc);
    if (!v->codecpar->extradata && e->extradata) {
        v->codecpar->extradata = av_mallocz(e->extradata_size + AV_INPUT_BUFFER_PADDING_SIZE);
        memcpy(v->codecpar->extradata, e->extradata, e->extradata_size);
        v->codecpar->extradata_size = e->extradata_size;
    }
    v->time_base = e->enc->time_base;
    if (e->audio_actif && e->audio_par) {
        AVStream *a = avformat_new_stream(e->seg, NULL);
        avcodec_parameters_copy(a->codecpar, e->audio_par);
        a->time_base = e->audio_tb;
    }
    if (avformat_write_header(e->seg, &o) < 0) {
        erreur(e, "segment: entête");
        avformat_free_context(e->seg);
        e->seg = NULL;
        av_dict_free(&o);
        return;
    }
    av_dict_free(&o);
    e->replay_actif = 1;
    e->forcer_idr = 1;
    e->attendre_idr = 1;
    e->ring_sec = 0;
    logx("replay: anneau %d s dans %s", e->cfg.replay_sec, e->tampon);
}

static void ring_ferme(struct etat *e)
{
    if (!e->seg) { e->replay_actif = 0; return; }
    av_write_trailer(e->seg);
    avformat_free_context(e->seg);
    e->seg = NULL;
    e->replay_actif = 0;
}

/* purge : lit la liste CSV du muxeur segment, jette les plus vieux */
/* CSV du muxeur segment : nom,debut,fin (secondes cumulées), chemins relatifs */
static int lit_liste(struct etat *e, char chemins[][700], double *durees, int max)
{
    FILE *f = fopen(e->seg_liste, "r");
    if (!f) return 0;
    int n = 0;
    char ligne[900];
    while (fgets(ligne, sizeof ligne, f) && n < max) {
        char nom[700];
        double t0, t1;
        if (sscanf(ligne, "%699[^,],%lf,%lf", nom, &t0, &t1) != 3) continue;
        const char *b = strrchr(nom, '/');
        b = b ? b + 1 : nom;
        int w = snprintf(chemins[n], 700, "%s/%s", e->tampon, b);
        if (w < 0 || w >= 700) continue;
        /* Le CSV n'est jamais réécrit quand un segment est purgé : une ligne
         * peut désigner un fichier déjà supprimé. La compter ferait refuser la
         * sauvegarde (« segments disparus ») alors que l'anneau a du contenu. */
        struct stat st;
        if (stat(chemins[n], &st) != 0) continue;
        durees[n] = t1 - t0;
        n++;
    }
    fclose(f);
    return n;
}

static void ring_purge(struct etat *e)
{
    if (e->sauvegarde) return;
    char chemins[MAX_SEG][700];
    double durees[MAX_SEG];
    int n = lit_liste(e, chemins, durees, MAX_SEG);
    double total = 0;
    for (int i = 0; i < n; i++) {
        struct stat st;
        if (stat(chemins[i], &st) == 0) total += durees[i];
    }
    int i = 0;
    /* jamais le dernier : un segment plus long que replay_sec (écran figé, donc
     * aucune image clé) est TOUT le buffer ; le supprimer vidait l'anneau */
    while (i < n - 1 && total > e->cfg.replay_sec) {
        struct stat st;
        if (stat(chemins[i], &st) == 0) {
            unlink(chemins[i]);
            total -= durees[i];
        }
        i++;
    }
    e->ring_sec = total;
}

/* sauvegarde : concat des segments restants -> mp4 (copie de flux) */
static int ring_sauve(struct etat *e, char *final, size_t n)
{
    char chemins[MAX_SEG][700];
    double durees[MAX_SEG];
    int nb = lit_liste(e, chemins, durees, MAX_SEG);
    if (nb < 1) { erreur(e, "anneau vide"); return -1; }

    /* garder les ~replay_sec dernières secondes */
    double total = 0;
    int debut = nb;
    while (debut > 0 && total < e->cfg.replay_sec) {
        debut--;
        total += durees[debut];
    }

    char liste[700];
    snprintf(liste, sizeof liste, "%s/sauve.txt", e->tampon);
    FILE *l = fopen(liste, "w");
    if (!l) return -1;
    int nb_ecrits = 0;
    for (int i = debut; i < nb; i++) {
        struct stat st;
        if (stat(chemins[i], &st) == 0) {
            fprintf(l, "file '%s'\n", chemins[i]);
            nb_ecrits++;
        }
    }
    fclose(l);
    if (!nb_ecrits) { erreur(e, "anneau: segments disparus"); return -1; }

    char horo[64];
    horodate(horo, sizeof horo);
    snprintf(final, n, "%s/Replay_%s.mp4", e->cfg.dossier, horo);
    char part[700];
    snprintf(part, sizeof part, "%s.part", final);

    const AVInputFormat *concat = av_find_input_format("concat");
    AVFormatContext *in = NULL;
    AVDictionary *opts = NULL;
    av_dict_set(&opts, "safe", "0", 0);
    if (avformat_open_input(&in, liste, concat, &opts) < 0) {
        av_dict_free(&opts);
        erreur(e, "concat: ouverture de %s", liste);
        return -1;
    }
    av_dict_free(&opts);
    if (avformat_find_stream_info(in, NULL) < 0) { avformat_close_input(&in); return -1; }

    AVFormatContext *out = NULL;
    avformat_alloc_output_context2(&out, NULL, "mp4", part);
    for (unsigned i = 0; i < in->nb_streams; i++) {
        AVStream *s = avformat_new_stream(out, NULL);
        if (avcodec_parameters_copy(s->codecpar, in->streams[i]->codecpar) < 0) return -1;
        s->codecpar->codec_tag = 0;
        s->time_base = in->streams[i]->time_base;
        if (s->codecpar->codec_id == AV_CODEC_ID_HEVC) s->codecpar->codec_tag = MKTAG('h','v','c','1');
    }
    mux_etiquette_jeu(out);
    if (avio_open(&out->pb, part, AVIO_FLAG_WRITE) < 0 || avformat_write_header(out, NULL) < 0) {
        erreur(e, "sauvegarde: %s", part);
        avformat_close_input(&in);
        return -1;
    }
    AVPacket *pkt = av_packet_alloc();
    /* le démultiplexeur concat recolle les segments par leurs durées : à la
     * jonction, une frame peut retomber sur un horodatage déjà écrit. On la
     * jette (une frame par jonction) plutôt que d'écrire un mp4 non monotone. */
    int64_t dernier[8];
    for (int i = 0; i < 8; i++) dernier[i] = INT64_MIN;
    int jetees = 0;
    while (av_read_frame(in, pkt) >= 0) {
        AVStream *si = in->streams[pkt->stream_index], *so = out->streams[pkt->stream_index];
        av_packet_rescale_ts(pkt, si->time_base, so->time_base);
        if (pkt->dts != AV_NOPTS_VALUE && pkt->dts <= dernier[pkt->stream_index]) {
            jetees++;
            av_packet_unref(pkt);
            continue;
        }
        if (pkt->dts != AV_NOPTS_VALUE) dernier[pkt->stream_index] = pkt->dts;
        av_interleaved_write_frame(out, pkt);
        av_packet_unref(pkt);
    }
    if (jetees) logx("sauvegarde: %d paquet(s) en collision d'horodatage jetés", jetees);
    av_packet_free(&pkt);
    av_write_trailer(out);
    avio_closep(&out->pb);
    avformat_free_context(out);
    avformat_close_input(&in);
    if (rename(part, final) == 0) {
        logx("replay sauvegardé: %s (%.1f s)", final, total);
        return (int)(total * 1000);
    }
    erreur(e, "rename %s", final);
    return -1;
}

/* ---------------------------------------------------------------- audio */

/* `off_us` : origine du fichier en µs (NULL = horodatage intact, cas des
 * segments de l'anneau). Les paquets ANTÉRIEURS à l'ouverture sont jetés —
 * l'audio est lu avec ~1 s de tampon, les écrire à 0 collerait du son d'avant
 * le début du clip sur la première image. */
static void ecrit_ref(AVFormatContext *mux, int idx, AVPacket *src, AVRational tb,
                      int64_t off_us, int recaler)
{
    AVPacket *p = av_packet_alloc();
    if (!p || av_packet_ref(p, src) < 0) { av_packet_free(&p); return; }
    if (recaler) {
        static const AVRational us = { 1, 1000000 };
        int64_t pt = p->pts == AV_NOPTS_VALUE ? p->dts : p->pts;
        if (pt != AV_NOPTS_VALUE) {
            if (av_rescale_q(pt, tb, us) < off_us) { av_packet_free(&p); return; }
            int64_t dec = av_rescale_q(off_us, us, tb);
            p->pts -= dec;
            if (p->dts != AV_NOPTS_VALUE) p->dts -= dec;
        }
    }
    av_packet_rescale_ts(p, tb, mux->streams[idx]->time_base);
    p->stream_index = idx;
    int rr = av_interleaved_write_frame(mux, p);   /* prend possession de p */
    if (rr < 0) {
        char e[128] = {0};
        av_strerror(rr, e, sizeof e);
        logx("écriture: échec sur le flux %d : %s", idx, e);
    }
    av_packet_free(&p);
}

/* Le muxeur MP4 exige l'extradata (hvcC/avcC) dans l'entête, alors que
 * l'encodeur VAAPI émet les VPS/SPS/PPS in-band. On les recopie depuis le
 * premier IDR — sinon tout mp4 ouvert en cours de route est illisible. */
static void memoire_extradata(struct etat *e, AVPacket *pkt)
{
    if (e->extradata || !(pkt->flags & AV_PKT_FLAG_KEY))
        return;
    int hevc = e->enc && e->enc->codec_id == AV_CODEC_ID_HEVC;
    uint8_t buf[4096];
    int n = 0;
    const uint8_t *p = pkt->data, *fin = pkt->data + pkt->size;

    while (p + 4 < fin) {
        if (!(p[0] == 0 && p[1] == 0 && p[2] == 1)) { p++; continue; }
        const uint8_t *nal = p + 3;
        int type = hevc ? (nal[0] >> 1) & 0x3f : nal[0] & 0x1f;
        const uint8_t *q = nal;
        while (q + 3 < fin && !(q[0] == 0 && q[1] == 0 && q[2] == 1)) q++;
        int len = (int)(q - nal);
        int garder = hevc ? (type == 32 || type == 33 || type == 34) : (type == 7 || type == 8);
        if (garder && len > 0 && n + 3 + len < (int)sizeof buf) {
            buf[n++] = 0; buf[n++] = 0; buf[n++] = 1;
            memcpy(buf + n, nal, len);
            n += len;
        }
        p = q;
    }
    if (!n) return;
    e->extradata = av_mallocz(n + AV_INPUT_BUFFER_PADDING_SIZE);
    if (!e->extradata) return;
    memcpy(e->extradata, buf, n);
    e->extradata_size = n;
    logx("extradata extraite du premier IDR: %d octets", n);
}

static void sortie_paquet(struct etat *e, AVPacket *pkt, int video, AVRational tb)
{
    if (!video && !e->audio_actif)
        return;
    if (video) {
        memoire_extradata(e, pkt);
        /* l'encodeur a quelques frames de retard : ne jamais commencer un
         * fichier sur une image qui référence des frames hors fichier */
        if (e->attendre_idr) {
            if (!(pkt->flags & AV_PKT_FLAG_KEY)) return;
            e->attendre_idr = 0;
            /* Le fichier DÉMARRE à cette frame : avec un PTS de grille, une
             * origine prise à l'horloge murale tombait après elle et la
             * première image clé était jetée (fichier sans avcC). */
            if (e->rec_actif && e->mux && pkt->pts != AV_NOPTS_VALUE)
                e->rec_off_us = av_rescale_q(pkt->pts, tb, (AVRational){ 1, 1000000 });
        }
    }
    pthread_mutex_lock(&e->verrou);
    if (e->rec_actif && e->mux) {
        int64_t off = video ? e->rec_off_us : e->rec_off_us + e->audio_off;
        int pret = video || e->audio_off_pret;
        ecrit_ref(e->mux, video ? e->v_index : e->a_index_mux, pkt, tb, off, pret);
    }
    if (e->replay_actif && e->seg)
        ecrit_ref(e->seg, video ? 0 : 1, pkt, tb, 0, 0);
    pthread_mutex_unlock(&e->verrou);
}

/* Maintien de la sortie audio : un flux de LECTURE muet sur le sink par
 * défaut. Sans lui, le sink s'endort dès qu'aucun son ne joue ; le monitor
 * d'enregistrement ne délivre alors PLUS RIEN (mesuré : la piste audio
 * s'arrêtait au milieu du clip, puis plus aucun paquet) — un enregistreur ne
 * doit pas dépendre du hasard d'un son en cours. ~192 Ko/s de zéros, aucun CPU,
 * et il n'est ouvert que pendant une session. */
struct garde {
    pa_simple *s;
    volatile int arret;
    pthread_t fil;
    int actif;
};

static void *thread_garde(void *arg)
{
    struct garde *g = arg;
    static const uint8_t silence[4800 * 4] = { 0 };   /* 100 ms s16 stéréo */
    pa_sample_spec ss = { PA_SAMPLE_S16LE, 48000, 2 };
    int err = 0;
    g->s = pa_simple_new(NULL, "gpad-rec", PA_STREAM_PLAYBACK, NULL, "monitor",
                         &ss, NULL, NULL, &err);
    if (!g->s) { logx("audio: maintien du sink indisponible (%s)", pa_strerror(err)); return NULL; }
    while (!g->arret) pa_simple_write(g->s, silence, sizeof silence, &err);
    pa_simple_free(g->s);
    g->s = NULL;
    return NULL;
}

static void garde_ouvre(struct garde *g)
{
    if (g->actif) return;
    g->arret = 0;
    if (pthread_create(&g->fil, NULL, thread_garde, g) == 0) g->actif = 1;
}

static void garde_ferme(struct garde *g)
{
    if (!g->actif) return;
    g->arret = 1;
    pthread_join(g->fil, NULL);
    g->actif = 0;
}

/* ---------------------------------------------------------- replay auto */

/* Jeu LGP/WGP en cours, d'après la publication des lanceurs
 * (`$XDG_RUNTIME_DIR/gablue/running.txt`, `paquet=/chemin/x.lgp|.wgp`).
 * Les lanceurs sont la seule source fiable : le `.lgp` n'apparaît ni dans la
 * classe de fenêtre ni dans le nom du processus. */
static int jeu_paquet(char *out, size_t n)
{
    const char *rt = getenv("XDG_RUNTIME_DIR");
    char f[512];
    if (rt && *rt) snprintf(f, sizeof f, "%s/gablue/running.txt", rt);
    else snprintf(f, sizeof f, "/tmp/gablue-%d/running.txt", (int)getuid());
    FILE *fp = fopen(f, "r");
    if (!fp) return 0;
    char ligne[1200];
    int trouve = 0;
    while (fgets(ligne, sizeof ligne, fp)) {
        char *v = strstr(ligne, "paquet=");
        if (!v) continue;
        v += 7;
        v[strcspn(v, "\r\n")] = 0;
        size_t l = strlen(v);
        if (l > 4 && (!strcasecmp(v + l - 4, ".lgp") || !strcasecmp(v + l - 4, ".wgp"))) {
            snprintf(out, n, "%s", v);
            trouve = 1;
        }
        break;
    }
    fclose(fp);
    return trouve;
}

/* PID du jeu en cours, lus dans le `running.txt` du launcher ou de la session.
 * Deux sources : le launcher publie dans son cache (`nom=`, `slug=`, `pids=`,
 * chemin `cache_dir` de sa config — `GLAUNCHER_CACHE` le surcharge), les
 * lanceurs gwine/lgplaunch dans `$XDG_RUNTIME_DIR/gablue/running.txt`
 * (`titre=`, `pids=`). Un enregistrement démarré DANS un jeu doit s'arrêter
 * quand ce jeu disparaît, même à résolution identique — le scanout ne bouge
 * alors pas et ne peut pas servir de signal (demandé le 27/11/2026). */
static int pids_du_jeu(char *out, size_t n)
{
    const char *home = getenv("HOME") ?: "";
    const char *rt = getenv("XDG_RUNTIME_DIR");
    const char *gl = getenv("GLAUNCHER_CACHE");
    char chemins[4][600];
    int nb = 0;
    out[0] = 0;
    if (gl && *gl) snprintf(chemins[nb++], 600, "%s/running.txt", gl);
    snprintf(chemins[nb++], 600, "%s/.local/share/glauncher/running.txt", home);
    snprintf(chemins[nb++], 600, "%s/.cache/glauncher/running.txt", home);
    if (rt && *rt) snprintf(chemins[nb++], 600, "%s/gablue/running.txt", rt);
    for (int i = 0; i < nb; i++) {
        FILE *fp = fopen(chemins[i], "r");
        if (!fp) continue;
        char ligne[1200];
        while (fgets(ligne, sizeof ligne, fp)) {
            if (strncmp(ligne, "pids=", 5)) continue;
            char *v = ligne + 5;
            v[strcspn(v, "\r\n")] = 0;
            if (n) snprintf(out, n, "%.*s", (int)(n - 1), v);
            break;
        }
        fclose(fp);
        if (out[0]) return 1;
    }
    return 0;
}

/* Date de modification de recorder.conf (nanosecondes, 0 si absent) : le
 * fichier a plusieurs écrivains (overlay, Gablue Manager, un éditeur). Le
 * démon le surveille lui-même — aucun écrivain n'a besoin de connaître la
 * socket, et aucun oubli de `reload` ne peut laisser un réglage inappliqué. */
static int64_t mtime_conf(void)
{
    char chemin[700];
    snprintf(chemin, sizeof chemin, "%s/.config/gablue/recorder.conf", getenv("HOME") ?: "");
    struct stat st;
    if (stat(chemin, &st) < 0) return 0;
    return (int64_t)st.st_mtim.tv_sec * 1000000000LL + st.st_mtim.tv_nsec;
}

/* N'agit que sur les TRANSITIONS (jeu qui apparaît, jeu qui disparaît) : un
 * replay arrêté à la main ne redémarre pas tout seul pendant la partie.
 *
 * C'est aussi lui qui maintient la sortie audio réveillée pendant une session :
 * le faire fermer par le thread audio serait un interblocage (ce thread peut
 * être en train d'attendre un son dans `av_read_frame`, et c'est justement le
 * maintien qui le débloque). Il est refermé après quelques secondes de repos.
 *
 * Enfin, c'est lui qui SORT le démon après un long repos (`quitter_apres`) :
 * au repos il ne sert qu'une socket, pour ~68 Mo de RSS. Sortie propre (code
 * 0) : `Restart=on-failure` ne le relance pas, et les scripts clients
 * (`recorder.sh`, `replay.sh`) le redémarrent à la première demande. Seul le
 * replay AUTOMATIQUE a besoin d'un démon permanent : il guette l'apparition
 * d'un jeu, donc `auto_replay=1` l'exempte. */
static void *thread_auto(void *arg)
{
    struct etat *e = arg;
    char jeu[1024] = {0}, suivi[1024] = {0};
    int64_t conf_vue = mtime_conf();
    int repos = 0;
    int64_t oisif_depuis = maintenant_us();
    while (!e->arret) {
        struct timespec ts = { 0, 500 * 1000000L };
        nanosleep(&ts, NULL);
        int besoin = e->rec_demande || e->replay_demande;
        if (besoin || e->cfg.auto_replay) oisif_depuis = maintenant_us();
        else if (e->cfg.quitter_apres > 0 &&
                 maintenant_us() - oisif_depuis >= (int64_t)e->cfg.quitter_apres * 1000000) {
            logx("repos depuis %d s : sortie du démon (quitter_apres)", e->cfg.quitter_apres);
            e->arret = 1;
            break;
        }
        if (e->garde) {
            if (besoin) { garde_ouvre(e->garde); repos = 0; }
            else if (e->garde->actif && ++repos > 6) { garde_ferme(e->garde); repos = 0; }
        }
        int64_t m = mtime_conf();
        if (m != conf_vue) {
            conf_vue = m;
            pthread_mutex_lock(&e->verrou);
            e->reload_demande = 1;
            pthread_mutex_unlock(&e->verrou);
        }
        /* Enregistrement lancé DANS un jeu : il s'arrête quand ce jeu
         * disparaît. Le scanout ne suffit pas (une partie qui tourne à la
         * résolution du bureau ne change rien à l'écran au retour), et un
         * oubli d'arrêt ne doit pas produire vingt minutes de menu dans le
         * fichier. Seul un démarrage pendant une partie arme le suivi : un
         * enregistrement lancé depuis le menu n'a pas de PID à surveiller. */
        if (e->rec_jeu[0] && !pids_vivants(e->rec_jeu)) {
            pthread_mutex_lock(&e->verrou);
            if (e->rec_demande) {
                e->rec_demande = 0;
                logx("enregistrement arrêté (fin du jeu)");
            }
            e->rec_jeu[0] = 0;
            pthread_mutex_unlock(&e->verrou);
        }
        int actif = e->cfg.auto_replay && jeu_paquet(jeu, sizeof jeu);
        pthread_mutex_lock(&e->verrou);
        if (actif && strcmp(jeu, suivi)) {
            snprintf(suivi, sizeof suivi, "%s", jeu);
            if (!e->replay_demande) {
                e->replay_demande = 1;
                e->auto_lance = 1;
                logx("replay auto: %s", jeu);
            }
        } else if (!actif && suivi[0]) {
            if (e->auto_lance) {
                e->replay_demande = 0;
                e->auto_lance = 0;
                logx("replay auto: arrêt (fin du jeu)");
            }
            suivi[0] = 0;
        }
        pthread_mutex_unlock(&e->verrou);
    }
    return NULL;
}

/* ---------------------------------------------------------------- threads */

static void *thread_video(void *arg)
{
    struct etat *e = arg;
    uint32_t dernier_fb = 0;
    int64_t dernier_emit = 0;
    int64_t grille = 0;          /* échéance de cadence (grille fixe) */
    int64_t nb_pts = 0;          /* index de la frame dans la grille (PTS) */
    int echecs_filtre = 0;       /* frames refusées par le filtre, à la suite */
    AVFrame *vf = av_frame_alloc();

    while (!e->arret) {
        int64_t t = maintenant_us();

        /* arrêts et redémarrages demandés par la socket */
        pthread_mutex_lock(&e->verrou);
        if (!e->rec_demande && e->rec_actif) mux_ferme_mp4(e, 1);
        if (!e->replay_demande && e->replay_actif) ring_ferme(e);
        if (e->reload_demande && !e->rec_actif) {
            config_lit_fichier(&e->cfg);
            config_finalise(&e->cfg);
            config_res_source(e);
            e->reload_demande = 0;
            e->redemarrer = 1;
            logx("config relue (reload)");
        }
        if (e->redemarrer) {
            if (e->rec_actif) mux_ferme_mp4(e, 1);
            if (e->replay_actif) ring_ferme(e);
            if (e->graphe) { avfilter_graph_free(&e->graphe); e->src = e->sink = NULL; }
            if (e->enc) avcodec_free_context(&e->enc);
            /* l'extradata (avcC/hvcC) appartient au codec précédent : la garder
             * écrivait un avcC dans un fichier HEVC (illisible) */
            av_freep(&e->extradata);
            e->extradata_size = 0;
            e->enc_ouvert = 0;
            e->t0 = 0;
            e->redemarrer = 0;
        }
        pthread_mutex_unlock(&e->verrou);

        int besoin = e->rec_demande || e->replay_demande;
        if (!besoin) {
            /* Au repos on libère le moteur ET on remet la base de pts à zéro :
             * réutiliser un encodeur ouvert pendant une session précédente
             * donnait un mp4 dont la piste démarrait à t0 (mesuré 54 s de
             * durée pour 3 s capturées). Le démon étant un service de session,
             * libérer le GPU au repos est aussi ce qu'on veut. */
            pthread_mutex_lock(&e->verrou);
            if (e->rec_actif) mux_ferme_mp4(e, 1);
            if (e->replay_actif) ring_ferme(e);
            if (e->graphe) { avfilter_graph_free(&e->graphe); e->src = e->sink = NULL; }
            if (e->enc) avcodec_free_context(&e->enc);
            e->enc_ouvert = 0;
            e->t0 = 0;
            e->frames = 0;
            pthread_mutex_unlock(&e->verrou);
            dernier_fb = 0;
            dernier_emit = 0;
            grille = 0;
            /* 30 ms : un démon de session ne doit pas réveiller le CPU 500 fois
             * par seconde pour ne rien faire */
            usleep(30000);
            continue;
        }

        uint32_t fb = capture_fb_courant(&e->cap);
        if (!fb) { usleep(500); continue; }

        /* Deux régimes de cadence.
         *
         * Plafonné (défaut) : cadence FIXE, à l'échéance absolue. Surtout pas
         * de test « FB_ID a changé » : le compositeur recycle 2-3 buffers, donc
         * l'id revient sur une frame pourtant neuve → le démon croyait que rien
         * n'avait bougé et attendait le flip suivant (1,5 ms perdus par frame,
         * 55 fps au lieu de 60 ; mesuré 21/11/2026 en 1440p comme en 720p).
         * Une frame identique en trop coûte un P-frame quasi vide, alors qu'une
         * frame sautée se voit.
         *
         * `fps=flips` (VFR) : on émet à chaque changement de scanout, au mieux
         * — l'id recyclé y fait perdre quelques frames, d'où le défaut CFR. */
        if (e->cfg.plafond) {
            int64_t echeance = dernier_emit + 1000000LL / e->cfg.plafond;
            if (grille) echeance = grille;
            if (t < echeance) {
                /* échéance ABSOLUE : une boucle `usleep(300)` cumulait son
                 * retard de réveil à chaque frame */
                struct timespec ts = { (time_t)(echeance / 1000000),
                                       (long)(echeance % 1000000) * 1000 };
                clock_nanosleep(CLOCK_MONOTONIC, TIMER_ABSTIME, &ts, NULL);
                continue;
            }
        } else if (fb == dernier_fb) {
            usleep(300);
            continue;
        }

        /* Instant RÉEL de la capture. Pas `t` (haut de boucle) : entre les deux
         * il y a l'attente du framebuffer et le sommeil de plafond, jusqu'à
         * 15 ms — le PTS traînait donc ce retard et le fichier sortait à
         * 51-55 fps alors que les captures étaient à 60 (mesuré 21/11/2026). */
        int64_t t1 = maintenant_us();
        AVFrame *f = NULL;
        int r = capture_frame(&e->cap, &f);
        if (r < 0) {
            /* Scanout changé de taille/format : le jeu se ferme (ou change de
             * mode) et la géométrie capturée n'est plus celle de l'écran.
             * Avant le 27/11/2026 on posait `arret` : le démon ENTIER sortait,
             * la socket disparaissait, le buffer de replay avec, et le clip en
             * cours restait sans arrêt explicite — vécu en session jeu
             * (« le record s'arrête tout seul »). On finalise donc le clip
             * (complet, et déjà nommé par `recorder.sh start`), on arrête
             * l'enregistrement — le retour au menu n'a pas à finir dans la
             * vidéo — et on réouvre la capture. `replay_demande` est laissé
             * tel quel : l'anneau repart de lui-même une fois le moteur
             * réouvert, comme après un `reload`. */
            pthread_mutex_lock(&e->verrou);
            if (e->rec_actif) mux_ferme_mp4(e, 1);
            e->rec_demande = 0;
            e->rec_jeu[0] = 0;
            if (e->replay_actif) ring_ferme(e);
            e->redemarrer = 1;
            pthread_mutex_unlock(&e->verrou);
            /* La plane peut être détachée pendant la bascule de mode (fb_id
             * à 0, aucune plane active) : on retente pendant 2 s. */
            int ok = 0;
            for (int essai = 0; essai < 20 && !ok; essai++) {
                if (essai) usleep(100000);
                ok = capture_reouvre(&e->cap) == 0;
            }
            if (!ok) {
                logx("scanout changé : réouverture impossible, arrêt");
                e->arret = 1;
                break;
            }
            logx("scanout changé : clip finalisé, capture réouverte (%dx%d)", e->cap.w, e->cap.h);
            config_res_source(e);
            e->capture_signalee = 0;
            e->erreur[0] = 0;
            echecs_filtre = 0;
            dernier_fb = 0;
            grille = 0;
            nb_pts = 0;
            continue;
        }
        if (r == 2) {
            /* Scanout dans un format qu'on ne sait pas importer (aujourd'hui
             * ABGR2101010 + DCC) : insister à chaque frame ne
             * donne rien et remplissait le journal de millions de lignes.
             * On le dit UNE fois, on retire la demande (l'UI ne peut pas
             * rester « en cours » sans fichier) et on laisse la boucle au
             * repos — un changement de scanout la relancera (r < 0). */
            if (!e->capture_signalee) {
                e->capture_signalee = 1;
                erreur(e, "capture impossible : scanout 0x%08x (ABGR2101010) non importable",
                       e->cap.fourcc);
                pthread_mutex_lock(&e->verrou);
                e->rec_demande = 0;
                e->rec_jeu[0] = 0;
                e->replay_demande = 0;
                e->auto_lance = 0;
                pthread_mutex_unlock(&e->verrou);
            }
            usleep(200000);
            continue;
        }
        if (r > 0) { usleep(500); continue; }
        e->capture_signalee = 0;

        if (!e->graphe && graphe_ouvre(e) < 0) { e->arret = 1; break; }
        if (!e->t0) { e->t0 = t1; nb_pts = 0; e->dernier_idr = 0; }
        /* PTS de la GRILLE, pas de l'horloge : (n x 1 s / fps) donne 16666 puis
         * 16667 us et une cadence exacte. Avec l'horloge réelle, un réveil
         * tardif de 5 ms faisait tomber un 30 s à 59,97 fps. Le décalage de
         * contenu correspondant reste sous la milliseconde. */
        int64_t pts = e->cfg.plafond
            ? (nb_pts * 1000000LL) / e->cfg.plafond
            : t1 - e->t0;
        f->pts = pts;
        if (av_buffersrc_add_frame_flags(e->src, f, 0) < 0) {
            av_frame_free(&f);
            /* Un format que VAAPI refuse fait échouer *chaque* frame : sans
             * compter ni temporiser, la boucle tournait à ~700 img/s, 5,4 M de
             * lignes de journal et ~7 min de CPU pour rien (vécu 06/12/2026).
             * On temporise, on le dit une fois, et une demande qui n'a jamais
             * ouvert de mp4 est retirée : l'UI ne doit pas afficher « en
             * cours » pour une capture qui ne démarrera pas. */
            if (++echecs_filtre == 3) {
                erreur(e, "capture: images rejetées par le filtre (scanout 0x%08x)",
                       e->cap.fourcc);
                if (!e->rec_actif) {
                    pthread_mutex_lock(&e->verrou);
                    e->rec_demande = 0;
                    e->rec_jeu[0] = 0;
                    pthread_mutex_unlock(&e->verrou);
                }
            }
            if (echecs_filtre >= 3) usleep(100000);
            continue;
        }
        echecs_filtre = 0;
        av_frame_free(&f);

        r = av_buffersink_get_frame(e->sink, vf);
        if (r < 0) { usleep(300); continue; }
        curseur_melange(e, vf);

        if (!e->enc_ouvert) {
            if (encodeur_ouvre(e, vf) < 0) { e->arret = 1; break; }
            /* amorce : encoder la 1re frame donne l'extradata et un IDR.
             * Les sorties ne peuvent s'ouvrir qu'APRÈS, sinon l'entête mp4
             * part sans hvcC (fichier illisible). */
            AVFrame *a = av_frame_clone(vf);
            a->pts = pts;   /* même index de grille que la frame courante */
            a->pict_type = AV_PICTURE_TYPE_I;
            e->forcer_idr = 0;
            e->dernier_idr = pts;
            if (avcodec_send_frame(e->enc, a) == 0) {
                AVPacket *q = av_packet_alloc();
                while (e->nb_premiers < 8 && avcodec_receive_packet(e->enc, q) == 0) {
                    if (!(e->premiers[e->nb_premiers] = av_packet_clone(q))) break;
                    e->nb_premiers++;
                    av_packet_unref(q);
                }
                av_packet_free(&q);
            }
            av_frame_free(&a);
            if (e->nb_premiers) memoire_extradata(e, e->premiers[0]);

            pthread_mutex_lock(&e->verrou);
            if (e->rec_demande && !e->rec_actif) mux_ouvre_mp4(e);
            if (e->replay_demande && !e->replay_actif) ring_ouvre(e);
            pthread_mutex_unlock(&e->verrou);

            for (int k = 0; k < e->nb_premiers; k++) {
                sortie_paquet(e, e->premiers[k], 1, e->enc->time_base);
                e->frames++;
                av_packet_free(&e->premiers[k]);
            }
            e->nb_premiers = 0;
            av_frame_unref(vf);
            dernier_fb = fb;
            dernier_emit = t;
            nb_pts++;
            continue;
        }
        /* démarrage à chaud : sortie demandée après l'ouverture de l'encodeur */
        pthread_mutex_lock(&e->verrou);
        if (e->rec_demande && !e->rec_actif) mux_ouvre_mp4(e);
        if (e->replay_demande && !e->replay_actif) ring_ouvre(e);
        pthread_mutex_unlock(&e->verrou);

        vf->pts = pts;
        if (e->forcer_idr) {
            vf->pict_type = AV_PICTURE_TYPE_I;
            e->forcer_idr = 0;
            e->dernier_idr = pts;
        } else if (e->replay_actif && pts - e->dernier_idr >= RING_SEGMENT_SEC * 1000000LL) {
            /* Le muxeur `segment` ne coupe qu'à une image clé. En VFR, un GOP de
             * `fps_enc` IMAGES dure ce que dure l'activité de l'écran : un bureau
             * presque figé le faisait dépasser la minute, la liste CSV restait
             * vide et `replay.save` répondait « anneau vide » (constaté le
             * 24/11/2026). On force donc un IDR par seconde de CONTENU, la
             * granularité de l'anneau : rotation à l'heure, pas au compte
             * d'images. */
            vf->pict_type = AV_PICTURE_TYPE_I;
            e->dernier_idr = pts;
        }
        if (avcodec_send_frame(e->enc, vf) < 0) { av_frame_unref(vf); continue; }
        av_frame_unref(vf);
        nb_pts++;

        AVPacket *pkt = av_packet_alloc();
        while (avcodec_receive_packet(e->enc, pkt) == 0) {
            sortie_paquet(e, pkt, 1, e->enc->time_base);
            e->frames++;
            av_packet_unref(pkt);
        }
        av_packet_free(&pkt);
        dernier_fb = fb;
        /* Pas `t` (haut de boucle) : le traitement entre les deux comptait comme
         * du temps de frame et décalait l'échéance suivante.
         * `grille` = cadence sur une grille fixe, pas « dernière émission +
         * période » : le coût d'une frame (capture, filtre, encodage) se
         * rajoutait à chaque période (60 rendait 59,4 fps). Si on a pris du
         * retard au-delà d'une période entière, on recale au lieu de rattraper
         * en rafale. */
        int64_t em = maintenant_us();
        if (e->cfg.plafond) {
            int64_t periode = 1000000LL / e->cfg.plafond;
            grille = grille ? grille + periode : em + periode;
            if (grille < em) grille = em + periode;
        }
        dernier_emit = em;

        /* purge de l'anneau une fois par seconde environ */
        static int64_t dernier_purge;
        if (e->replay_actif && t - dernier_purge > 1000000) {
            pthread_mutex_lock(&e->verrou);
            ring_purge(e);
            pthread_mutex_unlock(&e->verrou);
            dernier_purge = t;
        }
    }

    av_frame_free(&vf);
    pthread_mutex_lock(&e->verrou);
    if (e->rec_actif) mux_ferme_mp4(e, 1);
    if (e->replay_actif) ring_ferme(e);
    pthread_mutex_unlock(&e->verrou);
    return NULL;
}

/* ------------------------------------------------------------------ audio */

struct audio {
    struct garde garde;   /* maintien de la sortie audio réveillée */
    pid_t pid;            /* `parec` de la session courante (0 = aucun) */
    int fd;               /* tube de sa sortie PCM (-1 = fermé) */
    AVCodecContext *enc;  /* encodeur de la session courante (NULL au repos) */
    int fs;               /* frame_size de l'encodeur */
    SwrContext *swr;
    AVAudioFifo *fifo;
    int64_t emis;         /* échantillons déjà encodés dans la session */
    struct etat *e;
    volatile int arret;
};

/* Capture PCM par `parec`, UN PROCESSUS PAR SESSION.
 *
 * Pourquoi pas le décodeur `pulse` d'FFmpeg : sa lecture attend un signal de
 * PulseAudio sans aucun crochet d'interruption (libavdevice/pulse_audio_dec.c,
 * `pa_threaded_mainloop_wait`). Une fois la sortie audio endormie, le thread
 * restait bloqué À VIE — mesuré : seule la première session avait une piste
 * audio, les suivantes rien du tout, même avec du son qui jouait. Un tube lu
 * avec `poll()` ne peut pas bloquer : la boucle garde la main sur l'état.
 */
static int audio_capture_ouvre(struct audio *a)
{
    int p[2];
    if (pipe2(p, O_CLOEXEC) < 0) return -1;
    pid_t pid = fork();
    if (pid == 0) {
        dup2(p[1], STDOUT_FILENO);
        close(p[0]);
        close(p[1]);
        execlp("parec", "parec", "--raw", "--format=s16le", "--rate=48000",
               "--channels=2", "--device=@DEFAULT_MONITOR@", "--latency-msec=60",
               (char *)NULL);
        _exit(127);
    }
    if (pid < 0) { close(p[0]); close(p[1]); return -1; }
    close(p[1]);
    a->pid = pid;
    a->fd = p[0];
    return 0;
}

static void audio_capture_ferme(struct audio *a)
{
    if (a->fd >= 0) { close(a->fd); a->fd = -1; }
    if (a->pid <= 0) return;
    kill(a->pid, SIGTERM);
    for (int i = 0; i < 40; i++) {           /* 200 ms, puis on insiste */
        if (waitpid(a->pid, NULL, WNOHANG) == a->pid) { a->pid = 0; return; }
        usleep(5000);
    }
    kill(a->pid, SIGKILL);
    waitpid(a->pid, NULL, 0);
    a->pid = 0;
}

/* Ouvre un encodeur AAC neuf pour une session. Ses paramètres (extradata
 * compris) sont identiques d'une session à l'autre : c'est le gabarit copié
 * dans `e->audio_par` qui sert aux flux du mux. */
static int audio_encodeur_neuf(struct audio *a)
{
    const AVCodec *c = avcodec_find_encoder(AV_CODEC_ID_AAC);
    if (!c) { logx("encodeur aac absent"); return -1; }
    a->enc = avcodec_alloc_context3(c);
    a->enc->sample_fmt = AV_SAMPLE_FMT_FLTP;
    a->enc->sample_rate = 48000;
    av_channel_layout_default(&a->enc->ch_layout, 2);
    a->enc->bit_rate = 192000;
    a->enc->time_base = (AVRational){ 1, 1000000 };
    if (avcodec_open2(a->enc, c, NULL) < 0) {
        logx("aac: open");
        avcodec_free_context(&a->enc);
        return -1;
    }
    a->fs = a->enc->frame_size > 0 ? a->enc->frame_size : 1024;
    a->emis = 0;
    if (a->fifo) av_audio_fifo_reset(a->fifo);
    return 0;
}

static int audio_ouvre(struct audio *a, struct etat *e)
{
    memset(a, 0, sizeof *a);
    a->e = e;
    a->fd = -1;

    if (audio_encodeur_neuf(a) < 0) return -1;
    /* gabarit des flux du mux, puis l'encodeur de ce gabarit est jeté : la
     * première session en ouvrira un à son tour */
    e->audio_par = avcodec_parameters_alloc();
    if (!e->audio_par || avcodec_parameters_from_context(e->audio_par, a->enc) < 0) {
        logx("aac: paramètres");
        return -1;
    }
    e->audio_tb = a->enc->time_base;

    /* swr est bâti AVANT de jeter le gabarit (il a besoin de sa disposition
     * de canaux) ; le FIFO aussi, il doit survivre aux sessions */
    AVChannelLayout st;
    av_channel_layout_default(&st, 2);
    if (swr_alloc_set_opts2(&a->swr, &a->enc->ch_layout, AV_SAMPLE_FMT_FLTP, 48000,
                            &st, AV_SAMPLE_FMT_S16, 48000, 0, NULL) < 0 || swr_init(a->swr) < 0) {
        logx("swr: init");
        return -1;
    }
    a->fifo = av_audio_fifo_alloc(AV_SAMPLE_FMT_FLTP, 2, 48000);
    avcodec_free_context(&a->enc);
    logx("audio: monitor du sink, aac 192k");
    return 0;
}

static void *thread_audio(void *arg)
{
    struct audio *a = arg;
    struct etat *e = a->e;
    AVPacket *pkt = av_packet_alloc();
    AVFrame *conv = av_frame_alloc();
    uint8_t *pcm = av_malloc(48000);   /* 250 ms s16 stéréo */

    conv->format = AV_SAMPLE_FMT_FLTP;
    conv->sample_rate = 48000;
    av_channel_layout_default(&conv->ch_layout, 2);
    conv->nb_samples = 8192;
    av_frame_get_buffer(conv, 0);

    int64_t t0_vu = 0;
    while (!e->arret && !a->arret) {
        int besoin = e->rec_demande || e->replay_demande;
        if (!besoin) {
            /* repos : capture et encodeur de la session sont jetés ensemble.
             * Rien à drainer : les trames en attente de l'encodeur
             * appartiennent au fichier qu'on vient de fermer. */
            if (a->fd >= 0) audio_capture_ferme(a);
            if (a->enc) avcodec_free_context(&a->enc);
            usleep(20000);
            continue;
        }
        if (!e->t0) { usleep(2000); continue; }

        if (e->t0 != t0_vu) {
            t0_vu = e->t0;
            if (a->fifo) av_audio_fifo_reset(a->fifo);
            /* chaque session a sa propre origine : la piste du clip repart de
             * 0 et `audio_off` l'aligne sur l'image au premier échantillon */
            e->audio_off = 0;
            e->audio_off_pret = 0;
        }
        if (a->fd < 0 && audio_capture_ouvre(a) < 0) { usleep(200000); continue; }
        if (!a->enc && audio_encodeur_neuf(a) < 0) { usleep(200000); continue; }

        /* lecture bornée : jamais plus de 100 ms d'attente, donc l'état de la
         * session est relu même quand la sortie audio ne produit rien */
        struct pollfd pf = { .fd = a->fd, .events = POLLIN };
        int pret = poll(&pf, 1, 100);
        if (pret <= 0) continue;
        ssize_t lus = read(a->fd, pcm, 48000);
        if (lus <= 0) { audio_capture_ferme(a); continue; }

        /* horodatage : `contenu` = temps écoulé depuis t0, à la lecture */
        int64_t contenu = maintenant_us() - e->t0;

        int reste = (int)(lus / 4);   /* s16 stéréo : 4 octets par échantillon */
        const uint8_t *in = pcm;
        while (reste > 0) {
            int n = swr_convert(a->swr, conv->data, conv->nb_samples, &in, reste);
            if (n <= 0) break;
            reste -= n;
            av_audio_fifo_write(a->fifo, (void **)conv->data, n);
            if (!e->audio_off_pret) {
                e->audio_off = a->emis * 1000000LL / 48000 - contenu;
                e->audio_off_pret = 1;
            }

            /* l'encodeur AAC exige exactement frame_size échantillons */
            while (a->fifo && av_audio_fifo_size(a->fifo) >= a->fs) {
                AVFrame *f = av_frame_alloc();
                f->format = AV_SAMPLE_FMT_FLTP;
                f->sample_rate = 48000;
                av_channel_layout_default(&f->ch_layout, 2);
                f->nb_samples = a->fs;
                f->pts = a->emis * 1000000LL / 48000;
                av_frame_get_buffer(f, 0);
                av_audio_fifo_read(a->fifo, (void **)f->data, a->fs);
                a->emis += a->fs;
                if (avcodec_send_frame(a->enc, f) == 0) {
                    AVPacket *out = av_packet_alloc();
                    while (avcodec_receive_packet(a->enc, out) == 0) {
                        sortie_paquet(e, out, 0, e->audio_tb);
                        av_packet_unref(out);
                    }
                    av_packet_free(&out);
                }
                av_frame_free(&f);
            }
        }
    }
    audio_capture_ferme(a);
    av_free(pcm);
    av_packet_free(&pkt);
    av_frame_free(&conv);
    return NULL;
}

/* ------------------------------------------------------------ socket ctl */

static void mkdir_parent(const char *chemin)
{
    char b[700];
    snprintf(b, sizeof b, "%s", chemin);
    char *p = strrchr(b, '/');
    if (!p) return;
    *p = 0;
    char tmp[700];
    snprintf(tmp, sizeof tmp, "%s", b);
    for (char *q = tmp + 1; *q; q++) {
        if (*q == '/') { *q = 0; mkdir(tmp, 0700); *q = '/'; }
    }
    mkdir(tmp, 0700);
}

static void repondre(int fd, const char *fmt, ...)
{
    char b[1024];
    va_list ap;
    va_start(ap, fmt);
    int n = vsnprintf(b, sizeof b - 2, fmt, ap);
    va_end(ap);
    if (n < 0) return;
    b[n] = '\n';
    (void)!write(fd, b, n + 1);
}

static void json_echappe(char *d, size_t n, const char *s)
{
    size_t j = 0;
    for (; *s && j + 8 < n; s++) {
        unsigned char c = (unsigned char)*s;
        if (c == '"' || c == '\\') { d[j++] = '\\'; d[j++] = c; }
        else if (c < 0x20) j += (size_t)snprintf(d + j, n - j, "\\u%04x", c);
        else d[j++] = c;
    }
    d[j] = 0;
}

static void statut_json(struct etat *e, char *b, size_t n)
{
    double t = (e->rec_actif && e->rec_debut) ? (maintenant_us() - e->rec_debut) / 1e6 : 0;
    /* `err` doit dire l'ERREUR, pas le contraire : l'ancien format émettait
     * "" quand une erreur existait et null sinon (inversé, constaté le
     * 06/12/2026). Échappé pour rester du JSON valide. */
    char erreur_json[320] = "null";
    if (e->erreur[0]) {
        char esc[280];
        json_echappe(esc, sizeof esc, e->erreur);
        snprintf(erreur_json, sizeof erreur_json, "\"%s\"", esc);
    }
    snprintf(b, n,
             "{\"ok\":true,\"recording\":%s,\"replay\":%s,\"replay_sec\":%d,"
             "\"ring\":%.1f,\"file\":\"%s\",\"t\":%.1f,\"frames\":%" PRId64 ","
             "\"pending\":%s,\"curseur\":\"%s\",\"err\":%s}",
             e->rec_demande ? "true" : "false", e->replay_demande ? "true" : "false",
             e->cfg.replay_sec, e->ring_sec, e->rec_actif ? e->rec_fichier : "", t, e->frames,
             e->reload_demande ? "true" : "false",
             (e->curseur_session >= 0 ? e->curseur_session : e->cfg.curseur)
                 ? "affiche" : "masque",
             erreur_json);
}

static void *thread_ctl(void *arg)
{
    struct etat *e = arg;
    struct sockaddr_un sa = { .sun_family = AF_UNIX };
    if (strlen(e->cfg.socket) >= sizeof sa.sun_path) {
        erreur(e, "chemin de socket trop long: %s", e->cfg.socket);
        return NULL;
    }
    memcpy(sa.sun_path, e->cfg.socket, strlen(e->cfg.socket) + 1);

    int srv = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
    if (srv < 0) { erreur(e, "socket: %s", strerror(errno)); return NULL; }
    unlink(sa.sun_path);
    if (bind(srv, (struct sockaddr *)&sa, sizeof sa) < 0 || listen(srv, 8) < 0) {
        erreur(e, "bind %s: %s", sa.sun_path, strerror(errno));
        close(srv);
        return NULL;
    }
    e->srv = srv;
    logx("socket de contrôle: %s", sa.sun_path);
    if (e->cfg.quitter_apres > 0)
        logx("repos: sortie du démon après %d s", e->cfg.quitter_apres);

    while (!e->arret) {
        int fd = accept(srv, NULL, NULL);
        if (fd < 0) { if (errno == EINTR) continue; break; }
        char ligne[512] = {0};
        ssize_t n = read(fd, ligne, sizeof ligne - 1);
        if (n <= 0) { close(fd); continue; }

        char cmd[64] = {0};
        char *p = strstr(ligne, "\"cmd\"");
        if (p && (p = strchr(p, ':'))) {
            p = strchr(p, '"');
            if (p) {
                p++;
                size_t i = 0;
                while (*p && *p != '"' && i < sizeof cmd - 1) cmd[i++] = *p++;
            }
        }

        char js[1024];
        if (!strcmp(cmd, "status")) {
            statut_json(e, js, sizeof js);
            repondre(fd, "%s", js);
        } else if (!strcmp(cmd, "record.start")) {
            /* `curseur` optionnel : vaut pour CETTE capture, sans écrire dans
             * recorder.conf (l'interrupteur de l'overlay, lui, est persistant).
             * Absent = on garde le choix de session déjà posé par la commande
             * `curseur` (`grec curseur masque` avant de démarrer). */
            char *pc = strstr(ligne, "\"curseur\"");
            if (pc && (pc = strchr(pc, ':'))) {
                if (strstr(pc, "affiche")) e->curseur_session = 1;
                else if (strstr(pc, "masque")) e->curseur_session = 0;
                else e->curseur_session = -1;   /* "auto" = recorder.conf */
            }
            e->rec_fichier[0] = 0;
            e->rec_demande = 1;
            /* une nouvelle demande efface l'erreur précédente : elle ne doit
             * pas rester affichée pour toujours */
            e->erreur[0] = 0;
            e->capture_signalee = 0;
            /* Jeu en cours au moment du départ : on retient ses PID. Un
             * `running.txt` resté après un plantage porte des PID morts — on
             * ne l'arme pas, sinon l'enregistrement s'arrêterait aussitôt. */
            e->rec_jeu[0] = 0;
            if (pids_du_jeu(e->rec_jeu, sizeof e->rec_jeu) &&
                !pids_vivants(e->rec_jeu))
                e->rec_jeu[0] = 0;
            statut_json(e, js, sizeof js);
            repondre(fd, "%s", js);
        } else if (!strcmp(cmd, "record.stop")) {
            e->rec_demande = 0;
            e->rec_jeu[0] = 0;
            e->curseur_session = -1;
            /* répondre seulement quand le mp4 est fermé (moov écrit) : les
             * scripts relisent le fichier juste après, ils doivent le trouver
             * complet. Borne : un encodeur bloqué ne fige pas l'appelant. */
            for (int i = 0; i < 200 && e->rec_actif; i++) usleep(25000);
            statut_json(e, js, sizeof js);
            repondre(fd, "%s", js);
        } else if (!strcmp(cmd, "replay.start")) {
            /* `sec` optionnel : le déclencheur historique passait REPLAY_SEC à
             * chaque appel, la valeur doit suivre sans écriture de config */
            char *ps = strstr(ligne, "\"sec\"");
            if (ps && (ps = strchr(ps, ':'))) {
                int sec = atoi(ps + 1);
                if (sec >= 5 && sec <= 3600) e->cfg.replay_sec = sec;
            }
            e->replay_demande = 1;
            e->auto_lance = 0;          /* choix explicite de l'utilisateur */
            e->erreur[0] = 0;
            e->capture_signalee = 0;
            statut_json(e, js, sizeof js);
            repondre(fd, "%s", js);
        } else if (!strcmp(cmd, "replay.stop")) {
            e->replay_demande = 0;
            e->auto_lance = 0;          /* un arrêt manuel coupe l'automatisme */
            statut_json(e, js, sizeof js);
            repondre(fd, "%s", js);
        } else if (!strcmp(cmd, "replay.save")) {
            char f[700] = {0};
            e->sauvegarde = 1;
            int ms = ring_sauve(e, f, sizeof f);
            e->sauvegarde = 0;
            if (ms < 0)
                repondre(fd, "{\"ok\":false,\"err\":\"%s\"}", e->erreur);
            else
                repondre(fd, "{\"ok\":true,\"file\":\"%s\",\"t\":%.1f}", f, ms / 1000.0);
        } else if (!strcmp(cmd, "reload")) {
            /* Jamais au milieu d'un mp4 : couper l'encodeur finaliserait le
             * fichier à l'instant du changement (l'utilisateur perdrait la
             * fin de son enregistrement). On diffère : appliqué au prochain
             * démarrage ou dès que l'enregistrement est fermé. */
            e->reload_demande = 1;
            statut_json(e, js, sizeof js);
            repondre(fd, "%s", js);
        } else if (!strcmp(cmd, "quit")) {
            e->arret = 1;
            repondre(fd, "{\"ok\":true}");
        } else {
            repondre(fd, "{\"ok\":false,\"err\":\"commande inconnue\"}");
        }
        close(fd);
    }
    close(srv);
    e->srv = 0;
    unlink(sa.sun_path);
    return NULL;
}

/* ------------------------------------------------------------------- main */

int main(int argc, char **argv)
{
    static struct etat e;
    memset(&e, 0, sizeof e);
    e.curseur_session = -1;
    config_defaut(&e.cfg);
    config_lit_fichier(&e.cfg);

    const char *card = "/dev/dri/card1";
    int secondes = 0, save = 0, daemon_mode = 0;
    for (int i = 1; i < argc; i++) {
        const char *a = argv[i], *v = i + 1 < argc ? argv[i + 1] : "";
        if (!strcmp(a, "--card")) { card = v; i++; }
        else if (!strcmp(a, "--seconds")) { secondes = atoi(v); i++; }
        else if (!strcmp(a, "--out")) { snprintf(e.rec_fichier, sizeof e.rec_fichier, "%s", v); i++; }
        else if (!strcmp(a, "--record")) e.rec_demande = 1;
        else if (!strcmp(a, "--replay")) e.replay_demande = 1;
        else if (!strcmp(a, "--save")) save = 1;
        else if (!strcmp(a, "--tampon")) { snprintf(e.tampon, sizeof e.tampon, "%s", v); i++; }
        else if (!strcmp(a, "--socket")) { snprintf(e.cfg.socket, sizeof e.cfg.socket, "%s", v); i++; }
        else if (!strcmp(a, "--daemon")) daemon_mode = 1;
        else if (!strcmp(a, "--codec")) { snprintf(e.cfg.codec, sizeof e.cfg.codec, "%s", v); i++; }
        else if (!strcmp(a, "--qualite")) { e.cfg.qualite = atoi(v); i++; }
        else if (!strcmp(a, "--fps")) { e.cfg.plafond = !strcmp(v, "flips") ? 0 : atoi(v); i++; }
        else if (!strcmp(a, "--replay-sec")) { e.cfg.replay_sec = atoi(v); i++; }
        /* `--quitter-apres 0` = démon permanent (banc, ou qui veut l'état
         * toujours lisible) ; défaut : 600 s de repos. */
        else if (!strcmp(a, "--quitter-apres")) { e.cfg.quitter_apres = atoi(v); i++; }
        else if (!strcmp(a, "--scale")) { sscanf(v, "%dx%d", &e.cfg.res_w, &e.cfg.res_h); i++; }
        else if (!strcmp(a, "--dix-bits")) e.cfg.dix_bits = 1;
        else if (!strcmp(a, "--no-audio")) e.cfg.audio = 0;
        else { fprintf(stderr, "option inconnue: %s\n", a); return 2; }
    }
    config_finalise(&e.cfg);
    if (!e.tampon[0]) snprintf(e.tampon, sizeof e.tampon, "/dev/shm/gpad-rec-%d", (int)getpid());
    mkdir(e.tampon, 0700);
    mkdir(e.cfg.dossier, 0755);
    pthread_mutex_init(&e.verrou, NULL);
    signal(SIGPIPE, SIG_IGN);
    avdevice_register_all();

    if (capture_ouvre(&e.cap, card) < 0) return 1;
    /* pas d'upscale : si l'écran est plus petit que 1080p, on capture natif */
    config_res_source(&e);

    struct audio au;
    memset(&au, 0, sizeof au);
    static struct garde garde;
    e.garde = &garde;
    if (e.cfg.audio && audio_ouvre(&au, &e) == 0) {
        e.audio_actif = 1;
    } else {
        logx("audio désactivé");
    }

    pthread_t tv, ta, tauto;
    pthread_create(&tv, NULL, thread_video, &e);
    if (pthread_create(&tauto, NULL, thread_auto, &e) != 0) tauto = 0;
    if (e.audio_actif) pthread_create(&ta, NULL, thread_audio, &au);

    pthread_t tc;
    int ctl_actif = 0;
    if (daemon_mode || !secondes) {
        mkdir_parent(e.cfg.socket);
        if (pthread_create(&tc, NULL, thread_ctl, &e) == 0) ctl_actif = 1;
    }

    int64_t fin = secondes ? maintenant_us() + (int64_t)secondes * 1000000 : 0;
    while (!e.arret) {
        if (fin && maintenant_us() >= fin) break;
        usleep(50000);
    }
    e.arret = 1;
    if (tauto) pthread_join(tauto, NULL);
    pthread_join(tv, NULL);
    if (e.audio_actif) { au.arret = 1; pthread_join(ta, NULL); }
    if (ctl_actif) { if (e.srv > 0) shutdown(e.srv, SHUT_RDWR); pthread_join(tc, NULL); }

    if (save && e.replay_demande) {
        char f[700] = {0};
        int ms = ring_sauve(&e, f, sizeof f);
        if (ms < 0) logx("sauvegarde replay: échec (%s)", e.erreur);
    }
    /* Le tampon de l'anneau vit dans `e.tampon` : `rmdir` (pas `rm -rf`) ne
     * retire que s'il est vide, donc jamais un segment en cours. Le démon
     * sortant maintenant seul au repos, laisser le dossier derrière lui
     * empilerait un dossier vide par session dans /dev/shm. */
    rmdir(e.tampon);
    logx("%" PRId64 " frames encodées", e.frames);
    return 0;
}

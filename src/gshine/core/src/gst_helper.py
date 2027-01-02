#!/usr/bin/python3
"""Helper d'encodage GStreamer persistant pour Gshine.

Lance le pipeline décrit en argv[1] (même syntaxe que gst-launch-1.0), écrit
les access units H.264 multipart sur stdout et lit des commandes sur stdin :
  key                 -> événement upstream force-key-unit au h264parse (IDR
                         immédiat sans tuer/relancer pipewiresrc) ;
  bitrate <kbps>      -> débit cible logique de vah264enc à chaud (compensé
                         ×30/cadence réelle, l'encodeur supposant 30 i/s sans
                         framerate dans les caps) ;
  scale <w> <h>       -> caps du capsfilter après videoscale (nouvelle SPS/IDR
                         sans déconnecter PipeWire) ;
  fps <n>             -> cadence cible par sonde de pad (décime les images
                         avant l'encodeur, sans renégocier les caps) ;
  quit                -> arrêt propre.
Argument optionnel argv[6] : plafond de cadence (`max-fps`) pour les sources
dont la cadence réelle est inconnue ou supérieure (screencast KWin de gremote,
écran 120/144 Hz) : sonde temporelle sur les PTS, garde ~60 i/s au lieu d'une
décimation par ratio (argv[2]/argv[3]) réservée à Gshine/gamescope.
Argument optionnel argv[7] (`1` = actif) : détection de changement sec dans la
sonde (échantillons de luminance comparés à l'image précédente) → événement
`force-key-unit` immédiat (image clé IDR) au lieu d'attendre la clé périodique ;
activé par gremote seulement, Gshine/gamescope garde son comportement.
Les erreurs du bus GStreamer sont écrites sur stderr et le processus sort.

Aucune de ces commandes ne recrée pipewiresrc : sur gamescope 3.17, une
déconnexion/reconnexion PipeWire pendant la peinture déclenche un SIGSEGV
dans paint_pipewire (vulkan_screenshot/destroy_buffer).
"""

import os
import sys
import time

import gi

gi.require_version("Gst", "1.0")
gi.require_version("GstVideo", "1.0")
from gi.repository import GLib, Gst, GstVideo


def main() -> int:
    if len(sys.argv) < 2:
        sys.stderr.write("usage: gst_helper.py <pipeline> [source_fps] [target_fps]\n")
        return 2
    try:
        source_fps = max(1, int(sys.argv[2])) if len(sys.argv) > 2 else 60
        target_fps = max(1, int(sys.argv[3])) if len(sys.argv) > 3 else source_fps
        out_w = max(2, int(sys.argv[4])) if len(sys.argv) > 4 else 0
        out_h = max(2, int(sys.argv[5])) if len(sys.argv) > 5 else 0
        max_fps = max(0, int(sys.argv[6])) if len(sys.argv) > 6 else 0
        scene_enabled = (sys.argv[7].strip() == "1") if len(sys.argv) > 7 else False
    except ValueError:
        source_fps = 60
        target_fps = 60
        out_w = out_h = 0
        max_fps = 0
        scene_enabled = False
    Gst.init(None)
    try:
        pipe = Gst.parse_launch(sys.argv[1])
    except GLib.Error as exc:
        sys.stderr.write("parse_launch: %s\n" % (exc.message,))
        return 1
    parse = pipe.get_by_name("parse")
    enc = pipe.get_by_name("enc")
    scalecaps = pipe.get_by_name("scalecaps")
    # Décimation temporelle par sonde de pad : contrairement à un changement
    # de caps videorate, elle ne renégocie rien avec pipewiresrc (sinon
    # « not-negotiated » / gel sur les buffers gamescope). La sonde n'est
    # posée que si target < source : sinon elle ferait un aller-retour
    # C → Python (GIL) sur chaque image pour rien.
    fps_state = {"source": source_fps, "target": target_fps, "acc": 0}
    cap_state = {"fps": max_fps, "due": None}
    caps_state = {"w": out_w, "h": out_h}
    probe_state = {"id": None}
    # Détection de changement sec (gremote) : grille de luminance réduite
    # comparée image par image ; un saut net (changement de fenêtre, coupe)
    # déclenche une image clé IDR immédiate au lieu de laisser le CBR en
    # P-frames floues jusqu'à la clé périodique (~17 s à 60 i/s).
    SCENE_GRID_W = 32
    SCENE_GRID_H = 18
    SCENE_CUT_THRESHOLD = 15.0
    SCENE_KEY_MIN_INTERVAL_NS = 250_000_000
    scene_state = {"prev": None, "last_key": 0, "pending": False}
    fps_pad = scalecaps.get_static_pad("src") if scalecaps is not None else None
    # Les caps sortant de videoscale n'ont pas de framerate (en ajouter un
    # fait échouer la négociation avec pipewiresrc) : vah264enc CBR suppose
    # donc 30 i/s et répartit bitrate/30 par image. La cadence réellement
    # encodée est fps_state["target"] (60 par défaut) : sans compensation un
    # débit cible 10 Mbit/s émettait ~20 Mbit/s à 60 i/s.
    ENCODER_ASSUMED_FPS = 30.0
    try:
        bitrate_state = {
            "logical_kbps": max(1, int(enc.get_property("bitrate"))) if enc is not None else 0
        }
    except (TypeError, ValueError):
        bitrate_state = {"logical_kbps": 0}

    def apply_bitrate() -> None:
        if enc is None or bitrate_state["logical_kbps"] <= 0:
            return
        target = max(1, fps_state["target"])
        kbps = max(1, int(round(bitrate_state["logical_kbps"] * ENCODER_ASSUMED_FPS / target)))
        enc.set_property("bitrate", kbps)

    def apply_scalecaps() -> None:
        # Changement de résolution par capsfilter après videoscale :
        # pipewiresrc n'est jamais renégocié ni reconnecté.
        if scalecaps is None or caps_state["w"] <= 0 or caps_state["h"] <= 0:
            return
        caps = Gst.Caps.from_string(
            "video/x-raw,format=NV12,width=%d,height=%d"
            % (caps_state["w"], caps_state["h"])
        )
        scalecaps.set_property("caps", caps)

    def scene_sample(buf):
        """Échantillon de luminance (grille 32×18) du buffer NV12."""
        w = caps_state["w"]
        h = caps_state["h"]
        if w <= 0 or h <= 0:
            return None
        total = buf.get_size()
        stride = w
        # NV12 : Y sur stride*h octets, total = stride*h*3/2 (stride aligné
        # par GStreamer, ex. 1366 → 1368).
        if h > 0 and total > 0:
            guess = total * 2 // (3 * h)
            if guess >= w and guess * h * 3 // 2 <= total:
                stride = guess
        out = []
        for gy in range(SCENE_GRID_H):
            y = min(h - 1, int((gy + 0.5) * h / SCENE_GRID_H))
            row = buf.extract_dup(y * stride, w)
            if row is None or len(row) < w:
                return None
            for gx in range(SCENE_GRID_W):
                x = min(w - 1, int((gx + 0.5) * w / SCENE_GRID_W))
                out.append(row[x])
        return out

    def on_buffer(_pad, info):
        src = fps_state["source"]
        dst = fps_state["target"]
        if dst < src:
            fps_state["acc"] += dst
            if fps_state["acc"] < src:
                return Gst.PadProbeReturn.DROP
            fps_state["acc"] -= src
        buf = info.get_buffer()
        cap = cap_state["fps"]
        if cap > 0 and buf is not None:
            pts = buf.pts
            if pts is None or pts == Gst.CLOCK_TIME_NONE or pts < 0:
                now_ns = time.monotonic_ns()
            else:
                now_ns = pts
            period = 1_000_000_000.0 / cap
            due = cap_state["due"]
            if due is None:
                cap_state["due"] = now_ns + period
            elif now_ns + period * 0.45 < due:
                return Gst.PadProbeReturn.DROP
            else:
                cap_state["due"] += period
                # Source plus lente/pause : repartir de l'instant courant pour
                # ne pas rattraper en rafale.
                if cap_state["due"] <= now_ns:
                    cap_state["due"] = now_ns + period
        if scene_enabled and buf is not None:
            sample = scene_sample(buf)
            if sample is not None:
                prev = scene_state["prev"]
                if prev is not None and len(prev) == len(sample):
                    score = sum(abs(a - b) for a, b in zip(prev, sample)) / len(sample)
                    if score >= SCENE_CUT_THRESHOLD:
                        scene_state["pending"] = True
                if scene_state["pending"]:
                    now = time.monotonic_ns()
                    if now - scene_state["last_key"] >= SCENE_KEY_MIN_INTERVAL_NS:
                        scene_state["last_key"] = now
                        scene_state["pending"] = False
                        # Événement upstream immédiat depuis la sonde : la
                        # trame de la coupure elle-même devient IDR (un report
                        # au tour de boucle principal laissait passer une
                        # P-frame coûteuse et affamait la clé suivante). Une
                        # coupe pendant l'intervalle anti-rafale reste en
                        # attente et reçoit sa clé dès la fin de l'intervalle.
                        sys.stderr.write("changement sec détecté → image clé immédiate\n")
                        sys.stderr.flush()
                        send_key()
                scene_state["prev"] = sample
        return Gst.PadProbeReturn.OK

    def set_fps_probe(active: bool) -> None:
        if fps_pad is None:
            return
        if active and probe_state["id"] is None:
            probe_state["id"] = fps_pad.add_probe(Gst.PadProbeType.BUFFER, on_buffer)
        elif not active and probe_state["id"] is not None:
            fps_pad.remove_probe(probe_state["id"])
            probe_state["id"] = None

    set_fps_probe(target_fps < source_fps or cap_state["fps"] > 0 or scene_enabled)
    apply_bitrate()
    loop = GLib.MainLoop()
    bus = pipe.get_bus()

    def on_bus(_bus, msg):
        if msg.type == Gst.MessageType.ERROR:
            err, dbg = msg.parse_error()
            sys.stderr.write("ERREUR: %s\n" % (err.message,))
            if dbg:
                sys.stderr.write("Information de débogage supplémentaire :\n%s\n" % (dbg,))
            loop.quit()
            return False
        if msg.type == Gst.MessageType.EOS:
            loop.quit()
            return False
        return True

    bus.add_signal_watch()
    bus.connect("message", on_bus)

    def send_key() -> None:
        if parse is None:
            return
        ev = GstVideo.video_event_new_upstream_force_key_unit(
            Gst.CLOCK_TIME_NONE, True, 0
        )
        parse.send_event(ev)

    def handle_command(line: str) -> bool:
        parts = line.strip().split()
        if not parts:
            return True
        cmd = parts[0].lower()
        try:
            if cmd == "quit":
                return False
            if cmd == "key":
                send_key()
            elif cmd == "bitrate" and len(parts) >= 2 and enc is not None:
                bitrate_state["logical_kbps"] = max(1, int(parts[1]))
                apply_bitrate()
            elif cmd == "scale" and len(parts) >= 3 and scalecaps is not None:
                caps_state["w"] = max(2, int(parts[1]))
                caps_state["h"] = max(2, int(parts[2]))
                apply_scalecaps()
            elif cmd == "fps" and len(parts) >= 2 and scalecaps is not None:
                fps = max(1, int(parts[1]))
                fps_state["target"] = fps
                fps_state["acc"] = 0
                set_fps_probe(
                    fps < fps_state["source"] or cap_state["fps"] > 0
                )
                apply_bitrate()
            else:
                sys.stderr.write("commande inconnue ou incomplète: %s\n" % (line.strip(),))
        except (ValueError, TypeError, GLib.Error) as exc:
            sys.stderr.write("commande '%s' échouée: %s\n" % (line.strip(), exc))
        return True

    stdin_buf = bytearray()

    def on_stdin(fd, _cond) -> bool:
        try:
            data = os.read(fd, 4096)
        except BlockingIOError:
            return True
        except OSError:
            loop.quit()
            return False
        if not data:
            loop.quit()
            return False
        stdin_buf.extend(data)
        while True:
            idx = stdin_buf.find(b"\n")
            if idx < 0:
                break
            line = bytes(stdin_buf[:idx]).decode("utf-8", "replace")
            del stdin_buf[: idx + 1]
            if not handle_command(line):
                loop.quit()
                return False
        return True

    try:
        os.set_blocking(sys.stdin.fileno(), False)
    except OSError:
        pass
    GLib.io_add_watch(
        sys.stdin.fileno(),
        GLib.IO_IN | GLib.IO_HUP | GLib.IO_ERR,
        on_stdin,
    )
    if pipe.set_state(Gst.State.PLAYING) == Gst.StateChangeReturn.FAILURE:
        sys.stderr.write("impossible de passer le pipeline en PLAYING\n")
        return 1
    try:
        loop.run()
    finally:
        pipe.set_state(Gst.State.NULL)
    return 0


if __name__ == "__main__":
    sys.exit(main())

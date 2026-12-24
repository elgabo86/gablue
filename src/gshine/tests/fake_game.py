#!/usr/bin/python3
"""Cible de test X11 pour Gshine.

Affiche une image animée + l'état de la manette virtuelle uinput (lue via
evdev comme le ferait SDL/Wine). Lancé DANS gamescope headless par le serveur :
  server.py --cmd '/usr/bin/python3 tests/fake_game.py'
"""

from __future__ import annotations

import argparse
import os
import select
import signal
import sys
import time

import evdev
from evdev import ecodes
from PIL import Image, ImageDraw, ImageFont
from Xlib import X, display as xdisplay


def find_virtual_pad() -> evdev.InputDevice | None:
    for path in evdev.list_devices():
        try:
            dev = evdev.InputDevice(path)
        except OSError:
            continue
        if (dev.name or "").startswith("Xbox 360 Controller") and "py-evdev-uinput" in (dev.phys or ""):
            return dev
        dev.close()
    return None


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--width", type=int, default=960)
    ap.add_argument("--height", type=int, default=540)
    ap.add_argument("--duration", type=float, default=0.0)
    args = ap.parse_args()
    w, h = args.width, args.height

    stop = False

    def on_signal(*_args):
        nonlocal stop
        stop = True

    signal.signal(signal.SIGTERM, on_signal)
    signal.signal(signal.SIGINT, on_signal)

    disp = xdisplay.Display()
    screen = disp.screen()
    win = screen.root.create_window(
        0,
        0,
        w,
        h,
        0,
        screen.root_depth,
        X.InputOutput,
        X.CopyFromParent,
        background_pixel=screen.black_pixel,
        event_mask=X.ExposureMask | X.StructureNotifyMask,
    )
    win.set_wm_name("gshine-fake-game")
    win.map()
    disp.sync()
    gc = win.create_gc(foreground=screen.white_pixel, background=screen.black_pixel)

    pad = find_virtual_pad()
    if pad is not None:
        try:
            os.set_blocking(pad.fd, False)
        except Exception:
            pass

    axes = {
        "ABS_X": 128,
        "ABS_Y": 128,
        "ABS_RX": 128,
        "ABS_RY": 128,
        "ABS_Z": 0,
        "ABS_RZ": 0,
        "ABS_HAT0X": 0,
        "ABS_HAT0Y": 0,
    }
    buttons = {name: 0 for name in ("SOUTH", "EAST", "NORTH", "WEST", "TL", "TR", "SELECT", "START", "MODE", "THUMBL", "THUMBR")}
    code_to_name = {ecodes.ecodes["BTN_" + n]: n for n in buttons}

    try:
        font = ImageFont.load_default(size=24)
    except Exception:
        font = ImageFont.load_default()

    start = time.monotonic()
    frames = 0
    while not stop:
        if args.duration and time.monotonic() - start >= args.duration:
            break
        # Lire les événements manette disponibles
        if pad is not None:
            for _ in range(64):
                try:
                    r, _, _ = select.select([pad.fd], [], [], 0)
                    if not r:
                        break
                    ev = pad.read_one()
                except Exception:
                    break
                if ev is None:
                    break
                if ev.type == ecodes.EV_ABS:
                    name = ecodes.ABS.get(ev.code)
                    if name in axes:
                        axes[name] = ev.value
                elif ev.type == ecodes.EV_KEY:
                    name = code_to_name.get(ev.code)
                    if name:
                        buttons[name] = ev.value

        # Événements X à vider pour ne pas saturer
        try:
            while disp.pending_events():
                ev = disp.next_event()
                if ev.type == X.DestroyNotify:
                    stop = True
        except Exception:
            break

        t = time.monotonic() - start
        img = Image.new("RGB", (w, h), (14, 18, 28))
        d = ImageDraw.Draw(img)

        # Bande animée (garantit que l'image change en continu)
        bar_x = int((t * 180) % (w + 80)) - 40
        d.rectangle([bar_x, 0, bar_x + 36, h], fill=(28, 72, 150))

        d.text((24, 18), "Gshine — fake game", fill=(230, 235, 245), font=font)
        d.text((24, 54), f"frames={frames}  t={t:5.1f}s  pad={'oui' if pad else 'non'}", fill=(150, 165, 190), font=font)

        # Sticks
        lx = 150 + int((axes["ABS_X"] - 128) / 127 * 95)
        ly = 230 + int((axes["ABS_Y"] - 128) / 127 * 95)
        d.ellipse([60, 140, 240, 320], outline=(70, 85, 110), width=3)
        d.ellipse([lx - 18, ly - 18, lx + 18, ly + 18], fill=(70, 190, 120))

        rx = 340 + int((axes["ABS_RX"] - 128) / 127 * 95)
        ry = 230 + int((axes["ABS_RY"] - 128) / 127 * 95)
        d.ellipse([250, 140, 430, 320], outline=(70, 85, 110), width=3)
        d.ellipse([rx - 18, ry - 18, rx + 18, ry + 18], fill=(220, 150, 60))

        # Gâchettes
        for i, (name, x) in enumerate((("Z", 500), ("RZ", 620))):
            val = axes["ABS_Z" if i == 0 else "ABS_RZ"]
            d.rectangle([x, 140, x + 90, 160], outline=(90, 105, 130), width=1)
            d.rectangle([x, 140, x + int(90 * val / 255), 160], fill=(90, 170, 240))
            d.text((x, 110), ("LT" if i == 0 else "RT") + f" {val}", fill=(200, 210, 225), font=font)

        # Boutons
        labels = [
            ("SOUTH", "A", 520, 250), ("EAST", "B", 600, 250),
            ("NORTH", "X", 520, 320), ("WEST", "Y", 600, 320),
        ]
        for key, label, bx, by in labels:
            on = buttons.get(key, 0)
            d.ellipse([bx - 26, by - 26, bx + 26, by + 26],
                      fill=(60, 200, 110) if on else (45, 55, 75), outline=(120, 135, 160), width=2)
            d.text((bx - 9, by - 16), label, fill=(240, 244, 250), font=font)

        # D-pad
        hx, hy = axes["ABS_HAT0X"], axes["ABS_HAT0Y"]
        d.rectangle([700, 230, 800, 330], outline=(70, 85, 110), width=2)
        if hx:
            d.rectangle([700 if hx < 0 else 760, 265, 740 if hx < 0 else 800, 300], fill=(230, 190, 70))
        if hy:
            d.rectangle([735, 230 if hy < 0 else 295, 765, 265 if hy < 0 else 330], fill=(230, 190, 70))
        d.text((704, 195), f"hat {hx},{hy}", fill=(200, 210, 225), font=font)

        # Autres boutons
        x0 = 24
        for key in ("TL", "TR", "SELECT", "START", "MODE", "THUMBL", "THUMBR"):
            on = buttons.get(key, 0)
            label = key[:6]
            col = (220, 120, 70) if on else (45, 55, 75)
            d.rectangle([x0, 430, x0 + 118, 478], fill=col, outline=(110, 125, 150))
            d.text((x0 + 8, 436), f"{label}:{on}", fill=(240, 244, 250), font=font)
            x0 += 128
            if x0 > w - 120:
                break

        # Affichage
        try:
            win.put_pil_image(gc, 0, 0, img)
            disp.flush()
        except Exception as exc:
            print(f"fake_game: erreur X {exc!r}", file=sys.stderr, flush=True)
            break
        frames += 1
        time.sleep(1 / 60)

    if pad is not None:
        try:
            pad.close()
        except Exception:
            pass
    return 0


if __name__ == "__main__":
    sys.exit(main())

#!/usr/bin/python3
"""Cible X11 du banc de latence Gshine (TK-10).

Affiche les 32 bits de l'horloge murale (ms, modulo 2^32) en 16×2 grands blocs
noir/blanc mis à jour à ~60 Hz : le navigateur décode le timestamp de la frame
reçue et mesure `Date.now() - timestamp`. Lit aussi la manette virtuelle uinput
et journalise les appuis BTN_SOUTH dans GSHINE_BENCH_PAD_LOG (ms epoch).
"""

from __future__ import annotations

import os
import select
import signal
import sys
import threading
import time

import evdev
from evdev import ecodes
from PIL import Image, ImageDraw
from Xlib import X, display as xdisplay


def log_pad(path: str, dev) -> None:
    try:
        os.set_blocking(dev.fd, False)
    except Exception:
        pass
    while True:
        try:
            r, _, _ = select.select([dev.fd], [], [], 0.1)
        except Exception:
            return
        if not r:
            continue
        try:
            events = list(dev.read())
        except BlockingIOError:
            continue
        except OSError:
            return
        for ev in events:
            if ev.type == ecodes.EV_KEY and ev.code == ecodes.BTN_SOUTH and ev.value == 1:
                try:
                    with open(path, "a", encoding="utf-8") as f:
                        f.write(f"{time.time() * 1000.0:.3f}\n")
                except OSError:
                    pass


def pad_reader(path: str, stop: threading.Event) -> None:
    while not stop.is_set():
        dev = None
        for p in evdev.list_devices():
            try:
                d = evdev.InputDevice(p)
            except OSError:
                continue
            if (d.name or "").startswith("Xbox 360 Controller") and "py-evdev-uinput" in (
                d.phys or ""
            ):
                dev = d
                break
            d.close()
        if dev is None:
            time.sleep(0.1)
            continue
        try:
            log_pad(path, dev)
        finally:
            try:
                dev.close()
            except Exception:
                pass


def main() -> int:
    width = int(os.environ.get("GSHINE_BENCH_WIDTH", "960"))
    height = int(os.environ.get("GSHINE_BENCH_HEIGHT", "540"))
    pad_log = os.environ.get("GSHINE_BENCH_PAD_LOG")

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
        width,
        height,
        0,
        screen.root_depth,
        X.InputOutput,
        X.CopyFromParent,
        background_pixel=screen.black_pixel,
        event_mask=X.ExposureMask | X.StructureNotifyMask,
    )
    win.set_wm_name("gshine-latency-game")
    win.map()
    disp.sync()
    gc = win.create_gc(foreground=screen.white_pixel, background=screen.black_pixel)

    stop_ev = threading.Event()
    if pad_log:
        threading.Thread(target=pad_reader, args=(pad_log, stop_ev), daemon=True).start()

    # Géométrie des 16×2 blocs de bits (bit i : colonne i%16, ligne i//16).
    cells = []
    for i in range(32):
        col, row = i % 16, i // 16
        x0 = int(col * width / 16)
        x1 = int((col + 1) * width / 16)
        y0 = int(row * height / 2)
        y1 = int((row + 1) * height / 2)
        cells.append((x0, y0, x1 - 1, y1 - 1))

    period = 1.0 / 60.0
    try:
        while not stop:
            t0 = time.perf_counter()
            ms = int(time.time() * 1000) & 0xFFFFFFFF
            img = Image.new("RGB", (width, height), (0, 0, 0))
            draw = ImageDraw.Draw(img)
            for i, box in enumerate(cells):
                if (ms >> i) & 1:
                    draw.rectangle(box, fill=(255, 255, 255))
            try:
                win.put_pil_image(gc, 0, 0, img)
                disp.flush()
            except Exception:
                break
            delay = period - (time.perf_counter() - t0)
            if delay > 0:
                time.sleep(delay)
    finally:
        stop_ev.set()
        try:
            win.destroy()
            disp.close()
        except Exception:
            pass
    return 0


if __name__ == "__main__":
    sys.exit(main())

#!/usr/bin/python3
"""Cible X11 de test clavier/souris Gshine (TK-11).

Lancée DANS gamescope headless par le serveur, elle écoute les événements X11
reçus par sa fenêtre (touches, boutons, mouvements, focus) et les journalise en
JSONL dans GSHINE_INPUT_LOG. Sert de preuve headless que les saisies envoyées
par la page atteignent bien le jeu (via XTest sur l'affichage du run).
"""

from __future__ import annotations

import json
import os
import signal
import sys
import time

from Xlib import X
from Xlib import display as xdisplay


def main() -> int:
    width = int(os.environ.get("GSHINE_INPUT_WIDTH", "960"))
    height = int(os.environ.get("GSHINE_INPUT_HEIGHT", "540"))
    log_path = os.environ.get("GSHINE_INPUT_LOG")

    stop = False

    def on_signal(*_args):
        nonlocal stop
        stop = True

    signal.signal(signal.SIGTERM, on_signal)
    signal.signal(signal.SIGINT, on_signal)

    disp = xdisplay.Display()
    # Les erreurs X asynchrones (ex. focus demandé avant MapNotify) ne doivent
    # pas tuer la cible de test.
    disp.set_error_handler(lambda _err, _req: None)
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
        event_mask=X.ExposureMask
        | X.StructureNotifyMask
        | X.KeyPressMask
        | X.KeyReleaseMask
        | X.ButtonPressMask
        | X.ButtonReleaseMask
        | X.PointerMotionMask
        | X.FocusChangeMask
        | X.EnterWindowMask,
    )
    win.set_wm_name("gshine-input-game")
    win.map()
    disp.sync()
    try:
        win.set_input_focus(X.RevertToParent, X.CurrentTime)
        disp.sync()
    except Exception:
        pass

    logf = open(log_path, "a", encoding="utf-8", buffering=1) if log_path else None
    gc = win.create_gc(foreground=screen.white_pixel, background=screen.black_pixel)
    frame = 0
    last_draw = 0.0
    try:
        while not stop:
            while disp.pending_events():
                ev = disp.next_event()
                rec = None
                if ev.type in (X.KeyPress, X.KeyRelease):
                    rec = {
                        "kind": "key",
                        "press": ev.type == X.KeyPress,
                        "code": ev.detail,
                        "state": ev.state,
                    }
                elif ev.type in (X.ButtonPress, X.ButtonRelease):
                    rec = {
                        "kind": "button",
                        "press": ev.type == X.ButtonPress,
                        "button": ev.detail,
                        "x": ev.event_x,
                        "y": ev.event_y,
                        "root_x": ev.root_x,
                        "root_y": ev.root_y,
                    }
                elif ev.type == X.MotionNotify:
                    rec = {
                        "kind": "motion",
                        "x": ev.event_x,
                        "y": ev.event_y,
                        "root_x": ev.root_x,
                        "root_y": ev.root_y,
                    }
                elif ev.type == X.FocusIn:
                    rec = {"kind": "focus", "in": True}
                elif ev.type == X.FocusOut:
                    rec = {"kind": "focus", "in": False}
                elif ev.type == X.EnterNotify:
                    rec = {"kind": "enter"}
                if rec is not None:
                    rec["ts"] = round(time.time(), 3)
                    if logf is not None:
                        logf.write(json.dumps(rec) + "\n")
            now = time.monotonic()
            if now - last_draw >= 1.0 / 30.0:
                last_draw = now
                frame += 1
                try:
                    win.change_attributes(background_pixel=0x202020 if frame % 2 else 0x101010)
                    win.clear_area(0, 0, width, height)
                    disp.flush()
                except Exception:
                    break
            time.sleep(0.002)
    finally:
        try:
            win.destroy()
            disp.close()
        except Exception:
            pass
        if logf is not None:
            logf.close()
    return 0


if __name__ == "__main__":
    sys.exit(main())

#!/usr/bin/python3
"""Banc comparatif TK-28 : WS+WebCodecs local vs tunnel dans gamescope réel.

Enchaîne tests/bench_latency.py pour une matrice config × mode :
- 960x540@30 qualité medium et 1280x720@60 qualité high ;
- WS+WebCodecs local, WS+WebCodecs via tunnel Cloudflare.
Chaque run mesure l'âge image affichée, la latence manette (uinput), un
spectateur qui rejoint en cours de route, les compteurs audio/transport et
produit une capture PNG. Résultat agrégé en JSON + tableau lisible.

Usage :
  .venv/bin/python tests/bench_compare.py [--video-samples 40] [--pad-trials 25]
      [--out-dir tests/2026-12-21] [--json-out fichier]
"""
from __future__ import annotations

import argparse
import json
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

CONFIGS = [
    ("960x540-30-medium", {"size": "960x540", "fps": 30, "quality": "medium"}),
    ("1280x720-60-high", {"size": "1280x720", "fps": 60, "quality": "high"}),
]
MODES = [
    ("ws-local", ["--transport", "ws"]),
    ("ws-tunnel", ["--transport", "ws", "--tunnel"]),
]


def med(v) -> str:
    if not v or v.get("count", 0) == 0:
        return "—"
    return f"{v['median']:.1f}"


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--video-samples", type=int, default=40)
    ap.add_argument("--pad-trials", type=int, default=25)
    ap.add_argument("--out-dir", default=str(ROOT / "tests" / "2026-12-21"))
    ap.add_argument("--json-out")
    args = ap.parse_args()

    py = ROOT / ".venv" / "bin" / "python"
    if not py.exists():
        py = Path(sys.executable)
    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    results = []
    errors = []
    started = time.time()
    for cfg_name, cfg in CONFIGS:
        for mode_name, mode_args in MODES:
            label = f"{cfg_name}-{mode_name}"
            out_json = out_dir / f"bench-{label}.json"
            shot = out_dir / f"bench-{label}.png"
            cmd = [
                str(py),
                str(ROOT / "tests" / "bench_latency.py"),
                "--size",
                cfg["size"],
                "--fps",
                str(cfg["fps"]),
                "--quality",
                cfg["quality"],
                "--video-samples",
                str(args.video_samples),
                "--pad-trials",
                str(args.pad_trials),
                "--late-joiner",
                "--relaunch",
                "--screenshot",
                str(shot),
                "--json-out",
                str(out_json),
                *mode_args,
            ]
            print(f"=== {label} ===", flush=True)
            r = subprocess.run(
                cmd,
                cwd=str(ROOT),
                capture_output=True,
                text=True,
                timeout=240,
            )
            if r.returncode != 0 or not out_json.exists():
                print(r.stdout[-2000:], file=sys.stderr)
                print(r.stderr[-3000:], file=sys.stderr)
                errors.append(f"{label}: rc={r.returncode}")
                continue
            data = json.loads(out_json.read_text(encoding="utf-8"))
            data["label"] = label
            data["screenshot"] = str(shot) if shot.exists() else None
            results.append(data)
            print(
                f"  vidéo médiane {med(data['video'])} ms · p95 {data['video'].get('p95')} ms · "
                f"manette {med(data['pad']['state_to_pad'])} ms",
                flush=True,
            )

    print("\n| Config | Mode | Vidéo méd. | Moy. | p95 | p99 | Manette état→uinput | Envoi→uinput | Tardif méd. | Relance (PID → méd.) | Audio | Erreurs |")
    print("|---|---|---:|---:|---:|---:|---:|---:|---:|---|---|---|")
    for d in results:
        v = d["video"]
        p = d["pad"]
        late = d.get("late_joiner") or {}
        lv = late.get("video") or {}
        t = d.get("transport_snapshot") or {}
        stats = d.get("stats") or {}
        audio = ""
        if t.get("mode") == "ws":
            audio = f"{t.get('audioFrames')} txt Opus"
        rl = d.get("relaunch")
        relaunch_txt = "—"
        errs = []
        if d.get("page_errors"):
            errs.append("page")
        if t.get("errors"):
            errs.append("ws")
        if (late.get("errors") or late.get("page_errors")):
            errs.append("tardif")
        if rl:
            pid_ok = rl["before"].get("pid") != rl["after"].get("pid") and rl["after"].get("running")
            relaunch_txt = (
                f"{'OK' if pid_ok else 'ÉCHEC'} {rl['before'].get('pid')}→{rl['after'].get('pid')} "
                f"· {med(rl.get('video'))}"
            )
            if not pid_ok or rl.get("errors") or rl.get("ui_state") != "playing":
                errs.append("relance")
        print(
            f"| {d['config']['size']}@{d['config']['fps']} {d['config']['quality']} | "
            f"{d['label'][len(d['config']['size']) + len(str(d['config']['fps'])) + len(d['config']['quality']) + 3:]} | "
            f"{med(v)} | {v.get('mean')} | {v.get('p95')} | "
            f"{v.get('p99')} | {med(p.get('state_to_pad'))} | {med(p.get('send_to_pad'))} | "
            f"{med(lv)} | {relaunch_txt} | {audio} | {', '.join(errs) if errs else '0'} |"
        )

    summary = {
        "generated_at": time.time(),
        "duration_s": round(time.time() - started, 1),
        "video_samples": args.video_samples,
        "pad_trials": args.pad_trials,
        "runs": results,
        "errors": errors,
    }
    json_path = Path(args.json_out) if args.json_out else out_dir / "bench_compare.json"
    json_path.write_text(json.dumps(summary, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"\nJSON agrégé : {json_path}")
    if errors:
        print("ÉCHECS : " + "; ".join(errors), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())

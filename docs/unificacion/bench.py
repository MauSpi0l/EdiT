"""Measure process launch and journal replay independently of display hardware."""
import hashlib
import json
import math
import platform
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

exe = Path(sys.argv[1]).resolve(strict=True)
demo = Path(__file__).resolve().parents[2] / "demo"


def run(*args):
    start = time.perf_counter_ns()
    data = subprocess.check_output([exe, *args])
    return (time.perf_counter_ns() - start) / 1e6, data


def sample(*args):
    # Cold process per sample, warm filesystem. Validate deterministic replay.
    _, expected = run(*args)
    times = []
    for _ in range(100):
        ms, data = run(*args)
        if data != expected:
            raise ValueError("Non-deterministic output")
        times.append(round(ms, 3))
    return dict(ms=times, **{"p" + str(p): sorted(times)[math.ceil(len(times)*p/100)-1]
                             for p in (50, 95, 99)})


report = dict(platform=platform.system(), arch=platform.machine(),
              binary_sha256=hashlib.sha256(exe.read_bytes()).hexdigest(),
              help=sample("--help"))
with tempfile.TemporaryDirectory() as root:
    path = Path(root)
    for name in ("red.mp4", "green.mp4", "blue.mp4", "music.wav", "production.studio.json"):
        shutil.copyfile(demo / name, path / name)
    project = path / "v2.json"
    journal = path / "journal"
    request = path / "request.json"
    run("migrate", path / "production.studio.json", project)
    run("edit-init", project, journal)
    for rev in range(101):
        if rev in (0, 20, 100):
            report[str(rev)] = sample("edit-status", journal)
        if rev == 100:
            break
        op = dict(op="index_marker", frame=rev, text=f"Marker {rev}")
        request.write_text(json.dumps(dict(expected_revision=rev, request_id=f"bench-{rev}",
                                           change=dict(action="edit", ops=[op]))), encoding="utf8")
        run("edit-commit", journal, request)
print(json.dumps(report, indent=2))

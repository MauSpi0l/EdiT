#!/usr/bin/env python3
"""Gate local clippy/fmt con ratchet de no-regresión.

La deuda actual es grande (ver docs/GATES-CLIPPY-FMT.md), así que el
gate no exige cero: exige que ningún conteo supere la baseline
versionada en tools/gates-baseline.json. Bajar un conteo es bienvenido
y se registra con --update en un commit propio; subirlo, o introducir
un crate/código nuevo, hace fallar el gate.

Alcance fijo (cambiarlo exige regenerar la baseline y decirlo):
  fmt:    cargo fmt --all -- --check
          conteo = archivos fuera de formato por crate + hunks totales
  clippy: cargo clippy --workspace --all-targets --locked -j2
          conteo = ubicaciones únicas (código, archivo, línea, columna)
          por crate y código; los duplicados entre targets (lib/test/
          bin) se deduplican. Errores de compilación siempre fallan.

Uso:
  python3 tools/gate_clippy_fmt.py            # gate completo
  python3 tools/gate_clippy_fmt.py --fmt-only # solo fmt (segundos)
  python3 tools/gate_clippy_fmt.py --update   # reescribe la baseline
"""
import argparse
import json
import os
import re
import subprocess
import sys
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CARGO = os.environ.get("CARGO", "cargo")


def run(cmd):
    return subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True)


def measure_fmt():
    proc = run([CARGO, "fmt", "--all", "--", "--check"])
    files = {}
    hunks = 0
    for line in proc.stdout.splitlines():
        m = re.match(r"Diff in (.+):(\d+):$", line)
        if not m:
            continue
        hunks += 1
        path = Path(m.group(1))
        try:
            rel = path.relative_to(ROOT)
        except ValueError:
            rel = path
        parts = rel.parts
        crate = parts[1] if len(parts) > 2 and parts[0] == "crates" else str(rel.parent)
        files.setdefault(crate, set()).add(str(rel))
    return {
        "files_by_crate": {k: len(v) for k, v in sorted(files.items())},
        "files_total": sum(len(v) for v in files.values()),
        "hunks_total": hunks,
    }


def measure_clippy():
    proc = run(
        [
            CARGO,
            "clippy",
            "--workspace",
            "--all-targets",
            "--locked",
            "-j2",
            "--message-format=json",
        ]
    )
    unique = set()
    emitted = 0
    errors = []
    for line in proc.stdout.splitlines():
        try:
            msg = json.loads(line)
        except json.JSONDecodeError:
            continue
        if msg.get("reason") != "compiler-message":
            continue
        diag = msg["message"]
        if diag.get("level") == "error":
            errors.append(diag.get("message", "?"))
            continue
        if diag.get("level") != "warning":
            continue
        emitted += 1
        pkg = msg.get("package_id", "")
        crate = pkg.rsplit("#", 1)[-1].split("@")[0] if "#" in pkg else pkg
        code = (diag.get("code") or {}).get("code", "-")
        span = (diag.get("spans") or [{}])[0]
        unique.add(
            (
                crate,
                code,
                span.get("file_name"),
                span.get("line_start"),
                span.get("column_start"),
            )
        )
    by_crate_code = Counter((crate, code) for crate, code, *_ in unique)
    by_crate = Counter(crate for crate, *_ in unique)
    return {
        "unique_by_crate": dict(sorted(by_crate.items())),
        "unique_by_crate_code": {
            f"{crate} {code}": n for (crate, code), n in sorted(by_crate_code.items())
        },
        "unique_total": len(unique),
        "emitted_total": emitted,
    }, errors


def compare(name, current, baseline, regressions, improvements):
    """Compara dicts de conteos; cualquier subida es regresión."""
    for key in sorted(set(current) | set(baseline)):
        now, was = current.get(key, 0), baseline.get(key, 0)
        if now > was:
            regressions.append(f"{name} {key}: {was} -> {now}")
        elif now < was:
            improvements.append(f"{name} {key}: {was} -> {now}")


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--update", action="store_true", help="reescribe la baseline")
    ap.add_argument("--fmt-only", action="store_true")
    ap.add_argument("--clippy-only", action="store_true")
    ap.add_argument("--baseline", default=str(ROOT / "tools" / "gates-baseline.json"))
    args = ap.parse_args()

    measured = {}
    errors = []
    if not args.clippy_only:
        measured["fmt"] = measure_fmt()
        f = measured["fmt"]
        print(f"fmt: {f['files_total']} archivos fuera de formato, {f['hunks_total']} hunks")
    if not args.fmt_only:
        measured["clippy"], errors = measure_clippy()
        c = measured["clippy"]
        print(
            f"clippy: {c['unique_total']} warnings únicos "
            f"({c['emitted_total']} emitidos entre targets)"
        )
    if errors:
        print("ERRORES de compilación/clippy:")
        for e in errors[:20]:
            print(f"  {e}")
        return 1

    baseline_path = Path(args.baseline)
    if args.update:
        baseline = (
            json.loads(baseline_path.read_text()) if baseline_path.exists() else {}
        )
        baseline.update(measured)
        baseline_path.write_text(json.dumps(baseline, indent=1, sort_keys=True) + "\n")
        print(f"baseline actualizada: {baseline_path}")
        return 0

    if not baseline_path.exists():
        print(f"sin baseline ({baseline_path}); genera una con --update")
        return 1
    baseline = json.loads(baseline_path.read_text())
    regressions, improvements = [], []
    if "fmt" in measured:
        compare(
            "fmt archivos",
            measured["fmt"]["files_by_crate"],
            baseline.get("fmt", {}).get("files_by_crate", {}),
            regressions,
            improvements,
        )
        compare(
            "fmt",
            {"hunks_total": measured["fmt"]["hunks_total"]},
            {"hunks_total": baseline.get("fmt", {}).get("hunks_total", 0)},
            regressions,
            improvements,
        )
    if "clippy" in measured:
        compare(
            "clippy",
            measured["clippy"]["unique_by_crate_code"],
            baseline.get("clippy", {}).get("unique_by_crate_code", {}),
            regressions,
            improvements,
        )
    for line in improvements:
        print(f"  mejora: {line} (registra con --update en commit propio)")
    if regressions:
        print("REGRESIÓN de gate clippy/fmt:")
        for line in regressions:
            print(f"  {line}")
        return 1
    print("gate clippy/fmt: sin regresión contra la baseline")
    return 0


if __name__ == "__main__":
    sys.exit(main())

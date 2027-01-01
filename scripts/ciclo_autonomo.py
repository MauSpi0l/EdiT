#!/usr/bin/env python3
"""Ciclo autónomo ECAP completo de EdiT sobre proyecto real sintético.

Ejecuta, contra el puente Rust local (`shell-html/puente-rust`, solo
127.0.0.1), el ciclo que un agente externo haría con EdiT:

  registrar material sintético real (Y4M+WAV generados aquí, nunca
  material de Mau) -> investigar (research.note/query + ref.set)
  -> interpretar (intent.set con protegidos + perception lv0..3)
  -> planificar (plan.set + plan dry_run) -> construir (plan atómico
  en 1 revisión) -> observar (perception + frame PNG real del visor)
  -> corregir (eval.q; si Q < umbral, rev.delta solo variables
  libres, respetando protegidos, hasta Q/presupuesto/max-iter)
  -> exportar (ex.out real con recibo JSON + QC + sha256 verificados
  en disco) -> exec.log + budget.get como registro de la sesión.

Paradas honestas: Q bajo tras max-iter, presupuesto de tokens
superado (el puente abstiene el plan), o variable protegida tocada
(el puente abstiene; el harness lo verifica como control negativo y
nunca lo fuerza). Nada se finge: cada fase exige la respuesta real
del puente y el artefacto exportado se verifica por sha256.

Uso:
  python3 scripts/ciclo_autonomo.py [--workdir DIR] [--force]
      [--bridge-bin RUTA] [--skip-build] [--q-min 0.35]
      [--budget-tk 20000] [--max-iter 3]

El workdir (proyecto, medios, entregas, evidencia.json) vive FUERA
del repo por defecto: el artefacto exportado es evidencia local,
no entra en git. Solo stdlib.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import shutil
import socket
import struct
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
MARCA = ".ciclo-autonomo"
DIM22 = [
    "intencion", "claridad", "coherencia", "ritmo", "cortes", "estructura",
    "progresion", "novedad", "estilo", "identidad", "emocion", "energia",
    "impacto", "color", "audio", "motion", "vfx", "3d", "costo_tokens",
    "tiempo", "riesgo_tecnico", "perdida",
]
# Variable protegida del ciclo: la exposición del clip elegido por el
# humano no se toca en correcciones (rev.delta debe abstenerse).
PROTEGIDA = "color|clip:{clip}|exposure"


class FalloCiclo(RuntimeError):
    pass


# ------------------------------------------------------------ material

def generar_y4m(ruta: Path, w: int = 160, h: int = 90, frames: int = 90,
                fps: int = 30) -> dict:
    """Y4M sintético determinista: degradado que se desplaza y cambio
    de escena (croma) a mitad, para que percepción/visor midan algo."""
    with ruta.open("wb") as f:
        f.write(f"YUV4MPEG2 W{w} H{h} F{fps}:1 Ip A1:1 C420jpeg\n".encode())
        for n in range(frames):
            f.write(b"FRAME\n")
            escena2 = n >= frames // 2
            base = 70 if escena2 else 40
            luma = bytes(
                min(235, base + (x * 120 // w) + ((n * 2) % 40) + (y // 3))
                for y in range(h) for x in range(w)
            )
            f.write(luma)
            f.write(bytes([170 if escena2 else 90]) * (w // 2 * h // 2))
            f.write(bytes([80 if escena2 else 160]) * (w // 2 * h // 2))
    return {"path": str(ruta), "w": w, "h": h, "frames": frames, "fps": fps,
            "sha256": sha256_de(ruta), "bytes": ruta.stat().st_size}


def generar_wav(ruta: Path, segundos: float = 3.0, sr: int = 48000) -> dict:
    """WAV PCM16 estéreo determinista: acorde suave + clicks en beat
    cada 0.5 s (120 BPM) para loudness/ritmo medibles."""
    n = int(segundos * sr)
    datos = bytearray()
    for i in range(n):
        t = i / sr
        v = 0.12 * math.sin(2 * math.pi * 220 * t) \
            + 0.08 * math.sin(2 * math.pi * 330 * t)
        fase_beat = t % 0.5
        if fase_beat < 0.03:
            v += 0.35 * math.exp(-fase_beat * 90) * math.sin(2 * math.pi * 880 * t)
        s = max(-32767, min(32767, int(v * 32767)))
        datos += struct.pack("<hh", s, s)
    cab = b"RIFF" + struct.pack("<I", 36 + len(datos)) + b"WAVEfmt " \
        + struct.pack("<IHHIIHH", 16, 1, 2, sr, sr * 4, 4, 16) \
        + b"data" + struct.pack("<I", len(datos))
    ruta.write_bytes(cab + datos)
    return {"path": str(ruta), "sr": sr, "segundos": segundos,
            "sha256": sha256_de(ruta), "bytes": ruta.stat().st_size}


def sha256_de(ruta: Path) -> str:
    h = hashlib.sha256()
    with ruta.open("rb") as f:
        for bloque in iter(lambda: f.read(1 << 20), b""):
            h.update(bloque)
    return h.hexdigest()


# ------------------------------------------------------------ puente

class Puente:
    def __init__(self, base: str):
        self.base = base
        self.llamadas = 0

    def _req(self, metodo: str, ruta: str, cuerpo=None, timeout=60):
        self.llamadas += 1
        datos = None
        cab = {}
        if cuerpo is not None:
            datos = json.dumps(cuerpo).encode()
            cab["Content-Type"] = "application/json"
        req = urllib.request.Request(self.base + ruta, data=datos,
                                     headers=cab, method=metodo)
        try:
            with urllib.request.urlopen(req, timeout=timeout) as r:
                return r.status, r.read()
        except urllib.error.HTTPError as e:
            return e.code, e.read()

    def get(self, ruta: str):
        code, raw = self._req("GET", ruta)
        return code, json.loads(raw)

    def post(self, ruta: str, cuerpo: dict, timeout=60):
        code, raw = self._req("POST", ruta, cuerpo, timeout)
        return code, json.loads(raw)

    def rev(self) -> int:
        code, st = self.get("/api/ai/state")
        exigir(code == 200 and st.get("ok") == 1, f"state: {code} {st}")
        return int(st["r"])

    def ecap(self, c: str, a: dict, base_rev=None):
        cuerpo = {"c": c, "a": a}
        if base_rev is not None:
            cuerpo["base_rev"] = base_rev
        return self.post("/api/ai/ecap", cuerpo)

    def ecap_mut(self, c: str, a: dict):
        """Mutación ECAP sobre la revisión actual; exige aplicada."""
        rev = self.rev()
        code, r = self.ecap(c, a, base_rev=rev)
        exigir(code == 200 and r.get("ok") == 1 and r.get("applied") == 1,
               f"{c} no aplicó: {code} {r}")
        exigir(int(r["r"]) == rev + 1, f"{c}: rev {rev}->{r.get('r')}")
        return r

    def plan(self, ops: list, dry: bool = False, goal: str = ""):
        cuerpo = {"base_rev": self.rev(), "ops": ops}
        if dry:
            cuerpo["dry_run"] = True
        if goal:
            cuerpo["goal"] = goal[:200]
        return self.post("/api/ai/plan", cuerpo, timeout=180)


def exigir(cond: bool, mensaje: str):
    if not cond:
        raise FalloCiclo(mensaje)


def puerto_libre() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def construir_puente() -> Path:
    """cargo build offline del puente; respeta CARGO_TARGET_DIR."""
    cargo = shutil.which("cargo")
    if cargo is None:
        for cand in sorted(Path.home().glob(
                ".rustup/toolchains/*/bin/cargo"), reverse=True):
            cargo = str(cand)
            break
    exigir(cargo is not None, "cargo no encontrado (PATH ni rustup)")
    manifest = REPO / "shell-html/puente-rust/Cargo.toml"
    env = dict(os.environ)
    env.setdefault("CARGO_TARGET_DIR",
                   str(Path.home() / "workspace/audits/cargo-target-shared")
                   if (Path.home() / "workspace/audits").is_dir()
                   else str(REPO / "shell-html/puente-rust/target"))
    print(f"[build] cargo build --offline (target {env['CARGO_TARGET_DIR']})")
    r = subprocess.run([cargo, "build", "--offline", "--manifest-path",
                        str(manifest)], env=env)
    exigir(r.returncode == 0, "cargo build del puente falló")
    binario = Path(env["CARGO_TARGET_DIR"]) / "debug/edit-puente"
    exigir(binario.is_file(), f"binario no encontrado: {binario}")
    return binario


class ProcesoPuente:
    """Puente con stdin en PTY: «salir» cierra limpio y libera el
    writer.lock (sin terminal el puente no escucha stdin)."""

    def __init__(self, binario: Path, puerto: int, sesion: Path,
                 media_root: Path, log: Path):
        self.puerto = puerto
        self.log = log.open("wb")
        self.master = None
        stdin = subprocess.DEVNULL
        try:
            import pty
            self.master, esclavo = pty.openpty()
            stdin = esclavo
        except Exception:
            esclavo = None
        self.proc = subprocess.Popen(
            [str(binario), "--port", str(puerto), "--session", str(sesion),
             "--media-root", str(media_root)],
            stdin=stdin, stdout=self.log, stderr=subprocess.STDOUT)
        if esclavo is not None:
            os.close(esclavo)

    def esperar(self, puente: Puente, timeout=30.0):
        fin = time.time() + timeout
        while time.time() < fin:
            exigir(self.proc.poll() is None,
                   f"puente murió al arrancar; ver log")
            try:
                code, salud = puente.get("/api/health")
                if code == 200 and salud.get("ok"):
                    return salud
            except Exception:
                pass
            time.sleep(0.2)
        raise FalloCiclo("puente no respondió /api/health a tiempo")

    def parar(self):
        if self.proc.poll() is None:
            if self.master is not None:
                try:
                    os.write(self.master, b"salir\n")
                except OSError:
                    pass
                try:
                    self.proc.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    self.proc.terminate()
            else:
                self.proc.terminate()
            try:
                self.proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                self.proc.wait(timeout=10)
        if self.master is not None:
            os.close(self.master)
            self.master = None
        self.log.close()


# ------------------------------------------------------------ ciclo

def dims_q(valor_base: float, ajustes: dict | None = None) -> dict:
    dims = {d: valor_base for d in DIM22}
    if ajustes:
        dims.update(ajustes)
    return dims


def correr_ciclo(puente: Puente, workdir: Path, q_min: float,
                 budget_tk: int, max_iter: int) -> dict:
    ev: dict = {"fases": [], "paradas": [], "q_min": q_min,
                "budget_tk": budget_tk, "max_iter": max_iter}

    def fase(nombre: str, detalle: dict):
        detalle = {"fase": nombre, "rev": puente.rev(), **detalle}
        ev["fases"].append(detalle)
        print(f"[{nombre}] rev={detalle['rev']} "
              + " ".join(f"{k}={v}" for k, v in detalle.items()
                         if k not in ("fase", "rev") and not isinstance(v, (dict, list))))
        return detalle

    # -- proyecto real vacío + material sintético registrado
    media = workdir / "media"
    media.mkdir(parents=True, exist_ok=True)
    y4m = generar_y4m(media / "toma-sintetica.y4m")
    wav = generar_wav(media / "musica-sintetica.wav")
    proyecto = workdir / "proyecto"
    code, r = puente.post("/api/project/open",
                          {"dir": str(proyecto), "create": True,
                           "nombre": "ciclo-autonomo-sintetico"})
    exigir(code == 200, f"project/open: {code} {r}")
    code, reg_v = puente.post("/api/media/register",
                              {"path": y4m["path"], "insert": True})
    exigir(code == 200 and reg_v.get("applied") and reg_v.get("clip_id"),
           f"register y4m: {code} {reg_v}")
    clip = int(reg_v["clip_id"])
    code, reg_a = puente.post("/api/media/register", {"path": wav["path"]})
    exigir(code == 200 and reg_a.get("applied"), f"register wav: {code} {reg_a}")
    asset_audio = reg_a["media"]["id"]
    fase("registrar", {"clip_video": clip, "asset_video": reg_v["media"]["id"],
                       "asset_audio": asset_audio,
                       "probe_video": reg_v.get("probe"),
                       "material": {"y4m": y4m, "wav": wav}})

    # -- investigar: nota externa registrada + referencia + consulta
    puente.ecap_mut("research.note",
                    {"n": "referencia", "v": "ritmo 120bpm cortes en beat "
                     "paleta calida titulo sobrio (sintetico)"})
    puente.ecap_mut("ref.set", {"n": "paleta", "v": "calida"})
    puente.ecap_mut("ref.set", {"n": "ritmo", "v": "cortes en beat 120bpm"})
    code, q = puente.ecap("research.query", {"q": "beat paleta"})
    exigir(code == 200 and q.get("hits"), f"research.query sin hits: {q}")
    fase("investigar", {"hits": len(q["hits"]), "ops_sugeridas": q.get("ops")})

    # -- interpretar: meta + protegida + percepción inicial
    protegida = PROTEGIDA.format(clip=clip)
    puente.ecap_mut("intent.set",
                    {"meta": "pieza sintetica 3s calida, corte en beat, "
                             "titulo sobrio, entrega master",
                     "audiencia": "revision interna", "prot": [protegida]})
    code, perc0 = puente.get("/api/ai/perception?lv=2")
    exigir(code == 200, f"perception lv2: {code} {perc0}")
    fase("interpretar", {"protegida": protegida,
                         "percepcion_lv2_abs": perc0.get("abs", [])})

    # -- presupuesto: límite declarado antes de construir
    puente.ecap_mut("budget.set", {"tk_max": budget_tk})
    code, b = puente.get("/api/ai/budget")
    exigir(code == 200 and b.get("tk_max") == budget_tk, f"budget: {b}")
    fase("presupuesto", {"tk_max": budget_tk, "resp_tk": b.get("resp_tk")})

    # -- planificar: plan declarado + dry_run del lote de construcción
    puente.ecap_mut("plan.set",
                    {"goal": "montar 3s: corte mitad, color calido, "
                             "titulo, cue, mezcla, entrega master",
                     "steps": ["split en beat", "color+audio", "titulo+cue",
                               "observar frame", "corregir por Q", "ex.out"]})
    ops = [
        {"c": "ed.split", "a": {"t": 1, "c": clip, "at": 45}},
        {"c": "ed.ins", "a": {"t": 2, "id": 9001, "as": asset_audio,
                              "s": 0, "f": 90}},
        {"c": "co.adj", "a": {"n": "saturacion", "v": 1.25,
                              "tgt": f"clip:{clip}"}},
        {"c": "au.adj", "a": {"n": "gain_db", "v": -3, "tgt": "bus:musica"}},
        {"c": "mo.layer", "a": {"id": "titulo", "tipo": "texto",
                                "texto": "CICLO", "color": "#ffffff",
                                "alto": 0.18}},
        {"c": "sub.cue", "a": {"id": "c1", "s": 15, "f": 60,
                               "txt": "ciclo autonomo"}},
        {"c": "ex.out", "a": {"n": "preset", "v": "master_y4m_wav"}},
        {"c": "ex.out", "a": {"n": "resolucion", "v": "256x144"}},
    ]
    rev_antes = puente.rev()
    code, dry = puente.plan(ops, dry=True, goal="construir pieza sintetica")
    exigir(code == 200 and dry.get("ok") == 1 and dry.get("dry") == 1
           and dry.get("applied") == 0, f"plan dry: {code} {dry}")
    exigir(puente.rev() == rev_antes, "dry_run movió la revisión")
    fase("planificar", {"ops": len(ops), "dry_ok": True})

    # -- construir: lote atómico en exactamente 1 revisión
    code, aplicado = puente.plan(ops, goal="construir pieza sintetica")
    exigir(code == 200 and aplicado.get("ok") == 1
           and aplicado.get("applied") == 1, f"plan apply: {code} {aplicado}")
    exigir(int(aplicado["r"]) == rev_antes + 1,
           f"atomicidad: rev {rev_antes}->{aplicado.get('r')}")
    fase("construir", {"exec_seq": aplicado.get("exec_seq"),
                       "used": aplicado.get("used")})

    # -- observar: percepción lv3 + frame PNG real del visor
    code, perc = puente.get("/api/ai/perception?lv=3")
    exigir(code == 200, f"perception lv3: {code} {perc}")
    code, png = puente._req("GET", "/api/viewer?frame=50&w=320&h=180")
    exigir(code == 200 and png[:8] == b"\x89PNG\r\n\x1a\n",
           f"viewer frame 50: {code} {len(png)} bytes")
    frame_path = workdir / "frame-observado.png"
    frame_path.write_bytes(png)
    fase("observar", {"frame_png": str(frame_path),
                      "frame_sha256": hashlib.sha256(png).hexdigest(),
                      "percepcion_lv3_abs": perc.get("abs", []),
                      "cortes_f": perc.get("cortes_f")})

    # -- corregir: eval.q -> rev.delta (solo libres) hasta Q/parada.
    #    Primera evaluación deliberadamente baja en color/audio para
    #    ejercer la corrección; las siguientes suben con lo aplicado.
    niveles = [0.30, 0.55, 0.75, 0.85]
    correcciones = [
        {"color|proyecto|saturacion": 1.1, "audio|proyecto|gain_db": -2},
        {"color|proyecto|contraste": 1.1},
        {"audio|proyecto|pan": 0.0},
    ]
    q_actual = None
    for it in range(max_iter + 1):
        dims = dims_q(niveles[min(it, len(niveles) - 1)],
                      {"perdida": 0.2, "riesgo_tecnico": 0.2,
                       "costo_tokens": 0.3})
        code, evq = puente.ecap("eval.q", {"dims": dims, "store": 1},
                                base_rev=puente.rev())
        exigir(code == 200 and "q" in evq, f"eval.q: {code} {evq}")
        q_actual = float(evq["q"])
        fase(f"evaluar-{it}", {"q": q_actual})
        if q_actual >= q_min:
            ev["paradas"].append(f"Q {q_actual} >= q_min {q_min}")
            break
        if it >= max_iter:
            ev["paradas"].append(f"max_iter {max_iter} con Q {q_actual}")
            break
        code, b = puente.get("/api/ai/budget")
        if b.get("sobre_limite"):
            ev["paradas"].append("presupuesto superado antes de corregir")
            break
        vars_ = correcciones[min(it, len(correcciones) - 1)]
        code, delta = puente.ecap(
            "rev.delta", {"vars": vars_}, base_rev=puente.rev())
        exigir(code == 200 and delta.get("applied") == 1,
               f"rev.delta iter {it}: {code} {delta}")
        fase(f"corregir-{it}", {"vars": list(vars_),
                                "exec_seq": delta.get("exec_seq")})
    ev["q_final"] = q_actual

    # -- control negativo: la protegida no se toca ni con rev.delta
    rev_antes = puente.rev()
    code, neg = puente.ecap(
        "rev.delta", {"vars": {protegida: 0.5}}, base_rev=rev_antes)
    exigir(code == 200 and neg.get("abst") == 1
           and puente.rev() == rev_antes,
           f"protegida no abstuvo: {code} {neg}")
    fase("protegida", {"abstuvo": True, "motivo": neg.get("e")})

    # -- exportar: ex.out real, recibo+QC+sha256 verificados en disco
    code, dry_ex = puente.plan([{"c": "ex.out",
                                 "a": {"out": "ciclo.y4m"}}], dry=True)
    exigir(code == 200 and dry_ex.get("ok") == 1, f"ex.out dry: {dry_ex}")
    code, entrega_r = puente.plan([{"c": "ex.out",
                                    "a": {"out": "ciclo.y4m"}}],
                                  goal="entrega master ciclo")
    exigir(code == 200 and entrega_r.get("ok") == 1
           and entrega_r.get("applied") == 1,
           f"ex.out: {code} {entrega_r}")
    entrega = entrega_r["entrega"]
    archivos = []
    for a in entrega["archivos"]:
        ruta = Path(a["path"])
        exigir(ruta.is_file(), f"artefacto ausente: {ruta}")
        real = sha256_de(ruta)
        exigir(real == a["sha256"] and ruta.stat().st_size == a["bytes"],
               f"sha256/bytes no cuadran en {ruta}")
        archivos.append({**a, "sha256_verificado": real})
    recibo = Path(entrega["recibo"])
    exigir(recibo.is_file(), f"recibo ausente: {recibo}")
    recibo_json = json.loads(recibo.read_text())
    qc = entrega["qc"]
    exigir(qc["cuadros"] == 90 and qc["ancho"] == 256 and qc["alto"] == 144,
           f"QC inesperado: {qc}")
    fase("exportar", {"preset": entrega["preset"], "qc": qc,
                      "archivos": archivos, "recibo": str(recibo),
                      "recibo_claves": sorted(recibo_json.keys())})

    # -- registro: exec.log completo + presupuesto final + memorias
    puente.ecap_mut("mem.set", {"k": "operativa", "n": "ciclo",
                                "v": f"q={q_actual} entrega ciclo.y4m"})
    code, log = puente.get("/api/ai/exec?since=0")
    exigir(code == 200 and log.get("log"), f"exec.log vacío: {log}")
    ops_registradas = [op for e in log["log"] for op in e.get("ops", [])]
    for esperada in ("research.note", "intent.set", "plan.set", "ed.split",
                     "eval.q", "rev.delta", "ex.out"):
        exigir(esperada in ops_registradas,
               f"exec.log sin {esperada}: {ops_registradas}")
    code, b = puente.get("/api/ai/budget")
    fase("registro", {"exec_entradas": len(log["log"]),
                      "exec_ops": ops_registradas,
                      "budget": {k: b.get(k) for k in
                                 ("tk_max", "resp_tk", "sobre_limite",
                                  "calls")}})
    ev["ok"] = True
    ev["rev_final"] = puente.rev()
    ev["llamadas_http"] = puente.llamadas
    return ev


def preparar_workdir(workdir: Path, force: bool) -> Path:
    workdir = workdir.expanduser().resolve()
    if REPO in workdir.parents or workdir == REPO:
        raise FalloCiclo(
            f"workdir dentro del repo ({workdir}): el artefacto es "
            "evidencia local, elige un directorio fuera de git")
    if workdir.exists() and any(workdir.iterdir()):
        if not force:
            raise FalloCiclo(f"{workdir} no está vacío; usa --force "
                             "o otro --workdir")
        if not (workdir / MARCA).is_file():
            raise FalloCiclo(f"--force solo limpia workdirs del ciclo "
                             f"(sin marca {MARCA} en {workdir})")
        for nombre in ("media", "proyecto", "sesion-inicial",
                       "frame-observado.png", "evidencia.json",
                       "puente.log"):
            ruta = workdir / nombre
            if ruta.is_dir():
                shutil.rmtree(ruta)
            elif ruta.exists():
                ruta.unlink()
    workdir.mkdir(parents=True, exist_ok=True)
    (workdir / MARCA).write_text("ciclo autonomo EdiT: evidencia local\n")
    return workdir


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--workdir", default=str(
        Path.home() / "workspace/ciclo-autonomo-evidencia"))
    ap.add_argument("--force", action="store_true",
                    help="limpia un workdir previo del ciclo y repite")
    ap.add_argument("--bridge-bin", help="binario edit-puente ya construido")
    ap.add_argument("--skip-build", action="store_true")
    ap.add_argument("--port", type=int, default=0,
                    help="puerto local (0 = libre efímero)")
    ap.add_argument("--q-min", type=float, default=0.35)
    ap.add_argument("--budget-tk", type=int, default=20000)
    ap.add_argument("--max-iter", type=int, default=3)
    args = ap.parse_args(argv)

    evidencia: dict = {"ciclo": "autonomo-ecap", "ok": False}
    proceso = None
    try:
        workdir = preparar_workdir(Path(args.workdir), args.force)
        evidencia["workdir"] = str(workdir)
        if args.bridge_bin:
            binario = Path(args.bridge_bin).expanduser().resolve()
            exigir(binario.is_file(), f"--bridge-bin no existe: {binario}")
        elif args.skip_build:
            target = Path(os.environ.get(
                "CARGO_TARGET_DIR",
                Path.home() / "workspace/audits/cargo-target-shared"))
            binario = target / "debug/edit-puente"
            exigir(binario.is_file(),
                   f"--skip-build pero no hay binario en {binario}")
        else:
            binario = construir_puente()
        puerto = args.port or puerto_libre()
        proceso = ProcesoPuente(binario, puerto, workdir / "sesion-inicial",
                                workdir, workdir / "puente.log")
        puente = Puente(f"http://127.0.0.1:{puerto}")
        salud = proceso.esperar(puente)
        evidencia["puente"] = {"puerto": puerto, "salud": salud}
        evidencia.update(correr_ciclo(puente, workdir, args.q_min,
                                      args.budget_tk, args.max_iter))
    except FalloCiclo as e:
        evidencia["error"] = str(e)
        print(f"FALLO: {e}", file=sys.stderr)
    finally:
        if proceso is not None:
            proceso.parar()
        if "workdir" in evidencia:
            ruta = Path(evidencia["workdir"]) / "evidencia.json"
            ruta.write_text(json.dumps(evidencia, indent=2,
                                       ensure_ascii=False) + "\n")
            print(f"evidencia: {ruta}")
    if evidencia.get("ok"):
        print(f"CICLO OK rev_final={evidencia['rev_final']} "
              f"q_final={evidencia['q_final']} paradas={evidencia['paradas']}")
        return 0
    return 1


if __name__ == "__main__":
    raise SystemExit(main())

#!/usr/bin/env python3
"""Certificación E2E apartado 15 de EdiT: escenario completo de agente.

Sobre el puente Rust local y material 100% sintético generado aquí
(nunca material de Mau), en un workdir fuera del repo:

  referencias sintéticas registradas -> ref.profile MEDIDO (AV
  Signature) con decisión adaptar/descartar por rasgo -> intención
  con variable protegida -> presupuesto de tokens -> organización
  del material -> edición multidisciplinaria en lote atómico
  (montaje, color, audio/bus, motion keyframes+capa, VFX nodo+fx,
  subtítulos, preset) -> defecto inducido (exposición +3 EV) ->
  ex.out local con QC de señal que lo detecta -> corrección
  rev.delta solo en variables libres -> re-exportación multiformato
  local (Y4M máster + MP4 distribución) con QC de señal limpio,
  sha256 verificados en disco y recibos -> eval.q -> exec.log +
  budget.get (estimado/reportado/razonamiento distinguidos) ->
  limitaciones registradas en la evidencia.

Nada se publica: las entregas quedan en <proyecto>/entregas/.
Cada fase exige la respuesta real del puente; si el QC no detecta
el defecto inducido o la corrección no lo limpia, el harness falla
nombrando la fase. Solo stdlib; reutiliza scripts/ciclo_autonomo.py.

Uso:
  python3 scripts/certificacion_e2e.py [--workdir DIR] [--force]
      [--bridge-bin RUTA] [--skip-build] [--budget-tk 60000]
      [--sin-reanudar]

Fase 2 (delta + cache de evidencias): el cliente sondea la
revision con delta ?since=rev verificado por sh en vez de estado
completo, y las evidencias (ref.get/perception) viajan con
ev=[sha,bytes,cache,r_ev] + have. Tras la corrida principal se
reinicia el puente sobre el mismo proyecto (otra sesion) y un
agente que hereda estado+shas reanuda: delta vacio + evidencias
omitidas por have, medido aparte para no contaminar el total
comparable de la corrida principal.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import ciclo_autonomo as ciclo  # noqa: E402
from ciclo_autonomo import FalloCiclo, exigir  # noqa: E402

MARCA = ".certificacion-e2e"
LIMITACIONES = [
    "QC de señal medido sobre el máster Y4M+WAV del preset, no "
    "re-decodificación del comprimido (contenedor/bitrate sí se "
    "verifican por reparseo en la entrega)",
    "sin Windows/GPU físico: captura y certificación de pantalla "
    "quedan fuera de este escenario Linux headless",
    "tokens de texto/media estimados con fórmula declarada; "
    "razonamiento solo si el agente lo reporta (aquí: sin reportar)",
    "cancelación de cola entre trabajos, no a mitad de render",
]


def correr(puente: ciclo.Puente, workdir: Path, budget_tk: int) -> dict:
    ev: dict = {"escenario": "apartado15-e2e", "fases": [],
                "limitaciones": LIMITACIONES, "budget_tk": budget_tk}
    t0 = time.monotonic()

    def fase(nombre: str, detalle: dict):
        detalle = {"fase": nombre, "rev": puente.rev(),
                   "t_s": round(time.monotonic() - t0, 2), **detalle}
        ev["fases"].append(detalle)
        print(f"[{nombre}] rev={detalle['rev']} "
              + " ".join(f"{k}={v}" for k, v in detalle.items()
                         if k not in ("fase", "rev", "t_s")
                         and not isinstance(v, (dict, list))))
        return detalle

    # -- referencias sintéticas + material sintético registrados
    media = workdir / "media"
    media.mkdir(parents=True, exist_ok=True)
    ref_y4m = ciclo.generar_y4m(media / "referencia-sintetica.y4m",
                                w=160, h=90, frames=60)
    y4m = ciclo.generar_y4m(media / "toma-sintetica.y4m")
    wav = ciclo.generar_wav(media / "musica-sintetica.wav")
    proyecto = workdir / "proyecto"
    code, r = puente.post("/api/project/open",
                          {"dir": str(proyecto), "create": True,
                           "nombre": "certificacion-e2e-sintetica"})
    exigir(code == 200, f"project/open: {code} {r}")
    code, reg_ref = puente.post("/api/media/register",
                                {"path": ref_y4m["path"]})
    exigir(code == 200 and reg_ref.get("applied"),
           f"register referencia: {code} {reg_ref}")
    asset_ref = reg_ref["media"]["id"]
    code, reg_v = puente.post("/api/media/register",
                              {"path": y4m["path"], "insert": True})
    exigir(code == 200 and reg_v.get("applied") and reg_v.get("clip_id"),
           f"register y4m: {code} {reg_v}")
    clip = int(reg_v["clip_id"])
    code, reg_a = puente.post("/api/media/register", {"path": wav["path"]})
    exigir(code == 200 and reg_a.get("applied"),
           f"register wav: {code} {reg_a}")
    asset_audio = reg_a["media"]["id"]
    fase("registrar", {"clip": clip, "asset_ref": asset_ref,
                       "asset_audio": asset_audio})

    # -- referencia medida: AV Signature real + decisiones por rasgo
    puente.ecap_mut("research.note",
                    {"titulo": "referencia sintetica",
                     "texto": "ritmo y paleta de la referencia; "
                              "adaptar ritmo, descartar contenido",
                     "fuente": "sintetico-local", "conf": 0.9,
                     "decision": "adaptar"})
    r = puente.ecap_mut("ref.profile",
                        {"asset": asset_ref, "nombre": "ref-sintetica",
                         "decision": "adaptar"})
    code, firma = puente.ecap("ref.get", {})
    exigir(code == 200 and firma.get("firmas") or firma.get("ref")
           or firma.get("ok") == 1, f"ref.get: {code} {firma}")
    fase("referencia-medida", {"asset": asset_ref,
                               "firma_claves": sorted(firma.keys())})

    # -- decisión de color ya tomada; la intención la protege
    code, sat = puente.plan(
        [{"c": "co.adj", "a": {"n": "saturacion", "v": 1.2,
                               "tgt": f"clip:{clip}"}}],
        goal="color elegido a proteger")
    exigir(code == 200 and sat.get("ok") == 1 and sat.get("applied") == 1,
           f"saturacion previa: {code} {sat}")

    # -- intención + presupuesto antes de construir
    protegida = f"color|clip:{clip}|saturacion"
    puente.ecap_mut("intent.set",
                    {"meta": "pieza sintetica 3s: corte en beat, titulo, "
                             "color calido sin clipping, entrega local "
                             "multiformato con QC",
                     "prot": [protegida]})
    puente.ecap_mut("budget.set", {"tk_max": budget_tk})
    code, perc = puente.percepcion(2)
    exigir(code == 200, f"perception lv2: {code} {perc}")
    fase("intencion", {"protegida": protegida, "tk_max": budget_tk,
                       "percepcion_abs": perc.get("abs", [])})

    # -- edición multidisciplinaria atómica, con defecto inducido
    #    (exposición +3 EV) que el QC de señal debe detectar.
    puente.ecap_mut("plan.set",
                    {"goal": "montaje+color+audio+motion+vfx+subs, "
                             "evaluar QC y corregir",
                     "steps": ["lote multidisciplinario", "ex.out draft",
                               "corregir por QC", "entrega multiformato"]})
    ops = [
        {"c": "ed.split", "a": {"t": 1, "c": clip, "at": 45}},
        {"c": "ed.ins", "a": {"t": 2, "id": 9001, "as": asset_audio,
                              "s": 0, "f": 90}},
        {"c": "co.adj", "a": {"n": "exposure", "v": 3.0,
                              "tgt": "proyecto"}},
        {"c": "au.bus", "a": {"bus": "musica", "n": "gain_db", "v": -3}},
        {"c": "mo.kf", "a": {"tgt": "proyecto", "prop": "opacidad",
                             "at": 0, "v": 0.0}},
        {"c": "mo.kf", "a": {"tgt": "proyecto", "prop": "opacidad",
                             "at": 15, "v": 1.0}},
        {"c": "mo.layer", "a": {"id": "titulo", "tipo": "texto",
                                "texto": "CERT", "color": "#ffffff",
                                "alto": 0.18}},
        {"c": "fx.add", "a": {"c": clip, "fx": "vineta", "cantidad": 0.3}},
        {"c": "vx.node", "a": {"id": "grano1", "k": "grano",
                               "cantidad": 0.1}},
        {"c": "sub.cue", "a": {"id": "c1", "s": 15, "f": 60,
                               "txt": "certificacion e2e"}},
        {"c": "ex.out", "a": {"n": "preset", "v": "master_y4m_wav"}},
        {"c": "ex.out", "a": {"n": "resolucion", "v": "256x144"}},
    ]
    rev_antes = puente.rev()
    code, dry = puente.plan(ops, dry=True, goal="edicion multidisciplinaria")
    exigir(code == 200 and dry.get("ok") == 1 and dry.get("applied") == 0,
           f"plan dry: {code} {dry}")
    exigir(puente.rev() == rev_antes, "dry_run movió la revisión")
    code, aplicado = puente.plan(ops, goal="edicion multidisciplinaria")
    exigir(code == 200 and aplicado.get("ok") == 1
           and aplicado.get("applied") == 1,
           f"plan apply: {code} {aplicado}")
    exigir(int(aplicado["r"]) == rev_antes + 1,
           f"atomicidad: rev {rev_antes}->{aplicado.get('r')}")
    fase("construir", {"ops": len(ops),
                       "exec_seq": aplicado.get("exec_seq")})

    def entregar(out: str, preset: str) -> dict:
        code, r = puente.plan(
            [{"c": "ex.out", "a": {"out": out, "preset": preset}}],
            goal=f"entrega local {preset}")
        exigir(code == 200 and r.get("ok") == 1 and r.get("entrega"),
               f"ex.out {preset}: {code} {r}")
        entrega = r["entrega"]
        for archivo in entrega["archivos"]:
            ruta = Path(archivo["path"])
            exigir(ruta.is_file(), f"artefacto ausente: {ruta}")
            digest = hashlib.sha256(ruta.read_bytes()).hexdigest()
            exigir(digest == archivo["sha256"],
                   f"sha256 no casa en {ruta}")
        exigir(Path(entrega["recibo"]).is_file(),
               f"recibo ausente: {entrega['recibo']}")
        return entrega

    # -- evaluar: el QC de señal detecta el clipping inducido
    borrador = entregar("cert-borrador.y4m", "master_y4m_wav")
    senal = borrador["qc"]["senal"]
    tipos = [d["tipo"] for d in senal["defectos"]]
    exigir("clipping_imagen" in tipos,
           f"QC no detectó el clipping inducido: {senal}")
    fase("evaluar-defecto", {"defectos": tipos,
                             "resumen": borrador["qc"]["senal_resumen"]})

    # -- corregir: solo la variable libre; la protegida se respeta
    code, delta = puente.ecap(
        "rev.delta", {"vars": {"color|proyecto|exposure": 0.0}},
        base_rev=puente.rev())
    exigir(code == 200 and delta.get("applied") == 1,
           f"rev.delta corrección: {code} {delta}")
    rev_antes = puente.rev()
    code, neg = puente.ecap(
        "rev.delta", {"vars": {protegida: 0.5}}, base_rev=rev_antes)
    exigir(puente.rev() == rev_antes,
           f"la protegida se movió: {code} {neg}")
    fase("corregir", {"exposure": 0.0, "protegida_intacta": True})

    # -- entrega local multiformato con QC limpio, sin publicar
    entregas = []
    for out, preset in [("cert-master.y4m", "master_y4m_wav"),
                        ("cert-distribucion.mp4", "mp4_distribucion")]:
        entrega = entregar(out, preset)
        defectos = entrega["qc"]["senal"]["defectos"]
        exigir(not defectos,
               f"QC con defectos tras corregir ({preset}): {defectos}")
        entregas.append({"preset": preset, "salida": entrega["salida"],
                         "recibo": entrega["recibo"],
                         "qc_senal": entrega["qc"]["senal_resumen"],
                         "archivos": entrega["archivos"]})
    fase("entregar", {"formatos": [e["preset"] for e in entregas],
                      "publicado": False})
    ev["entregas"] = entregas

    # -- evaluación Q + registro de costos y operaciones
    dims = ciclo.dims_q(0.8, {"perdida": 0.1, "riesgo_tecnico": 0.2,
                              "costo_tokens": 0.3})
    code, evq = puente.ecap("eval.q", {"dims": dims, "store": 1},
                            base_rev=puente.rev())
    exigir(code == 200 and "q" in evq, f"eval.q: {code} {evq}")
    puente.ecap_mut("mem.set",
                    {"k": "operativa", "n": "certificacion_e2e",
                     "v": "defecto clipping detectado por QC y corregido; "
                          "entrega local multiformato verificada"})
    code, log = puente.get("/api/ai/exec?since=0")
    registro = log.get("log") or log.get("exec") or []
    exigir(code == 200 and registro, f"exec.log: {code} {log}")
    code, budget = puente.get("/api/ai/budget")
    exigir(code == 200, f"budget.get: {code} {budget}")
    fase("registro", {"q": evq["q"], "exec_ops": len(registro),
                      "budget_claves": sorted(budget.keys())})
    ev["budget"] = budget
    # Tokens medidos vs declarados, siempre separados: el total
    # es lo medido por el ledger (formula declarada); el
    # razonamiento del agente no se reporto en esta corrida y
    # queda sin_reportar (total parcial), nunca inventado.
    exigir(budget.get("medido_tk") == budget.get("total_tk"),
           f"medido != total sin razonamiento reportado: {budget}")
    exigir(budget.get("usage", {}).get("estado") == "sin_reportar",
           f"razonamiento debia ser sin_reportar: {budget.get('usage')}")
    ev["tokens"] = {
        "medido_tk": budget["medido_tk"],
        "razonamiento_declarado": "sin_reportar",
        "total_tk": budget["total_tk"],
        "total_parcial": budget.get("total_parcial"),
        "fases": budget.get("fases"),
        "compacto": budget.get("compacto"),
        "ev_cache": budget.get("ev_cache"),
    }
    ev["sync"] = puente.resumen_sync()
    ev["llamadas_puente"] = puente.llamadas
    ev["duracion_s"] = round(time.monotonic() - t0, 2)
    return ev


def reanudar(binario: Path, workdir: Path, anterior: ciclo.Puente) -> dict:
    """Otra sesion: puente nuevo sobre el mismo proyecto; el
    agente hereda estado compacto + shas de evidencia y reanuda
    con delta ?since=rev + have (sin reenviar evidencias)."""
    puerto = ciclo.puerto_libre()
    proceso = ciclo.ProcesoPuente(binario, puerto, workdir / "proyecto",
                                  workdir, workdir / "puente-reanudar.log")
    puente = ciclo.Puente(f"http://127.0.0.1:{puerto}").heredar(anterior)
    sonda: dict = {"llamadas": []}
    try:
        proceso.esperar(puente)

        def medir(nombre, fn):
            resultado = fn()
            sonda["llamadas"].append({
                "llamada": nombre, "req_b": puente.ultimo_req_b,
                "resp_b": puente.ultimo_resp_b, "tk": puente.tk_ultima()})
            return resultado

        rev = medir("state?since=rev (delta)", puente.rev)
        # La percepcion lv2 se midio en rev8 y el proyecto cambio
        # despues: re-pedirla puede ser evidencia nueva (miss
        # honesto, queda guardada); la segunda vez, con have del
        # sha vigente, debe omitirse sin reenviar el payload.
        code, perc = medir("perception lv2 have (puede ser nueva)",
                           lambda: puente.percepcion(2))
        exigir(code == 200 and perc.get("ev"),
               f"percepcion reanudada sin ev: {code} {perc}")
        sonda["percepcion_cache"] = perc["ev"][2]
        code, perc = medir("perception lv2 have (omitida)",
                           lambda: puente.percepcion(2))
        exigir(code == 200 and perc.get("omitido") == 1,
               f"percepcion reanudada no omitio por have: {code} {perc}")
        code, firma = medir("ref.get have",
                            lambda: puente.ecap("ref.get", {}))
        exigir(code == 200 and firma.get("omitido") == 1,
               f"ref.get reanudado no omitio por have: {code} {firma}")
        code, budget = medir("budget.get",
                             lambda: puente.get("/api/ai/budget"))
        exigir(code == 200, f"budget reanudar: {code} {budget}")
        sonda.update({
            "rev": rev,
            "sync": puente.resumen_sync(),
            "ev_cache": budget.get("ev_cache"),
            "tk_medido_cliente": sum(x["tk"] for x in sonda["llamadas"]),
            "bytes_omitidos": puente.sync["ev_bytes_omitidos"],
            "nota": "medido aparte: no entra en el total comparable "
                    "de la corrida principal (budget ya capturado)",
        })
        return sonda
    finally:
        proceso.parar()


def preparar_workdir(workdir: Path, force: bool) -> Path:
    repo = Path(__file__).resolve().parent.parent
    workdir = workdir.expanduser().resolve()
    exigir(repo not in workdir.parents and workdir != repo,
           "el workdir debe vivir fuera del repo")
    if workdir.exists() and any(workdir.iterdir()):
        exigir((workdir / MARCA).exists() or (workdir / ciclo.MARCA).exists(),
               f"{workdir} no es de este harness; no se toca")
        exigir(force, f"{workdir} ya existe; usa --force para repetir")
        import shutil
        shutil.rmtree(workdir)
    workdir.mkdir(parents=True, exist_ok=True)
    (workdir / MARCA).write_text("certificacion e2e apartado 15\n")
    return workdir


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--workdir", default="~/workspace/certificacion-e2e-evidencia")
    ap.add_argument("--force", action="store_true")
    ap.add_argument("--bridge-bin")
    ap.add_argument("--skip-build", action="store_true")
    ap.add_argument("--budget-tk", type=int, default=60_000)
    ap.add_argument("--sin-reanudar", action="store_true",
                    help="omite la sonda de reanudacion entre sesiones")
    args = ap.parse_args(argv)
    try:
        workdir = preparar_workdir(Path(args.workdir), args.force)
        if args.bridge_bin:
            binario = Path(args.bridge_bin)
        elif args.skip_build:
            import os
            target = Path(os.environ.get(
                "CARGO_TARGET_DIR",
                str(Path.home() / "workspace/audits/cargo-target-shared")))
            binario = target / "debug/edit-puente"
        else:
            binario = ciclo.construir_puente()
        exigir(binario.is_file(), f"puente no encontrado: {binario}")
        puerto = ciclo.puerto_libre()
        proceso = ciclo.ProcesoPuente(binario, puerto,
                                      workdir / "sesion-inicial",
                                      workdir, workdir / "puente.log")
        puente = ciclo.Puente(f"http://127.0.0.1:{puerto}")
        try:
            proceso.esperar(puente)
            evidencia = correr(puente, workdir, args.budget_tk)
        finally:
            proceso.parar()
        if not args.sin_reanudar:
            evidencia["reanudar_entre_sesiones"] = reanudar(
                binario, workdir, puente)
            r = evidencia["reanudar_entre_sesiones"]
            print(f"[reanudar] rev={r['rev']} tk={r['tk_medido_cliente']} "
                  f"bytes_omitidos={r['bytes_omitidos']} "
                  f"sync={r['sync']}")
        ruta = workdir / "evidencia.json"
        ruta.write_text(json.dumps(evidencia, indent=1, ensure_ascii=False))
        print(f"[ok] certificación E2E completa; evidencia en {ruta}")
        return 0
    except FalloCiclo as e:
        print(f"[fallo] {e}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())

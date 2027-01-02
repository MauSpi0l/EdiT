#!/usr/bin/env python3
"""EdiT Voice sobre Kokoro-82M (pesos Apache-2.0) vía kokoro-onnx (MIT).

Lo invoca el backend Rust `douno-gen-audio::kokoro` (au.voice /
edit_voice). Los pesos (~116 MB int8: kokoro-v1.0.int8.onnx +
voices-v1.0.bin) NO viajan en el repo: se instalan aparte y se
apuntan con --modelo-dir o EDIT_KOKORO_DIR.

Voz abierta: cualquier mezcla nombre:peso; una voz que no existe
en el modelo no rechaza la síntesis — se declara en
`voces_no_disponibles` del recibo y se usa el resto de la mezcla
(o ef_dora si no queda ninguna, también declarado). Idioma no
soportado cae a español declarado en `ajustes`.
"""
import argparse, hashlib, json, os, sys, time

import numpy as np
import soundfile as sf
from kokoro_onnx import Kokoro

BASE = os.path.dirname(os.path.abspath(__file__))


def localizar_modelo(modelo_dir):
    candidatos = []
    if modelo_dir:
        candidatos.append(modelo_dir)
    for var in ("EDIT_KOKORO_DIR", "EDIT_VOICE_DIR"):
        if os.environ.get(var):
            candidatos.append(os.environ[var])
    candidatos += [
        os.path.join(BASE, "modelo"),
        os.path.join(BASE, "..", "..", "assets", "kokoro"),
        os.path.join(os.getcwd(), "assets", "kokoro"),
        os.path.join(os.getcwd(), "kokoro", "modelo"),
    ]
    for dir_ in candidatos:
        if not dir_ or not os.path.isdir(dir_):
            continue
        onnx = sorted(f for f in os.listdir(dir_) if f.endswith(".onnx"))
        voces = sorted(
            f for f in os.listdir(dir_) if f.startswith("voices") and f.endswith(".bin")
        )
        if onnx and voces:
            return os.path.join(dir_, onnx[0]), os.path.join(dir_, voces[0])
    raise SystemExit(
        "modelo Kokoro no encontrado: instala kokoro-v1.0.int8.onnx + "
        "voices-v1.0.bin (Apache-2.0, ~116MB) y apunta --modelo-dir o EDIT_KOKORO_DIR"
    )


def estilo(k, spec):
    """Mezcla nombre:peso,... -> vector de estilo normalizado.

    Voces ausentes en el modelo: declaradas, nunca rechazo.
    """
    partes = {}
    for trozo in spec.split(","):
        trozo = trozo.strip()
        if not trozo:
            continue
        if ":" in trozo:
            nombre, peso = trozo.rsplit(":", 1)
            try:
                peso = float(peso)
            except ValueError:
                peso = 1.0
            partes[nombre.strip()] = peso
        else:
            partes[trozo] = 1.0
    disponibles = set(k.get_voices()) if hasattr(k, "get_voices") else None
    no_disponibles = []
    vec, total = None, 0.0
    for nombre, peso in partes.items():
        try:
            v = k.get_voice_style(nombre)
        except Exception:
            no_disponibles.append(nombre)
            continue
        if disponibles is not None and nombre not in disponibles:
            no_disponibles.append(nombre)
            continue
        vec = v * peso if vec is None else vec + v * peso
        total += peso
    ajustes = []
    if vec is None or abs(total) < 1e-9:
        ajustes.append(
            "ninguna voz de la mezcla existe en el modelo: base ef_dora declarada"
        )
        return k.get_voice_style("ef_dora"), {"ef_dora": 1.0}, no_disponibles, ajustes
    mezcla = {
        n: p / total for n, p in partes.items() if n not in no_disponibles
    }
    return (vec / total).astype(np.float32), mezcla, no_disponibles, ajustes


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--texto", required=True)
    ap.add_argument("--voz", default="ef_dora")
    ap.add_argument("--mezcla", default=None, help="nombre:peso,nombre:peso")
    ap.add_argument("--velocidad", type=float, default=1.0)
    ap.add_argument("--idioma", default="es")
    ap.add_argument("--modelo-dir", default=None)
    ap.add_argument("--salida", required=True)
    a = ap.parse_args()

    onnx, voces = localizar_modelo(a.modelo_dir)
    k = Kokoro(onnx, voces)
    vec, mezcla, no_disponibles, ajustes = estilo(k, a.mezcla or a.voz)
    velocidad = min(2.0, max(0.5, float(a.velocidad)))
    t0 = time.time()
    try:
        audio, sr = k.create(a.texto, voice=vec, speed=velocidad, lang=a.idioma)
        idioma_usado = a.idioma
    except Exception as e:  # idioma/acentos libres: cae a es declarado
        ajustes.append(f"idioma {a.idioma!r} no soportado por Kokoro ({e}): usado 'es'")
        audio, sr = k.create(a.texto, voice=vec, speed=velocidad, lang="es")
        idioma_usado = "es"
    dt = time.time() - t0
    sf.write(a.salida, audio, sr, subtype="PCM_16")
    pcm = (np.clip(audio, -1, 1) * 32767).astype("<i2").tobytes()
    print(json.dumps({
        "motor": "kokoro-82m-int8",
        "licencia_pesos": "Apache-2.0",
        "texto": a.texto,
        "mezcla": mezcla,
        "voces_no_disponibles": no_disponibles,
        "ajustes": ajustes,
        "velocidad": velocidad,
        "idioma": idioma_usado,
        "sr": sr,
        "duracion_s": round(len(audio) / sr, 3),
        "rms_dbfs": round(float(20 * np.log10(np.sqrt(np.mean(audio ** 2)) + 1e-12)), 2),
        "pico_dbfs": round(float(20 * np.log10(np.max(np.abs(audio)) + 1e-12)), 2),
        "inferencia_s": round(dt, 3),
        "rtf": round(dt / (len(audio) / sr), 3) if len(audio) else None,
        "sha256_pcm16": hashlib.sha256(pcm).hexdigest(),
        "salida": a.salida,
    }, ensure_ascii=False))


if __name__ == "__main__":
    main()

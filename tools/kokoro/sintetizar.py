#!/usr/bin/env python3
"""EdiT Voice sobre Kokoro-82M (pesos Apache-2.0) vía kokoro-onnx (MIT).

Lo invoca el backend Rust `douno-gen-audio::kokoro` (au.voice /
edit_voice). Los pesos (~116 MB int8: kokoro-v1.0.int8.onnx +
voices-v1.0.bin) NO viajan en el repo: se instalan aparte y se
apuntan con --modelo-dir o EDIT_KOKORO_DIR.

Con --fonemas (G2P propio de EdiT en Rust, español) espeak-ng
(GPL) NO se carga: se sustituyen phonemizer/espeakng_loader por
stubs que fallan si algo intenta fonemizar, y Kokoro crea desde
fonemas (is_phonemes). Sin --fonemas (otros idiomas) espeak-ng
actúa como herramienta separada, declarada en el recibo (g2p);
EdiT no lo empaqueta.

Español mexicano es-MX: los fonemas llegan del G2P propio en
Rust con R/rr pesada y poderosa (`--peso-rr`, defecto 2 = rɾ),
modismos mexas moldeados y emoción centrada ya aplicada a
velocidad/mezcla/pausas (`--pausa-frase`/`--pausa-clausula`);
este puente los declara en el recibo y pasa las pausas a Kokoro.

Voz abierta: cualquier mezcla nombre:peso; una voz que no existe
en el modelo no rechaza la síntesis — se declara en
`voces_no_disponibles` del recibo y se usa el resto de la mezcla
(o ef_dora si no queda ninguna, también declarado). Idioma no
soportado cae a español declarado en `ajustes`.
"""
import argparse, hashlib, json, os, sys, time

import numpy as np
import soundfile as sf


def _sin_espeak():
    """Stubs que impiden cargar espeak-ng (GPL) en modo fonemas.

    kokoro-onnx importa phonemizer y resuelve la librería espeak
    al construir el Tokenizer aunque luego no fonemice. Con estos
    stubs el constructor no carga espeak y cualquier intento de
    fonemizar falla nombrado en vez de usarlo en silencio.
    """
    import types

    import onnxruntime

    for nombre in (
        "phonemizer",
        "phonemizer.backend",
        "phonemizer.backend.espeak",
        "phonemizer.backend.espeak.wrapper",
    ):
        sys.modules[nombre] = types.ModuleType(nombre)

    def _prohibido(*a, **k):
        raise RuntimeError("espeak-ng no se usa: fonemas del G2P propio de EdiT")

    sys.modules["phonemizer"].phonemize = _prohibido

    class _Wrapper:
        @staticmethod
        def set_data_path(_p):
            pass

        @staticmethod
        def set_library(_p):
            pass

    sys.modules["phonemizer.backend.espeak.wrapper"].EspeakWrapper = _Wrapper
    loader = types.ModuleType("espeakng_loader")
    # Librería real cargable (onnxruntime) solo para que el
    # constructor no caiga al espeak del sistema; nunca se llama.
    capi = os.path.join(os.path.dirname(onnxruntime.__file__), "capi")
    libs = [f for f in os.listdir(capi) if f.startswith("libonnxruntime.")]
    loader.get_library_path = lambda: os.path.join(capi, libs[0]) if libs else None
    loader.get_data_path = lambda: None
    sys.modules["espeakng_loader"] = loader


if "--fonemas" in sys.argv:
    _sin_espeak()

from kokoro_onnx import Kokoro  # noqa: E402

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
    ap.add_argument("--pausa-frase", type=float, default=0.25,
                    help="pausa entre frases s (emoción centrada)")
    ap.add_argument("--pausa-clausula", type=float, default=0.10,
                    help="pausa entre cláusulas s (emoción centrada)")
    ap.add_argument("--peso-rr", type=float, default=2.0,
                    help="peso R/rr mexicana ya aplicado en los fonemas (2=rɾ pesada defecto); se declara")
    ap.add_argument("--fonemas", default=None,
                    help="fonemas IPA del G2P propio de EdiT (sin espeak-ng)")
    ap.add_argument("--salida", required=True)
    a = ap.parse_args()

    onnx, voces = localizar_modelo(a.modelo_dir)
    k = Kokoro(onnx, voces)
    vec, mezcla, no_disponibles, ajustes = estilo(k, a.mezcla or a.voz)
    velocidad = min(2.0, max(0.5, float(a.velocidad)))
    t0 = time.time()
    if a.fonemas:
        audio, sr = k.create(a.fonemas, voice=vec, speed=velocidad,
                             lang=a.idioma, is_phonemes=True,
                             sentence_pause=max(a.pausa_frase, 0.0),
                             clause_pause=max(a.pausa_clausula, 0.0))
        idioma_usado = a.idioma
    else:
        ajustes.append("g2p espeak-ng como herramienta separada (GPL, no empaquetada por EdiT)")
        try:
            audio, sr = k.create(a.texto, voice=vec, speed=velocidad, lang=a.idioma,
                                 sentence_pause=max(a.pausa_frase, 0.0),
                                 clause_pause=max(a.pausa_clausula, 0.0))
            idioma_usado = a.idioma
        except Exception as e:  # idioma/acentos libres: cae a es declarado
            ajustes.append(f"idioma {a.idioma!r} no soportado por Kokoro ({e}): usado 'es'")
            audio, sr = k.create(a.texto, voice=vec, speed=velocidad, lang="es",
                                 sentence_pause=max(a.pausa_frase, 0.0),
                                 clause_pause=max(a.pausa_clausula, 0.0))
            idioma_usado = "es"
    dt = time.time() - t0
    sf.write(a.salida, audio, sr, subtype="PCM_16")
    pcm = (np.clip(audio, -1, 1) * 32767).astype("<i2").tobytes()
    print(json.dumps({
        "motor": "kokoro-82m-int8",
        "g2p": "edit-g2p-es" if a.fonemas else "espeak-ng-separado",
        "licencia_pesos": "Apache-2.0",
        "texto": a.texto,
        "mezcla": mezcla,
        "voces_no_disponibles": no_disponibles,
        "ajustes": ajustes,
        "velocidad": velocidad,
        "peso_rr": a.peso_rr,
        "pausa_frase_s": a.pausa_frase,
        "pausa_clausula_s": a.pausa_clausula,
        "dialecto": "es-MX (mexicana, no española)" if a.idioma.startswith("es") else a.idioma,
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

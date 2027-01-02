#!/usr/bin/env python3
"""Verifica/empaqueta las fuentes UI OFL de EdiT (Outfit/Inter).

Sin red y sin descargar nada: comprueba assets/fonts (o --dir) y,
con --instalar-desde DIR, copia fuentes+licencia desde un directorio
que ya las trae bajo OFL. Salida JSON; 0=completo, 2=faltan
(fallback declarado), 1=inválido o sin licencia.
"""
import argparse, hashlib, json, os, shutil, sys
from pathlib import Path

ESPERADAS = ("outfit", "inter")
PERMITIDAS = ("outfit", "inter", "jetbrains", "plex")
MAGICS = {b"wOF2": "woff2", b"wOFF": "woff", b"\x00\x01\x00\x00": "ttf",
          b"OTTO": "otf", b"true": "ttf", b"ttcf": "ttc"}

def es_fuente(nombre):
    bajo = nombre.lower()
    return (any(f in bajo for f in PERMITIDAS)
            and bajo.rsplit(".", 1)[-1] in ("woff2", "woff", "ttf", "otf")
            and "/" not in nombre and "\\" not in nombre and ".." not in nombre)

def es_licencia(nombre):
    bajo = nombre.lower()
    return "license" in bajo or "licencia" in bajo or "ofl" in bajo

def revisar(directorio):
    presentes, licencias, invalidas = [], [], []
    if directorio.is_dir():
        for ruta in sorted(directorio.iterdir()):
            if not ruta.is_file():
                continue
            if es_licencia(ruta.name):
                texto = ruta.read_bytes()[:65536].decode("utf-8", "ignore")
                licencias.append({"archivo": ruta.name,
                                  "ofl": "OPEN FONT LICENSE" in texto.upper() or "OFL" in texto.upper()})
            elif es_fuente(ruta.name):
                magic = ruta.read_bytes()[:4]
                formato = MAGICS.get(magic)
                entrada = {"archivo": ruta.name, "bytes": ruta.stat().st_size,
                           "formato": formato,
                           "sha256": hashlib.sha256(ruta.read_bytes()).hexdigest()}
                (presentes if formato else invalidas).append(entrada)
    faltantes = [f for f in ESPERADAS
                 if not any(f in p["archivo"].lower() for p in presentes)]
    return presentes, licencias, invalidas, faltantes

def main():
    ap = argparse.ArgumentParser(description=__doc__)
    raiz = Path(__file__).resolve().parent.parent
    ap.add_argument("--dir", default=os.environ.get("EDIT_UI_FONT_DIR") or str(raiz / "assets/fonts"))
    ap.add_argument("--instalar-desde", metavar="DIR",
                    help="copia fuentes OFL+licencia desde DIR a --dir")
    args = ap.parse_args()
    destino = Path(args.dir)
    if args.instalar_desde:
        origen = Path(args.instalar_desde)
        presentes, licencias, invalidas, faltantes = revisar(origen)
        if invalidas or faltantes or not any(l["ofl"] for l in licencias):
            print(json.dumps({"ok": False, "error": "origen sin Outfit+Inter válidas con licencia OFL; no se copia nada",
                              "faltantes": faltantes, "invalidas": invalidas,
                              "licencias": licencias}, ensure_ascii=False))
            return 1
        destino.mkdir(parents=True, exist_ok=True)
        for entrada in presentes:
            shutil.copy2(origen / entrada["archivo"], destino / entrada["archivo"])
        for lic in licencias:
            shutil.copy2(origen / lic["archivo"], destino / lic["archivo"])
    presentes, licencias, invalidas, faltantes = revisar(destino)
    licencia_ofl = any(l["ofl"] for l in licencias)
    completo = not faltantes and not invalidas and licencia_ofl
    print(json.dumps({
        "ok": completo, "dir": str(destino), "presentes": presentes,
        "esperadas": list(ESPERADAS), "faltantes": faltantes,
        "invalidas": invalidas, "licencias": licencias,
        "fallback": bool(faltantes),
        "nota": ("Outfit e Inter empaquetadas con licencia OFL" if completo else
                 "faltan fuentes/licencia: fallback del sistema declarado; "
                 "deja los .woff2/.ttf OFL + LICENSE-OFL.txt en assets/fonts"),
    }, ensure_ascii=False, indent=1))
    if invalidas or (presentes and not licencia_ofl):
        return 1
    return 0 if completo else 2

if __name__ == "__main__":
    sys.exit(main())

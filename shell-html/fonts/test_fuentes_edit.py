#!/usr/bin/env python3
"""Verifica las fuentes propias: cobertura, nombres, mono fijo, WOFF2."""
import os, sys
from fontTools.ttLib import TTFont

AQUI = os.path.dirname(os.path.abspath(__file__))
ESPERADAS = {
    'EdiTGeo-Medium': 'EdiT Geo', 'EdiTGeo-Bold': 'EdiT Geo',
    'EdiTUI-Regular': 'EdiT UI', 'EdiTUI-SemiBold': 'EdiT UI',
    'EdiTUI-Bold': 'EdiT UI', 'EdiTMono-Regular': 'EdiT Mono',
    'EdiTMono-Bold': 'EdiT Mono',
}
REQUERIDOS = "ABCDEFGHIJKLMNÑOPQRSTUVWXYZabcdefghijklmnñopqrstuvwxyz" \
             "0123456789áéíóúüÁÉÍÓÚÜ¡¿çÇ.,:;!?-–—/()[]<>=+%#@&$€°•'\"◆●○■▶✓✕→←↑↓±×÷"

def main():
    fallos = []
    for base, familia in ESPERADAS.items():
        for ext in ('ttf', 'woff2'):
            ruta = os.path.join(AQUI, f'{base}.{ext}')
            if not os.path.isfile(ruta) or os.path.getsize(ruta) < 4000:
                fallos.append(f'falta o vacía: {ruta}')
                continue
            f = TTFont(ruta)
            cmap = f.getBestCmap()
            faltan = [c for c in REQUERIDOS if ord(c) not in cmap]
            if faltan:
                fallos.append(f'{base}.{ext}: sin glifos {faltan}')
            nombre = f['name'].getDebugName(1)
            if nombre != familia:
                fallos.append(f'{base}.{ext}: familia {nombre!r} != {familia!r}')
            if 'MauChrys' not in (f['name'].getDebugName(0) or ''):
                fallos.append(f'{base}.{ext}: copyright sin MauChrys')
            if familia == 'EdiT Mono':
                advs = {f['hmtx'][cmap[ord(c)]][0] for c in '0123456789:.-'}
                if advs != {600}:
                    fallos.append(f'{base}.{ext}: mono no fijo {advs}')
            if familia == 'EdiT UI':
                advs = {f['hmtx'][cmap[ord(c)]][0] for c in '0123456789'}
                if len(advs) != 1:
                    fallos.append(f'{base}.{ext}: cifras no tabulares {advs}')
    if not os.path.isfile(os.path.join(AQUI, 'OFL.txt')):
        fallos.append('falta OFL.txt junto a las fuentes')
    if fallos:
        print('\n'.join(fallos)); return 1
    print(f'OK: {len(ESPERADAS)} fuentes × TTF/WOFF2, cobertura '
          f'{len(REQUERIDOS)} caracteres, mono fijo 600, UI tabular')
    return 0

if __name__ == '__main__':
    sys.exit(main())

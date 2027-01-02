#!/usr/bin/env python3
"""Fuentes propias de EdiT, dibujadas desde cero por código.

Investigación (2027-01-01): Outfit (Smartsheet/Rodrigo Fuenzalida) e
Inter (Rasmus Andersson) son SIL OFL 1.1: se pueden empaquetar y
modificar con su licencia, sin vender el archivo solo. Mau pidió
crear unas propias "en base a esas": aquí NO se copia ningún glifo ni
archivo de Outfit/Inter. Se toman solo las ideas métricas públicas de
una geométrica de marca (círculos plenos, terminales limpios) y de una
humanista de pantalla (x alta, aperturas abiertas, cifras tabulares),
y cada letra se define como esqueleto propio parametrizado.

Familias:
  EdiT Geo  — identidad/encabezados (espíritu geométrico tipo Outfit)
  EdiT UI   — controles/parámetros (espíritu humanista tipo Inter)
  EdiT Mono — timecodes/mediciones (avance fijo 600)

Salida: TTF + WOFF2 por peso, licencia OFL 1.1 propia junto a ellas.
Reproducible: python3 generar_fuentes_edit.py
"""
import math, os, sys
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen

UPM = 1000
CAP = 700

# ---------- primitivas de esqueleto ----------
def arc(cx, cy, rx, ry, a1, a2, n=None):
    if n is None:
        n = max(6, int(abs(a2 - a1) / 9))
    return [(cx + rx * math.cos(math.radians(a1 + (a2 - a1) * i / n)),
             cy + ry * math.sin(math.radians(a1 + (a2 - a1) * i / n)))
            for i in range(n + 1)]

def quad(p0, p1, p2, n=12):
    return [((1 - t) ** 2 * p0[0] + 2 * (1 - t) * t * p1[0] + t * t * p2[0],
             (1 - t) ** 2 * p0[1] + 2 * (1 - t) * t * p1[1] + t * t * p2[1])
            for t in (i / n for i in range(n + 1))]

def cubic(p0, p1, p2, p3, n=18):
    out = []
    for i in range(n + 1):
        t = i / n
        out.append(((1-t)**3*p0[0] + 3*(1-t)**2*t*p1[0] + 3*(1-t)*t*t*p2[0] + t**3*p3[0],
                    (1-t)**3*p0[1] + 3*(1-t)**2*t*p1[1] + 3*(1-t)*t*t*p2[1] + t**3*p3[1]))
    return out

def join(*paths):
    out = []
    for p in paths:
        out.extend(p[1:] if out and p and out[-1] == p[0] else p)
    return out

def s_curve(cx, top, bot, rx):
    """S propia: dos arcos tangentes unidos en el centro."""
    mid = (top + bot) / 2
    h = (top - bot) / 2
    upper = arc(cx, mid + h / 2, rx, h / 2, 42, 262)
    lower = arc(cx, mid - h / 2, rx, h / 2, 82, -138)
    return join(upper, lower)

# ---------- glifos: char -> (avance, [trazos], [puntos rellenos]) ----------
# Trazos en unidades UPM, línea base y=0, x desde el bearing izquierdo.
def glyphs(xh, asc):
    G = {}
    def g(ch, adv, strokes, dots=()):
        G[ch] = (adv, strokes, list(dots))
    d = -215  # descendente
    # Mayúsculas
    g('A', 680, [[(55,0),(340,CAP),(625,0)], [(168,232),(512,232)]])
    g('B', 645, [[(95,0),(95,CAP)],
                 join([(95,CAP),(315,CAP)], arc(315,528,232,172,90,-90), [(95,356)]),
                 join([(95,356),(340,356)], arc(340,178,248,178,90,-90), [(95,0)])])
    g('C', 685, [arc(355,350,288,350,52,308)])
    g('D', 685, [[(95,0),(95,CAP)],
                 join([(95,CAP),(295,CAP)], arc(295,350,298,350,90,-90), [(95,0)])])
    g('E', 600, [[(95,0),(95,CAP)], [(95,CAP),(545,CAP)], [(95,356),(485,356)], [(95,0),(545,0)]])
    g('F', 565, [[(95,0),(95,CAP)], [(95,CAP),(545,CAP)], [(95,356),(470,356)]])
    g('G', 710, [arc(360,350,295,350,52,318), [(405,292),(645,292),(645,150)]])
    g('H', 705, [[(95,0),(95,CAP)], [(610,0),(610,CAP)], [(95,350),(610,350)]])
    g('I', 330, [[(165,0),(165,CAP)], [(65,CAP),(265,CAP)], [(65,0),(265,0)]])
    g('J', 565, [join([(475,CAP),(475,195)], arc(305,195,170,195,0,-178), [(135,300)])])
    g('K', 665, [[(95,0),(95,CAP)], [(565,CAP),(150,322)], [(245,425),(585,0)]])
    g('L', 565, [[(95,0),(95,CAP)], [(95,0),(525,0)]])
    g('M', 865, [[(80,0),(80,CAP),(432,255),(785,CAP),(785,0)]])
    g('N', 725, [[(95,0),(95,CAP),(630,0),(630,CAP)]])
    g('O', 745, [arc(372,350,312,350,0,360)])
    g('P', 645, [[(95,0),(95,CAP)],
                 join([(95,CAP),(320,CAP)], arc(320,522,238,178,90,-90), [(95,344)])])
    g('Q', 745, [arc(372,350,312,350,0,360), [(468,148),(655,-45)]])
    g('R', 665, [[(95,0),(95,CAP)],
                 join([(95,CAP),(320,CAP)], arc(320,522,238,178,90,-90), [(95,344)]),
                 [(365,344),(605,0)]])
    g('S', 625, [s_curve(322, CAP, 0, 228)])
    g('T', 645, [[(55,CAP),(590,CAP)], [(322,CAP),(322,0)]])
    g('U', 705, [join([(95,CAP),(95,215)], arc(352,215,257,215,180,360), [(610,CAP)])])
    g('V', 665, [[(55,CAP),(332,0),(610,CAP)]])
    g('W', 925, [[(45,CAP),(238,0),(462,515),(686,0),(880,CAP)]])
    g('X', 645, [[(70,CAP),(575,0)], [(575,CAP),(70,0)]])
    g('Y', 645, [[(55,CAP),(322,355),(590,CAP)], [(322,355),(322,0)]])
    g('Z', 625, [[(80,CAP),(545,CAP),(80,0),(545,0)]])
    # Minúsculas (x alta, aperturas abiertas)
    g('a', 585, [arc(282,xh/2,222,xh/2,0,360), [(508,xh),(508,0)],
                 quad((508,xh-42),(420,xh+8),(300,xh))])
    g('b', 605, [[(95,asc),(95,0)], arc(345,xh/2,232,xh/2,0,360)])
    g('c', 525, [arc(285,xh/2,222,xh/2,50,310)])
    g('d', 605, [arc(262,xh/2,232,xh/2,0,360), [(510,asc),(510,0)]])
    g('e', 565, [arc(288,xh/2,228,xh/2,8,332), [(62,xh*0.56),(512,xh*0.56)]])
    g('f', 345, [join(quad((315,asc-35),(185,asc+15),(182,asc-150)), [(182,0)]),
                 [(88,xh*0.88),(302,xh*0.88)]])
    g('g', 585, [arc(282,xh/2,222,xh/2,0,360),
                 join([(508,xh),(508,-95)], arc(362,-95,146,105,0,-185))])
    g('h', 605, [[(95,asc),(95,0)],
                 join([(95,xh*0.58)], arc(302,xh*0.58,207,xh*0.42,180,0), [(510,0)])])
    g('i', 285, [[(142,xh),(142,0)]], [(142, xh+150, 60)])
    g('j', 305, [join([(205,xh),(205,-105)], arc(120,-105,85,110,0,-160))],
      [(205, xh+150, 60)])
    g('k', 565, [[(95,asc),(95,0)], [(488,xh),(152,xh*0.46)], [(245,xh*0.64),(505,0)]])
    g('l', 285, [join([(142,asc),(142,55)], quad((142,55),(142,0),(215,0)))])
    g('m', 925, [[(90,xh),(90,0)],
                 join([(90,xh*0.58)], arc(275,xh*0.58,185,xh*0.42,180,0), [(460,0)]),
                 join([(460,xh*0.58)], arc(645,xh*0.58,185,xh*0.42,180,0), [(830,0)])])
    g('n', 605, [[(95,xh),(95,0)],
                 join([(95,xh*0.58)], arc(302,xh*0.58,207,xh*0.42,180,0), [(510,0)])])
    g('o', 585, [arc(292,xh/2,235,xh/2,0,360)])
    g('p', 605, [[(95,xh),(95,d)], arc(345,xh/2,232,xh/2,0,360)])
    g('q', 605, [arc(262,xh/2,232,xh/2,0,360),
                 join([(510,xh),(510,d+55)], quad((510,d+55),(510,d),(585,d)))])
    g('r', 385, [[(95,xh),(95,0)], quad((95,xh*0.72),(150,xh),(300,xh))])
    g('s', 505, [s_curve(262, xh, 0, 190)])
    g('t', 365, [join([(185,xh+95),(185,80)], quad((185,80),(185,0),(300,8))),
                 [(82,xh*0.84),(312,xh*0.84)]])
    g('u', 605, [join([(95,xh),(95,205)], arc(302,205,207,205,180,360), [(510,xh)]),
                 [(510,xh),(510,0)]])
    g('v', 545, [[(55,xh),(272,0),(490,xh)]])
    g('w', 805, [[(45,xh),(205,0),(402,xh*0.82),(600,0),(760,xh)]])
    g('x', 525, [[(65,xh),(460,0)], [(460,xh),(65,0)]])
    g('y', 545, [[(55,xh),(272,xh*0.34),(490,xh)],
                 join([(272,xh*0.34),(205,d+70)], quad((205,d+70),(185,d),(95,d)))])
    g('z', 505, [[(72,xh),(432,xh),(72,0),(432,0)]])
    # Cifras tabulares (mismo avance 620 en las tres familias)
    g('0', 620, [arc(310,350,238,350,0,360)])
    g('1', 620, [[(195,545),(335,CAP),(335,0)], [(185,0),(475,0)]])
    g('2', 620, [join(arc(312,498,222,202,168,-28), [(105,0),(540,0)])])
    g('3', 620, [join(arc(300,522,215,178,150,-95), arc(315,178,232,178,95,-155))])
    g('4', 620, [[(425,0),(425,CAP),(88,205),(565,205)]])
    g('5', 620, [join([(520,CAP),(130,CAP),(130,415)], arc(315,208,228,208,105,-168))])
    g('6', 620, [join(quad((505,655),(180,560),(118,300)), arc(312,205,225,205,140,500))])
    g('7', 620, [[(88,CAP),(540,CAP),(295,0)]])
    g('8', 620, [arc(310,522,205,178,0,360), arc(310,178,232,178,0,360)])
    g('9', 620, [join(arc(312,495,225,205,-40,320), quad((505,300),(470,60),(150,30)))])
    # Puntuación y símbolos de interfaz
    g(' ', 300, [])
    g('.', 300, [], [(150, 48, 52)])
    g(',', 300, [quad((185,95),(150,-40),(82,-95))], [(168, 92, 50)])
    g(':', 300, [], [(150, 420, 50), (150, 70, 50)])
    g(';', 300, [quad((185,250),(150,110),(82,55))], [(168, 420, 50)])
    g('!', 320, [[(160,CAP),(160,185)]], [(160, 48, 52)])
    g('¡', 320, [[(160,420),(160,-95)]], [(160, 565, 52)])
    g('?', 565, [join(arc(285,505,205,195,165,-75), [(285,300),(285,190)])],
      [(285, 48, 52)])
    g('¿', 565, [join(arc(285,195,205,195,-15,255), [(285,400),(285,510)])],
      [(285, 652, 52)])
    g('-', 380, [[(60,255),(320,255)]])
    g('–', 520, [[(60,255),(460,255)]])
    g('—', 760, [[(40,255),(720,255)]])
    g('_', 560, [[(40,-95),(520,-95)]])
    g('/', 420, [[(80,-60),(340,720)]])
    g('\\', 420, [[(80,720),(340,-60)]])
    g('|', 300, [[(150,720),(150,-80)]])
    g('(', 380, [arc(300,310,185,430,115,245)])
    g(')', 380, [arc(80,310,185,430,-65,65)])
    g('[', 380, [[(285,720),(130,720),(130,-80),(285,-80)]])
    g(']', 380, [[(95,720),(250,720),(250,-80),(95,-80)]])
    g('{', 420, [join(quad((320,720),(160,700),(165,480)),
                      quad((165,480),(165,360),(85,315)),
                      quad((85,315),(165,270),(165,150)),
                      quad((165,150),(160,-60),(320,-80)))])
    g('}', 420, [join(quad((100,720),(260,700),(255,480)),
                      quad((255,480),(255,360),(335,315)),
                      quad((335,315),(255,270),(255,150)),
                      quad((255,150),(260,-60),(100,-80)))])
    g('<', 520, [[(420,520),(110,255),(420,-10)]])
    g('>', 520, [[(100,520),(410,255),(100,-10)]])
    g('=', 560, [[(70,380),(490,380)], [(70,180),(490,180)]])
    g('+', 560, [[(280,520),(280,40)], [(70,280),(490,280)]])
    g('*', 480, [[(240,640),(240,300)], [(95,555),(385,385)], [(385,555),(95,385)]])
    g('%', 820, [arc(215,520,140,175,0,360), arc(605,175,140,175,0,360),
                 [(640,700),(180,0)]])
    g('#', 680, [[(245,700),(205,0)], [(475,700),(435,0)],
                 [(85,455),(610,455)], [(70,225),(595,225)]])
    g('@', 920, [arc(455,330,385,345,0,360), arc(450,330,185,205,0,360),
                 [(635,535),(635,210)]])
    g('&', 700, [join(arc(320,525,175,175,115,-150),
                      cubic((210,395),(120,210),(300,40),(520,55))),
                 [(395,300),(620,0)]])
    g('$', 620, [s_curve(310, CAP, 0, 215), [(310,760),(310,-60)]])
    g('€', 620, [arc(345,350,265,350,52,308), [(95,425),(430,425)], [(95,275),(430,275)]])
    g('£', 600, [join(quad((470,640),(250,720),(190,470)), [(190,470),(190,0),(520,0)]),
                 [(95,300),(390,300)]])
    g('°', 420, [arc(210,585,125,125,0,360)])
    g('•', 380, [], [(190, 255, 68)])
    g('·', 300, [], [(150, 255, 46)])
    g("'", 300, [[(195,700),(140,480)]])
    g('"', 420, [[(155,700),(105,480)], [(320,700),(270,480)]])
    g('`', 300, [[(110,700),(185,490)]])
    g('^', 520, [[(80,430),(260,640),(440,430)]])
    g('~', 560, [cubic((60,300),(190,430),(370,170),(500,300))])
    g('×', 520, [[(105,470),(415,90)], [(415,470),(105,90)]])
    g('÷', 520, [[(80,280),(440,280)]], [(260, 480, 48), (260, 80, 48)])
    g('±', 560, [[(280,640),(280,300)], [(95,470),(465,470)], [(95,110),(465,110)]])
    g('→', 720, [[(60,300),(600,300)], [(430,500),(630,300),(430,100)]])
    g('←', 720, [[(660,300),(120,300)], [(290,500),(90,300),(290,100)]])
    g('↑', 560, [[(280,0),(280,620)], [(90,430),(280,640),(470,430)]])
    g('↓', 560, [[(280,640),(280,20)], [(90,210),(280,0),(470,210)]])
    g('◆', 560, [[(280,540),(480,280),(280,20),(80,280),(280,540)]])
    g('●', 560, [], [(280, 280, 205)])
    g('○', 560, [arc(280,280,205,205,0,360)])
    g('■', 560, [[(95,465),(465,465),(465,95),(95,95),(95,465)]])
    g('□', 560, [[(95,465),(465,465),(465,95),(95,95),(95,465)]])
    g('▶', 560, [[(150,520),(460,280),(150,40),(150,520)]])
    g('◀', 560, [[(410,520),(100,280),(410,40),(410,520)]])
    g('▲', 560, [[(280,540),(490,60),(70,60),(280,540)]])
    g('▼', 560, [[(280,20),(490,500),(70,500),(280,20)]])
    g('✓', 620, [[(70,300),(235,110),(555,610)]])
    g('✕', 560, [[(110,520),(450,80)], [(450,520),(110,80)]])
    g('©', 760, [arc(380,350,330,350,0,360), arc(395,350,180,205,55,305)])
    g('®', 760, [arc(380,350,330,350,0,360), [(270,180),(270,520)],
                 join([(270,520),(395,520)], arc(395,425,120,95,90,-90), [(270,330)]),
                 [(410,330),(520,180)]])
    g('™', 860, [[(60,700),(330,700)], [(195,700),(195,430)],
                 [(400,430),(400,700),(600,520),(800,700),(800,430)]])
    return G

ACCENTS = {  # marca sobre vocal: (trazos relativos a cx, puntos)
    'acute': ([[( -70, 0), (80, 150)]], []),
    'grave': ([[(70, 0), (-80, 150)]], []),
    'circ':  ([[(-105, 0), (0, 125), (105, 0)]], []),
    'diaer': ([], [(-85, 70, 48), (85, 70, 48)]),
    'tilde': ([cubic((-130, 55), (-45, 145), (45, -35), (130, 55))], []),
}
PRECOMP = {}
for base, marks in [('a','áàâä'), ('e','éèêë'), ('i','íìîï'), ('o','óòôö'),
                    ('u','úùûü'), ('A','ÁÀÂÄ'), ('E','ÉÈÊË'), ('I','ÍÌÎÏ'),
                    ('O','ÓÒÔÖ'), ('U','ÚÙÛÜ')]:
    for mark, kind in zip(marks, ['acute','grave','circ','diaer']):
        PRECOMP[mark] = (base, kind)
PRECOMP.update({'ñ': ('n','tilde'), 'Ñ': ('N','tilde'),
                'ç': ('c','cedilla'), 'Ç': ('C','cedilla')})

# ---------- esqueleto -> contornos (cápsulas por segmento) ----------
def capsule(p, q, r):
    dx, dy = q[0]-p[0], q[1]-p[1]
    L = math.hypot(dx, dy) or 1.0
    ux, uy = dx/L, dy/L
    nx, ny = -uy, ux
    pts = []
    base = math.atan2(uy, ux)
    for i in range(7):  # cap en q
        a = base + math.pi/2 - math.pi*i/6
        pts.append((q[0] + r*math.cos(a), q[1] + r*math.sin(a)))
    for i in range(7):  # cap en p
        a = base - math.pi/2 - math.pi*i/6
        pts.append((p[0] + r*math.cos(a), p[1] + r*math.sin(a)))
    return pts

def contours(strokes, dots, stroke_w, sx, dx, mono_dot=False):
    r = stroke_w / 2
    out = []
    for path in strokes:
        pts = [(x*sx+dx, y) for x, y in path]
        if len(pts) == 1:
            dots = dots + [(pts[0][0], pts[0][1], r)]
            continue
        for p, q in zip(pts, pts[1:]):
            if math.hypot(q[0]-p[0], q[1]-p[1]) > 1:
                out.append(capsule(p, q, r))
    for (cx, cy, rad) in dots:
        out.append(arc(cx*sx+dx if abs(cx) < 900 else cx, cy, rad, rad, 0, 360, 20))
    # limpiar duplicados consecutivos
    clean = []
    for c in out:
        cc = []
        for p in c:
            ip = (round(p[0]), round(p[1]))
            if not cc or cc[-1] != ip:
                cc.append(ip)
        if len(cc) > 2:
            clean.append(cc)
    return clean

FAMILIES = {
    'EdiTGeo':  dict(name='EdiT Geo',  xh=500, asc=715, sx=1.055,
                     weights={500: 92, 700: 114}, ps='EdiTGeo'),
    'EdiTUI':   dict(name='EdiT UI',   xh=532, asc=752, sx=0.965,
                     weights={400: 80, 600: 102, 700: 112}, ps='EdiTUI'),
    'EdiTMono': dict(name='EdiT Mono', xh=515, asc=735, sx=1.0, mono=True,
                     weights={400: 82, 700: 108}, ps='EdiTMono'),
}
STYLE = {400: 'Regular', 500: 'Medium', 600: 'SemiBold', 700: 'Bold'}

def build(fam_key, cfg, weight, stroke_w, outdir):
    G = glyphs(cfg['xh'], cfg['asc'])
    # precompuestas
    for ch, (base, kind) in PRECOMP.items():
        adv, strokes, dots = G[base]
        top = CAP if base.isupper() else (cfg['asc'] if base in 'bdhkl' else cfg['xh'])
        cx = adv / 2
        if kind == 'cedilla':
            extra = [join(quad((cx+40,-25),(cx+95,-130),(cx-15,-150)),
                          quad((cx-15,-150),(cx-95,-165),(cx-70,-95)))]
            G[ch] = (adv, strokes + extra, dots)
        else:
            ms, md = ACCENTS[kind]
            y0 = top + 95
            base_dots = [] if base in 'ij' else dots  # í/í sin punto
            G[ch] = (adv,
                     strokes + [[(x+cx, y+y0) for x, y in s] for s in ms],
                     base_dots + [(x+cx, y+y0, r) for x, y, r in md])
    order = ['.notdef'] + [f'uni{ord(c):04X}' for c in sorted(G)]
    cmap = {ord(c): f'uni{ord(c):04X}' for c in G}
    glyph_objs, metrics = {}, {}
    # .notdef: caja con diagonal
    pen = TTGlyphPen(None)
    for c in contours([[(90,0),(510,0),(510,CAP),(90,CAP),(90,0)],
                       [(90,0),(510,CAP)]], [], stroke_w, 1.0, 0):
        pen.moveTo(c[0])
        for p in c[1:]:
            pen.lineTo(p)
        pen.closePath()
    glyph_objs['.notdef'] = pen.glyph()
    metrics['.notdef'] = (600, 90)
    widen = (stroke_w - 82) * 0.45
    for ch, (adv, strokes, dots) in G.items():
        name = f'uni{ord(ch):04X}'
        if cfg.get('mono'):
            # avance fijo 600; escalar para caber en 520 y centrar
            fit = min(1.0, 520 / max(adv - 90, 1)) if strokes or dots else 1.0
            sx = fit
            dx = (600 - adv * fit) / 2
            adv_out = 600
            if ch == '0':  # cero con punto central, inconfundible
                dots = dots + [(adv/2, 350, 46)]
            if ch in 'il1':
                strokes = strokes + [[(adv/2-130, 0), (adv/2+130, 0)]]
        else:
            sx = cfg['sx']
            dx = widen / 2 - 20
            adv_out = round(adv * sx + widen) - min(48, round(adv*0.14))
            if ch.isdigit():
                adv_out = round(620 * cfg['sx'] + widen) - 30  # tabular
        pen = TTGlyphPen(None)
        for c in contours(strokes, dots, stroke_w, sx, dx):
            pen.moveTo(c[0])
            for p in c[1:]:
                pen.lineTo(p)
            pen.closePath()
        glyph_objs[name] = pen.glyph()
        metrics[name] = (adv_out, 55)
    style = STYLE[weight]
    fb = FontBuilder(UPM, isTTF=True)
    fb.setupGlyphOrder(order)
    fb.setupCharacterMap(cmap)
    fb.setupGlyf(glyph_objs)
    fb.setupHorizontalMetrics(metrics)
    fb.setupHorizontalHeader(ascent=880, descent=-280)
    fb.setupNameTable({
        'familyName': cfg['name'], 'styleName': style,
        'uniqueFontIdentifier': f"EdiT;{cfg['ps']}-{style};1.000",
        'fullName': f"{cfg['name']} {style}",
        'psName': f"{cfg['ps']}-{style}",
        'version': 'Version 1.000',
        'copyright': 'Copyright 2027 The EdiT Project Authors (MauChrys)',
        'trademark': 'EdiT is a trademark of MauChrys',
        'manufacturer': 'EdiT by MauChrys',
        'designer': 'EdiT by MauChrys',
        'description': 'Fuente propia de EdiT, dibujada por codigo desde '
                       'esqueletos originales; sin glifos de Outfit/Inter.',
        'licenseDescription': 'SIL Open Font License 1.1',
        'licenseInfoURL': 'https://openfontlicense.org',
    })
    fb.setupOS2(sTypoAscender=880, sTypoDescender=-280, sTypoLineGap=0,
                usWinAscent=950, usWinDescent=320,
                sCapHeight=CAP, sxHeight=cfg['xh'],
                usWeightClass=weight,
                fsSelection=0x20 if weight >= 700 else (0x40 if weight == 400 else 0))
    fb.setupPost(isFixedPitch=1 if cfg.get('mono') else 0)
    fb.font['head'].unitsPerEm = UPM
    fb.font['head'].macStyle = 1 if weight >= 700 else 0
    base = os.path.join(outdir, f"{cfg['ps']}-{style}")
    fb.save(base + '.ttf')
    fb.font.flavor = 'woff2'
    fb.save(base + '.woff2')
    return base

def main():
    outdir = os.path.dirname(os.path.abspath(__file__))
    for fam_key, cfg in FAMILIES.items():
        for weight, sw in cfg['weights'].items():
            base = build(fam_key, cfg, weight, sw, outdir)
            print(base + '.ttf', os.path.getsize(base + '.ttf'),
                  'woff2', os.path.getsize(base + '.woff2'))

if __name__ == '__main__':
    main()

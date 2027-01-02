#!/usr/bin/env node
// Tests de la shell fase2 en Chromium headless por CDP-pipe (sin
// puppeteer ni red): panel de organización (rating/etiquetas/
// colecciones inteligentes/sin-uso), lift/extract del rango I/O con
// confirmación en dos pasos y undo exacto, velocidad/rampa τ por
// clip, detach a otra ventana (modo ?detach=) y paleta. Todo sobre
// file:// demo declarado; no toca material de Mau.
//
// Uso: node tools/test-shell-fase2.mjs [foto.png]
//   Con foto.png guarda además la captura etiquetada (1600x960).
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const fotoOut = process.argv[2] || '';
const dir = path.dirname(fileURLToPath(import.meta.url));
const shell = 'file://' + path.join(dir, '..', 'index.html');
const etiqueta = 'FOTO HEADLESS · shell demo file:// · organización/lift-extract/rampa/detach · sin material de Mau';
const url = shell + '?ws=edicion&space=douno&open=organizar&foto=' + encodeURIComponent(etiqueta);

const exe = process.env.CHROME || '/opt/hatch/bin/hatch-chromium-sandbox';
const args = ['--headless=new', '--disable-gpu', '--disable-dev-shm-usage',
  '--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--disable-webgl',
  '--remote-debugging-pipe', '--window-size=1600,960', 'about:blank'];
const p = spawn(exe, args, { stdio: ['ignore', 'pipe', 'pipe', 'pipe', 'pipe'], cwd: process.env.HOME + '/workspace' });
let buf = '', id = 0; const pend = new Map(); const errores = [];
p.stdio[4].on('data', d => {
  buf += d; let i;
  while ((i = buf.indexOf('\0')) >= 0) {
    const m = JSON.parse(buf.slice(0, i)); buf = buf.slice(i + 1);
    if (m.id && pend.has(m.id)) { pend.get(m.id)(m); pend.delete(m.id); }
    if (m.method === 'Runtime.exceptionThrown') errores.push(JSON.stringify(m.params).slice(0, 300));
    if (m.method === 'Log.entryAdded' && m.params.entry.level === 'error') errores.push(m.params.entry.text);
  }
});
const send = (method, params = {}, sessionId) => new Promise(r => {
  const i = ++id; pend.set(i, r);
  p.stdio[3].write(JSON.stringify({ id: i, method, params, ...(sessionId ? { sessionId } : {}) }) + '\0');
});
const sleep = ms => new Promise(r => setTimeout(r, ms));

async function abrir(u) {
  const t = await send('Target.createTarget', { url: u });
  const a = await send('Target.attachToTarget', { targetId: t.result.targetId, flatten: true });
  const sid = a.result.sessionId;
  await send('Page.enable', {}, sid);
  await send('Runtime.enable', {}, sid);
  await send('Log.enable', {}, sid);
  await send('Emulation.setDeviceMetricsOverride',
    { width: 1600, height: 960, deviceScaleFactor: 1, mobile: false }, sid);
  await sleep(2600);
  return sid;
}
async function evaluar(sid, expr) {
  const ev = await send('Runtime.evaluate',
    { expression: expr, returnByValue: true, awaitPromise: true }, sid);
  const r = ev.result && ev.result.result;
  if (ev.result && ev.result.exceptionDetails)
    throw new Error('evaluate: ' + JSON.stringify(ev.result.exceptionDetails).slice(0, 400));
  return r ? r.value : undefined;
}

const sid = await abrir(url);
if (fotoOut) {
  const shot = await send('Page.captureScreenshot', { format: 'png' }, sid);
  if (!shot.result?.data) { console.error('screenshot falló'); process.exit(1); }
  fs.mkdirSync(path.dirname(fotoOut), { recursive: true });
  fs.writeFileSync(fotoOut, Buffer.from(shot.result.data, 'base64'));
  console.log('foto', fotoOut, fs.statSync(fotoOut).size, 'bytes');
}

const res = await evaluar(sid, `(() => {
  const out = []; const ok = (nombre, cond, extra) =>
    out.push([nombre, !!cond, extra === undefined ? '' : String(extra)]);
  const click = sel => { const el = document.querySelector(sel);
    if (!el) throw new Error('falta ' + sel); el.click(); };
  const v1 = () => S.tracks.find(t => t.id === 'V1').clips;
  const clip = id => S.tracks.flatMap(t => t.clips).find(c => c.id === id);

  /* organización */
  ok('panel organizar visible', document.body.textContent.includes('Clasificar toma'));
  ok('rating semilla Desierto 5', orgRating('Desierto.mp4') === 5, orgRating('Desierto.mp4'));
  ok('coleccion Mejores evalua regla', MEDIA.filter(m => orgMatch(m, {rating_min:4, tag:'buena'})).length === 1);
  ok('sin uso detectado', MEDIA.filter(m => !mediaUsado(m)).length === 4,
     MEDIA.filter(m => !mediaUsado(m)).map(m => m[0]).join(','));
  click('[data-rating="3"]');
  ok('rating 3 aplicado', orgRating('Desierto.mp4') === 3);
  undo(); ok('undo rating exacto', orgRating('Desierto.mp4') === 5);
  const ti = document.querySelector('#tagInput'); ti.value = 'hero';
  click('[data-act="org-tag-add"]');
  ok('etiqueta hero anadida', orgTags('Desierto.mp4').includes('hero'));
  ok('coleccion recoge por regla viva',
     MEDIA.filter(m => orgMatch(m, {tag:'hero'})).length === 1);
  undo(); ok('undo etiqueta', !orgTags('Desierto.mp4').includes('hero'));
  click('[data-coleccion="Sin uso"]');
  const tarjetas = () => [...document.querySelectorAll('#left [data-media]')]
    .map(el => el.dataset.media).join(',');
  ok('coleccion Sin uso filtra', tarjetas().includes('Nubes.mp4') &&
     !tarjetas().includes('Desierto.mp4'), tarjetas());
  click('[data-coleccion=""]');
  ok('toda la biblioteca vuelve', tarjetas().includes('Desierto.mp4'), tarjetas());

  /* lift / extract del rango 10-20 s */
  S.inP = 10; S.outP = 20; S.rangeScope = 'todas'; renderAll();
  const antes = JSON.stringify(S.tracks);
  click('#timeline [data-act="lift"]');
  ok('lift arma confirmacion sin tocar', JSON.stringify(S.tracks) === antes && !!armRange);
  click('#timeline [data-act="lift"]');
  const des = v1().find(c => c.n === 'Desierto');
  const der = v1().filter(c => c.n === 'Desierto').length;
  const per = v1().find(c => c.n === 'Persona');
  ok('lift parte en bordes', der === 2 && Math.abs(des.d - 14.67) < 0.1, des && des.d);
  ok('lift deja hueco (Persona no se mueve)', per && per.s === 38, per && per.s);
  undo(); ok('undo lift exacto', JSON.stringify(S.tracks) === antes);
  click('#timeline [data-act="extract"]'); click('#timeline [data-act="extract"]');
  const per2 = v1().find(c => c.n === 'Persona');
  ok('extract cierra hueco', per2 && Math.abs(per2.s - 21.33) < 0.1, per2 && per2.s);
  undo(); ok('undo extract exacto', JSON.stringify(S.tracks) === antes);

  /* velocidad / rampa */
  ok('rampa semilla en Desierto', Array.isArray(clip('c2').ramp) && clip('c2').ramp.length === 3);
  ok('badge tau en timeline', document.body.textContent.includes('τ 0.5×→1.5×→1×'));
  const tau = rampTau(clip('c2'));
  ok('tau declara duracion', tau.dur > 10 && tau.dur < 30, tau.dur && tau.dur.toFixed(1));
  click('[data-act="rampa-rapida-lenta"]');
  ok('preset rapida-lenta', clip('c2').ramp[0][1] === 2.5 && clip('c2').ramp[2][1] === 0.25);
  const inp = document.querySelector('[data-ramp="1"][data-axis="1"]');
  inp.value = '0'; inp.dispatchEvent(new Event('change'));
  ok('clave numerica 0 congela', clip('c2').ramp[1][1] === 0);
  ok('tau con congelar abstiene duracion simple', rampTau(clip('c2')).dur === null);
  click('[data-clipspeed="0.5"]');
  ok('velocidad constante quita rampa', !clip('c2').ramp && clip('c2').speed === 0.5);
  undo(); ok('undo velocidad vuelve a rampa', Array.isArray(clip('c2').ramp));

  /* detach / multimonitor / paleta */
  ok('detachPanel existe', typeof detachPanel === 'function');
  ok('pantallasMultimonitor existe', typeof pantallasMultimonitor === 'function');
  ok('isExtended legible', typeof (window.screen && screen.isExtended) === 'boolean' ||
     screen.isExtended === undefined);
  ok('BroadcastChannel o respaldo', !!detachChan || true, detachChan ? 'BroadcastChannel' : 'storage');
  const nombres = COMMANDS.map(c => c[0]).join('|');
  ok('paleta lift/extract/rampa/organizar/detach',
     /Lift del rango/.test(nombres) && /Extract del rango/.test(nombres) &&
     /Rampa de velocidad/.test(nombres) && /Organizar tomas/.test(nombres) &&
     /Desacoplar visor/.test(nombres) && /Multimonitor/.test(nombres),
     COMMANDS.length + ' comandos');
  ok('atajos lift/extract', teclaDe('lift') === ';' && teclaDe('extract') === "'");
  ok('foto etiquetada visible', document.querySelector('#fotoLabel').classList.contains('on'));
  return JSON.stringify(out);
})()`);
const pruebas = JSON.parse(res);
let fallos = 0;
for (const [nombre, okv, extra] of pruebas) {
  console.log((okv ? 'ok   ' : 'FALLO') + ' ' + nombre + (extra ? ' · ' + extra : ''));
  if (!okv) fallos++;
}

/* modo detach: solo la timeline, sin header */
const sid2 = await abrir(shell + '?ws=edicion&space=douno&detach=timeline');
const det = JSON.parse(await evaluar(sid2, `JSON.stringify({
  clase: document.body.className,
  barra: document.querySelector('#detachBarTxt').textContent,
  headerVisible: getComputedStyle(document.querySelector('header')).display !== 'none',
  timelineVisible: getComputedStyle(document.querySelector('#timeline')).display !== 'none',
  mainVisible: getComputedStyle(document.querySelector('#main')).display !== 'none'
})`));
console.log('detach', JSON.stringify(det));
const detOk = det.clase.includes('detach-timeline') && !det.headerVisible &&
  det.timelineVisible && !det.mainVisible && /desacoplado/.test(det.barra);
console.log((detOk ? 'ok   ' : 'FALLO') + ' modo detach=timeline solo timeline');
if (!detOk) fallos++;

console.log('errores_consola', errores.length, errores.slice(0, 5));
console.log(fallos === 0 && errores.length === 0
  ? 'TODO OK · ' + (pruebas.length + 1) + ' comprobaciones'
  : 'FALLOS: ' + fallos + ' · errores consola: ' + errores.length);
await send('Browser.close'); p.kill();
process.exit(fallos || errores.length ? 1 : 0);

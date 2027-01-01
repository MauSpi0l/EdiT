#!/usr/bin/env node
// Fotos reales de la shell con Chromium headless por CDP-pipe.
// Sin puppeteer ni red: spawn del sandbox de Hatch (o $CHROME) con
// --remote-debugging-pipe y flags software (SwiftShader, sin GPU/WebGL
// de hardware). El sandbox no tiene red: sirve file://; para foto con
// frame real del puente hace falta que el sandbox alcance 127.0.0.1 —
// si no, la insignia declara visor demo CSS y la foto lo muestra.
//
// Uso: node tools/fotos-cdp.mjs <url> <salida.png> [ancho] [alto] [espera_ms]
import { spawn } from 'node:child_process';
import fs from 'node:fs';

const [url, out, w = '1600', h = '960', espera = '3500'] = process.argv.slice(2);
if (!url || !out) { console.error('uso: fotos-cdp.mjs <url> <salida.png> [ancho] [alto] [espera_ms]'); process.exit(2); }
const exe = process.env.CHROME || '/opt/hatch/bin/hatch-chromium-sandbox';
const args = ['--headless=new', '--disable-gpu', '--disable-dev-shm-usage',
  '--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--disable-webgl',
  '--remote-debugging-pipe', `--window-size=${w},${h}`, 'about:blank'];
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
const t = await send('Target.createTarget', { url });
const a = await send('Target.attachToTarget', { targetId: t.result.targetId, flatten: true });
const sid = a.result.sessionId;
await send('Page.enable', {}, sid);
await send('Runtime.enable', {}, sid);
await send('Log.enable', {}, sid);
await send('Emulation.setDeviceMetricsOverride',
  { width: +w, height: +h, deviceScaleFactor: 1, mobile: +w < 720 }, sid);
await sleep(+espera);
const ev = await send('Runtime.evaluate', {
  expression: `JSON.stringify({titulo:document.title,insignia:(document.querySelector('#realBadge')||{}).textContent||null,frameVisible:!!(document.querySelector('#realFrame')&&!document.querySelector('#realFrame').hidden),pie:(document.querySelector('#footEngine')||{}).textContent||null})`,
  returnByValue: true,
}, sid);
console.log('estado', ev.result?.result?.value || JSON.stringify(ev).slice(0, 300));
const shot = await send('Page.captureScreenshot', { format: 'png' }, sid);
if (!shot.result?.data) { console.error('screenshot falló', JSON.stringify(shot).slice(0, 300)); process.exit(1); }
fs.writeFileSync(out, Buffer.from(shot.result.data, 'base64'));
console.log('foto', out, fs.statSync(out).size, 'bytes');
console.log('errores_consola', errores.length, errores.slice(0, 5));
await send('Browser.close'); p.kill();
process.exit(errores.length ? 3 : 0);

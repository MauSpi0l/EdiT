'use strict';
// Exercise the actual browser helper, without inventing physical evidence.
// The surrounding native-session script is parsed but not executed.
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path');
const source=fs.readFileSync(path.join(__dirname,'../native-session/app.js'),'utf8');
new Function(source);
const start=source.indexOf('const liveScope='),end=source.indexOf('async function playHdrAsync()',start);
assert.ok(start>=0&&end>start);
const nodes=new Map();let draws=0,raster=null;
const context={clearRect(){},createImageData(w,h){return {data:new Uint8ClampedArray(w*h*4)};},putImageData(im){draws++;raster=im.data.slice();}};
const $=id=>{if(!nodes.has(id))nodes.set(id,{open:true,value:'wave',textContent:'',getContext:()=>context});return nodes.get(id);};
const run=new Function('$','sampleAt','assert',source.slice(start,end)+`
resetAvInstruments();
const packed=3*2**30+512+(512<<10)+(512<<20);
const full_histogram=Array(256).fill(0);full_histogram[123]=8294400;
const s={ready:true,draft:false,frame:5,width:64,height:36,words:Array(2304).fill(packed),full_histogram,full_pixels:8294400,full_max_nits:1000};
acceptLiveHdrScope(s,4);assert.equal(liveScope.sample,null);
acceptLiveHdrScope({...s,draft:true},5);assert.equal(liveScope.sample,null);
acceptLiveHdrScope({...s,words:Array(2304).fill(0)},5);assert.equal(liveScope.sample,null);
acceptLiveHdrScope(s,5);assert.equal(liveScope.last,5);
acceptLiveHdrScope({...s,frame:4},5);assert.equal(liveScope.last,5);
for(const m of ['wave','hist','parade','vector']){$('liveHdrScopeMode').value=m;drawLiveHdrScope();}
assert.match($('liveHdrScopeStatus').textContent,/8294400 píxeles/);
$('liveHdrInstruments').open=false;drawLiveHdrScope();
const b={start:0,audio:{length:9600},loudness:[{end_frame:4800,momentary:null,short_term:null,integrated:null},{end_frame:9600,momentary:-23,short_term:null,integrated:-23}]};
showLiveLufs(b,4799,0);assert.equal(b.loudnessShown,undefined);
showLiveLufs(b,4800,0);assert.equal(b.loudnessShown,4800);
showLiveLufs(b,9599,0);assert.equal(b.loudnessShown,4800);
showLiveLufs(b,9600,0);assert.equal(b.loudnessShown,9600);
assert.match($('liveLufs').textContent,/M -23.0/);
resetAvInstruments();assert.equal(liveScope.last,-1);
`);
run($,f=>f*1600,assert);assert.equal(draws,5);assert.equal(raster.length,128*96*4);
console.log('PASS native-session committed scope identity, raster reuse and logical cursor gate; not physical playback');

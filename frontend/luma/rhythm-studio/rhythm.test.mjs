import test from 'node:test';
import assert from 'node:assert/strict';
import {analyzeRhythm,planRhythm} from './rhythm.mjs';

const rate=8000;
function impulses(times,seconds=8){
 const x=new Float32Array(rate*seconds);
 for(const t of times)for(let i=0;i<100&&Math.round(t*rate)+i<x.length;i++)x[Math.round(t*rate)+i]=.8*Math.sin(i*1.1);
 return x;
}
test('120 BPM impulses, bounded deterministic segments',()=>{
 const pcm=impulses(Array.from({length:15},(_,i)=>(i+1)*.5));
 const a=analyzeRhythm([pcm],rate);
 assert.equal(a.beats.length,15);assert.ok(Math.abs(a.bpm-120)<6);
 const p=planRhythm(a,{mediaCount:3,density:2});
 assert.deepEqual(p,planRhythm(a,{mediaCount:3,density:2}));
 assert.equal(p[0].frame,0);assert.equal(p.at(-1).endFrame,240);
 for(const [i,c] of p.entries()){
  assert.ok(c.endFrame>c.frame);assert.ok(c.frames<=(c.endFrame-c.frame)/2);
  assert.ok(c.source>=0&&c.source<3);
  if(i)assert.equal(p[i-1].endFrame,c.frame);
 }
});
test('silence produces no detected attacks or fabricated rhythmic cuts',()=>{
 const a=analyzeRhythm([new Float32Array(rate)],rate);
 assert.equal(a.beats.length,0);assert.equal(a.bpm,null);
 const p=planRhythm(a,{mediaCount:1});
 assert.equal(p.length,1);assert.equal(p[0].transition,'cut');
});
test('opposite phase stereo does not cancel detected energy',()=>{
 const pcm=impulses(Array.from({length:15},(_,i)=>(i+1)*.5));
 const a=analyzeRhythm([pcm,Float32Array.from(pcm,x=>-x)],rate);
 assert.equal(a.beats.length,15);assert.ok(Math.abs(a.bpm-120)<6);
});
test('explicit tempo change triggers a bounded adaptive transition',()=>{
 const beats=Array.from({length:12},(_,i)=>({time:i<6?(i+1)*.5:3+(i-5)*.3,accent:1,energy:.3,period:i<6?.5:.3,bpm:i<6?120:200}));
 const a={duration:6,beats};const p=planRhythm(a,{mediaCount:2,density:2});
 assert.ok(p.some(c=>c.transition==='wipe'&&c.reason==='cambio de pulso estimado'));
 assert.ok(p.every(c=>c.frames<=(c.endFrame-c.frame)/2));
 assert.ok(planRhythm(a,{mediaCount:2,mode:'cut'}).every(c=>c.frames===0));
});
test('rejects non-finite PCM, invalid fps and invalid media counts',()=>{
 assert.throws(()=>analyzeRhythm([Float32Array.of(NaN,0)],rate));
 const a=analyzeRhythm([new Float32Array(rate)],rate);
 assert.throws(()=>planRhythm(a,{mediaCount:0}));
 assert.throws(()=>planRhythm(a,{mediaCount:1,fps:0}));
});

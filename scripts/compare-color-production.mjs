// Compare paired, operator-recorded experiments. No simulated competitor.
import fs from 'node:fs';
import assert from 'node:assert/strict';
const path=process.argv[2];
if(!path)throw Error('Usage: node scripts/compare-color-production.mjs <paired-evidence.json>');
const rows=JSON.parse(fs.readFileSync(path,'utf8'));
assert(Array.isArray(rows)&&rows.length>=3&&rows.length<=256,'at least three paired repetitions');
const metrics=['seconds','manual_actions','de00_mean','de00_p95','temporal_ev_rms','export_de00_mean'];
const keys=new Set();
const finite=(n)=>typeof n==='number'&&Number.isFinite(n)&&n>=0;
for(const r of rows){
 assert(typeof r.task==='string'&&r.task.length>0&&typeof r.operator==='string'&&r.operator.length>0);
 for(const k of ['source_sha256','reference_sha256','settings_sha256'])assert(/^[a-f0-9]{64}$/.test(r[k]),k);
 assert(Number.isInteger(r.repeat)&&r.repeat>=1&&r.repeat<=100);
 const key=JSON.stringify([r.task,r.operator,r.source_sha256,r.reference_sha256,r.settings_sha256,r.repeat]);assert(!keys.has(key),'duplicate pair');keys.add(key);
 for(const k of ['edit','resolve']){const p=r[k];assert(typeof p.version==='string'&&p.version.length>0&&/^[a-f0-9]{64}$/.test(p.output_sha256),'version/output identity');assert(metrics.every(m=>finite(p[m])),'missing metric');assert(p.seconds>0&&Number.isInteger(p.manual_actions));}
}
const median=a=>{a=[...a].sort((x,y)=>x-y);const m=Math.floor(a.length/2);return a.length%2?a[m]:(a[m-1]+a[m])/2};
const out=[];
for(const task of new Set(rows.map(r=>r.task))){
 const group=rows.filter(r=>r.task===task);assert(group.length>=3,'three pairs per task');
 const metricsOut=Object.fromEntries(metrics.map(m=>{const d=group.map(r=>r.edit[m]-r.resolve[m]);return [m,{edit_median:median(group.map(r=>r.edit[m])),resolve_median:median(group.map(r=>r.resolve[m])),paired_median_delta:median(d),edit_lower:d.filter(x=>x<0).length,ties:d.filter(x=>x===0).length,resolve_lower:d.filter(x=>x>0).length}]}));
 out.push({task,pairs:group.length,metrics:metricsOut});
}
console.log(JSON.stringify({scope:'descriptive paired measurements supplied by operators; no superiority certification or inferential statistics',tasks:out},null,2));

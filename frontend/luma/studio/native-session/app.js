'use strict';
const $=id=>document.getElementById(id);const token=location.hash.slice(1);
history.replaceState(null,'',location.pathname);let state=null,prepared=null,busy=false,closed=false,formEpoch=0,playing=false,playEpoch=0,playAbort=null,audioContext=null,audioNodes=new Set(),selectedMix=null,mixEpoch=0,acousticAdvice=null;
const say=s=>{$('status').textContent=s};
async function rpc(value,binary=false,signal=undefined){const r=await fetch('/rpc',{method:'POST',headers:{'Content-Type':'application/json','X-Luma-Token':token},body:JSON.stringify(value),cache:'no-store',credentials:'omit',signal});if(!r.ok){let detail=await r.text();try{detail=JSON.parse(detail).error}catch{}throw Error(detail||r.statusText)}return binary?r.arrayBuffer():r.json()}
function invalidate(){formEpoch++;prepared=null;$('commit').disabled=true;acousticAdvice=null;$('applyAudio').disabled=true}
function selected(){return state?.tracks.flatMap(t=>t.items.map(i=>({...i,track:t.id,role:t.role}))).find(i=>i.id===$('clip').value)}
function select(id){$('clip').value=id;const i=selected();if(i){$('track').value=i.track;$('start').value=i.start;$('end').value=i.end}invalidate();document.querySelectorAll('.clip').forEach(b=>b.classList.toggle('selected',b.dataset.id===id))}
function option(value,text){const o=document.createElement('option');o.value=value;o.textContent=text;return o}
function draw(){const old=$('clip').value,scope=$('analysisTrack').value;$('analysisTrack').replaceChildren(option('','Mezcla completa'));for(const t of state.tracks){if(t.role==='dialogue'||t.role==='music')$('analysisTrack').append(option(t.id,t.id+' · '+t.role))}if([...$('analysisTrack').options].some(o=>o.value===scope))$('analysisTrack').value=scope;$('clip').replaceChildren();$('track').replaceChildren();$('tracks').replaceChildren();$('revision').textContent='REV '+state.status.revision+' · '+state.status.document_sha256.slice(0,12);$('frame').max=state.frames-1;$('frame').value=Math.min(state.frames-1,Number($('frame').value)||0);$('time').textContent=state.frames+' frames';$('seek').max=state.frames-1;
 for(const t of state.tracks){if(t.role==='video')$('track').append(option(t.id,t.id));const row=document.createElement('div');row.className='track';const label=document.createElement('label');label.textContent=t.id+' · '+t.role;const rail=document.createElement('div');rail.className='rail';for(const i of t.items){if(t.role==='video')$('clip').append(option(i.id,i.name+' · '+i.id));const b=document.createElement('button');b.className='clip';b.dataset.id=i.id;b.dataset.role=t.role;b.style.left=(100*i.start/state.frames)+'%';b.style.width=(100*(i.end-i.start)/state.frames)+'%';b.textContent=i.name+(i.locked?' 🔒':'');b.title=i.id+' '+i.start+'–'+i.end;b.disabled=t.role!=='video';b.onclick=()=>select(i.id);rail.append(b)}const playhead=document.createElement('i');playhead.className='playhead-native';rail.append(playhead);row.append(label,rail);$('tracks').append(row)}
 select(Array.from($('clip').options).some(o=>o.value===old)?old:$('clip').value);$('undo').disabled=!state.status.undo_depth;$('redo').disabled=!state.status.redo_depth;$('rollRight').replaceChildren(...state.tracks.filter(t=>t.role==='video').flatMap(t=>t.items.map(i=>option(i.id,i.name+' · '+i.id))));drawMetrics();drawAssets();setMonitorFrame(Number($('frame').value)||0);}
function setMonitorFrame(f){if(!state)return;f=Math.max(0,Math.min(state.frames-1,Math.round(f)));$('frame').value=f;$('seek').value=f;const tc=[Math.floor(f/108000),Math.floor(f/1800)%60,Math.floor(f/30)%60,f%30];$('timecode').textContent=tc.map(n=>String(n).padStart(2,'0')).join(':');document.querySelectorAll('.playhead-native').forEach(x=>x.style.left=(100*f/state.frames)+'%')}
function drawAssets(){if(!state)return;const q=$('assetSearch').value.toLowerCase(),seen=new Set(),out=$('assetBin');out.replaceChildren();for(const t of state.tracks){for(const i of t.items){if(seen.has(i.source_id))continue;seen.add(i.source_id);if(!i.name.toLowerCase().includes(q))continue;const b=document.createElement('button');b.className='native-asset';const tag=document.createElement('small');tag.textContent=t.role.toUpperCase();const name=document.createElement('span');name.textContent=i.name;b.append(tag,name);b.onclick=()=>{if(playing)stopPlayback();invalidate();setMonitorFrame(i.start);if(t.role==='video')select(i.id)};out.append(b)}}$('assetCount').textContent=seen.size+' fuentes'}
$('assetSearch').oninput=drawAssets;
const workspaces={edit:['editWs','editControls'],audio:['audioWs','audioControls'],automation:['automationWs','automationControls'],diagnostics:['diagnosticsWs','diagnosticsControls']};
function workspace(mode){for(const [key,[button,panel]] of Object.entries(workspaces)){const active=key===mode;$(panel).hidden=!active;$(button).classList.toggle('active',active);$(button).setAttribute('aria-pressed',String(active))}if(mode==='diagnostics')drawMetrics()}
for(const [key,[button]] of Object.entries(workspaces))$(button).onclick=()=>workspace(key);
workspace('edit');
function drawMetrics(){if(!state)return;const items=state.tracks.flatMap(t=>t.items),out=$('projectMetrics');out.replaceChildren();for(const [label,value] of [['Revisión',state.status.revision],['Pistas',state.tracks.length],['Elementos',items.length],['Bloqueados',items.filter(i=>i.locked).length],['Duración',(state.frames/30).toFixed(2)+' s'],['Proveedor',state.preview_provider||'N/D']]){const el=document.createElement('div'),a=document.createElement('small'),b=document.createElement('strong');a.textContent=label;b.textContent=value;el.append(a,b);out.append(el)}}
$('readEngineStats').onclick=()=>work(async()=>{$('engineStats').textContent=JSON.stringify(await rpc({method:'av_stats'}),null,2)});
let agentCatalog=null,agentCalls=[];
const examples={1:[97,98,99],3:['music',.8,.7,.6],4:[0,1,.5],7:[[0,0,0],[255,255,255]],9:{style:'music',events:[{sample:48000,rhythm:1,accent:1,scene:1,motion:0,protection:'unknown',locked:false,overlap:0}]},10:[[.5,0,0,.5],[0,0,1,1]],11:48000,12:[[0,1],[0,0],[2,1],90],13:[[0,1],[0,0],[1,0]]};
function agentSelection(){const id=Number($('agentOperation').value),op=agentCatalog?.operations.find(o=>o.id===id);$('agentFormula').textContent=op?op.formula+' · '+op.owner:'';$('agentArgs').value=op?JSON.stringify(examples[id]??null,null,2):'';$('addAgentCall').disabled=!op||agentCalls.length>=32}
function drawQueue(){$('agentQueue').textContent=agentCalls.length+' operaciones · '+agentCalls.map(c=>c[0]).join(', ');$('runAgent').disabled=!agentCatalog||!agentCalls.length;$('addAgentCall').disabled=!agentCatalog||agentCalls.length>=32}
$('loadCatalog').onclick=()=>work(async()=>{const c=await rpc({method:'agent_discover'});const n=await rpc({method:'agent_negotiate',digest:c.digest,ids:c.operations.map(o=>o.id)});if(!n.capabilities.every(r=>r[1]))throw Error('Catálogo incompatible');agentCatalog=c;agentCalls=[];$('agentOperation').replaceChildren(...c.operations.map(o=>option(o.id,o.id+' · '+o.name)));agentSelection();drawQueue();say('Catálogo nativo verificado · '+c.operations.length+' operaciones')});
$('agentOperation').onchange=agentSelection;
$('addAgentCall').onclick=()=>{try{if(!agentCatalog||agentCalls.length>=32)return;const args=JSON.parse($('agentArgs').value);agentCalls.push([Number($('agentOperation').value),args]);drawQueue()}catch(e){say('JSON inválido: '+e.message)}};
$('clearAgentCalls').onclick=()=>{agentCalls=[];drawQueue();$('agentResult').textContent=''};
$('runAgent').onclick=()=>work(async()=>{if(!agentCatalog||!agentCalls.length)return;const result=await rpc({method:'agent_execute',packet:{digest:agentCatalog.digest,calls:agentCalls}});$('agentResult').textContent=JSON.stringify(result,null,2);say('Lote nativo · '+result.executed+' ejecutadas · '+result.reused+' reutilizadas · '+result.session_hits+' caché · '+(result.errors+result.blocked)+' incidencias')});
function delta(){const v=Number($('editDelta').value);if(!Number.isSafeInteger(v)||Math.abs(v)>54000||v===0)throw Error('Desplazamiento inválido');return v}
$('editDelta').oninput=invalidate;$('rollRight').onchange=invalidate;
for(const name of ['slip','slide','ripple'])$(name).onclick=()=>work(()=>preview({op:name+'_video',id:clip(),delta_frames:delta()}));
$('roll').onclick=()=>work(()=>preview({op:'roll_video',left:clip(),right:$('rollRight').value,delta_frames:delta()}));
$('seek').oninput=()=>{if(playing)stopPlayback();invalidate();setMonitorFrame(Number($('seek').value))};
document.addEventListener('keydown',e=>{if(closed||!state||e.target.matches('input,select,button,textarea'))return;if(e.code==='Space'){e.preventDefault();if(playing)$('pause').click();else $('playAv').click()}else if(e.key==='ArrowLeft'||e.key==='ArrowRight'){e.preventDefault();if(playing)stopPlayback();invalidate();setMonitorFrame(Number($('frame').value)+(e.key==='ArrowLeft'?-1:1))}else if((e.ctrlKey||e.metaKey)&&e.key.toLowerCase()==='k'){e.preventDefault();if(!playing)$('split').click()}});
function resize(id,property,target,sign,min,max){const el=$(id),parent=$(target),axis=id==='bottomSplit'?'clientY':'clientX';let drag=null;function apply(n){parent.style.setProperty(property,Math.max(min,Math.min(max,n))+'px')}function current(){return parseFloat(getComputedStyle(parent).getPropertyValue(property))||min}el.addEventListener('pointerdown',e=>{if(e.button!==0)return;let n=id==='bottomSplit'?$('upper').getBoundingClientRect().height:current();drag={at:e[axis],size:n};el.setPointerCapture(e.pointerId)});el.addEventListener('pointermove',e=>{if(drag)apply(drag.size+(e[axis]-drag.at)*sign)});for(const event of ['pointerup','pointercancel','lostpointercapture'])el.addEventListener(event,()=>drag=null);el.addEventListener('keydown',e=>{if(!['ArrowLeft','ArrowRight','ArrowUp','ArrowDown'].includes(e.key))return;e.preventDefault();apply((id==='bottomSplit'?$('upper').getBoundingClientRect().height:current())+(['ArrowLeft','ArrowUp'].includes(e.key)?-12:12)*sign)})}
resize('leftSplit','--left','upper',1,160,380);resize('rightSplit','--right','upper',-1,240,420);resize('bottomSplit','--upper','workspace',1,190,620);

async function refresh(){state=await rpc({method:'view'});invalidate();draw();say('Journal conectado · revisión '+state.status.revision+' · '+(state.preview_provider==='verified_h264_proxy_d3d11va'?'Proxy H.264 · D3D11VA (experimental)':state.preview_provider==='verified_h264_proxy'?'Proxy H.264':'Original'))}
async function work(fn){if(busy||closed||playing)return;busy=true;try{await fn()}catch(e){invalidate();say(e.message)}finally{busy=false}}
function integer(id){const n=Number($(id).value);if(!Number.isSafeInteger(n)||n<0)throw Error('Fotograma inválido');return n}
function req(change){return {expected_revision:state.status.revision,request_id:crypto.randomUUID(),change}}
async function preview(op){const epoch=formEpoch,request=req({action:'edit',ops:[op]});const result=await rpc({method:'preview',request});if(epoch!==formEpoch){say('Controles modificados; vuelve a validar.');return}prepared=request;$('receipt').textContent=JSON.stringify(result,null,2);$('commit').disabled=false;say('Edición validada; aún no aplicada')}
function clip(){const i=selected();if(!i||i.locked)throw Error('Selecciona un clip desbloqueado');return i.id}
$('reload').onclick=()=>work(refresh);$('clip').onchange=()=>select($('clip').value);for(const id of ['track','start','end','frame'])$(id).oninput=()=>{if(playing)stopPlayback();invalidate();if(id==='frame'&&state&&$('frame').value!==''){const n=Number($('frame').value);if(Number.isSafeInteger(n)&&n>=0&&n<state.frames){$('seek').value=n;$('timecode').textContent=[Math.floor(n/108000),Math.floor(n/1800)%60,Math.floor(n/30)%60,n%30].map(x=>String(x).padStart(2,'0')).join(':');document.querySelectorAll('.playhead-native').forEach(x=>x.style.left=(100*n/state.frames)+'%')}}};
$('move').onclick=()=>work(()=>preview({op:'move_video',id:clip(),track:$('track').value,start_frame:integer('start')}));
$('trim').onclick=()=>work(()=>preview({op:'trim_video',id:clip(),start_frame:integer('start'),end_frame:integer('end')}));
$('split').onclick=()=>work(()=>preview({op:'split_video',id:clip(),at_frame:integer('frame'),new_id:'v:'+crypto.randomUUID()}));
$('addTrack').onclick=()=>work(()=>preview({op:'add_video_track',id:'V-'+crypto.randomUUID()}));
$('commit').onclick=()=>work(async()=>{if(!prepared)return;const request=prepared;invalidate();const r=await rpc({method:'commit',request});$('receipt').textContent=JSON.stringify(r,null,2);await refresh()});
for(const action of ['undo','redo'])$(action).onclick=()=>work(async()=>{const r=await rpc({method:'commit',request:req({action})});$('receipt').textContent=JSON.stringify(r,null,2);await refresh()});
function ppm(buffer){const a=new Uint8Array(buffer);let p=0;function word(){while(p<a.length&&a[p]<=32)p++;let s=p;while(p<a.length&&a[p]>32)p++;return new TextDecoder().decode(a.subarray(s,p))}const magic=word(),w=Number(word()),h=Number(word()),max=word();p++;if(magic!=='P6'||max!=='255'||!Number.isInteger(w)||!Number.isInteger(h)||w<1||h<1||w>480||h>480||a.length-p!==w*h*3)throw Error('Cuadro PPM inválido');const c=$('proof');c.width=w;c.height=h;const ctx=c.getContext('2d'),im=ctx.createImageData(w,h);for(let i=0,j=p;i<im.data.length;i+=4,j+=3){im.data[i]=a[j];im.data[i+1]=a[j+1];im.data[i+2]=a[j+2];im.data[i+3]=255}ctx.putImageData(im,0,0)}
function batchDecode(buffer,first,count){const d=new DataView(buffer);if(d.byteLength<32||d.getUint32(0,false)!==0x4c4d4231)throw Error('Formato de lote inválido');const w=d.getUint32(4,true),h=d.getUint32(8,true),n=d.getUint32(12,true),at=d.getBigUint64(16,true);if(w<1||h<1||w>480||h>480||n!==count||at!==BigInt(first)||buffer.byteLength!==32+w*h*3*n)throw Error('Geometría de lote inválida');return {w,h,n,hits:d.getUint32(24,true),opens:d.getUint32(28,true),pixels:new Uint8Array(buffer,32)}}
function paintBatch(b,i){const c=$('proof');if(c.width!==b.w||c.height!==b.h){c.width=b.w;c.height=b.h}const ctx=c.getContext('2d'),im=ctx.createImageData(b.w,b.h);for(let p=0,j=i*b.w*b.h*3;p<im.data.length;p+=4,j+=3){im.data[p]=b.pixels[j];im.data[p+1]=b.pixels[j+1];im.data[p+2]=b.pixels[j+2];im.data[p+3]=255}ctx.putImageData(im,0,0)}
function stopPlayback(){playEpoch++;for(const n of audioNodes){try{n.stop()}catch{}}audioNodes.clear();if(audioContext){audioContext.close().catch(()=>{});audioContext=null}$('playAv').disabled=false;playAbort?.abort();playAbort=null;playing=false;$('play').disabled=false;$('pause').disabled=true}
const delay=ms=>new Promise(resolve=>setTimeout(resolve,ms));
async function play(){if(playing||busy||closed||!state)return;playing=true;const epoch=++playEpoch;$('play').disabled=true;$('playAv').disabled=true;$('pause').disabled=false;invalidate();
 let frame=integer('frame'),stamp=state.status,alive=()=>playing&&epoch===playEpoch&&!document.hidden;
 const active=()=>epoch===playEpoch;const controller=new AbortController();playAbort=controller;
 const fetchBatch=(first)=>{const count=Math.min(8,state.frames-first);return rpc({method:'preview_batch',revision:stamp.revision,document_sha256:stamp.document_sha256,start:first,count},true,controller.signal).then(buffer=>({b:batchDecode(buffer,first,count)})).catch(error=>({error}))};
 let pending=frame<state.frames?fetchBatch(frame):null;
 try{
  while(alive()&&pending){
   say('Preparando cuadros desde '+frame);const result=await pending;if(!alive())break;if(result.error)throw result.error;
   const b=result.b,count=b.n,anchor=performance.now(),next=frame+count;
   // One lookahead only: never queue more than current display + one next batch.
   pending=next<state.frames?fetchBatch(next):null;
   for(let i=0;i<count&&alive();i++){await delay(Math.max(0,anchor+i*1000/30-performance.now()));if(!alive())break;paintBatch(b,i);setMonitorFrame(frame+i);say('Monitor · '+(frame+i)+' · caché '+b.hits+'/'+count+' · sin audio');}
   frame=next;
  }
 }catch(e){if(active())say(e.message)}finally{if(active())stopPlayback()}
}
function avDecode(buffer,first,count,ctx){
 const d=new DataView(buffer);if(d.byteLength<32||d.getUint32(0,false)!==0x4c415631)throw Error('Lote A/V inválido');
 const w=d.getUint32(4,true),h=d.getUint32(8,true),n=d.getUint32(12,true);
 if(w<1||h<1||w>480||h>480||n!==count||d.getBigUint64(16,true)!==BigInt(first))throw Error('Geometría A/V inválida');
 const end=32+w*h*3*n,samples=n*1600;if(buffer.byteLength!==end+samples*8)throw Error('Tamaño PCM inválido');
 const audio=ctx.createBuffer(2,samples,48000);let peak=0;
 for(let c=0;c<2;c++){const ch=audio.getChannelData(c);for(let i=0;i<samples;i++){const v=d.getFloat32(end+(i*2+c)*4,true);if(!Number.isFinite(v)||Math.abs(v)>1)throw Error('PCM inválido');ch[i]=v;peak=Math.max(peak,Math.abs(v))}}
 return {w,h,n,pixels:new Uint8Array(buffer,32,end-32),audio,peak};
}
$('mixFile').onchange=async()=>{invalidate();const epoch=++mixEpoch;stopPlayback();selectedMix=null;const f=$('mixFile').files[0];if(!f){$('mixState').textContent='Mezcla neutra';return}try{if(f.size>48000)throw Error('Perfil supera 48 KiB');const stamp=state?.status;if(!stamp)throw Error('Journal no conectado');const v=JSON.parse(await f.text());if(epoch!==mixEpoch)return;if(!v||typeof v!=='object'||Array.isArray(v))throw Error('Perfil inválido');selectedMix={value:v,revision:stamp.revision,digest:stamp.document_sha256};$('mixState').textContent='Perfil seleccionado; validación nativa al reproducir'}catch(e){if(epoch===mixEpoch)$('mixState').textContent='Perfil rechazado: '+e.message+'; vuelve a seleccionar o restablece'}};
$('resetMix').onclick=()=>{invalidate();mixEpoch++;stopPlayback();selectedMix=null;$('mixFile').value='';$('mixState').textContent='Mezcla neutra de monitor'};
function currentMix(){
 const stamp=state.status;if($('mixFile').files.length&&!selectedMix)throw Error('Perfil no validado');if(selectedMix&&(selectedMix.revision!==stamp.revision||selectedMix.digest!==stamp.document_sha256))throw Error('Perfil de mezcla obsoleto: vuelve a seleccionarlo o restablece');return selectedMix?.value||{raw_dialogue:true,master_gain:.65};
}
function acousticKey(){return JSON.stringify([state.status.revision,state.status.document_sha256,integer('frame'),integer('analysisCount'),$('voiceIntent').checked,$('analysisTrack').value,currentMix()])}
for(const id of ['analysisCount','voiceIntent','analysisTrack'])$(id).oninput=()=>{invalidate();$('analysisReport').textContent='Rango o intención cambiaron; vuelve a analizar.'};
$('analyzeAudio').onclick=()=>work(async()=>{
 const key=acousticKey(),stamp=state.status,start=integer('frame'),count=integer('analysisCount'),mix=currentMix(),voice=$('voiceIntent').checked,track=$('analysisTrack').value||null;
 if(count<2||count>900||start+count>state.frames)throw Error('Rango de análisis inválido (2–900 frames dentro de secuencia)');
 const epoch=formEpoch;acousticAdvice=null;$('applyAudio').disabled=true;say('Analizando audio nativo…');$('analysisReport').textContent='Analizando…';
 const a=await rpc({method:'audio_analyze',revision:stamp.revision,document_sha256:stamp.document_sha256,start,count,mix,voice,track});
 if(epoch!==formEpoch||key!==acousticKey()){ $('analysisReport').textContent='Resultado obsoleto; vuelve a analizar.';return}
 const n=v=>Number.isFinite(v)?v.toFixed(2):'N/D',l=a.baseline.loudness,c=a.comparison;
 const lines=[a.diagnostic_track?'Pista aislada: '+a.diagnostic_track:'Mezcla completa','LUFS integrado: '+n(l.integrated_lufs),'RMS: '+n(a.baseline.rms_dbfs)+' dBFS','Pico: '+n(a.baseline.peak_dbfs)+' dBFS','Correlación estéreo: '+n(l.stereo_correlation),'Pérdida mono: '+n(l.mono_fold_loss_db)+' dB','Centroide: '+n(a.baseline.centroid_hz)+' Hz','Bloques sobre compuerta: '+l.relative_gate_blocks+'/'+l.complete_blocks];
 if(c)lines.push('Cambio LUFS: '+n(c.loudness_delta_lu)+' LU','Compensación RMS: '+n(c.rms_matching_gain_db)+' dB','Compensación LUFS: '+n(c.loudness_matching_gain_db)+' dB');
 for(const e of a.baseline.mains_tone.candidates)lines.push('Tono persistente '+e.hz+' Hz · revisión manual, no notch automático');lines.push(...a.rationale,...a.warnings);$('analysisReport').textContent=lines.join('\n');acousticAdvice={key,candidate:a.diagnostic_track?null:a.candidate};$('applyAudio').disabled=!acousticAdvice.candidate;say('Análisis acústico terminado; mezcla sin cambios');
});
$('applyAudio').onclick=()=>work(async()=>{
 if(!acousticAdvice?.candidate||acousticAdvice.key!==acousticKey())throw Error('Propuesta acústica obsoleta');
 const stamp=state.status;selectedMix={value:{...currentMix(),dsp:acousticAdvice.candidate},revision:stamp.revision,digest:stamp.document_sha256};mixEpoch++;invalidate();$('mixState').textContent='DSP propuesto aplicado al monitor (no guardado)';say('DSP aplicado a la mezcla de monitor; journal intacto');
});

async function playAv(){
 if(playing||busy||closed||!state)return;
 const stamp=state.status;let frame=integer('frame');if(frame>=state.frames)throw Error('Fuera de secuencia');
 const mix=currentMix();
 const epoch=++playEpoch,controller=new AbortController(),ctx=new AudioContext({latencyHint:'interactive'});
 audioContext=ctx;playAbort=controller;playing=true;invalidate();$('play').disabled=true;$('playAv').disabled=true;$('pause').disabled=false;
 const alive=()=>playing&&epoch===playEpoch&&!document.hidden,active=()=>epoch===playEpoch;
 let endTime=0,dropped=0,stalls=0,rebufferMs=0,presented=0,firstPaint=null,maxLogicalLatenessMs=0;const timings=[],started=performance.now(),initialFrame=frame;delete $('perf').dataset.metrics;
 const display=(b,i,at,anchor)=>{paintBatch(b,i);setMonitorFrame(at);presented++;if(firstPaint===null)firstPaint=performance.now();maxLogicalLatenessMs=Math.max(maxLogicalLatenessMs,Math.max(0,(ctx.currentTime-anchor-i/30)*1000));};
 const fetchBatch=first=>{const count=Math.min(8,state.frames-first),t=performance.now();return rpc({method:'av_batch',revision:stamp.revision,document_sha256:stamp.document_sha256,start:first,count,mix},true,controller.signal).then(buffer=>({b:avDecode(buffer,first,count,ctx),ms:performance.now()-t})).catch(error=>({error}))};
 try{
  await ctx.resume();if(!alive())return;if(ctx.state!=='running')throw Error('Reloj de audio no disponible');
  let pending=fetchBatch(frame);
  while(alive()&&pending){
   say('Preparando A/V desde '+frame);const result=await pending;if(!alive())break;if(result.error)throw result.error;
   const b=result.b,next=frame+b.n;timings.push(result.ms);if(timings.length>128)timings.shift();const sorted=[...timings].sort((a,b)=>a-b);$('perf').textContent='Preparación '+result.ms.toFixed(1)+' ms · p95 '+sorted[Math.ceil(sorted.length*.95)-1].toFixed(1)+' ms · '+timings.length+' lotes';pending=next<state.frames?fetchBatch(next):null;
   const now=ctx.currentTime;if(endTime&&endTime<now+.015)stalls++;
   const anchor=endTime>=now+.015?endTime:now+.05;if(endTime)rebufferMs+=Math.max(0,anchor-endTime)*1000;endTime=anchor+b.n/30;
   const node=ctx.createBufferSource();node.buffer=b.audio;node.connect(ctx.destination);audioNodes.add(node);node.onended=()=>{audioNodes.delete(node);node.disconnect()};node.start(anchor);
   let shown=-1;
   while(alive()&&ctx.currentTime<endTime){
    if(ctx.state!=='running')throw Error('Reloj de audio suspendido');
    const i=Math.min(b.n-1,Math.floor((ctx.currentTime-anchor)*30));
    if(i>=0&&i>shown){dropped+=Math.max(0,i-shown-1);shown=i;display(b,i,frame+i,anchor);say('A/V · '+(frame+i)+' · pico '+b.peak.toFixed(3)+' · saltos '+dropped+' · pausas '+stalls)}
    if(shown===b.n-1)break;await delay(5);
   }
   if(alive()&&shown<b.n-1){dropped+=Math.max(0,b.n-2-shown);display(b,b.n-1,next-1,anchor);say('A/V · '+(next-1)+' · pico '+b.peak.toFixed(3)+' · saltos '+dropped+' · pausas '+stalls)}
   frame=next;
  }
  while(alive()&&ctx.currentTime<endTime){if(ctx.state!=='running')throw Error('Reloj de audio suspendido');await delay(5)}
  if(alive()&&firstPaint!==null){const elapsed=Math.max(1,performance.now()-firstPaint),metrics={scope:'logical_canvas_updates_not_physical',first_frame_ms:firstPaint-started,elapsed_ms:elapsed,requested_frames:frame-initialFrame,presented_frames:presented,dropped_frames:dropped,rebuffer_events:stalls,rebuffer_ms:rebufferMs,effective_canvas_fps:presented*1000/elapsed,max_logical_lateness_ms:maxLogicalLatenessMs};$('perf').dataset.metrics=JSON.stringify(metrics);$('perf').textContent+=' · '+metrics.effective_canvas_fps.toFixed(1)+' FPS lógicos · '+dropped+' saltos · '+rebufferMs.toFixed(0)+' ms buffer';}
 }catch(e){if(active())say(e.message)}finally{if(active())stopPlayback()}
}
$('playAv').onclick=()=>playAv().catch(e=>{stopPlayback();say(e.message)});

$('play').onclick=()=>{if(!state||closed)return;play().catch(e=>{stopPlayback();say(e.message)})};
$('pause').onclick=()=>{stopPlayback();say('Monitor pausado; el lote en curso puede terminar en el motor')};
document.addEventListener('visibilitychange',()=>{if(document.hidden&&playing)stopPlayback()});

$('show').onclick=()=>work(async()=>{const frame=integer('frame');if(frame>=state.frames)throw Error('Fuera de secuencia');say('Generando cuadro nativo…');ppm(await rpc({method:'proof',revision:state.status.revision,document_sha256:state.status.document_sha256,frame},true));say('Cuadro nativo · '+frame)});
$('close').onclick=()=>work(async()=>{await rpc({method:'close'});closed=true;say('Sesión cerrada');document.querySelectorAll('button,input,select').forEach(x=>x.disabled=true)});
if(!/^[0-9a-f]{64}$/i.test(token)){say('Abre el enlace de sesión impreso por el motor Rust.');document.querySelectorAll('button,input,select').forEach(x=>x.disabled=true)}else work(refresh);

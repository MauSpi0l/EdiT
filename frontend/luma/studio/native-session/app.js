'use strict';
const $=id=>document.getElementById(id);const token=location.hash.slice(1);
history.replaceState(null,'',location.pathname);let state=null,prepared=null,preparedImpact=null,busy=false,closed=false,formEpoch=0,playing=false,playEpoch=0,playAbort=null,audioContext=null,audioNodes=new Set(),selectedMix=null,mixEpoch=0,acousticAdvice=null;
// The server uses absolute floor(frame*48000*den/num). Mirror that integer
// boundary for PCM packet validation and presentation, not rounded per-frame time.
const rate=()=>state?.profile?.fps||{num:30,den:1};
const fps=()=>rate().num/rate().den;
const sampleAt=f=>Number(BigInt(f)*48000n*BigInt(rate().den)/BigInt(rate().num));
const maxFrames=()=>Math.floor(7200*fps());
const frameLabel=f=>{const nominal=Math.round(fps());return [Math.floor(f/(nominal*3600)),Math.floor(f/(nominal*60))%60,Math.floor(f/nominal)%60,f%nominal].map(n=>String(n).padStart(2,'0')).join(':')};
const say=s=>{$('status').textContent=s};
async function rpc(value,binary=false,signal=undefined){const route=['spatial_select','spatial_import','spatial_import_track'].includes(value.method)?'/spatial-rpc':'/rpc';const r=await fetch(route,{method:'POST',headers:{'Content-Type':'application/json','X-Luma-Token':token},body:JSON.stringify(value),cache:'no-store',credentials:'omit',signal});if(!r.ok){let detail=await r.text();try{detail=JSON.parse(detail).error}catch{}throw Error(detail||r.statusText)}return binary?r.arrayBuffer():r.json()}
function invalidate(){formEpoch++;if(typeof clearColorProof==='function'&&$('gradeCompare'))clearColorProof();prepared=null;preparedImpact=null;$('commit').disabled=true;$('cancelEdit').disabled=true;clearGhosts();$('editImpact').textContent='';acousticAdvice=null;$('applyAudio').disabled=true}
function selected(){return state?.tracks.flatMap(t=>t.items.map(i=>({...i,track:t.id,role:t.role}))).find(i=>i.id===$('clip').value)}
function select(id,extend=false){$('clip').value=id;const i=selected();if(i){$('track').value=i.track;$('start').value=i.start;$('end').value=i.end}invalidate();if($('colorControls')&&!$('colorControls').hidden&&i?.role==='video'&&!i.locked&&[...$('gradeClip').options].some(o=>o.value===id)&&$('gradeClip').value!==id){$('gradeClip').value=id;resetColorBinding()}if(!extend)selection.clear();if(i){if(extend&&selection.has(id))selection.delete(id);else selection.add(id)}paintSelection()}

 // Timeline geometry is only an interaction preview. Rust remains the authority.
 const selection=new Set();let semanticCues=null;let windowStart=0,windowSpan=1,drag=null,suppressClick=false;
 function clearGhosts(){document.querySelectorAll('.edit-ghost').forEach(x=>x.remove())}
 function paintSelection(){document.querySelectorAll('.clip').forEach(b=>{const active=selection.has(b.dataset.id);b.classList.toggle('selected',active);b.setAttribute('aria-pressed',String(active))});$('selectionCount').textContent=selection.size+' seleccionados';const items=state?.tracks.flatMap(t=>t.items)||[];const valid=selection.size>0&&selection.size<=64&&[...selection].every(id=>items.some(i=>i.id===id&&!i.locked));$('nudgeLeft').disabled=!valid;$('nudgeRight').disabled=!valid}
 function layoutTimeline(){if(!state)return;windowSpan=Math.max(1,Math.ceil(state.frames/Number($('timelineZoom').value)));windowStart=Math.max(0,Math.min(state.frames-windowSpan,Number($('timelinePan').value)||0));$('timelinePan').max=state.frames-windowSpan;$('timelinePan').value=windowStart;$('timelineWindow').textContent=windowStart+'–'+(windowStart+windowSpan)+' f';
 for(const b of document.querySelectorAll('.clip,.color-adjustment-band')){const a=Number(b.dataset.start),z=Number(b.dataset.end);b.hidden=z<=windowStart||a>=windowStart+windowSpan;const left=Math.max(a,windowStart),right=Math.min(z,windowStart+windowSpan);b.style.left=(100*(left-windowStart)/windowSpan)+'%';b.style.width=(100*Math.max(0,right-left)/windowSpan)+'%';for(const h of b.querySelectorAll('.trim-handle'))h.hidden=h.dataset.edge==='start'?a<windowStart:z>windowStart+windowSpan}
 paintPlayhead(Number($('frame').value)||0);clearGhosts();if(preparedImpact)drawImpact(preparedImpact)}
 function paintPlayhead(f){document.querySelectorAll('.playhead-native').forEach(x=>{x.hidden=f<windowStart||f>=windowStart+windowSpan;x.style.left=(100*(f-windowStart)/windowSpan)+'%'})}
 function boundaries(exclude){return [...new Set([0,state.frames,...state.tracks.flatMap(t=>t.items.filter(i=>i.id!==exclude).flatMap(i=>[i.start,i.end]))])].sort((a,b)=>a-b)}
 $('prepareSemantic').onclick=()=>work(async()=>{if(!state)return;const stamp=state.status;const r=await rpc({method:'semantic_cues',revision:stamp.revision,document_sha256:stamp.document_sha256});if(r.revision!==state.status.revision||r.document_sha256!==state.status.document_sha256)throw Error('Análisis musical obsoleto');semanticCues=r;$('semanticSnap').disabled=!r.cues.length;$('semanticSnap').checked=!!r.cues.length;$('semanticState').textContent=r.cues.length+' puntos · '+(r.recurring_accents?.length??0)+' recurrentes · '+(r.bpm?.toFixed(1)??'BPM N/D');say('Análisis rítmico local · '+r.cues.length+' puntos seguros')});
 function snapAt(v,id,width){v=Math.round(v);if(!$('snapTimeline').checked)return v;const threshold=Math.max(1,6*windowSpan/Math.max(1,width));const candidates=[...boundaries(id),Number($('frame').value)];let best=v,dist=threshold;for(const c of candidates){const d=Math.abs(c-v);if(d<dist){best=c;dist=d}}if($('semanticSnap').checked&&semanticCues?.revision===state.status.revision&&semanticCues.document_sha256===state.status.document_sha256){let score=0;for(const [at,confidence] of semanticCues.cues){const d=Math.abs(at-v);const value=confidence*(1-d/threshold);if(d<threshold&&value>score&&d<=dist){best=at;score=value}}}return best}
 function showGhost(track,start,end,label){const rail=[...document.querySelectorAll('.rail')].find(r=>r.dataset.track===track);if(!rail)return;const a=Math.max(start,windowStart),b=Math.min(end,windowStart+windowSpan);if(b<=a)return;const g=document.createElement('div');g.className='edit-ghost';g.style.left=(100*(a-windowStart)/windowSpan)+'%';g.style.width=(100*(b-a)/windowSpan)+'%';g.textContent=label;rail.append(g)}
 function drawImpact(impact){clearGhosts();for(const i of impact.after)showGhost(i.track,i.start,i.end,i.role+' · '+i.start+'–'+i.end);}

 function beginDrag(e,b,i,t){if(e.button!==0||e.shiftKey||busy||playing||closed||i.locked)return;const rail=b.parentElement;const r=rail.getBoundingClientRect();if(r.width<=0)return;const edge=e.target.dataset.edge||'move';drag={pointer:e.pointerId,b,i,t,edge,x:e.clientX,width:r.width,span:windowSpan,stamp:state.status.revision,moved:false,op:null};b.setPointerCapture(e.pointerId)}
 document.addEventListener('pointermove',e=>{if(!drag||e.pointerId!==drag.pointer)return;const d=drag;if(!d.moved&&Math.abs(e.clientX-d.x)<4)return;if(!d.moved){d.moved=true;select(d.i.id)}const offset=Math.round((e.clientX-d.x)*d.span/d.width);let a=d.i.start,z=d.i.end;const len=z-a;if(d.edge==='move'){a=Math.max(0,Math.min(state.frames-len,snapAt(a+offset,d.i.id,d.width)));z=a+len;d.op={op:'move_video',id:d.i.id,track:d.t.id,start_frame:a}}else{if(d.edge==='start')a=Math.max(0,Math.min(z-1,snapAt(a+offset,d.i.id,d.width)));else z=Math.max(a+1,Math.min(state.frames,snapAt(z+offset,d.i.id,d.width)));d.op={op:'trim_video',id:d.i.id,start_frame:a,end_frame:z}}clearGhosts();showGhost(d.t.id,a,z,'Propuesta '+a+'–'+z);$('editImpact').textContent='Vista de gesto · '+a+'–'+z+' f'});
 function endDrag(e,cancel=false){if(!drag||e.pointerId!==drag.pointer)return;const d=drag;drag=null;if(!d.moved)return;suppressClick=true;setTimeout(()=>{suppressClick=false},0);clearGhosts();if(cancel||!d.op||d.stamp!==state?.status.revision){invalidate();return}work(()=>preview(d.op))}
 document.addEventListener('pointerup',e=>endDrag(e));document.addEventListener('pointercancel',e=>endDrag(e,true));
 $('timelineZoom').oninput=()=>{if(!state)return;const span=Math.max(1,Math.ceil(state.frames/Number($('timelineZoom').value)));$('timelinePan').max=Math.max(0,state.frames-span);$('timelinePan').value=Math.max(0,Math.min(state.frames-span,Number($('frame').value)-Math.floor(span/2)));layoutTimeline()};
 $('timelinePan').oninput=layoutTimeline;$('fitTimeline').onclick=()=>{$('timelineZoom').value=1;$('timelinePan').value=0;layoutTimeline()};
 function jumpBoundary(dir){if(!state||busy||closed)return;if(playing)stopPlayback();invalidate();const f=Number($('frame').value);const a=boundaries();const next=dir>0?a.find(x=>x>f&&x<state.frames):a.filter(x=>x<f).pop();if(next!==undefined){setMonitorFrame(next);if(next<windowStart||next>=windowStart+windowSpan){$('timelinePan').value=Math.max(0,Math.min(state.frames-windowSpan,next-Math.floor(windowSpan/2)));layoutTimeline()}}}
 $('prevCut').onclick=()=>jumpBoundary(-1);$('nextCut').onclick=()=>jumpBoundary(1);
 function nudge(step){return work(async()=>{if(!selection.size||selection.size>64)return;const ops=[];for(const t of state.tracks)for(const i of t.items)if(selection.has(i.id)){if(t.role!=='video'||i.locked||i.start+step<0||i.end+step>state.frames)throw Error('Desplazamiento fuera de rango o bloqueado');ops.push({op:'move_video',id:i.id,track:t.id,start_frame:i.start+step})}await previewOps(ops)})}
 $('nudgeLeft').onclick=()=>nudge(-1);$('nudgeRight').onclick=()=>nudge(1);$('cancelEdit').onclick=()=>{invalidate();$('receipt').textContent='';say('Propuesta cancelada; journal intacto')};
function option(value,text){const o=document.createElement('option');o.value=value;o.textContent=text;return o}
function draw(){const old=$('clip').value,scope=$('analysisTrack').value;$('analysisTrack').replaceChildren(option('','Mezcla completa'));for(const t of state.tracks){if(t.role==='dialogue'||t.role==='music')$('analysisTrack').append(option(t.id,t.id+' · '+t.role))}if([...$('analysisTrack').options].some(o=>o.value===scope))$('analysisTrack').value=scope;$('clip').replaceChildren();$('track').replaceChildren();$('tracks').replaceChildren();$('revision').textContent='REV '+state.status.revision+' · '+state.status.document_sha256.slice(0,12);$('frame').max=state.frames-1;$('frame').value=Math.min(state.frames-1,Number($('frame').value)||0);$('time').textContent=state.frames+' frames';$('seek').max=state.frames-1;
 for(const t of state.tracks){if(t.role==='video')$('track').append(option(t.id,t.id));const row=document.createElement('div');row.className='track';const label=document.createElement('label');label.textContent=t.id+' · '+t.role;const rail=document.createElement('div');rail.className='rail';rail.dataset.track=t.id;rail.onclick=e=>{if(e.target!==rail||busy||closed||playing)return;invalidate();const r=rail.getBoundingClientRect();setMonitorFrame(windowStart+Math.round((e.clientX-r.left)/r.width*windowSpan))};for(const i of t.items){if(t.role==='video')$('clip').append(option(i.id,i.name+' · '+i.id));const b=document.createElement('button');b.className='clip';b.dataset.id=i.id;b.dataset.role=t.role;b.dataset.start=i.start;b.dataset.end=i.end;b.dataset.track=t.id;b.dataset.locked=String(i.locked);b.textContent=i.name+(i.locked?' 🔒':'');b.title=i.id+' '+i.start+'–'+i.end;b.disabled=t.role!=='video';if(t.role==='video'){for(const edge of ['start','end']){const h=document.createElement('span');h.className='trim-handle '+edge;h.dataset.edge=edge;h.setAttribute('aria-hidden','true');b.append(h)}b.onclick=e=>{if(suppressClick){suppressClick=false;return}select(i.id,e.shiftKey)};b.onpointerdown=e=>beginDrag(e,b,i,t)}rail.append(b)}const playhead=document.createElement('i');playhead.className='playhead-native';rail.append(playhead);row.append(label,rail);$('tracks').append(row)}
 drawAdjustmentLanes();
 select(Array.from($('clip').options).some(o=>o.value===old)?old:$('clip').value);$('undo').disabled=!state.status.undo_depth;$('redo').disabled=!state.status.redo_depth;$('rollRight').replaceChildren(...state.tracks.filter(t=>t.role==='video').flatMap(t=>t.items.map(i=>option(i.id,i.name+' · '+i.id))));drawMetrics();drawAssets();drawStudioControls();layoutTimeline();setMonitorFrame(Number($('frame').value)||0);}
function setMonitorFrame(f){if(!state)return;f=Math.max(0,Math.min(state.frames-1,Math.round(f)));if(compositionResult&&compositionResult.frame!==f)clearComposition();if(Number($('frame').value)!==f&&colorProof)invalidate();$('frame').value=f;$('seek').value=f;$('timecode').textContent=frameLabel(f);paintPlayhead(f)}
function drawAssets(){if(!state)return;const q=$('assetSearch').value.toLowerCase(),seen=new Set(),out=$('assetBin');out.replaceChildren();for(const t of state.tracks){for(const i of t.items){if(seen.has(i.source_id))continue;seen.add(i.source_id);if(!i.name.toLowerCase().includes(q))continue;const b=document.createElement('button');b.className='native-asset';const tag=document.createElement('small');tag.textContent=t.role.toUpperCase();const name=document.createElement('span');name.textContent=i.name;b.append(tag,name);b.onclick=()=>{if(playing)stopPlayback();invalidate();setMonitorFrame(i.start);if(t.role==='video')select(i.id)};out.append(b)}}for(const a of state.library||[]){if(seen.has(a.id))continue;seen.add(a.id);if(!a.name.toLowerCase().includes(q))continue;const b=document.createElement('button');b.className='native-asset';const tag=document.createElement('small');tag.textContent=(a.kind||'MEDIA').toUpperCase()+' · BIBLIOTECA';const name=document.createElement('span');name.textContent=a.name;b.append(tag,name);b.onclick=()=>work(async()=>{if(playing)stopPlayback();if(!a.available_samples)throw Error('Medio sin intervalo finito');const role=a.kind==='audio'?'dialogue':'video';const targets=state.tracks.filter(t=>t.role===role);const target=targets.find(t=>!t.items.some(i=>i.start<=Number($('frame').value)&&i.end>Number($('frame').value)));if(!target)throw Error('No hay pista libre en la posición actual');const at=integer('frame');let available=Math.floor(a.available_samples*fps()/48000);while(available>0&&sampleAt(at+available)-sampleAt(at)>a.available_samples)available--;const next=target.items.filter(i=>i.start>at).reduce((v,i)=>Math.min(v,i.start-at),available);const n=Math.min(available,next,role==='dialogue'?state.frames-at:maxFrames()-at);if(n<1)throw Error('Sin espacio disponible');const id='import:'+crypto.randomUUID();const op=role==='dialogue'?{op:'insert_audio',id,asset:a.id,track:target.id,start_frame:at,frames:n,source_start:0}:{op:'insert_media',id,asset:a.id,video_track:target.id,dialogue_track:null,start_frame:at,frames:n,source_start:0};await previewOps([op])});out.append(b)}$('assetCount').textContent=seen.size+' fuentes'}
$('assetSearch').oninput=drawAssets;
const workspaces={edit:['editWs','editControls'],audio:['audioWs','audioControls'],automation:['automationWs','automationControls'],diagnostics:['diagnosticsWs','diagnosticsControls'],composition:['compositionWs','compositionControls'],delivery:['deliveryWs','deliveryControls'],color:['colorWs','colorControls']};
function workspace(mode){for(const [key,[button,panel]] of Object.entries(workspaces)){const active=key===mode;$(panel).hidden=!active;$(button).classList.toggle('active',active);$(button).setAttribute('aria-pressed',String(active))}if(mode==='diagnostics')drawMetrics();if(mode==='color'&&state){const id=$('clip').value;if([...$('gradeClip').options].some(o=>o.value===id)&&$('gradeClip').value!==id){$('gradeClip').value=id;invalidate();resetColorBinding()}}}
for(const [key,[button]] of Object.entries(workspaces))$(button).onclick=()=>workspace(key);
workspace('edit');
let compositionResult=null;
function clearComposition(){compositionResult=null;$('compositionStamp').textContent='Sin análisis vigente';$('compositionReport').textContent='';const c=$('compositionMap');c.getContext('2d').clearRect(0,0,c.width,c.height)}
function paintComposition(){const r=compositionResult;if(!r)return;const c=$('compositionMap'),g=c.getContext('2d'),[w,h]=r.grid;const fit=Math.min(300/w,170/h);c.width=Math.max(1,Math.round(w*fit));c.height=Math.max(1,Math.round(h*fit));const W=c.width,H=c.height;const scale=Number($('compositionScale').value);const data=scale<0?r.analysis.descriptor:r.scales[scale];const regions=scale<0?r.analysis.regions:data.regions;
 g.fillStyle='#101821';g.fillRect(0,0,W,H);for(let i=0;i<9;i++){const x=i%3*W/3,y=Math.floor(i/3)*H/3;g.fillStyle='rgba(60,207,180,'+Math.min(.85,(data.attention[i]||0)*2)+')';g.fillRect(x,y,W/3,H/3);g.strokeStyle='#526475';g.strokeRect(x,y,W/3,H/3)}
 g.strokeStyle='#f8ca78';g.lineWidth=1.5;for(const line of r.geometry.lines){g.beginPath();g.moveTo(line.endpoints[0][0]*W,line.endpoints[0][1]*H);g.lineTo(line.endpoints[1][0]*W,line.endpoints[1][1]*H);g.stroke()}
 g.strokeStyle='#78c7ff';for(const v of regions){const [x,y,w,h]=v.bbox;g.strokeRect(x*W,y*H,w*W,h*H)}
 if(scale<0&&r.hierarchy){
 g.setLineDash([4,3]);g.strokeStyle='#8ee0af';for(const [x,y,w,h] of r.hierarchy.quiet_rectangles||[]){g.strokeRect(x*W,y*H,w*W,h*H)}g.setLineDash([]);
 g.font='10px sans-serif';g.fillStyle='#f8d288';for(const [i,v] of (r.hierarchy.regions||[]).entries()){const [x,y]=v.center;g.fillText(String(i+1),Math.min(W-14,Math.max(2,x*W)),Math.min(H-3,Math.max(12,y*H)));}}

 const q=r.geometry.convergence?.point;if(q&&q.every(v=>v>=0&&v<=1)){g.fillStyle='#f8ca78';g.beginPath();g.arc(q[0]*W,q[1]*H,4,0,Math.PI*2);g.fill()}
 $('compositionStamp').textContent='Revisión '+r.revision+' · frame '+r.frame+' · '+r.geometry.lines.length+' líneas · '+regions.length+' regiones';
}
$('compositionScale').onchange=paintComposition;
$('inspectComposition').onclick=()=>work(async()=>{clearComposition();const frame=integer('frame'),stamp=state.status;const r=await rpc({method:'composition_inspect',revision:stamp.revision,document_sha256:stamp.document_sha256,frame});if(r.revision!==state.status.revision||r.document_sha256!==state.status.document_sha256||frame!==integer('frame'))throw Error('Análisis de composición obsoleto');compositionResult=r;$('compositionScale').replaceChildren(option(-1,'Global'),...r.scales.map((s,i)=>option(i,'Radio '+s.radius+' px')));paintComposition();$('compositionReport').textContent=JSON.stringify(r,null,2);say('Composición nativa analizada · frame '+frame)});

function drawMetrics(){if(!state)return;const items=state.tracks.flatMap(t=>t.items),out=$('projectMetrics');out.replaceChildren();for(const [label,value] of [['Revisión',state.status.revision],['Pistas',state.tracks.length],['Elementos',items.length],['Bloqueados',items.filter(i=>i.locked).length],['Duración',(state.frames/fps()).toFixed(2)+' s'],['Fotogramas',state.frames]]){const el=document.createElement('div'),a=document.createElement('small'),b=document.createElement('strong');a.textContent=label;b.textContent=value;el.append(a,b);out.append(el)}}
$('readEngineStats').onclick=()=>work(async()=>{
 const stats=await rpc({method:'av_stats'});
 $('engineStats').textContent='Reproducción · '+(stats.window_hits??0)+' fragmentos reutilizados';
});
for(const button of document.querySelectorAll('[data-guide]')){
 button.onclick=()=>work(async()=>{
  const id=button.dataset.guide,target=$(id);
  workspace(id==='analyzeAudio'?'audio':'color');
  if(['gradeAuto','spatialAnalyze','gradeKeyAdd'].includes(id)&&!colorBound())await loadColor();
  for(let el=target.parentElement;el;el=el.parentElement)if(el.tagName==='DETAILS')el.open=true;
  target.scrollIntoView({block:'center'});
  target.focus({preventScroll:true});
  say(target.disabled?'Selecciona un clip editable y carga su color.':'Ajusta los controles y compara antes de confirmar.');
 });
}
function delta(){const v=Number($('editDelta').value);if(!Number.isSafeInteger(v)||Math.abs(v)>maxFrames()||v===0)throw Error('Desplazamiento inválido');return v}
$('editDelta').oninput=invalidate;$('rollRight').onchange=invalidate;
for(const name of ['slip','slide','ripple'])$(name).onclick=()=>work(()=>preview({op:name+'_video',id:clip(),delta_frames:delta()}));
$('roll').onclick=()=>work(()=>preview({op:'roll_video',left:clip(),right:$('rollRight').value,delta_frames:delta()}));
$('seek').oninput=()=>{if(playing)stopPlayback();invalidate();setMonitorFrame(Number($('seek').value))};
document.addEventListener('keydown',e=>{if(closed||!state||e.target.matches('input,select,button,textarea'))return;if(e.code==='Space'){e.preventDefault();if(playing)$('pause').click();else $('playAv').click()}else if(e.key==='ArrowLeft'||e.key==='ArrowRight'){e.preventDefault();if(playing)stopPlayback();invalidate();setMonitorFrame(Number($('frame').value)+(e.key==='ArrowLeft'?-1:1))}else if((e.ctrlKey||e.metaKey)&&e.key.toLowerCase()==='k'){e.preventDefault();if(!playing)$('split').click()}});
function resize(id,property,target,sign,min,max){const el=$(id),parent=$(target),axis=id==='bottomSplit'?'clientY':'clientX';let drag=null;function apply(n){parent.style.setProperty(property,Math.max(min,Math.min(max,n))+'px')}function current(){return parseFloat(getComputedStyle(parent).getPropertyValue(property))||min}el.addEventListener('pointerdown',e=>{if(e.button!==0)return;let n=id==='bottomSplit'?$('upper').getBoundingClientRect().height:current();drag={at:e[axis],size:n};el.setPointerCapture(e.pointerId)});el.addEventListener('pointermove',e=>{if(drag)apply(drag.size+(e[axis]-drag.at)*sign)});for(const event of ['pointerup','pointercancel','lostpointercapture'])el.addEventListener(event,()=>drag=null);el.addEventListener('keydown',e=>{if(!['ArrowLeft','ArrowRight','ArrowUp','ArrowDown'].includes(e.key))return;e.preventDefault();apply((id==='bottomSplit'?$('upper').getBoundingClientRect().height:current())+(['ArrowLeft','ArrowUp'].includes(e.key)?-12:12)*sign)})}
resize('leftSplit','--left','upper',1,160,380);resize('rightSplit','--right','upper',-1,240,420);resize('bottomSplit','--upper','workspace',1,190,620);

let hdrPreference=null;
function hdrSelected(){return Boolean(state?.native_hdr?.installed&&$('nativeHdr').checked)}
function updateHdrMode(){const enabled=Boolean(state?.native_hdr?.installed&&state.native_hdr.batch_limit>0);$('nativeHdr').disabled=!enabled;$('nativeHdr').checked=enabled&&(hdrPreference??Boolean(state.native_hdr.primary_hdr_candidate));$('monitorMode').textContent=hdrSelected()?(state.native_hdr.surface_requested==='d3d11_resident_texture'?(state.native_hdr.chromium_scene_configured?'HDR PQ10 · GPU + CHROMIUM':'HDR PQ10 · GPU RESIDENTE'):'HDR PQ10 · VENTANA NATIVA'):'PREVIEW NATIVA SDR'}
$('nativeHdr').onchange=()=>{hdrPreference=$('nativeHdr').checked;if(playing)stopPlayback();updateHdrMode();if(!hdrSelected())rpc({method:'hdr_close'}).catch(e=>say(e.message))};
async function refresh(){state=await rpc({method:'view'});updateHdrMode();clearComposition();if(semanticCues&&(semanticCues.revision!==state.status.revision||semanticCues.document_sha256!==state.status.document_sha256)){semanticCues=null;$('semanticSnap').checked=false;$('semanticSnap').disabled=true;$('semanticState').textContent='Reanalizar ritmo'}invalidate();draw();say('Journal conectado · revisión '+state.status.revision+' · '+(state.preview_provider==='verified_h264_proxy_d3d11va'?'Proxy H.264 · D3D11VA (experimental)':state.preview_provider==='verified_h264_proxy'?'Proxy H.264':'Original'))}
async function work(fn){if(busy||closed||playing)return;busy=true;try{await fn()}catch(e){invalidate();say(e.message)}finally{busy=false}}
function integer(id){const n=Number($(id).value);if(!Number.isSafeInteger(n)||n<0)throw Error('Fotograma inválido');return n}
function req(change){return {expected_revision:state.status.revision,request_id:crypto.randomUUID(),change}}
async function preview(op){return previewOps([op])}
async function previewOps(ops){invalidate();const epoch=formEpoch,request=req({action:'edit',ops});const impact=await rpc({method:'preview_impact',request});const result=impact.receipt;if(epoch!==formEpoch){say('Controles modificados; vuelve a validar.');return}prepared=request;preparedImpact=impact;$('receipt').textContent=JSON.stringify(impact,null,2);$('commit').disabled=false;$('cancelEdit').disabled=false;$('editImpact').textContent=(result.affected_items?.length??0)+' elementos afectados · revisión propuesta '+result.revision+' · '+impact.before_frames+'→'+impact.after_frames+' f';drawImpact(impact);say('Edición validada; aún no aplicada')}
function clip(){const i=selected();if(!i||i.locked)throw Error('Selecciona un clip desbloqueado');return i.id}
$('reload').onclick=()=>work(refresh);$('clip').onchange=()=>select($('clip').value);for(const id of ['track','start','end','frame'])$(id).oninput=()=>{if(playing)stopPlayback();invalidate();if(id==='frame'&&state&&$('frame').value!==''){const n=Number($('frame').value);if(Number.isSafeInteger(n)&&n>=0&&n<state.frames){$('seek').value=n;$('timecode').textContent=frameLabel(n);paintPlayhead(n)}}};
$('move').onclick=()=>work(()=>preview({op:'move_video',id:clip(),track:$('track').value,start_frame:integer('start')}));
$('trim').onclick=()=>work(()=>preview({op:'trim_video',id:clip(),start_frame:integer('start'),end_frame:integer('end')}));
$('split').onclick=()=>work(()=>preview({op:'split_video',id:clip(),at_frame:integer('frame'),new_id:'v:'+crypto.randomUUID()}));
$('addTrack').onclick=()=>work(()=>preview({op:'add_video_track',id:'V-'+crypto.randomUUID()}));
$('commit').onclick=()=>work(async()=>{if(!prepared)return;const request=prepared,expected=preparedImpact?.receipt;invalidate();const r=await rpc({method:'commit',request});$('receipt').textContent=JSON.stringify(r,null,2);await refresh();if(!expected||r.document_sha256!==expected.document_sha256||r.revision!==expected.revision)throw Error('El cambio no coincide con la prueba; revisión actualizada')});
for(const action of ['undo','redo'])$(action).onclick=()=>work(async()=>{const r=await rpc({method:'commit',request:req({action})});$('receipt').textContent=JSON.stringify(r,null,2);await refresh()});
function ppm(buffer){const a=new Uint8Array(buffer);let p=0;function word(){while(p<a.length&&a[p]<=32)p++;let s=p;while(p<a.length&&a[p]>32)p++;return new TextDecoder().decode(a.subarray(s,p))}const magic=word(),w=Number(word()),h=Number(word()),max=word();p++;if(magic!=='P6'||max!=='255'||!Number.isInteger(w)||!Number.isInteger(h)||w<1||h<1||w>480||h>480||a.length-p!==w*h*3)throw Error('Cuadro PPM inválido');const c=$('proof');c.width=w;c.height=h;const ctx=c.getContext('2d'),im=ctx.createImageData(w,h);for(let i=0,j=p;i<im.data.length;i+=4,j+=3){im.data[i]=a[j];im.data[i+1]=a[j+1];im.data[i+2]=a[j+2];im.data[i+3]=255}ctx.putImageData(im,0,0)}
function batchDecode(buffer,first,count){const d=new DataView(buffer);if(d.byteLength<32||d.getUint32(0,false)!==0x4c4d4231)throw Error('Formato de lote inválido');const w=d.getUint32(4,true),h=d.getUint32(8,true),n=d.getUint32(12,true),at=d.getBigUint64(16,true);if(w<1||h<1||w>480||h>480||n!==count||at!==BigInt(first)||buffer.byteLength!==32+w*h*3*n)throw Error('Geometría de lote inválida');return {w,h,n,hits:d.getUint32(24,true),opens:d.getUint32(28,true),pixels:new Uint8Array(buffer,32)}}
// A single geometry-keyed ImageData shelf. Proof writes may resize the canvas;
// geometry is checked every time. No cached rendered content crosses revisions.
let monitorImage=null,monitorAllocations=0,monitorReuses=0;
function paintBatch(b,i){if(!Number.isInteger(i)||i<0||i>=b.n)throw Error('Índice de cuadro inválido');const c=$('proof');if(c.width!==b.w||c.height!==b.h){c.width=b.w;c.height=b.h}const ctx=c.getContext('2d');
 if(!monitorImage||monitorImage.width!==b.w||monitorImage.height!==b.h){monitorImage=ctx.createImageData(b.w,b.h);monitorAllocations++}else monitorReuses++;
 const im=monitorImage;for(let p=0,j=i*b.w*b.h*3;p<im.data.length;p+=4,j+=3){im.data[p]=b.pixels[j];im.data[p+1]=b.pixels[j+1];im.data[p+2]=b.pixels[j+2];im.data[p+3]=255}ctx.putImageData(im,0,0)}
let hdrGeneration=null;
function stopPlayback(){const generation=hdrGeneration;hdrGeneration=null;if(generation)rpc({method:'hdr_async_stop',generation}).catch(()=>{});playEpoch++;for(const n of audioNodes){try{n.stop()}catch{}}audioNodes.clear();if(audioContext){audioContext.close().catch(()=>{});audioContext=null}$('playAv').disabled=false;playAbort?.abort();playAbort=null;playing=false;$('play').disabled=false;$('pause').disabled=true}
const delay=ms=>new Promise(resolve=>setTimeout(resolve,ms));
async function play(){if(playing||busy||closed||!state)return;playing=true;const epoch=++playEpoch;$('play').disabled=true;$('playAv').disabled=true;$('pause').disabled=false;invalidate();
 let frame=integer('frame'),stamp=state.status,alive=()=>playing&&epoch===playEpoch&&!document.hidden;
 const active=()=>epoch===playEpoch;const controller=new AbortController();playAbort=controller;
 const fetchBatch=(first)=>{const count=Math.min(8,state.frames-first);return rpc({method:'preview_batch',revision:stamp.revision,document_sha256:stamp.document_sha256,start:first,count},true,controller.signal).then(buffer=>({b:batchDecode(buffer,first,count)})).catch(error=>({error}))};
 let pending=frame<state.frames?fetchBatch(frame):null;let dropped=0,presented=0,requested=0,hits=0,lastOpens=0,stalls=0,end=0;const started=performance.now(),alloc=monitorAllocations,reuse=monitorReuses;delete $('perf').dataset.metrics;
 try{
  while(alive()&&pending){
   say('Preparando cuadros desde '+frame);const result=await pending;if(!alive())break;if(result.error)throw result.error;
   const b=result.b,count=b.n,now=performance.now(),anchor=end&&end>=now-1000/fps()?end:now,next=frame+count;if(end&&anchor!==end)stalls++;end=anchor+count*1000/fps();hits+=b.hits;lastOpens=b.opens;requested+=count;
   // One lookahead only: never queue more than current display + one next batch.
   pending=next<state.frames?fetchBatch(next):null;
   let shown=-1;while(alive()){
    const i=Math.max(0,Math.min(count-1,Math.floor((performance.now()-anchor)*fps()/1000)));
    if(i>shown){dropped+=i-shown-1;shown=i;paintBatch(b,i);setMonitorFrame(frame+i);presented++;say('Monitor · '+(frame+i)+' · caché '+b.hits+'/'+count+' · saltos '+dropped+' · sin audio')}
    if(shown===count-1)break;await delay(Math.max(1,Math.min(8,anchor+(shown+1)*1000/fps()-performance.now())));
   }
   frame=next;
  }
  if(alive()){const elapsed=Math.max(1,performance.now()-started),metrics={scope:'logical_canvas_updates_not_physical',requested_frames:requested,presented_frames:presented,dropped_frames:dropped,rebuffer_events:stalls,cache_hits:hits,last_decoder_opens:lastOpens,rgba_allocations:monitorAllocations-alloc,rgba_reuses:monitorReuses-reuse,effective_canvas_fps:presented*1000/elapsed};$('perf').dataset.metrics=JSON.stringify(metrics);$('perf').textContent=metrics.effective_canvas_fps.toFixed(1)+' FPS lógicos · '+dropped+' saltos · '+hits+' caché · '+metrics.rgba_reuses+' buffers reutilizados';}
 }catch(e){if(active())say(e.message)}finally{if(active())stopPlayback()}
}
function hdrAudioDecode(buffer,first,count,ctx){
 const d=new DataView(buffer),samples=sampleAt(first+count)-sampleAt(first);if(buffer.byteLength!==samples*8)throw Error('PCM HDR inválido');
 const audio=ctx.createBuffer(2,samples,48000);let peak=0;
 for(let c=0;c<2;c++){const ch=audio.getChannelData(c);for(let i=0;i<samples;i++){const v=d.getFloat32((i*2+c)*4,true);if(!Number.isFinite(v)||Math.abs(v)>1)throw Error('PCM HDR inválido');ch[i]=v;peak=Math.max(peak,Math.abs(v))}}
 return {n:count,audio,peak};
}
function avDecode(buffer,first,count,ctx){
 const d=new DataView(buffer);if(d.byteLength<32||d.getUint32(0,false)!==0x4c415631)throw Error('Lote A/V inválido');
 const w=d.getUint32(4,true),h=d.getUint32(8,true),n=d.getUint32(12,true);
 if(w<1||h<1||w>480||h>480||n!==count||d.getBigUint64(16,true)!==BigInt(first))throw Error('Geometría A/V inválida');
 const end=32+w*h*3*n,samples=sampleAt(first+n)-sampleAt(first);if(buffer.byteLength!==end+samples*8)throw Error('Tamaño PCM inválido');
 const audio=ctx.createBuffer(2,samples,48000);let peak=0;
 for(let c=0;c<2;c++){const ch=audio.getChannelData(c);for(let i=0;i<samples;i++){const v=d.getFloat32(end+(i*2+c)*4,true);if(!Number.isFinite(v)||Math.abs(v)>1)throw Error('PCM inválido');ch[i]=v;peak=Math.max(peak,Math.abs(v))}}
 return {w,h,n,pixels:new Uint8Array(buffer,32,end-32),audio,peak};
}
$('mixFile').onchange=async()=>{invalidate();const epoch=++mixEpoch;stopPlayback();selectedMix=null;const f=$('mixFile').files[0];if(!f){$('mixState').textContent='Mezcla neutra';return}try{if(f.size>48000)throw Error('Perfil supera 48 KiB');const stamp=state?.status;if(!stamp)throw Error('Journal no conectado');const v=JSON.parse(await f.text());if(epoch!==mixEpoch)return;if(!v||typeof v!=='object'||Array.isArray(v))throw Error('Perfil inválido');selectedMix={value:v,revision:stamp.revision,digest:stamp.document_sha256};$('mixState').textContent='Perfil seleccionado; validación nativa al reproducir'}catch(e){if(epoch===mixEpoch)$('mixState').textContent='Perfil rechazado: '+e.message+'; vuelve a seleccionar o restablece'}};
$('resetMix').onclick=()=>{invalidate();mixEpoch++;stopPlayback();selectedMix=null;$('mixFile').value='';$('mixState').textContent='Mezcla neutra de monitor'};
function currentMix(){
 const stamp=state.status;if($('mixFile').files.length&&!selectedMix)throw Error('Perfil no validado');if(selectedMix&&(selectedMix.revision!==stamp.revision||selectedMix.digest!==stamp.document_sha256))throw Error('Perfil de mezcla obsoleto: vuelve a seleccionarlo o restablece');return selectedMix?.value||{raw_dialogue:true,master_gain:Number($('masterGain').value),tracks:mixerControls};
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

// Independent bounded preparation and presentation tickets. Audio is scheduled
// immediately on ready PCM; the displayed frame follows the audio clock.

// Compact committed PQ10 sample only. Reuse bounded density and raster storage.
const liveScope={sample:null,counts:new Uint16Array(128*96*3),lut:Float64Array.from({length:1024},(_,i)=>{
 const p=Math.pow(i/1023,32/2523);return 10000*Math.pow(Math.max(p-3424/4096,0)/(2413/128-2392/128*p),16384/2610);
}),last:-1,image:null};
function resetAvInstruments(){liveScope.sample=null;liveScope.last=-1;$('liveHdrScopeStatus').textContent='Esperando muestra PQ10 comprometida';$('liveHdrCanvas').getContext('2d').clearRect(0,0,128,96);$('liveLufs').textContent='M — · S — · I —';}
function drawLiveHdrScope(){
 if(!$('liveHdrInstruments').open||!liveScope.sample)return;
 const s=liveScope.sample,mode=$('liveHdrScopeMode').value,W=128,H=96,counts=liveScope.counts;counts.fill(0);const full=Array.isArray(s.full_histogram)&&s.full_histogram.length===256&&s.full_histogram.every(n=>Number.isInteger(n)&&n>=0)&&s.full_histogram.reduce((a,b)=>a+b,0)===s.full_pixels&&s.full_pixels>0&&s.full_pixels<=3840*2160&&Number.isFinite(s.full_max_nits);const hist=full?new Uint32Array(128):null;if(hist)for(let i=0;i<256;i++)hist[i>>1]+=s.full_histogram[i];
 const row=n=>Math.max(0,Math.min(H-1,Math.round((1-Math.log1p(Math.max(0,n))/Math.log1p(10000))*(H-1))));
 const add=(x,y,c)=>{x=Math.max(0,Math.min(W-1,Math.round(x)));y=Math.max(0,Math.min(H-1,Math.round(y)));counts[(y*W+x)*3+c]++;};
 let max=0,sum=0;
 for(let i=0;i<s.words.length;i++){const p=s.words[i]>>>0,r=p&1023,g=(p>>>10)&1023,b=(p>>>20)&1023,y=.2627*liveScope.lut[r]+.678*liveScope.lut[g]+.0593*liveScope.lut[b];max=Math.max(max,y);sum+=y;
  const x=(i%64+.5)*2;
  if(mode==='wave')add(x,row(y),1);
  else if(mode==='hist')add(Math.log1p(y)/Math.log1p(10000)*(W-1),0,0);
  else if(mode==='parade'){add((i%64+.5)/64*W/3,(1-r/1023)*(H-1),0);add((1+(i%64+.5)/64)*W/3,(1-g/1023)*(H-1),1);add((2+(i%64+.5)/64)*W/3,(1-b/1023)*(H-1),2);}
  else{const l=.2627*r+.678*g+.0593*b,cb=(b-l)/(2*(1-.0593)*1023),cr=(r-l)/(2*(1-.2627)*1023);add((cb+.5)*(W-1),(.5-cr)*(H-1),1);}
 }
 const context=$('liveHdrCanvas').getContext('2d');const im=liveScope.image||(liveScope.image=context.createImageData(W,H)),rgba=im.data;
 let peak=1;for(const v of mode==='hist'&&hist?hist:counts)peak=Math.max(peak,v);
 for(let y=0;y<H;y++)for(let x=0;x<W;x++){const k=y*W+x,off=k*4;rgba[off]=9;rgba[off+1]=11;rgba[off+2]=15;rgba[off+3]=255;
  if(mode==='hist'){if(H-y<=(hist?hist[x]:counts[x*3])/peak*H){rgba[off]=242;rgba[off+1]=177;rgba[off+2]=52;}}
  else{for(let c=0;c<3;c++)rgba[off+c]=Math.max(rgba[off+c],Math.round(255*Math.sqrt(counts[k*3+c]/peak)));}
 }
 context.putImageData(im,0,0);$('liveHdrScopeStatus').textContent='Cuadro '+s.frame+' · '+s.words.length+' muestras · Y máx/prom '+max.toFixed(1)+' / '+(sum/s.words.length).toFixed(1)+' nits · '+({wave:'Y log(1+nits)',hist:'Y log(1+nits)',parade:'RGB código PQ',vector:'Cb/Cr BT.2020 NCL'}[mode])+(full?' · Y máximo GPU '+s.full_max_nits.toFixed(2)+' nits / '+s.full_pixels+' píxeles':'')+' · no calibración física';
}
function acceptLiveHdrScope(s,at){if(!s?.ready||s.draft!==false||!Number.isInteger(s.frame)||s.frame>at||s.frame<=liveScope.last||s.width!==64||s.height!==36||!Array.isArray(s.words)||s.words.length!==2304||s.words.some(w=>!Number.isInteger(w)||w<0||w>4294967295||(w>>>30)!==3))return;liveScope.last=s.frame;liveScope.sample=s;drawLiveHdrScope();}
$('liveHdrScopeMode').onchange=drawLiveHdrScope;$('liveHdrInstruments').ontoggle=drawLiveHdrScope;
function showLiveLufs(b,elapsed,origin){
 if(!Array.isArray(b.loudness)){if(b.loudness===null)$('liveLufs').textContent='LUFS no disponible · PCM invalidado';return;}
 const cursor=sampleAt(b.start)-origin+Math.max(0,Math.min(b.audio.length,elapsed));
 let latest=null;for(const row of b.loudness){if(row.end_frame<=cursor)latest=row;else break;}
 if(latest&&latest.end_frame!==b.loudnessShown){b.loudnessShown=latest.end_frame;const fmt=v=>Number.isFinite(v)?v.toFixed(1):'—';$('liveLufs').textContent='M '+fmt(latest.momentary)+' · S '+fmt(latest.short_term)+' · I '+fmt(latest.integrated)+' LUFS · reloj WebAudio, no salida física';}
}

async function playHdrAsync(){
 if(playing||busy||closed||!state)return;
 const stamp=state.status,first=integer('frame'),total=state.frames,mix=currentMix();resetAvInstruments();const origin=sampleAt(first);
 const generation=crypto.randomUUID(),epoch=++playEpoch,controller=new AbortController(),ctx=new AudioContext({latencyHint:'interactive'});
 audioContext=ctx;playAbort=controller;playing=true;invalidate();$('play').disabled=true;$('playAv').disabled=true;$('pause').disabled=false;
 const alive=()=>playing&&epoch===playEpoch&&!document.hidden,active=()=>epoch===playEpoch;
 const call=(method,fields={},binary=false)=>rpc({method,generation,...fields},binary,controller.signal);
 const check=s=>{if(s.error)throw Error(s.error);if(s.cancelled||s.stopped)throw Error('Generación HDR cancelada');return s};
 let batch=1,maxBatch=1,slow=0,fast=0,requested=0,presented=0,dropped=0,stalls=0,rebufferMs=0,endTime=0,firstPaint=null,maxAckLatenessMs=0;
 const started=performance.now(),timings=[],sizes=[];delete $('perf').dataset.metrics;
 const waitStatus=async(predicate,limit)=>{const deadline=performance.now()+limit;while(alive()){const s=check(await call('hdr_async_status'));if(predicate(s))return s;if(performance.now()>=deadline)throw Error('Tiempo límite de cola HDR');await delay(5)}throw Error('Reproducción cancelada')};
 const fetchWindow=async(start,release)=>{
  const count=Math.min(batch,total-start),t=performance.now();
  await call('hdr_async_submit',{start,count,release_before:release,mix});
  const ready=await waitStatus(s=>s.ready?.start===start&&s.ready.count===count,180000);
  const pcm=await call('hdr_async_take',{start},true);
  const b=hdrAudioDecode(pcm,start,count,ctx);b.start=start;b.ms=performance.now()-t;b.loudness=ready.ready.loudness??null;
  timings.push(b.ms/count);if(timings.length>128)timings.shift();sizes.push(count);if(sizes.length>128)sizes.shift();
  const ordered=[...timings].sort((a,b)=>a-b),p95=ordered[Math.ceil(ordered.length*.95)-1],period=1000/fps();
  // Hysteresis: raise lookahead on sustained pressure; shrink only with headroom.
  if(p95>period*.8){slow++;fast=0}else if(p95<period*.4){fast++;slow=0}else{slow=fast=0}
  if(slow>=2){batch=Math.min(maxBatch,batch+1);slow=0}else if(fast>=5){batch=Math.max(1,batch-1);fast=0}
  return b;
 };
 const schedule=b=>{
  if(!alive()||ctx.state!=='running')throw Error('Reloj de audio no disponible');
  const now=ctx.currentTime,previous=endTime;
  b.anchor=previous>=now+.015?previous:now+.05;
  if(previous&&b.anchor>previous){stalls++;rebufferMs+=(b.anchor-previous)*1000}
  b.end=b.anchor+b.audio.length/48000;endTime=b.end;
  const node=ctx.createBufferSource();node.buffer=b.audio;node.connect(ctx.destination);audioNodes.add(node);node.onended=()=>{audioNodes.delete(node);node.disconnect()};node.start(b.anchor);
  requested+=b.n;return b;
 };
 const prefetch=(at,release)=>fetchWindow(at,release).then(b=>({b:schedule(b)})).catch(error=>({error}));
 try{
  await ctx.resume();if(!alive())return;
  const admitted=await rpc({method:'hdr_async_start',generation,revision:stamp.revision,document_sha256:stamp.document_sha256,start:first});
  if(!alive()){await rpc({method:'hdr_async_stop',generation}).catch(()=>{});return}
  hdrGeneration=generation;
  maxBatch=Math.max(1,Math.min(8,Number(admitted.max_batch)||1));batch=Math.min(maxBatch,Math.max(1,Number(state.av_scheduler?.initial_batch)||2));
  // Prime two windows before starting audio; startup latency is explicit.
  let b=await fetchWindow(first,first),primed=null;
  if(b.start+b.n<total)primed=await fetchWindow(b.start+b.n,b.start);
  b=schedule(b);let firstLookahead=primed?{b:schedule(primed)}:null;
  while(alive()){
   const next=b.start+b.n;
   // At most one next window, retained beside the current one by server credits.
   const pending=firstLookahead?Promise.resolve(firstLookahead):next<total?prefetch(next,b.start):null;firstLookahead=null;
   let shown=-1;
   while(alive()&&ctx.currentTime<b.end){
    if(ctx.state!=='running')throw Error('Reloj de audio suspendido');
    const elapsed=Math.floor((ctx.currentTime-b.anchor)*48000);if(elapsed>=0)showLiveLufs(b,elapsed,origin);
    let i=-1;while(i+1<b.n&&sampleAt(b.start+i+1)-sampleAt(b.start)<=elapsed)i++;
    if(i>=0&&i>shown){
     const at=b.start+i;dropped+=i-shown-1;shown=i;
     const deadline=b.anchor+(sampleAt(at+1)-sampleAt(b.start))/48000;
     const ttl_ms=Math.max(1,Math.min(100,Math.ceil((deadline-ctx.currentTime)*1000)));
     await call('hdr_async_show',{frame:at,ttl_ms});
     await waitStatus(s=>s.present_ready===at,120000);
     const receipt=await call('hdr_async_take_show',{frame:at});
     if(receipt.frame!==at)throw Error('Identidad de presentación HDR inválida');
     if(!alive())break;if(receipt.skipped){dropped++;continue}presented++;setMonitorFrame(at);if(receipt.active_route)$('monitorMode').textContent='HDR PQ10 · '+receipt.active_route;
     if(receipt.scope_sample?.ready&&receipt.scope_sample.draft===false&&receipt.revision===stamp.revision&&receipt.document_sha256===stamp.document_sha256){const s=receipt.scope_sample;acceptLiveHdrScope(s,at);$('perf').dataset.scopeSample=JSON.stringify({frame:s.frame,readback_bytes:s.readback_bytes,compile_and_setup_us:s.compile_and_setup_us,issue_us:s.issue_us,map_us:s.map_us,dispatch_gpu_ns:s.dispatch_gpu_ns,pipe_roundtrip_us:s.pipe_roundtrip_us});$('monitorMode').textContent+=' · scope '+s.frame+' · '+(s.dispatch_gpu_ns==null?'GPU sin reloj':(s.dispatch_gpu_ns/1e6).toFixed(3)+' ms GPU');}
     if(firstPaint===null)firstPaint=performance.now();
     maxAckLatenessMs=Math.max(maxAckLatenessMs,(ctx.currentTime-b.anchor-(sampleAt(at)-sampleAt(b.start))/48000)*1000);
     say('HDR A/V · '+at+' · saltos '+dropped+' · pausas '+stalls);
    }
    if(shown===b.n-1)break;await delay(5);
   }
   if(!alive())break;dropped+=Math.max(0,b.n-1-shown);
   while(alive()&&ctx.currentTime<b.end){showLiveLufs(b,Math.floor((ctx.currentTime-b.anchor)*48000),origin);await delay(5)}if(alive())showLiveLufs(b,b.audio.length,origin);
   // Never force a late final frame after its audio interval.
   if(!pending)break;
   const result=await pending;if(result.error)throw result.error;b=result.b;
  }
  while(alive()&&ctx.currentTime<endTime)await delay(5);
  if(alive()){
   const backend=check(await call('hdr_async_status')),elapsed=Math.max(1,performance.now()-(firstPaint??started));
   const metrics={scope:'dxgi_present_ack_not_physical',revision:stamp.revision,document_sha256:stamp.document_sha256,generation,requested_route:state.native_hdr?.requested_route,first_frame_ms:firstPaint===null?null:firstPaint-started,elapsed_ms:elapsed,requested_frames:requested,presented_frames:presented,dropped_frames:dropped,rebuffer_events:stalls,rebuffer_ms:rebufferMs,effective_ack_fps:presented*1000/elapsed,max_ack_lateness_ms:maxAckLatenessMs,adaptive_batch_limit:maxBatch,recent_batch_sizes:sizes,backend};
   $('perf').dataset.metrics=JSON.stringify(metrics);const full=backend.e13_full_generation?.video;const p99=full?.p99_upper_us??backend.video_p99_us;$('perf').textContent=metrics.effective_ack_fps.toFixed(1)+' ACK/s · '+dropped+' saltos · '+stalls+' pausas · P99 video '+(p99==null?'N/D':(p99/1000).toFixed(2)+' ms')+' · fuera de plazo '+(full?.over_budget??'N/D')+'/'+(full?.samples??'N/D');
  }
 }catch(e){if(active())say(e.message)}finally{if(active())stopPlayback()}
}
async function playAv(){
 if(playing||busy||closed||!state)return;
 if(hdrSelected()&&state.native_hdr?.async_transport)return playHdrAsync();
 const stamp=state.status,hdr=hdrSelected();let frame=integer('frame');if(frame>=state.frames)throw Error('Fuera de secuencia');
 const mix=currentMix();
 const epoch=++playEpoch,controller=new AbortController(),ctx=new AudioContext({latencyHint:'interactive'});
 audioContext=ctx;playAbort=controller;playing=true;invalidate();$('play').disabled=true;$('playAv').disabled=true;$('pause').disabled=false;
 const alive=()=>playing&&epoch===playEpoch&&!document.hidden,active=()=>epoch===playEpoch;
 let endTime=0,dropped=0,stalls=0,rebufferMs=0,presented=0,firstPaint=null,maxLogicalLatenessMs=0;const timings=[],started=performance.now(),initialFrame=frame,alloc=monitorAllocations,reuse=monitorReuses;delete $('perf').dataset.metrics;
 const display=async(b,i,at,anchor)=>{if(hdr){const receipt=await rpc({method:'hdr_present',revision:stamp.revision,document_sha256:stamp.document_sha256,frame:at},false,controller.signal);if(receipt.frame!==at)throw Error('Presentación HDR inválida')}else paintBatch(b,i);if(!alive())return;setMonitorFrame(at);presented++;if(firstPaint===null)firstPaint=performance.now();maxLogicalLatenessMs=Math.max(maxLogicalLatenessMs,Math.max(0,(ctx.currentTime-anchor-(sampleAt(at)-sampleAt(at-i))/48000)*1000));};
 const maxBatch=Math.max(1,Math.min(8,Number(state.av_scheduler?.max_batch)||8,hdr?Number(state.native_hdr.batch_limit):8));let batchSize=Math.max(1,Math.min(maxBatch,Number(state.av_scheduler?.initial_batch)||2)),slow=0,fast=0;const sizes=[];
 const fetchBatch=first=>{const count=Math.min(batchSize,state.frames-first),t=performance.now();return rpc({method:hdr?'hdr_prepare':'av_batch',revision:stamp.revision,document_sha256:stamp.document_sha256,start:first,count,mix},true,controller.signal).then(buffer=>({b:hdr?hdrAudioDecode(buffer,first,count,ctx):avDecode(buffer,first,count,ctx),ms:performance.now()-t})).catch(error=>({error}))};
 try{
  await ctx.resume();if(!alive())return;if(ctx.state!=='running')throw Error('Reloj de audio no disponible');
  let pending=fetchBatch(frame);
  while(alive()&&pending){
   say('Preparando A/V desde '+frame);const result=await pending;if(!alive())break;if(result.error)throw result.error;
   const b=result.b,next=frame+b.n;timings.push(result.ms);if(timings.length>128)timings.shift();sizes.push(b.n);if(sizes.length>128)sizes.shift();const perFrame=result.ms/b.n;if(perFrame>1000/fps()*.85){slow++;fast=0}else if(perFrame<1000/fps()*.4){fast++;slow=0}else{slow=0;fast=0}if(slow>=2){batchSize=Math.min(maxBatch,batchSize*2);slow=0}else if(fast>=4){batchSize=Math.max(1,Math.ceil(batchSize/2));fast=0}const sorted=[...timings].sort((a,b)=>a-b);$('perf').textContent='Preparación '+result.ms.toFixed(1)+' ms · p95 '+sorted[Math.ceil(sorted.length*.95)-1].toFixed(1)+' ms · '+timings.length+' lotes';pending=!hdr&&next<state.frames?fetchBatch(next):null;
   const now=ctx.currentTime;if(endTime&&endTime<now+.015)stalls++;
   const anchor=endTime>=now+.015?endTime:now+.05;if(endTime)rebufferMs+=Math.max(0,anchor-endTime)*1000;endTime=anchor+b.audio.length/48000;
   const node=ctx.createBufferSource();node.buffer=b.audio;node.connect(ctx.destination);audioNodes.add(node);node.onended=()=>{audioNodes.delete(node);node.disconnect()};node.start(anchor);
   let shown=-1;
   while(alive()&&ctx.currentTime<endTime){
    if(ctx.state!=='running')throw Error('Reloj de audio suspendido');
    const elapsedSamples=Math.floor((ctx.currentTime-anchor)*48000);let i=-1;while(i+1<b.n&&sampleAt(frame+i+1)-sampleAt(frame)<=elapsedSamples)i++;
    if(i>=0&&i>shown){dropped+=Math.max(0,i-shown-1);shown=i;await display(b,i,frame+i,anchor);say('A/V · '+(frame+i)+' · pico '+b.peak.toFixed(3)+' · saltos '+dropped+' · pausas '+stalls)}
    if(shown===b.n-1)break;await delay(5);
   }
   if(alive()&&!hdr&&shown<b.n-1){dropped+=Math.max(0,b.n-2-shown);await display(b,b.n-1,next-1,anchor);say('A/V · '+(next-1)+' · pico '+b.peak.toFixed(3)+' · saltos '+dropped+' · pausas '+stalls)}
   if(hdr){dropped+=Math.max(0,b.n-1-shown);pending=next<state.frames&&alive()?fetchBatch(next):null;}
   frame=next;
  }
  while(alive()&&ctx.currentTime<endTime){if(ctx.state!=='running')throw Error('Reloj de audio suspendido');await delay(5)}
  if(alive()&&firstPaint!==null){const elapsed=Math.max(1,performance.now()-firstPaint),metrics={scope:hdr?'dxgi_present_ack_not_physical':'logical_canvas_updates_not_physical',first_frame_ms:firstPaint-started,elapsed_ms:elapsed,requested_frames:frame-initialFrame,presented_frames:presented,dropped_frames:dropped,rebuffer_events:stalls,rebuffer_ms:rebufferMs,effective_canvas_fps:presented*1000/elapsed,max_logical_lateness_ms:maxLogicalLatenessMs,rgba_allocations:monitorAllocations-alloc,rgba_reuses:monitorReuses-reuse,adaptive_batch_limit:maxBatch,recent_batch_sizes:sizes};$('perf').dataset.metrics=JSON.stringify(metrics);$('perf').textContent+=' · '+metrics.effective_canvas_fps.toFixed(1)+(hdr?' FPS de ACK DXGI · ':' FPS lógicos · ')+dropped+' saltos · '+rebufferMs.toFixed(0)+' ms buffer';}
 }catch(e){if(active())say(e.message)}finally{if(active())stopPlayback()}
}
$('exportPerf').onclick=()=>{const raw=$('perf').dataset.metrics;if(!raw){say('No hay una medición de reproducción terminada');return}const url=URL.createObjectURL(new Blob([raw],{type:'application/json'}));const a=document.createElement('a');a.href=url;a.download='edit-playback-metrics.json';a.click();setTimeout(()=>URL.revokeObjectURL(url),1000)};
$('playAv').onclick=()=>playAv().catch(e=>{stopPlayback();say(e.message)});

$('play').onclick=()=>{if(!state||closed)return;if(hdrSelected()){hdrPreference=false;updateHdrMode();rpc({method:'hdr_close'}).catch(e=>say(e.message));}play().catch(e=>{stopPlayback();say(e.message)})};
$('pause').onclick=()=>{stopPlayback();say('Monitor pausado; se invalida la generación y se drena el trabajo en curso')};
document.addEventListener('visibilitychange',()=>{if(document.hidden&&playing)stopPlayback()});

$('show').onclick=()=>work(async()=>{const frame=integer('frame');if(frame>=state.frames)throw Error('Fuera de secuencia');say('Generando cuadro nativo…');if(hdrSelected()){const stamp=state.status;await rpc({method:'hdr_prepare',revision:stamp.revision,document_sha256:stamp.document_sha256,start:frame,count:1,mix:null});await rpc({method:'hdr_present',revision:stamp.revision,document_sha256:stamp.document_sha256,frame});say('HDR PQ10 · Present aceptado · '+frame)}else{ppm(await rpc({method:'proof',revision:state.status.revision,document_sha256:state.status.document_sha256,frame},true));say('Cuadro nativo SDR · '+frame)}});
// Graphical file import: only selected bytes, never a local path in JSON.
let uploadAbort=null,uploadId=null,mixerControls={},mixerRevision=null;
const ACCEPT={video:'.mp4,.mov,.mkv,.webm,.avi,.mxf,.mpg,.mpeg,.mts,.m2ts',image:'.png,.jpg,.jpeg',audio:'.wav,.mp3,.m4a,.aac,.flac,.ogg,.opus,.aiff,.aif'};
function importReady(){const f=$('importFile').files[0];$('importStart').disabled=!!uploadAbort||!state?.studio_io?.managed_import||!f||f.size<1||f.size>state.studio_io.max_upload_bytes}
$('importKind').onchange=()=>{$('importFile').value='';$('importFile').accept=ACCEPT[$('importKind').value];$('stillDuration').hidden=$('importKind').value!=='image';importReady()};
$('importFile').onchange=()=>{importReady();$('importState').textContent=$('importFile').files[0]?.name||'Selecciona un archivo local.'};
$('importCancel').onclick=()=>uploadAbort?.abort();
$('importStart').onclick=()=>work(async()=>{
 const f=$('importFile').files[0];if(!f||!state.studio_io?.managed_import)throw Error('Importación no disponible');
 const stamp=state.status,kind=$('importKind').value,id=crypto.randomUUID(),controller=new AbortController();uploadAbort=controller;uploadId=id;
 $('importStart').disabled=true;$('importCancel').disabled=false;$('importFile').disabled=true;$('importKind').disabled=true;$('importProgress').value=0;$('importState').textContent='Preparando '+f.name;
 try{
  const image_frames=kind==='image'?Number($('imageSeconds').value)*30:150;if(!Number.isSafeInteger(image_frames)||image_frames<1||image_frames>1800)throw Error('Duración de imagen inválida');
  await rpc({method:'import_begin',revision:stamp.revision,document_sha256:stamp.document_sha256,request_id:id,name:f.name,kind,size:f.size,image_frames},false,controller.signal);
  for(let at=0;at<f.size;){const next=Math.min(f.size,at+state.studio_io.chunk_bytes),body=f.slice(at,next);
   const response=await fetch('/import-chunk',{method:'POST',headers:{'Content-Type':'application/octet-stream','X-Luma-Token':token,'X-Edit-Upload':id,'X-Edit-Offset':String(at)},body,cache:'no-store',credentials:'omit',signal:controller.signal});
   if(!response.ok)throw Error(await response.text());const v=await response.json();if(v.received!==next||v.size!==f.size)throw Error('Confirmación de bloque inválida');at=next;$('importProgress').value=at/f.size;$('importState').textContent='Copiando '+Math.round(at/f.size*100)+'%';
  }
  // Commit/validation is atomic and not advertised as cancellable.
  $('importCancel').disabled=true;$('importState').textContent='Validando medio e identidad…';
  const v=await rpc({method:'import_finish',request_id:id});await refresh();$('placeAsset').value=v.asset;updatePlacement();$('importFile').value='';$('importState').textContent=v.duplicate?'Medio ya registrado':'Importación confirmada · revisión '+state.status.revision;
 }catch(e){try{await rpc({method:'import_abort',request_id:id})}catch{}$('importState').textContent=controller.signal.aborted?'Transferencia cancelada':e.message;throw e}
 finally{uploadAbort=null;uploadId=null;$('importCancel').disabled=true;$('importFile').disabled=false;$('importKind').disabled=false;importReady()}
});
function updatePlacement(){
 const a=state?.library?.find(x=>x.id===$('placeAsset').value),old=$('placeTrack').value,role=a?.kind==='audio'?'dialogue':'video';
 $('placeTrack').replaceChildren(...(state?.tracks||[]).filter(t=>t.role===role).map(t=>option(t.id,t.id)));
 if([...$('placeTrack').options].some(o=>o.value===old))$('placeTrack').value=old;
 $('previewPlace').disabled=!a||!a.available_samples||!$('placeTrack').value;
}
function drawStudioControls(){
 drawAdjustmentControls();
 const prevGrade=$('gradeClip').value;$('gradeClip').replaceChildren(...state.tracks.filter(t=>t.role==='video').flatMap(t=>t.items.filter(i=>!i.locked).map(i=>option(i.id,i.name+' · '+t.id))));if([...$('gradeClip').options].some(o=>o.value===prevGrade))$('gradeClip').value=prevGrade; if(!colorBound())resetColorBinding();else drawColorNodes();
 const r=rate();$('timelineRate').textContent=(r.den===1?r.num:fps().toFixed(3))+' FPS · 48 kHz';$('sequenceRate').value=r.num+'/'+r.den;
 const old=$('placeAsset').value;$('placeAsset').replaceChildren(...(state.library||[]).filter(a=>a.available_samples).map(a=>option(a.id,a.name+' · '+(a.kind||'media'))));
 if([...$('placeAsset').options].some(o=>o.value===old))$('placeAsset').value=old;updatePlacement();
 $('removeAudioClip').replaceChildren(...state.tracks.filter(t=>t.role==='dialogue').flatMap(t=>t.items.filter(i=>!i.linked_group&&!i.locked&&(state.library||[]).some(a=>a.id===i.source_id&&a.kind==='audio')).map(i=>option(i.id,i.name+' · '+t.id))));
 $('previewRemoveAudio').disabled=!$('removeAudioClip').value;
 if(mixerRevision!==state.status.revision){mixerControls={};mixerRevision=state.status.revision}
 const mixer=$('trackMixer');mixer.replaceChildren();
 for(const t of state.tracks.filter(t=>t.role==='dialogue'||t.role==='music')){
  const row=document.createElement('div');row.className='mixer-strip';const title=document.createElement('strong');title.textContent=t.id+' · '+t.role;row.append(title);
  const settings=mixerControls[t.id]||{gain:1,balance:0,mute:false,solo:false};mixerControls[t.id]=settings;
  for(const [key,min,max,step] of [['gain',0,2,.05],['balance',-1,1,.05]]){const label=document.createElement('label'),input=document.createElement('input');label.textContent=key==='gain'?'Ganancia':'Balance';input.type='range';input.min=min;input.max=max;input.step=step;input.value=settings[key];input.setAttribute('aria-label',t.id+' '+key);input.oninput=()=>{stopPlayback();invalidate();settings[key]=Number(input.value)};label.append(input);row.append(label)}
  for(const key of ['mute','solo']){const label=document.createElement('label'),input=document.createElement('input');input.type='checkbox';input.checked=settings[key];input.setAttribute('aria-label',t.id+' '+key);input.onchange=()=>{stopPlayback();invalidate();settings[key]=input.checked};label.append(input,document.createTextNode(key==='mute'?' Silencio':' Solo'));row.append(label)}
  mixer.append(row);
 }
 $('deliveryConfirm').checked=false;$('deliver').disabled=true;importReady();
}
$('masterGain').oninput=()=>{stopPlayback();invalidate();$('masterValue').textContent=$('masterGain').value};
$('placeAsset').onchange=()=>{invalidate();updatePlacement()};
for(const id of ['placeTrack','placeStart','placeCount','placeOffset','sequenceRate','rateFloor','removeAudioClip'])$(id).oninput=invalidate;
$('placeAtHead').onclick=()=>{$('placeStart').value=integer('frame');invalidate()};
$('previewRate').onclick=()=>work(async()=>{const [num,den]=$('sequenceRate').value.split('/').map(Number);await previewOps([{op:'set_sequence_rate',num,den,floor_boundaries:$('rateFloor').checked}])});
$('previewPlace').onclick=()=>work(async()=>{
 const a=state.library.find(x=>x.id===$('placeAsset').value);if(!a)throw Error('Selecciona un medio');
 const id='import:'+crypto.randomUUID(),start_frame=integer('placeStart'),frames=integer('placeCount'),source_start=integer('placeOffset'),track=$('placeTrack').value;
 const op=a.kind==='audio'?{op:'insert_audio',id,asset:a.id,track,start_frame,frames,source_start}:{op:'insert_media',id,asset:a.id,video_track:track,dialogue_track:null,start_frame,frames,source_start};
 await previewOps([op]);
});
$('addAudioTrack').onclick=()=>work(()=>previewOps([{op:'add_dialogue_track',id:'A-'+crypto.randomUUID()}]));
$('previewRemoveAudio').onclick=()=>work(()=>previewOps([{op:'remove_audio',id:$('removeAudioClip').value}]));
$('deliveryConfirm').onchange=()=>{$('deliver').disabled=!$('deliveryConfirm').checked};
$('deliver').onclick=()=>work(async()=>{
 if(!$('deliveryConfirm').checked)throw Error('Confirma la exportación');
 const stamp=state.status,mix=currentMix();$('deliver').disabled=true;$('deliveryConfirm').checked=false;$('deliveryReport').textContent='Exportando revisión '+stamp.revision+'…';say('Exportación local en proceso');
 try{const request_id=crypto.randomUUID();const v=await rpc({method:'deliver',revision:stamp.revision,document_sha256:stamp.document_sha256,request_id,mix});lastColorDelivery={revision:stamp.revision,document_sha256:stamp.document_sha256,request_id,sha256:v.report.sha256};$('deliveryColorAudit').disabled=false;$('deliveryColorReport').textContent='';$('deliveryReport').textContent='Video guardado en '+v.directory+' · '+v.file;say('Exportación local terminada')}
 catch(e){$('deliveryReport').textContent=e.message;throw e}
});
// Visual Color Studio uses the exact journal program, not a display filter.
let colorDraft=null,colorProof=null,colorSide='after',colorNode=-1;
const neutralPrimaries=()=>({lift_ppm:[0,0,0],gamma_ppm:[1000000,1000000,1000000],gain_ppm:[1000000,1000000,1000000],offset_ppm:[0,0,0]});
const neutralGrade=()=>({calibration_origin:false,warper:[],spatial:null,protected_colors:[],auto_origin:false,primaries:neutralPrimaries(),exposure_milli_ev:0,saturation_ppm:1000000,contrast_ppm:1000000,vibrance_ppm:0,black_lift_ppm:0,shoulder_ppm:0,warm_protection_ppm:0,tint_ppm:Array.from({length:3},()=>[0,0,0]),zones_milli_ev:Array(7).fill(0),master_curve_ppm:[],channel_curves_ppm:[[],[],[]],matrix_ppm:[[1000000,0,0],[0,1000000,0],[0,0,1000000]],selective_curves:[[],[],[],[],[],[]],strength_ppm:1000000,strength_keys:[],qualifier:null,region:null,invert_region:false});
const blankProgram=()=>({domain:'sdr',nodes:[],output:0,lut_cube:null});
function colorItem(){return state?.tracks.filter(t=>t.role==='video').flatMap(t=>t.items).find(i=>i.id===$('gradeClip').value&&!i.locked)}
function colorBound(){const i=colorItem();return !!(i&&colorDraft&&colorDraft.id===i.id&&colorDraft.rev===state.status.revision&&colorDraft.digest===state.status.document_sha256&&colorDraft.source===i.source_id)}
function clearColorProof(){colorProof=null;$('gradeCompare').hidden=true;$('gradeReport').textContent=''}
function colorChanged(){invalidate();clearColorProof();if(colorBound())$('gradeProgram').value=JSON.stringify(colorDraft.program)}
function resetColorBinding(){$('gradeAdvice').textContent='';clearCreativeBinding();clearSpatialBinding();clearCalibration();colorDraft=null;colorNode=-1;clearColorProof();$('gradeLoaded').textContent='Carga la corrección de este clip.';$('gradeProgram').value='';drawColorNodes()}
function editableGrade(){return colorBound()&&colorDraft.program.nodes[colorNode]?.op==='visual'?colorDraft.program.nodes[colorNode].grade:null}
function drawColorNodes(){
 const bound=colorBound(),p=bound?colorDraft.program:blankProgram();
 $('gradeNode').replaceChildren(...p.nodes.map((n,i)=>option(i,(i+1)+' · '+(n.op==='visual'?(n.grade.calibration_origin?'Calibración de cámara':n.grade.auto_origin?'Balance inteligente':'Ajuste visual'):n.op==='mix'?'Mezcla de nodos':'Ajuste histórico')+(p.output===i+1?' · salida':''))));
 $('gradeNode').value=String(colorNode);
 const mix=p.nodes[colorNode];$('gradeMixEditor').hidden=!bound||mix?.op!=='mix';if(bound&&mix?.op==='mix'){$('gradeMixWeight').value=mix.weight_ppm/10000;$('gradeMixInputs').textContent='Entrada A: '+mix.a+' · entrada B: '+mix.b}
 $('gradeFields').inert=!editableGrade();$('gradeAdd').disabled=!bound||p.nodes.length>=32;$('gradeReset').disabled=!editableGrade();$('gradePreview').disabled=!bound;$('gradeLut').disabled=!bound;$('gradeLutClear').disabled=!bound;
 $('gradeLutState').textContent=p.lut_cube?'LUT cargada · se aplica después del grafo':'Sin LUT';
 const ref=$('gradeReference'),old=ref.value;ref.replaceChildren(option('','Balance natural'),...(state?.tracks||[]).filter(t=>t.role==='video').flatMap(t=>t.items.filter(i=>i.id!==$('gradeClip').value).map(i=>option(i.id,i.name+' · '+t.id))));if([...ref.options].some(o=>o.value===old))ref.value=old;$('gradeAuto').disabled=!colorItem();
 drawCreativeReference();drawProfessionalGraph();drawCameraGroups();drawColorFields();
}
function addColorNode(){if(!colorBound()||colorDraft.program.nodes.length>=32)return;const p=colorDraft.program;p.nodes.push({op:'visual',input:p.output,grade:neutralGrade()});p.output=p.nodes.length;colorNode=p.nodes.length-1;colorChanged();drawColorNodes()}
function normalizeVisual(p){if(!p||p.domain!=='sdr'||!Array.isArray(p.nodes)||p.nodes.length>32||!Number.isInteger(p.output)||p.output<0||p.output>p.nodes.length)throw Error('Programa SDR no compatible');for(const n of p.nodes)if(n.op==='visual')n.grade={...neutralGrade(),...n.grade,primaries:{...neutralPrimaries(),...n.grade?.primaries}};return p}
$('gradeClip').onchange=()=>{invalidate();resetColorBinding()};
async function loadColor(){const item=colorItem();if(!item)throw Error('Selecciona un clip desbloqueado');invalidate();resetColorBinding();const epoch=formEpoch,stamp=state.status,v=await rpc({method:'color_read',revision:stamp.revision,document_sha256:stamp.document_sha256,id:item.id});if(epoch!==formEpoch||v.id!==item.id||v.source_sha256!==item.source_id||v.revision!==stamp.revision||v.document_sha256!==stamp.document_sha256||colorItem()?.id!==item.id)throw Error('Lectura obsoleta');
 if(v.program&&v.program.domain!=='sdr'){ $('gradeLoaded').textContent='Corrección HDR existente: no se sustituye desde este espacio SDR.';return }
 colorDraft={id:item.id,source:item.source_id,rev:stamp.revision,digest:stamp.document_sha256,program:normalizeVisual(v.program||blankProgram())};
 colorNode=colorDraft.program.nodes.length-1;$('gradeLoaded').textContent='Corrección cargada · revisión '+stamp.revision;
 if(colorNode<0)addColorNode();else{colorChanged();drawColorNodes()}
}
$('gradeLoad').onclick=()=>work(loadColor);
$('gradeNode').onchange=()=>{colorNode=Number($('gradeNode').value);drawColorNodes()};
$('gradeMixWeight').oninput=()=>{invalidate()};$('gradeMixWeight').onchange=()=>{if(!colorBound())return;const n=colorDraft.program.nodes[colorNode],v=Number($('gradeMixWeight').value);if(n?.op!=='mix'||$('gradeMixWeight').value===''||!Number.isFinite(v)||v<0||v>100){drawColorNodes();return}n.weight_ppm=Math.round(v*10000);colorChanged()};
$('gradeAdd').onclick=addColorNode;
$('gradeReset').onclick=()=>{if(!editableGrade())return;colorDraft.program.nodes[colorNode].grade=neutralGrade();colorChanged();drawColorNodes()};

$('gradeProgram').oninput=()=>{invalidate();clearColorProof()};
$('gradeLut').onchange=()=>work(async()=>{if(!colorBound())throw Error('Carga un clip primero');const f=$('gradeLut').files[0];if(!f)return;if(f.size>24000)throw Error('LUT supera 24 KB; máximo 9³ en este flujo');const draft=colorDraft,epoch=formEpoch,t=await f.text();if(draft!==colorDraft||epoch!==formEpoch||!colorBound())throw Error('LUT obsoleta');colorDraft.program.lut_cube=t;colorChanged();drawColorNodes();$('gradeLut').value=''});
$('gradeLutClear').onclick=()=>{if(colorBound()){colorDraft.program.lut_cube=null;colorChanged();drawColorNodes()}};
function numberControl(parent,label,value,min,max,step,change){
 const l=document.createElement('label'),e=document.createElement('input');l.textContent=label;e.type='number';e.min=min;e.max=max;e.step=step;e.value=value;e.oninput=()=>{invalidate();clearColorProof()};e.onchange=()=>{if(e.value===''||!Number.isFinite(Number(e.value))||Number(e.value)<min||Number(e.value)>max){e.value=value;say('Valor fuera de rango');return}change(Number(e.value));colorChanged()};l.append(e);parent.append(l);return e
}
function checkControl(parent,label,value,change){const l=document.createElement('label'),e=document.createElement('input');e.type='checkbox';e.checked=value;l.append(e,document.createTextNode(label));e.onchange=()=>{change(e.checked);colorChanged();drawColorFields()};parent.append(l)}
function drawColorFields(){
 const g=editableGrade();for(const id of ['gradePrimary','gradeLGGO','gradeWheels','gradeZones','gradeMatrix','gradeQualifier','gradePalette','gradeSpatial','gradeWarper','gradeRegion','gradeKeys','gradePoints'])$(id).replaceChildren();if(!g)return;
 const primary=[['Exposición (EV)','exposure_milli_ev',1000,-4,4,.1],['Saturación','saturation_ppm',1e6,0,3,.05],['Contraste','contrast_ppm',1e6,.4,2.5,.05],['Vibrance','vibrance_ppm',1e6,-1,1,.05],['Elevación de negros','black_lift_ppm',1e6,0,.2,.01],['Compresión de luces','shoulder_ppm',1e6,0,1,.05],['Protección de tonos cálidos','warm_protection_ppm',1e6,0,1,.05],['Intensidad','strength_ppm',1e6,0,1,.05]];
 for(const [l,k,d,min,max,step] of primary)numberControl($('gradePrimary'),l,g[k]/d,min,max,step,v=>g[k]=Math.round(v*d));
 // True primaries, separate from the original three tint wheels.
 for(const [key,label,min,max,neutral,amplitude]of [['lift_ppm','Lift',-.25,.25,0,.12],['gamma_ppm','Gamma',.25,4,1,.4],['gain_ppm','Gain',.25,4,1,.4],['offset_ppm','Offset',-.25,.25,0,.12]]){
  const section=document.createElement('div'),title=document.createElement('strong'),wheel=document.createElement('canvas');section.className='color-wheel';title.textContent=label;wheel.width=132;wheel.height=132;wheel.setAttribute('aria-label',label+' · balance RGB');section.append(title,wheel);$('gradeLGGO').append(section);
  const c=wheel.getContext('2d'),cx=66,cy=66,r=60;for(let h=0;h<360;h++){c.beginPath();c.moveTo(cx,cy);c.arc(cx,cy,r,h*Math.PI/180,(h+1.2)*Math.PI/180);c.closePath();c.fillStyle='hsl('+h+',85%,50%)';c.fill()}const fade=c.createRadialGradient(cx,cy,0,cx,cy,r);fade.addColorStop(0,'#aaa');fade.addColorStop(1,'#aaa0');c.fillStyle=fade;c.beginPath();c.arc(cx,cy,r,0,Math.PI*2);c.fill();
  const values=g.primaries[key].map(v=>v/1e6),mean=values.reduce((a,b)=>a+b,0)/3;
  const tx=(2*values[0]-values[1]-values[2])/3,ty=(values[1]-values[2])/Math.sqrt(3),len=Math.hypot(tx,ty),scale=len?Math.min(1,len/amplitude)*r/len:0;
  c.beginPath();c.arc(cx+tx*scale,cy+ty*scale,5,0,Math.PI*2);c.strokeStyle='#111';c.lineWidth=4;c.stroke();c.strokeStyle='#fff';c.lineWidth=2;c.stroke();
  wheel.onclick=e=>{const box=wheel.getBoundingClientRect(),x=(e.clientX-box.left)*132/box.width-cx,y=(e.clientY-box.top)*132/box.height-cy,amp=Math.min(1,Math.hypot(x,y)/r)*amplitude,angle=Math.atan2(y,x);g.primaries[key]=[0,2*Math.PI/3,4*Math.PI/3].map(t=>Math.round(Math.min(max,Math.max(min,mean+Math.cos(angle-t)*amp))*1e6));colorChanged();drawColorFields()};
  const master=document.createElement('div');master.className='color-master';section.append(master);numberControl(master,'Maestro',Number(mean.toFixed(3)),min,max,.01,v=>{g.primaries[key]=values.map(x=>Math.round(Math.min(max,Math.max(min,x+v-mean))*1e6));drawColorFields()});
  for(let k=0;k<3;k++)numberControl(section,['R','G','B'][k],values[k],min,max,.01,v=>g.primaries[key][k]=Math.round(v*1e6));
  const reset=document.createElement('button');reset.textContent='Neutralizar '+label;reset.className='color-master button';reset.onclick=()=>{g.primaries[key]=Array(3).fill(Math.round(neutral*1e6));colorChanged();drawColorFields()};section.append(reset);
 }
 for(let z=0;z<3;z++){
  const section=document.createElement('div'),title=document.createElement('strong'),wheel=document.createElement('canvas');section.className='color-wheel';title.textContent=['Sombras','Medios','Luces'][z];wheel.width=132;wheel.height=132;wheel.setAttribute('aria-label',title.textContent+' · tinte RGB');section.append(title,wheel);$('gradeWheels').append(section);
  const ctx=wheel.getContext('2d'),cx=66,cy=66,r=60;for(let h=0;h<360;h++){ctx.beginPath();ctx.moveTo(cx,cy);ctx.arc(cx,cy,r,h*Math.PI/180,(h+1.2)*Math.PI/180);ctx.closePath();ctx.fillStyle='hsl('+h+',85%,50%)';ctx.fill()}const fade=ctx.createRadialGradient(cx,cy,0,cx,cy,r);fade.addColorStop(0,'#aaa');fade.addColorStop(1,'#aaa0');ctx.fillStyle=fade;ctx.beginPath();ctx.arc(cx,cy,r,0,Math.PI*2);ctx.fill();const [red,green,blue]=g.tint_ppm[z].map(v=>v/1e6),tx=(2*red-green-blue)/3,ty=(green-blue)/Math.sqrt(3),len=Math.hypot(tx,ty),gain=len>0?Math.min(1,len/.35)*r/len:0;ctx.beginPath();ctx.arc(cx+tx*gain,cy+ty*gain,5,0,Math.PI*2);ctx.strokeStyle='#141414';ctx.lineWidth=4;ctx.stroke();ctx.strokeStyle='#fff';ctx.lineWidth=2;ctx.stroke();
  wheel.onclick=e=>{const box=wheel.getBoundingClientRect(),x=(e.clientX-box.left)*132/box.width-cx,y=(e.clientY-box.top)*132/box.height-cy,amp=Math.min(1,Math.hypot(x,y)/r)*.35,h=Math.atan2(y,x);g.tint_ppm[z]=[0,2*Math.PI/3,4*Math.PI/3].map(t=>Math.round(Math.cos(h-t)*amp*1e6));colorChanged();drawColorFields()};
  for(let c=0;c<3;c++)numberControl(section,['R','G','B'][c],g.tint_ppm[z][c]/1e6,-.35,.35,.01,v=>g.tint_ppm[z][c]=Math.round(v*1e6))
 }
 for(let k=0;k<7;k++)numberControl($('gradeZones'),['Negros profundos','Sombras','Sombras medias','Medios','Medios altos','Luces','Luces altas'][k]+' (EV)',g.zones_milli_ev[k]/1000,-3,3,.1,v=>g.zones_milli_ev[k]=Math.round(v*1000));
 for(let y=0;y<3;y++)for(let x=0;x<3;x++)numberControl($('gradeMatrix'),'Salida '+['R','G','B'][y]+' ← '+['R','G','B'][x],g.matrix_ppm[y][x]/1e6,-3,3,.05,v=>g.matrix_ppm[y][x]=Math.round(v*1e6));
 const qparent=$('gradeQualifier');checkControl(qparent,'Activar calificador',!!g.qualifier,on=>g.qualifier=on?{hue_deg:0,hue_width_deg:45,min_chroma_ppm:20000,luma_min_ppm:0,luma_max_ppm:1000000,feather_ppm:40000,invert:false}:null);
 if(g.qualifier){const q=g.qualifier;checkControl(qparent,'Limitar por tono',q.hue_deg!==null,on=>q.hue_deg=on?0:null);if(q.hue_deg!==null)numberControl(qparent,'Tono (°)',q.hue_deg,0,360,1,v=>q.hue_deg=Math.round(v));for(const [l,k,d,min,max,step]of [['Ancho (°)','hue_width_deg',1,1,180,1],['Croma mínimo','min_chroma_ppm',1e6,0,1,.01],['Luma mínima','luma_min_ppm',1e6,0,1,.01],['Luma máxima','luma_max_ppm',1e6,0,1,.01],['Suavidad','feather_ppm',1e6,.001,.5,.01]])numberControl(qparent,l,q[k]/d,min,max,step,v=>q[k]=Math.round(v*d));checkControl(qparent,'Invertir selección',q.invert,on=>q.invert=on)}
 const mparent=$('gradeRegion');checkControl(mparent,'Activar ventana',!!g.region,on=>{g.region=on?{center_ppm:[500000,500000],size_ppm:[500000,500000],feather_ppm:100000,ellipse:true,centers:[]}:null;if(!on)g.invert_region=false});
 if(g.region){const m=g.region;checkControl(mparent,'Elipse (desactivar = rectángulo)',m.ellipse,on=>m.ellipse=on);for(let k=0;k<2;k++){numberControl(mparent,'Centro '+['X','Y'][k],m.center_ppm[k]/1e6,0,1,.01,v=>m.center_ppm[k]=Math.round(v*1e6));numberControl(mparent,['Ancho','Alto'][k],m.size_ppm[k]/1e6,.001,4,.01,v=>m.size_ppm[k]=Math.round(v*1e6))}numberControl(mparent,'Feather',m.feather_ppm/1e6,0,1,.01,v=>m.feather_ppm=Math.round(v*1e6));checkControl(mparent,'Invertir ventana',g.invert_region,on=>g.invert_region=on)}
 const item=colorItem(),max=Math.max(0,item.end-item.start-1);for(const [k,v]of g.strength_keys.entries()){const row=document.createElement('div');row.className='color-point';numberControl(row,'Frame local',v.frame,0,max,1,n=>v.frame=Math.round(n));numberControl(row,'Intensidad',v.value/1e6,0,1,.01,n=>v.value=Math.round(n*1e6));const del=document.createElement('button');del.textContent='×';del.onclick=()=>{g.strength_keys.splice(k,1);colorChanged();drawColorFields()};row.append(del);$('gradeKeys').append(row)}
 drawProtectedGrade(g);drawSpatialGrade(g);drawWarper(g);drawCurve();
}
const curveNames=['Maestra','Rojo','Verde','Azul','Tono → Tono (°)','Tono → Croma','Tono → Luz','Luz → Croma','Croma → Croma','Croma → Luz'];
$('gradeCurve').replaceChildren(...curveNames.map((n,i)=>option(i,n)));
function curveSpec(g){const i=Number($('gradeCurve').value)||0;return {i,points:i===0?g.master_curve_ppm:i<4?g.channel_curves_ppm[i-1]:g.selective_curves[i-4],scale:i===4?1000:1e6,min:i===4?-180:i===6||i===9?-.5:0,max:i===4?180:i===6||i===9?.5:i>=5?3:1,neutral:i<4?null:i===4||i===6||i===9?0:1}}
function drawCurve(){
 const g=editableGrade(),c=$('gradeCurvePlot'),ctx=c.getContext('2d');ctx.clearRect(0,0,c.width,c.height);$('gradePoints').replaceChildren();if(!g)return;const q=curveSpec(g),w=c.width,h=c.height,px=x=>10+x*(w-20),py=y=>h-10-(y-q.min)/(q.max-q.min)*(h-20);
 ctx.fillStyle='#111821';ctx.fillRect(0,0,w,h);ctx.strokeStyle='#404958';for(let n=0;n<=4;n++){ctx.beginPath();ctx.moveTo(px(n/4),10);ctx.lineTo(px(n/4),h-10);ctx.moveTo(10,10+n*(h-20)/4);ctx.lineTo(w-10,10+n*(h-20)/4);ctx.stroke()}
 const points=q.points.length?q.points.map(p=>[p[0]/1e6,p[1]/q.scale]):[[0,q.neutral??0],[1,q.neutral??1]];ctx.strokeStyle='#a6a0f4';ctx.lineWidth=2;ctx.beginPath();points.forEach(([x,y],i)=>i?ctx.lineTo(px(x),py(y)):ctx.moveTo(px(x),py(y)));ctx.stroke();for(const [x,y]of points){ctx.fillStyle='#fff';ctx.beginPath();ctx.arc(px(x),py(y),3,0,Math.PI*2);ctx.fill()}
 for(const [i,p]of q.points.entries()){const row=document.createElement('div');row.className='color-point';numberControl(row,'Entrada',p[0]/1e6,0,1,.01,v=>{p[0]=Math.round(v*1e6);drawCurve()});numberControl(row,'Salida',p[1]/q.scale,q.min,q.max,q.i===4?1:.01,v=>{p[1]=Math.round(v*q.scale);drawCurve()});const del=document.createElement('button');del.textContent='×';del.onclick=()=>{q.points.splice(i,1);colorChanged();drawCurve()};row.append(del);$('gradePoints').append(row)}
}
$('gradeCurve').onchange=drawCurve;
$('gradeCurveReset').onclick=()=>{const g=editableGrade();if(g){curveSpec(g).points.length=0;colorChanged();drawCurve()}};
// New control points begin on the existing curve, not at black. For
// master/RGB an empty curve is identity, so preserve both endpoints.
function addCurvePoint(q){
 if(q.points.length>=128)return false;
 if(!q.points.length){if(q.neutral===null)q.points.push([0,0],[500000,500000],[1000000,1000000]);else q.points.push([500000,Math.round(q.neutral*q.scale)]);return true}
 const p=q.points,gaps=[];for(let i=1;i<p.length;i++)gaps.push([p[i-1][0],p[i][0],p[i-1][1],p[i][1]]);
 if(q.i===4||q.i===5||q.i===6){gaps.push([p[p.length-1][0],p[0][0]+1000000,p[p.length-1][1],p[0][1]])}
 else{gaps.push([0,p[0][0],p[0][1],p[0][1]],[p[p.length-1][0],1000000,p[p.length-1][1],p[p.length-1][1]])}
 gaps.sort((a,b)=>(b[1]-b[0])-(a[1]-a[0]));const [lo,hi,v0,v1]=gaps[0];if(hi-lo<2)return false;
 let x=Math.floor((lo+hi)/2),v=Math.round(v0+(v1-v0)*(x-lo)/(hi-lo));if(x>1000000)x-=1000000;
 if(p.some(k=>k[0]===x))return false;p.push([x,v]);p.sort((a,b)=>a[0]-b[0]);return true
}
$('gradePointAdd').onclick=()=>{const g=editableGrade();if(g&&addCurvePoint(curveSpec(g))){colorChanged();drawCurve()}};
let curveDrag=null;
$('gradeCurvePlot').onpointerdown=e=>{
 const g=editableGrade();if(!g||e.button!==0)return;
 const q=curveSpec(g),c=$('gradeCurvePlot'),rect=c.getBoundingClientRect(),px=(e.clientX-rect.left)*c.width/rect.width,py=(e.clientY-rect.top)*c.height/rect.height;
 if(!q.points.length&&!addCurvePoint(q))return;
 let best=-1,dist=Infinity;for(let i=0;i<q.points.length;i++){const [x,y]=q.points[i],dx=10+x/1e6*(c.width-20)-px,dy=c.height-10-(y/q.scale-q.min)/(q.max-q.min)*(c.height-20)-py,d=dx*dx+dy*dy;if(d<dist){dist=d;best=i}}
 if(best<0)return;curveDrag={grade:g,q,index:best,pointer:e.pointerId};c.setPointerCapture(e.pointerId);colorChanged();drawCurve();e.preventDefault();
};
$('gradeCurvePlot').onpointermove=e=>{
 const drag=curveDrag,c=$('gradeCurvePlot');if(!drag||drag.pointer!==e.pointerId||editableGrade()!==drag.grade||curveSpec(drag.grade).points!==drag.q.points)return;
 const {q,index:i}=drag,rect=c.getBoundingClientRect(),x=((e.clientX-rect.left)*c.width/rect.width-10)/(c.width-20),y=1-((e.clientY-rect.top)*c.height/rect.height-10)/(c.height-20),lo=i===0?0:q.points[i-1][0]+1,hi=i+1===q.points.length?1000000:q.points[i+1][0]-1;
 q.points[i][0]=Math.min(hi,Math.max(lo,Math.round(x*1e6)));q.points[i][1]=Math.round((q.min+Math.min(1,Math.max(0,y))*(q.max-q.min))*q.scale);colorChanged();drawCurve();
};
$('gradeCurvePlot').onpointerup=$('gradeCurvePlot').onpointercancel=()=>{curveDrag=null};
$('gradeKeyAdd').onclick=()=>{const g=editableGrade();if(!g)return;const max=colorItem().end-colorItem().start-1;if(g.strength_keys.length>=256)return;let f=0;while(g.strength_keys.some(k=>k.frame===f)&&f<=max)f++;if(f>max)return;g.strength_keys.push({frame:f,value:g.strength_ppm});g.strength_keys.sort((a,b)=>a.frame-b.frame);colorChanged();drawColorFields()};
function decodeColorProof(hex){
 if(typeof hex!=='string'||hex.length>1400000||hex.length%2||!/^[0-9a-f]+$/.test(hex))throw Error('Prueba cromática inválida');const a=new Uint8Array(hex.length/2);for(let i=0;i<a.length;i++)a[i]=parseInt(hex.slice(i*2,i*2+2),16);
 let pos=0;const line=()=>{const start=pos;while(pos<a.length&&a[pos]!==10&&pos-start<64)pos++;if(a[pos]!==10)throw Error('Cabecera PPM');return new TextDecoder().decode(a.subarray(start,pos++))};
 if(line()!=='P6')throw Error('Formato de prueba');const [w,h]=line().split(' ').map(Number);if(line()!=='255'||!Number.isInteger(w)||!Number.isInteger(h)||w<1||h<1||w>480||h>480||a.length-pos!==w*h*3)throw Error('Geometría de prueba');return {w,h,rgb:a.subarray(pos)}
}
function drawColorProof(){
 if(!colorProof)return;const f=colorProof[colorSide],c=$('gradeImage');c.width=f.w;c.height=f.h;const ctx=c.getContext('2d'),img=ctx.createImageData(f.w,f.h);
 for(let i=0,j=0;i<img.data.length;i+=4,j+=3){img.data[i]=f.rgb[j];img.data[i+1]=f.rgb[j+1];img.data[i+2]=f.rgb[j+2];img.data[i+3]=255}ctx.putImageData(img,0,0);
 $('gradeBefore').setAttribute('aria-pressed',String(colorSide==='before'));$('gradeAfter').setAttribute('aria-pressed',String(colorSide==='after'));
 const s=$('gradeScopePlot'),g=s.getContext('2d'),W=s.width,H=s.height,mode=$('gradeScope').value;g.fillStyle='#101821';g.fillRect(0,0,W,H);g.strokeStyle='#38404d';for(let k=1;k<4;k++){g.beginPath();g.moveTo(0,H*k/4);g.lineTo(W,H*k/4);g.stroke()}
 const stats=colorProof.scopes[colorSide],density=new Float64Array(W*H*3);
 function point(x,y,ch,n){x=Math.min(W-1,Math.max(0,Math.floor(x)));y=Math.min(H-1,Math.max(0,Math.floor(y)));density[(y*W+x)*3+ch]+=n}
 if(mode==='hist'){const hist=[stats.histogram.r,stats.histogram.g,stats.histogram.b];let peak=1;for(const h of hist)for(const n of h)peak=Math.max(peak,n);hist.forEach((h,k)=>{g.strokeStyle=['#ff7474','#73f3a6','#779aff'][k];g.beginPath();h.forEach((n,i)=>{const x=i*(W-1)/255,y=(H-1)*(1-n/peak);if(i)g.lineTo(x,y);else g.moveTo(x,y)});g.stroke()});return}
 if(mode==='vector'){const v=stats.vectorscope;for(let y=0;y<v.size;y++)for(let x=0;x<v.size;x++)point(x*(W-1)/(v.size-1),y*(H-1)/(v.size-1),1,v.data[y*v.size+x])}
 else {const traces=mode==='parade'?stats.parade.traces:stats.waveform.traces;for(const [k,t]of traces.entries())for(let y=0;y<t.rows;y++)for(let x=0;x<t.cols;x++){const xpos=(x/Math.max(1,t.cols-1)+k)/traces.length*(W-1);point(xpos,(1-y/(t.rows-1))*(H-1),mode==='parade'?k:1,t.data[y*t.cols+x])}}
 const out=g.getImageData(0,0,W,H);let peak=1;for(const n of density)peak=Math.max(peak,n);for(let i=0;i<W*H;i++){for(let k=0;k<3;k++){const d=density[i*3+k];if(d)out.data[i*4+k]=Math.max(out.data[i*4+k],Math.round(255*Math.log1p(d)/Math.log1p(peak)))}out.data[i*4+3]=255}g.putImageData(out,0,0)
}
$('gradeBefore').onclick=()=>{colorSide='before';drawColorProof()};$('gradeAfter').onclick=()=>{colorSide='after';drawColorProof()};$('gradeScope').onchange=drawColorProof;
async function previewColor(){
 const item=colorItem();if(!item||!colorBound())throw Error('Carga la corrección vigente del clip');
 if($('gradeProgram').value!==JSON.stringify(colorDraft.program))throw Error('Carga el programa manual o vuelve a editar visualmente antes de validar');
 const program=structuredClone(colorDraft.program),op={op:'set_color_program',id:item.id,source_sha256:item.source_id,program};
 invalidate();clearColorProof();const epoch=formEpoch,request=req({action:'edit',ops:[op]}),frame=Math.max(item.start,Math.min(item.end-1,integer('frame')));
 const v=await rpc({method:'color_preview',request,frame,visual:true});if(epoch!==formEpoch||!colorBound()||v.frame!==frame||v.revision!==colorDraft.rev||v.document_sha256!==colorDraft.digest)throw Error('Prueba obsoleta');
 const before=decodeColorProof(v.before_ppm_hex),after=decodeColorProof(v.after_ppm_hex);
 const impact=await rpc({method:'preview_impact',request});if(epoch!==formEpoch||!colorBound()||impact.receipt.document_sha256!==v.proposed_document_sha256)throw Error('La propuesta cambió');
 colorProof={before,after,scopes:{before:v.before,after:v.after}};colorSide='after';$('gradeCompare').hidden=false;drawColorProof();
 prepared=request;preparedImpact=impact;$('receipt').textContent=JSON.stringify(impact,null,2);$('commit').disabled=false;$('cancelEdit').disabled=false;drawImpact(impact);
 $('gradeReport').textContent='Cuadro '+v.frame+' · compara la imagen original y el resultado.';say('Corrección comparada · confirma para guardar');
}
$('gradePreview').onclick=()=>work(previewColor);

// Insert the automatic grade at source slot zero, retaining all graph
// dependencies and LUT. Re-running replaces the existing first automatic node.
function insertAutoGrade(p,grade){
 const next=structuredClone(p),g={...neutralGrade(),...grade,primaries:{...neutralPrimaries(),...grade.primaries},auto_origin:true};
 const autos=next.nodes.map((n,i)=>n.op==='visual'&&n.grade.auto_origin?i:-1).filter(i=>i>=0);
 if(autos.length){if(autos.length!==1||autos[0]!==0||next.nodes[0].input!==0)throw Error('Ya existe una corrección automática no inicial; edítala manualmente');next.nodes[0].grade=g;return next}
 if(next.nodes.length>=32)throw Error('Grafo completo: no se puede añadir ajuste');
 next.nodes=next.nodes.map(n=>{if(n.op==='mix')return {...n,a:n.a+1,b:n.b+1};return {...n,input:n.input+1}});
 next.nodes.unshift({op:'visual',input:0,grade:g});next.output++;return next
}
function protectedHue(hex){
 if(!/^#[0-9a-f]{6}$/i.test(hex))throw Error('Color inválido');
 const rgb=[1,3,5].map(i=>parseInt(hex.slice(i,i+2),16)/255).map(v=>v<=0.04045?v/12.92:Math.pow((v+0.055)/1.055,2.4));
 const hi=Math.max(...rgb),lo=Math.min(...rgb),d=hi-lo;if(d<1e-6)return null;
 const h=hi===rgb[0]?(rgb[1]-rgb[2])/d:hi===rgb[1]?2+(rgb[2]-rgb[0])/d:4+(rgb[0]-rgb[1])/d;
 return Math.round((h*60+360)%360)%360
}
$('gradeProtectColor').oninput=()=>{invalidate();$('gradeAdvice').textContent='';const h=protectedHue($('gradeProtectColor').value);if(h===null){$('gradeProtect').checked=false;say('Elige un color cromático; un gris no tiene tono definido');return}$('gradeProtectHue').value=h;$('gradeProtect').checked=true};
for(const id of ['gradeReference','gradeAutoStrength','gradeProtect','gradeProtectHue'])$(id).oninput=()=>{invalidate();$('gradeAdvice').textContent=''};
$('gradeAuto').onclick=()=>work(async()=>{
 if(!colorBound())await loadColor();if(!colorBound())throw Error('No hay clip SDR editable');
 if($('gradeProgram').value!==JSON.stringify(colorDraft.program))throw Error('Carga primero el programa manual');
 invalidate();const draft=colorDraft,epoch=formEpoch,item=colorItem(),reference=$('gradeReference').value||null,protect=$('gradeProtect').checked?Number($('gradeProtectHue').value):null;
 if(protect!==null&&(!Number.isInteger(protect)||protect<0||protect>360||$('gradeProtectHue').value===''))throw Error('Tono protegido inválido');
 const strength=Math.round(Number($('gradeAutoStrength').value)*10000);
 say('Analizando muestras originales…');
 const v=await rpc({method:'color_advise',revision:draft.rev,document_sha256:draft.digest,id:item.id,reference,strength,protect_hue:protect});
 if(epoch!==formEpoch||draft!==colorDraft||!colorBound()||v.id!==item.id||v.source_sha256!==item.source_id||v.revision!==draft.rev||v.document_sha256!==draft.digest)throw Error('Diagnóstico obsoleto');
 const a=v.advice;
 $('gradeAdvice').textContent='Muestras: '+v.sample_frames_local.length+' · '+(a.accepted?'Propuesta disponible':'Sin cambio seguro')+'\nMediana lineal: '+a.before.p50.toFixed(3)+' → '+a.after.p50.toFixed(3)+'\nP05/P95: '+a.before.p05.toFixed(3)+' / '+a.before.p95.toFixed(3)+'\nPíxeles cercanos al blanco: '+(a.before.white_fraction*100).toFixed(2)+'% → '+(a.after.white_fraction*100).toFixed(2)+'%\nDispersión temporal: '+a.before.temporal_ev_span.toFixed(2)+' EV\nObjetivo heurístico: '+a.objective_before.toFixed(3)+' → '+a.objective_after.toFixed(3)+'\nEvidencia de balance: '+(a.before.neutral_fraction*100).toFixed(1)+'% neutros candidatos\n'+a.reason;
 if(!a.accepted){say('No se encontró una mejora segura; corrección conservada');return}
 draft.program=insertAutoGrade(draft.program,a.grade);colorNode=0;colorChanged();drawColorNodes();
 await previewColor();
});
$('gradeCalibrate').onclick=()=>work(async()=>{
 const v=await rpc({method:'color_calibrate'});$('gradeCalibration').textContent=v.passed?'Patrones digitales correctos':'Revisa los instrumentos de color';say(v.passed?'Patrones digitales verificados; calibración física no medida':'Instrumentos sin cualificar');
});


// Independent sequence adjustment records live in the journal, not in source
// video clips. Each visual lane has a stable interval and selection.
let adjustmentDraft=null;
function drawAdjustmentLanes(){
 for(const a of state.color_adjustments||[]){
  const row=document.createElement('div'),label=document.createElement('label'),rail=document.createElement('div'),band=document.createElement('button'),head=document.createElement('i');
  row.className='track color-adjustment-track';label.textContent='FX · '+a.name;rail.className='rail';band.className='color-adjustment-band';band.dataset.start=a.start;band.dataset.end=a.end;band.textContent=a.name+(a.enabled?'':' · desactivada');band.title=a.start+'–'+a.end+' f · ajuste independiente';head.className='playhead-native';
  band.onclick=()=>{if(busy||closed||playing)return;invalidate();workspace('color');$('gradeAdjSelect').value=a.id;loadAdjustment();setMonitorFrame(a.start)};
  rail.append(band,head);row.append(label,rail);$('tracks').prepend(row)
 }
}
function drawAdjustmentControls(){
 if(!state)return;const sel=$('gradeAdjSelect'),old=sel.value;sel.replaceChildren(option('','Nueva capa'),...(state.color_adjustments||[]).map(a=>option(a.id,a.name)));if([...sel.options].some(o=>o.value===old))sel.value=old;
 $('gradeAdjStart').max=Math.max(0,state.frames-1);$('gradeAdjEnd').max=state.frames;loadAdjustment()
}
function loadAdjustment(){
 if(!state)return;const a=(state.color_adjustments||[]).find(a=>a.id===$('gradeAdjSelect').value);
 const head=Math.min(state.frames-1,Number($('frame').value)||0);
 adjustmentDraft=a?structuredClone(a):{id:'grade:'+crypto.randomUUID(),name:'Ajuste de color',start:Math.max(0,head),end:Math.min(state.frames,head+Math.max(1,Math.round(fps()))),enabled:true,grade:neutralGrade()};
 adjustmentDraft.grade={...neutralGrade(),...adjustmentDraft.grade,primaries:{...neutralPrimaries(),...adjustmentDraft.grade.primaries}};
 drawAdjustmentFields();$('gradeAdjRemove').disabled=!a;
}
function drawAdjustmentFields(){
 const a=adjustmentDraft;if(!a)return;
 for(const [id,v]of [['gradeAdjName',a.name],['gradeAdjStart',a.start],['gradeAdjEnd',a.end],['gradeAdjEv',a.grade.exposure_milli_ev/1000],['gradeAdjSat',a.grade.saturation_ppm/1e6],['gradeAdjContrast',a.grade.contrast_ppm/1e6],['gradeAdjStrength',a.grade.strength_ppm/1e6]])$(id).value=v;
 $('gradeAdjEnabled').checked=a.enabled;
}
$('gradeAdjSelect').onchange=()=>{invalidate();loadAdjustment()};
for(const id of ['gradeAdjName','gradeAdjStart','gradeAdjEnd','gradeAdjEnabled','gradeAdjEv','gradeAdjSat','gradeAdjContrast','gradeAdjStrength'])$(id).oninput=invalidate;
$('gradeAdjCopy').onclick=()=>{
 const g=editableGrade();if(!g||!adjustmentDraft){say('Carga y selecciona un ajuste visual primero');return}
 if(g.spatial){say('Una máscara de fuente no se puede copiar a una capa de secuencia');return}
 adjustmentDraft.grade=structuredClone(g);adjustmentDraft.grade.auto_origin=false;
 // Copy grade only, not the selected interval or its identity.
 for(const [id,v]of [['gradeAdjEv',g.exposure_milli_ev/1000],['gradeAdjSat',g.saturation_ppm/1e6],['gradeAdjContrast',g.contrast_ppm/1e6],['gradeAdjStrength',g.strength_ppm/1e6]])$(id).value=v;
 invalidate();$('gradeAdjInfo').textContent='Ajuste visual copiado, incluidos sus controles avanzados; valida el intervalo antes de confirmar.'
};
function adjustmentFromFields(){
 if(!state||!adjustmentDraft)throw Error('No hay secuencia');
 const a=structuredClone(adjustmentDraft),num=(id,min,max)=>{const e=$(id),v=Number(e.value);if(e.value===''||!Number.isFinite(v)||v<min||v>max)throw Error('Valor de capa fuera de rango');return v};
 a.name=$('gradeAdjName').value.trim();a.start=integer('gradeAdjStart');a.end=integer('gradeAdjEnd');a.enabled=$('gradeAdjEnabled').checked;
 if(!a.name||a.start>=a.end||a.end>state.frames)throw Error('Intervalo de capa inválido');
 a.grade.exposure_milli_ev=Math.round(num('gradeAdjEv',-4,4)*1000);a.grade.saturation_ppm=Math.round(num('gradeAdjSat',0,3)*1e6);a.grade.contrast_ppm=Math.round(num('gradeAdjContrast',.4,2.5)*1e6);a.grade.strength_ppm=Math.round(num('gradeAdjStrength',0,1)*1e6);a.grade.auto_origin=false;return a;
}
$('gradeAdjPreview').onclick=()=>work(async()=>{
 const a=adjustmentFromFields(),stamp=state.status,frame=Math.max(a.start,Math.min(a.end-1,integer('frame')));
 invalidate();const epoch=formEpoch,request=req({action:'edit',ops:[{op:'set_timeline_color',adjustment:a}]});
 const v=await rpc({method:'color_preview',request,frame,visual:true});
 if(epoch!==formEpoch||v.revision!==stamp.revision||v.document_sha256!==stamp.document_sha256||v.frame!==frame)throw Error('Prueba de capa obsoleta');
 const before=decodeColorProof(v.before_ppm_hex),after=decodeColorProof(v.after_ppm_hex),impact=await rpc({method:'preview_impact',request});
 if(epoch!==formEpoch||impact.receipt.document_sha256!==v.proposed_document_sha256)throw Error('Propuesta cambió');
 colorProof={before,after,scopes:{before:v.before,after:v.after}};colorSide='after';$('gradeCompare').hidden=false;drawColorProof();
 prepared=request;preparedImpact=impact;$('receipt').textContent=JSON.stringify(impact,null,2);$('commit').disabled=false;$('cancelEdit').disabled=false;drawImpact(impact);
 $('gradeReport').textContent='Capa independiente · '+a.name+' · '+a.start+'–'+a.end+' f · antes de gráficos';say('Capa comparada · confirma para guardar')
});
$('gradeAdjRemove').onclick=()=>work(async()=>{const id=$('gradeAdjSelect').value;if(!id)throw Error('Selecciona una capa existente');await previewOps([{op:'remove_timeline_color',id}])});


// Creative recipes are portable data, compiled on the backend into ordinary
// professional nodes. Repeated previews use an unmodified draft base.
const creativeStyles=[['natural','Natural'],['cinema','Cinematográfico'],['editorial','Editorial'],['warm','Cálido'],['noir','Monocromático'],['product','Producto']];
const creativeParams=[['mix','Mezcla A → B',0,100,0],['intensity','Intensidad',0,100,80],['depth','Profundidad',-100,100,0],['warmth','Calidez',-100,100,0],['color','Riqueza cromática',-100,100,0],['softness','Suavidad tonal',-100,100,0],['warm','Protección de tonos cálidos',0,100,0]];
let creativePalette=[],creativeDraft=null;
for(const id of ['creativeA','creativeB'])$(id).replaceChildren(...creativeStyles.map(([v,n])=>option(v,n)));
$('creativeB').value='cinema';
for(const [k,label,min,max,v]of creativeParams){const l=document.createElement('label'),e=document.createElement('input'),out=document.createElement('span');l.textContent=label+' ';out.id='creativeValue'+k;out.textContent=v;e.id='creativeParam'+k;e.type='range';e.min=min;e.max=max;e.value=v;e.oninput=()=>{out.textContent=e.value;invalidate();$('creativeReport').textContent='Parámetros modificados · vuelve a probar el look'};l.append(out,e);$('creativeSliders').append(l)}
function clearCreativeBinding(){creativeDraft=null;$('creativeReport').textContent='';$('creativeMatchReport').textContent='';for(const id of ['creativeLeft','creativeRight','creativeLeftScope','creativeRightScope']){const c=$(id);c.getContext('2d').clearRect(0,0,c.width,c.height)}}
function drawCreativeReference(){
 const e=$('creativeReference'),old=e.value;e.replaceChildren(option('','Selecciona referencia'),...(state?.tracks||[]).filter(t=>t.role==='video').flatMap(t=>t.items.filter(i=>i.id!==$('gradeClip').value).map(i=>option(i.id,t.id+' · '+i.name))));if([...e.options].some(o=>o.value===old))e.value=old;
 $('creativeCompare').disabled=!colorItem()||e.options.length<2;$('creativeApply').disabled=!colorItem();
}
function drawCreativePalette(){const out=$('creativePalette');out.replaceChildren();for(const [i,p]of creativePalette.entries()){const row=document.createElement('div');row.className='color-point';const name=document.createElement('span');name.textContent=p.hue_deg+'°';name.style.borderLeft='12px solid hsl('+p.hue_deg+',70%,50%)';row.append(name);const v=document.createElement('input');v.type='number';v.min=1;v.max=90;v.value=p.width_deg;v.setAttribute('aria-label','Ancho de protección');v.onchange=()=>{const n=Number(v.value);if(Number.isInteger(n)&&n>=1&&n<=90){p.width_deg=n;invalidate()}else v.value=p.width_deg};const del=document.createElement('button');del.textContent='×';del.onclick=()=>{creativePalette.splice(i,1);invalidate();drawCreativePalette()};row.append(v,del);out.append(row)}}
$('creativeProtect').onclick=()=>{if(creativePalette.length>=8){say('Máximo ocho colores protegidos');return}const h=protectedHue($('creativeColor').value);if(h===null){say('Elige un color cromático');return}if(creativePalette.some(p=>p.hue_deg===h))return;creativePalette.push({hue_deg:h,width_deg:25,min_chroma_ppm:20000});invalidate();drawCreativePalette()};
function drawProtectedGrade(g){const parent=$('gradePalette');for(const [i,p]of (g.protected_colors||[]).entries()){const row=document.createElement('div');row.className='color-point';numberControl(row,'Tono',p.hue_deg,0,360,1,v=>p.hue_deg=Math.round(v));numberControl(row,'Ancho',p.width_deg,1,90,1,v=>p.width_deg=Math.round(v));const del=document.createElement('button');del.textContent='×';del.onclick=()=>{g.protected_colors.splice(i,1);colorChanged();drawColorFields()};row.append(del);parent.append(row)}const add=document.createElement('button');add.textContent='Añadir tono protegido';add.disabled=(g.protected_colors||[]).length>=8;add.onclick=()=>{(g.protected_colors??=[]).push({hue_deg:0,width_deg:25,min_chroma_ppm:20000});colorChanged();drawColorFields()};parent.append(add)}
function readRecipe(){const n=k=>Number($('creativeParam'+k).value);return validateRecipe({version:1,name:$('creativeName').value.trim(),client:$('creativeClient').value.trim(),style:$('creativeA').value,second:$('creativeB').value,mix_ppm:n('mix')*10000,intensity_ppm:n('intensity')*10000,depth:n('depth'),warmth:n('warmth'),color:n('color'),softness:n('softness'),preserve_warm_ppm:n('warm')*10000,adaptive:$('creativeAdaptive').checked,palette:structuredClone(creativePalette)})}
function validateRecipe(p){
 const keys=['version','name','client','style','second','mix_ppm','intensity_ppm','depth','warmth','color','softness','preserve_warm_ppm','adaptive','palette'];
 if(!p||typeof p!=='object'||Array.isArray(p)||Object.keys(p).length!==keys.length||keys.some(k=>!Object.hasOwn(p,k))||p.version!==1||typeof p.name!=='string'||!p.name.trim()||p.name.length>80||typeof p.client!=='string'||p.client.length>80||/[\x00-\x1f\x7f]/.test(p.name+p.client)||![p.style,p.second].every(s=>creativeStyles.some(([v])=>v===s))||typeof p.adaptive!=='boolean')throw Error('Perfil creativo no válido');
 const bounded=(v,a,b)=>Number.isInteger(v)&&v>=a&&v<=b;
 if(!['mix_ppm','intensity_ppm','preserve_warm_ppm'].every(k=>bounded(p[k],0,1000000)&&p[k]%10000===0)||!['depth','warmth','color','softness'].every(k=>bounded(p[k],-100,100))||!Array.isArray(p.palette)||p.palette.length>8||p.palette.some(c=>!c||Object.keys(c).length!==3||!bounded(c.hue_deg,0,360)||!bounded(c.width_deg,1,90)||!bounded(c.min_chroma_ppm,1000,500000)))throw Error('Parámetros de perfil fuera de rango');
 return p
}
function loadRecipe(p){p=validateRecipe(p);$('creativeName').value=p.name;$('creativeClient').value=p.client;$('creativeA').value=p.style;$('creativeB').value=p.second;$('creativeAdaptive').checked=p.adaptive;
 for(const [k,v]of [['mix',p.mix_ppm/10000],['intensity',p.intensity_ppm/10000],['depth',p.depth],['warmth',p.warmth],['color',p.color],['softness',p.softness],['warm',p.preserve_warm_ppm/10000]]){$('creativeParam'+k).value=v;$('creativeValue'+k).textContent=v}
 creativePalette=structuredClone(p.palette);drawCreativePalette();invalidate();$('creativeReport').textContent='Perfil recuperado · listo para probar'}
for(const id of ['creativeName','creativeClient','creativeA','creativeB','creativeAdaptive'])$(id).oninput=()=>{invalidate();$('creativeReport').textContent='Perfil modificado · vuelve a probar'};
$('creativeSave').onclick=()=>work(async()=>{const p=readRecipe(),blob=new Blob([JSON.stringify(p,null,2)],{type:'application/json'}),url=URL.createObjectURL(blob),a=document.createElement('a');a.href=url;a.download=(p.name.replace(/[^a-zA-Z0-9_-]/g,'_')||'color')+'.edit-color.json';a.click();setTimeout(()=>URL.revokeObjectURL(url),1000);say('Perfil portátil preparado para guardar')});
$('creativeImport').onchange=()=>work(async()=>{const file=$('creativeImport').files[0];if(!file)return;if(file.size>16384)throw Error('Perfil supera el límite');const epoch=formEpoch,p=JSON.parse(await file.text());if(epoch!==formEpoch)throw Error('Perfil obsoleto');loadRecipe(p);$('creativeImport').value=''});
$('creativeApply').onclick=()=>work(async()=>{
 if(!colorBound())await loadColor();if(!colorBound())throw Error('Selecciona clip SDR');
 if($('gradeProgram').value!==JSON.stringify(colorDraft.program))throw Error('Vuelve a cargar el color del clip');
 const draft=colorDraft,recipe=readRecipe(),current=JSON.stringify(draft.program),base=creativeDraft&&creativeDraft.draft===draft&&creativeDraft.result===current?creativeDraft.base:structuredClone(draft.program);
 invalidate();const epoch=formEpoch,item=colorItem(),v=await rpc({method:'creative_propose',revision:draft.rev,document_sha256:draft.digest,id:item.id,base,recipe});
 if(epoch!==formEpoch||draft!==colorDraft||!colorBound()||v.id!==item.id||v.source_sha256!==item.source_id||v.revision!==draft.rev||v.document_sha256!==draft.digest)throw Error('Propuesta obsoleta');
 const p=v.proposal;$('creativeReport').textContent='Muestras: '+v.sample_frames_local.length+' · '+(p.accepted?'Look propuesto':'No se encontró intensidad segura')+'\nIntensidad relativa: '+(p.cap_ppm/10000)+'%\nFracción próxima al blanco: '+(100*p.before.white_fraction).toFixed(2)+'% → '+(100*p.after.white_fraction).toFixed(2)+'%\nFracción próxima al negro: '+(100*p.before.black_fraction).toFixed(2)+'% → '+(100*p.after.black_fraction).toFixed(2)+'%';
 if(!p.accepted){say('Sin cambio seguro');return}
 draft.program=normalizeVisual(p.program);creativeDraft={draft,base,result:JSON.stringify(draft.program)};colorNode=draft.program.nodes.findLastIndex(n=>n.op==='visual');colorChanged();drawColorNodes();await previewColor()
});
function drawSourceParade(id,parade){const c=$(id),g=c.getContext('2d'),w=c.width,h=c.height;g.fillStyle='#10131a';g.fillRect(0,0,w,h);g.strokeStyle='#404652';for(const v of [0,.25,.5,.75,1]){g.beginPath();g.moveTo(0,(1-v)*(h-1));g.lineTo(w,(1-v)*(h-1));g.stroke()}if(!parade||!Array.isArray(parade.traces)||parade.traces.length!==3)return;for(const [ch,t]of parade.traces.entries()){let peak=1;for(const n of t.data)peak=Math.max(peak,n);g.fillStyle=['#ff5555','#77ee88','#6699ff'][ch];for(let y=0;y<t.rows;y++)for(let x=0;x<t.cols;x++){const n=t.data[y*t.cols+x];if(n){g.globalAlpha=Math.log1p(n)/Math.log1p(peak);g.fillRect((ch+x/t.cols)*w/3,(1-y/Math.max(1,t.rows-1))*(h-1),Math.max(1,w/(3*t.cols)),1)}}}g.globalAlpha=1}
function drawSourceStill(id,hex){const f=decodeColorProof(hex),c=$(id);c.width=f.w;c.height=f.h;const ctx=c.getContext('2d'),im=ctx.createImageData(f.w,f.h);for(let i=0,j=0;i<im.data.length;i+=4,j+=3){im.data[i]=f.rgb[j];im.data[i+1]=f.rgb[j+1];im.data[i+2]=f.rgb[j+2];im.data[i+3]=255}ctx.putImageData(im,0,0)}
$('creativeReference').onchange=()=>{clearCalibration();$('creativeMatchReport').textContent='';for(const id of ['creativeLeft','creativeRight','creativeLeftScope','creativeRightScope']){const c=$(id);c.getContext('2d').clearRect(0,0,c.width,c.height)}};
$('creativeCompare').onclick=()=>work(async()=>{
 const item=colorItem(),right=$('creativeReference').value;if(!item||!right||item.id===right)throw Error('Selecciona dos tomas');
 const stamp=state.status,v=await rpc({method:'color_compare_sources',revision:stamp.revision,document_sha256:stamp.document_sha256,left:item.id,right,frame:integer('frame')});
 if(v.revision!==state.status.revision||v.document_sha256!==state.status.document_sha256||v.left.id!==colorItem()?.id||v.right.id!==$('creativeReference').value)throw Error('Comparación obsoleta');
 captureCalibration(v);drawSourceStill('creativeLeft',v.left.ppm_hex);drawSourceStill('creativeRight',v.right.ppm_hex);drawSourceParade('creativeLeftScope',v.left.parade);drawSourceParade('creativeRightScope',v.right.parade);
 const a=v.left.diagnosis,b=v.right.diagnosis,delta=Math.log2(Math.max(.001,b.p50)/Math.max(.001,a.p50));$('creativeMatchReport').textContent='Diferencia mediana: '+delta.toFixed(2)+' EV\nP05–P95 izquierda: '+a.p05.toFixed(3)+'–'+a.p95.toFixed(3)+'\nP05–P95 derecha: '+b.p05.toFixed(3)+'–'+b.p95.toFixed(3)+'\nNeutros candidatos: '+(100*a.neutral_fraction).toFixed(1)+'% / '+(100*b.neutral_fraction).toFixed(1)+'%\n'+v.scope+'';
});


$('creativeBatch').onclick=()=>work(async()=>{
 const items=(state?.tracks||[]).filter(t=>t.role==='video').flatMap(t=>t.items).filter(i=>selection.has(i.id));
 if(items.length<2||items.length>8||items.length!==selection.size||items.some(i=>i.locked))throw Error('Selecciona con Shift de 2 a 8 clips de vídeo desbloqueados');
 const recipe=readRecipe(),stamp=state.status;invalidate();const epoch=formEpoch,ops=[],report=[];
 const check=()=>{if(epoch!==formEpoch||state.status.revision!==stamp.revision||state.status.document_sha256!==stamp.document_sha256)throw Error('Selección o revisión cambió')};
 for(const [index,item]of items.entries()){
  say('Evaluando look '+(index+1)+'/'+items.length);
  const read=await rpc({method:'color_read',revision:stamp.revision,document_sha256:stamp.document_sha256,id:item.id});check();
  if(read.id!==item.id||read.source_sha256!==item.source_id||read.revision!==stamp.revision||read.document_sha256!==stamp.document_sha256)throw Error('Identidad de clip cambió');
  const base=read.program||blankProgram();if(base.domain!=='sdr')throw Error('El lote contiene una corrección HDR');
  const v=await rpc({method:'creative_propose',revision:stamp.revision,document_sha256:stamp.document_sha256,id:item.id,base,recipe});check();
  if(v.id!==item.id||v.source_sha256!==item.source_id||v.revision!==stamp.revision||v.document_sha256!==stamp.document_sha256)throw Error('Propuesta obsoleta');
  if(!v.proposal.accepted)throw Error('Lote detenido: '+item.name+' sin intensidad segura. Ningún clip modificado.');
  ops.push({op:'set_color_program',id:item.id,source_sha256:item.source_id,program:v.proposal.program});report.push(item.name+' · '+(v.proposal.cap_ppm/10000)+'% relativo · '+v.sample_frames_local.length+' muestras')
 }
 const head=items.find(i=>i.start<=integer('frame')&&integer('frame')<i.end)||items[0],frame=Math.max(head.start,Math.min(head.end-1,integer('frame')));
 const request=req({action:'edit',ops}),v=await rpc({method:'color_preview',request,frame,visual:true});check();
 if(v.revision!==stamp.revision||v.document_sha256!==stamp.document_sha256||v.frame!==frame)throw Error('Prueba de lote obsoleta');
 const before=decodeColorProof(v.before_ppm_hex),after=decodeColorProof(v.after_ppm_hex),impact=await rpc({method:'preview_impact',request});check();
 if(impact.receipt.document_sha256!==v.proposed_document_sha256)throw Error('Propuesta de lote cambió');
 colorProof={before,after,scopes:{before:v.before,after:v.after}};colorSide='after';$('gradeCompare').hidden=false;drawColorProof();
 prepared=request;preparedImpact=impact;$('receipt').textContent=JSON.stringify(impact,null,2);$('commit').disabled=false;$('cancelEdit').disabled=false;drawImpact(impact);
 $('creativeReport').textContent='Lote completo pendiente de confirmar · '+ops.length+' clips\n'+report.join('\n')+'\nA/B compuesto del frame '+frame+'; los demás clips tienen evaluación por muestras, no una prueba de composición completa.';
 say('Look de grupo validado; confirmar aplica una sola edición reversible')
});


// Spatial corrections change color-node coverage, not the clip alpha.
let spatialSession=null,spatialCandidate=null,spatialStroke=null,spatialApplied=null;
function clearSpatialBinding(){
 spatialSession=null;spatialCandidate=null;spatialStroke=null;spatialApplied=null;
 $('spatialStamp').textContent='Sin fuente';$('spatialReport').textContent='';
 for(const id of ['spatialCanvas','spatialResult']){const c=$(id);c.getContext('2d').clearRect(0,0,c.width,c.height)}
 $('spatialInspect').max=0;$('spatialInspect').value=0;
}
function spatialBound(){const s=spatialSession,i=colorItem();return !!(s&&i&&colorBound()&&s.id===i.id&&s.source===i.source_id&&s.rev===state.status.revision&&s.digest===state.status.document_sha256)}
function spatialInvalidate(){invalidate();spatialCandidate=null;$('spatialReport').textContent='Selección modificada · vuelve a analizar';$('spatialInspect').max=0;$('spatialInspect').value=0;const c=$('spatialResult');c.getContext('2d').clearRect(0,0,c.width,c.height)}
function drawSpatial(){
 if(!spatialBound())return;const s=spatialSession,c=$('spatialCanvas');c.width=s.w;c.height=s.h;const g=c.getContext('2d'),im=g.createImageData(s.w,s.h);
 for(let i=0,j=0;i<s.trimap.length;i++,j+=4){const rgb=[s.rgb[i*3],s.rgb[i*3+1],s.rgb[i*3+2]],t=s.trimap[i],a=t===255?.36:t===128?.42:0,col=t===255?[25,235,145]:[255,188,45];for(let k=0;k<3;k++)im.data[j+k]=Math.round(rgb[k]*(1-a)+col[k]*a);im.data[j+3]=255}g.putImageData(im,0,0)
}
function decodeSpatialMask(m){
 if(!m||!Number.isInteger(m.width)||!Number.isInteger(m.height)||m.width<3||m.height<3||m.width>192||m.height>192||typeof m.runs_hex!=='string'||m.runs_hex.length>56000||!/^([0-9a-f]{8})+$/.test(m.runs_hex))throw Error('Máscara raster inválida');
 const out=new Uint16Array(m.width*m.height);let at=0,prev=-1;
 for(let i=0;i<m.runs_hex.length;i+=8){const n=parseInt(m.runs_hex.slice(i,i+4),16),v=parseInt(m.runs_hex.slice(i+4,i+8),16);if(!n||v===prev||at+n>out.length)throw Error('RLE no canónico');out.fill(v,at,at+n);at+=n;prev=v}
 if(at!==out.length)throw Error('RLE incompleto');return out
}
function drawSpatialMask(){
 if(!spatialCandidate||!spatialBound())return;const sel=spatialCandidate.selection,i=Number($('spatialInspect').value),m=sel.masks[i];if(!m)return;
 const a=decodeSpatialMask(m),c=$('spatialResult');c.width=m.width;c.height=m.height;const g=c.getContext('2d'),im=g.createImageData(m.width,m.height);
 for(let j=0;j<a.length;j++){const v=Math.round((sel.invert?65535-a[j]:a[j])/257);im.data.set([v,v,v,255],j*4)}g.putImageData(im,0,0)
}
$('spatialInspect').oninput=drawSpatialMask;
function acceptSpatial(sel,description){
 if(!sel||!Array.isArray(sel.masks)||sel.masks.length<1||sel.masks.length>120||!Number.isInteger(sel.start_frame)||sel.start_frame<0||typeof sel.hold!=='boolean'||typeof sel.invert!=='boolean')throw Error('Selección inválida');
 for(const m of sel.masks)decodeSpatialMask(m);
 spatialCandidate={selection:structuredClone(sel)};$('spatialInspect').max=sel.masks.length-1;$('spatialInspect').value=0;$('spatialReport').textContent=description;drawSpatialMask()
}
$('spatialLoad').onclick=()=>work(async()=>{
 if(!colorBound())await loadColor();if(!colorBound())throw Error('Selecciona un clip SDR editable');
 invalidate();clearSpatialBinding();const item=colorItem(),d=colorDraft,local=Math.max(0,Math.min(item.end-item.start-1,integer('frame')-item.start)),epoch=formEpoch;
 const v=await rpc({method:'spatial_source',revision:d.rev,document_sha256:d.digest,id:item.id,local});
 if(epoch!==formEpoch||!colorBound()||d!==colorDraft||v.id!==item.id||v.source_sha256!==item.source_id||v.revision!==d.rev||v.document_sha256!==d.digest||v.frame_local!==local)throw Error('Fuente espacial obsoleta');
 const f=decodeColorProof(v.ppm_hex);if(v.grid[0]!==f.w||v.grid[1]!==f.h)throw Error('Geometría de fuente cambió');
 spatialSession={id:item.id,source:item.source_id,rev:d.rev,digest:d.digest,local,seed:v.seed_sha256,w:f.w,h:f.h,rgb:f.rgb,trimap:new Uint8Array(f.w*f.h),history:[]};
 $('spatialStamp').textContent='Fuente original · frame local '+local+' · '+f.w+'×'+f.h;$('spatialCount').value=Math.min(12,item.end-item.start-local);drawSpatial()
});
// Connected color region: an explicit heuristic, never a semantic label.
// Flood only the 4-connected component close to the clicked color.
function connectedRegion(rgb,w,h,x,y,tolerance){
 if(!Number.isInteger(w)||!Number.isInteger(h)||w<3||h<3||w>192||h>192||rgb.length!==w*h*3||!Number.isInteger(x)||!Number.isInteger(y)||x<0||y<0||x>=w||y>=h||!Number.isFinite(tolerance)||tolerance<5||tolerance>80)throw Error('Selección conectada inválida');
 const n=w*h,seed=y*w+x,base=[rgb[seed*3],rgb[seed*3+1],rgb[seed*3+2]],m=new Uint8Array(n),q=new Int32Array(n);let head=0,tail=1;q[0]=seed;m[seed]=1;
 while(head<tail){const p=q[head++],xx=p%w,yy=Math.floor(p/w),ns=[xx>0?p-1:-1,xx+1<w?p+1:-1,yy>0?p-w:-1,yy+1<h?p+w:-1];for(const k of ns){if(k<0||m[k])continue;const d=(rgb[k*3]-base[0])**2+(rgb[k*3+1]-base[1])**2+(rgb[k*3+2]-base[2])**2;if(d<=3*tolerance*tolerance){m[k]=1;q[tail++]=k}}}
 if(tail<9||tail>n*.90)throw Error('Región demasiado pequeña o extensa; ajusta tolerancia o pinta');
 const t=new Uint8Array(n);for(let p=0;p<n;p++){const xx=p%w,yy=Math.floor(p/w);let edge=false;for(let j=Math.max(0,yy-1);j<=Math.min(h-1,yy+1);j++)for(let i=Math.max(0,xx-1);i<=Math.min(w-1,xx+1);i++)if(m[j*w+i]!==m[p])edge=true;t[p]=edge?128:m[p]*255}
 if(!t.includes(255)||!t.includes(0)||t.filter(v=>v===128).length>8192)throw Error('Refina manualmente la región: evidencia de borde insuficiente');return t
}
function spatialRemember(){const h=spatialSession.history;h.push(spatialSession.trimap.slice());if(h.length>8)h.shift()}
function spatialPoint(e){const c=$('spatialCanvas'),b=c.getBoundingClientRect();return [Math.max(0,Math.min(c.width-1,Math.floor((e.clientX-b.left)*c.width/b.width))),Math.max(0,Math.min(c.height-1,Math.floor((e.clientY-b.top)*c.height/b.height)))]}
function spatialPaint(x,y,value){const s=spatialSession,r=Number($('spatialRadius').value);for(let j=Math.max(0,y-r);j<=Math.min(s.h-1,y+r);j++)for(let i=Math.max(0,x-r);i<=Math.min(s.w-1,x+r);i++)if((i-x)**2+(j-y)**2<=r*r)s.trimap[j*s.w+i]=value}
$('spatialCanvas').onpointerdown=e=>{
 if(!spatialBound()||busy||playing||e.button!==0)return;const [x,y]=spatialPoint(e),tool=$('spatialTool').value;spatialSession.point=[Math.round((x+.5)/spatialSession.w*1e6),Math.round((y+.5)/spatialSession.h*1e6)];
 try{if(tool==='connected'){const t=connectedRegion(spatialSession.rgb,spatialSession.w,spatialSession.h,x,y,Number($('spatialTolerance').value));spatialRemember();spatialSession.trimap=t;spatialInvalidate();drawSpatial();return}
 spatialRemember();spatialInvalidate();spatialStroke={pointer:e.pointerId,x,y,value:Number(tool)};$('spatialCanvas').setPointerCapture(e.pointerId);spatialPaint(x,y,spatialStroke.value);drawSpatial();e.preventDefault()}catch(err){say(err.message)}
};
$('spatialCanvas').onpointermove=e=>{if(!spatialStroke||spatialStroke.pointer!==e.pointerId||!spatialBound())return;const [x,y]=spatialPoint(e),a=spatialStroke,n=Math.max(1,Math.abs(x-a.x),Math.abs(y-a.y));for(let i=1;i<=n;i++)spatialPaint(Math.round(a.x+(x-a.x)*i/n),Math.round(a.y+(y-a.y)*i/n),a.value);a.x=x;a.y=y;drawSpatial()};
$('spatialCanvas').onpointerup=$('spatialCanvas').onpointercancel=()=>{spatialStroke=null};
$('spatialClear').onclick=()=>{if(spatialBound()){spatialRemember();spatialSession.trimap.fill(0);spatialInvalidate();drawSpatial()}};
$('spatialUndo').onclick=()=>{if(spatialBound()&&spatialSession.history.length){spatialSession.trimap=spatialSession.history.pop();spatialInvalidate();drawSpatial()}};
for(const id of ['spatialSpan','spatialCount','spatialInvert','spatialTrackId','spatialTrackAlpha'])$(id).oninput=()=>{if(spatialBound())spatialInvalidate();else invalidate()};
for(const id of ['spatialIntent','spatialStrength','spatialHue'])$(id).oninput=invalidate;
$('spatialAnalyze').onclick=()=>work(async()=>{
 if(!spatialBound())throw Error('Carga primero el fotograma original');const s=spatialSession,span=$('spatialSpan').value,hold=span==='hold',count=span==='track'?integer('spatialCount'):1;
 if(count<1||count>12||s.local+count>colorItem().end-colorItem().start)throw Error('Intervalo de seguimiento inválido');
 if(!s.trimap.includes(255)||!s.trimap.includes(0))throw Error('Marca región y fondo');
 invalidate();spatialCandidate=null;const epoch=formEpoch,v=await rpc({method:'spatial_select',revision:s.rev,document_sha256:s.digest,id:s.id,local:s.local,count,seed_sha256:s.seed,trimap:Array.from(s.trimap),hold,invert:$('spatialInvert').checked});
 if(epoch!==formEpoch||s!==spatialSession||!spatialBound()||v.id!==s.id||v.source_sha256!==s.source||v.revision!==s.rev||v.document_sha256!==s.digest||v.seed_sha256!==s.seed)throw Error('Propuesta espacial obsoleta');
 const p=v.proposal;acceptSpatial(p.selection,'Máscaras válidas: '+p.selection.masks.length+'/'+p.requested+'\nAperturas de decodificador: '+v.decoder_opens+'\n'+(p.stopped_at===null?'Ventana completada':'Seguimiento detenido en frame local '+p.stopped_at+'; no se aplicará fuera del tramo válido')+'\n'+p.evidence.map(x=>x.frame+' · '+x.state+' · cobertura '+(x.coverage_ppm/10000).toFixed(1)+'%').join('\n'))
});
$('spatialImport').onchange=()=>work(async()=>{
 if(!spatialBound())throw Error('Carga primero el fotograma original');const s=spatialSession,f=$('spatialImport').files[0];if(!f)return;if(f.size>65536)throw Error('Informe raster demasiado grande');
 if($('spatialSpan').value==='track')throw Error('Importación estática: elige un fotograma o mantenimiento explícito');
 invalidate();const epoch=formEpoch,report=JSON.parse(await f.text());if(epoch!==formEpoch||!spatialBound())throw Error('Informe obsoleto');
 const v=await rpc({method:'spatial_import',revision:s.rev,document_sha256:s.digest,id:s.id,local:s.local,report,hold:$('spatialSpan').value==='hold',invert:$('spatialInvert').checked});
 if(epoch!==formEpoch||!spatialBound()||s!==spatialSession||v.id!==s.id||v.source_sha256!==s.source||v.revision!==s.rev||v.document_sha256!==s.digest||v.frame_local!==s.local)throw Error('Informe no corresponde a la fuente');
 acceptSpatial(v.selection,'Máscara raster revisada, validada contra evidencia original. '+v.scope);$('spatialImport').value=''
});
$('spatialTrackImport').onchange=()=>work(async()=>{
 if(!spatialBound())throw Error('Carga primero el clip original');const s=spatialSession,f=$('spatialTrackImport').files[0];if(!f)return;if(f.size>2*1024*1024)throw Error('Informe temporal supera límite de Studio');
 const track=integer('spatialTrackId');if(!track)throw Error('Selecciona una identidad de objeto');
 invalidate();const epoch=formEpoch,report=JSON.parse(await f.text());if(epoch!==formEpoch||!spatialBound())throw Error('Informe obsoleto');
 const v=await rpc({method:'spatial_import_track',revision:s.rev,document_sha256:s.digest,id:s.id,track,report,alpha:$('spatialTrackAlpha').checked,invert:$('spatialInvert').checked});
 if(epoch!==formEpoch||!spatialBound()||s!==spatialSession||v.id!==s.id||v.source_sha256!==s.source||v.revision!==s.rev||v.document_sha256!==s.digest||v.track_id!==track)throw Error('Seguimiento obsoleto');
 acceptSpatial(v.selection,'Identidad '+track+' · '+v.selection.masks.length+' máscaras verificadas. '+v.scope);$('spatialTrackImport').value=''
});
function makeSpatialGrade(selection,intent,strength,hue){
 if(!Number.isInteger(strength)||strength<0||strength>100||!Number.isInteger(hue)||hue<-180||hue>180)throw Error('Intensidad o matiz inválido');
 const g=neutralGrade();g.spatial=structuredClone(selection);g.strength_ppm=strength*10000;
 switch(intent){case 'light':g.exposure_milli_ev=450;g.shoulder_ppm=180000;break;case 'skin':g.saturation_ppm=900000;g.contrast_ppm=960000;g.shoulder_ppm=200000;g.exposure_milli_ev=120;break;case 'pop':g.contrast_ppm=1090000;g.exposure_milli_ev=220;g.saturation_ppm=1080000;break;case 'quiet':g.saturation_ppm=650000;g.exposure_milli_ev=-300;break;case 'recolor':g.selective_curves[0]=[[0,hue*1000],[1000000,hue*1000]];break;default:throw Error('Intención no válida')}return g
}
$('spatialApply').onclick=()=>work(async()=>{
 if(!spatialBound()||!spatialCandidate)throw Error('Analiza y revisa una máscara primero');
 if($('gradeProgram').value!==JSON.stringify(colorDraft.program))throw Error('Vuelve a cargar el color del clip');
 const d=colorDraft,g=makeSpatialGrade(spatialCandidate.selection,$('spatialIntent').value,Number($('spatialStrength').value),Number($('spatialHue').value)),current=JSON.stringify(d.program),base=spatialApplied&&spatialApplied.draft===d&&spatialApplied.result===current?structuredClone(spatialApplied.base):structuredClone(d.program);
 if(base.nodes.length>=32)throw Error('Grafo completo');const p=structuredClone(base);p.nodes.push({op:'visual',input:p.output,grade:g});p.output=p.nodes.length;if(new TextEncoder().encode(JSON.stringify(p)).length>60000)throw Error('El programa espacial supera el presupuesto transaccional; reduce máscaras o nodos');d.program=p;colorNode=p.nodes.length-1;spatialApplied={draft:d,base,result:JSON.stringify(p)};colorChanged();drawColorNodes();
 // Preview a frame in the reviewed interval, rather than a frame with no mask.
 $('frame').value=String(colorItem().start+spatialSession.local);await previewColor()
});
function drawSpatialGrade(g){const parent=$('gradeSpatial');if(!g.spatial){parent.textContent='Este ajuste no tiene máscara espacial.';return}const s=g.spatial,info=document.createElement('p');info.textContent=s.hold?'Máscara fija explícita durante el clip':s.masks.length+' máscaras desde frame local '+s.start_frame+'; fuera del intervalo no se corrige.';parent.append(info);checkControl(parent,'Invertir región',s.invert,on=>s.invert=on);const remove=document.createElement('button');remove.textContent='Quitar máscara (aplica al cuadro completo)';remove.onclick=()=>{if(!confirm('¿Aplicar este ajuste al cuadro completo?'))return;g.spatial=null;colorChanged();drawColorFields()};parent.append(remove)}


let calibrationSession=null,calibrationFit=null;
function clearCalibration(){calibrationSession=null;calibrationFit=null;$('calPairs').replaceChildren();$('calReport').textContent='';$('brandReport').textContent='';$('calApply').disabled=true}
function captureCalibration(v){clearCalibration();calibrationSession={revision:v.revision,digest:v.document_sha256,left:v.left,right:v.right,points:[null,null],pairs:[]};}
function calibrationBound(){const s=calibrationSession;return !!(s&&state&&s.revision===state.status.revision&&s.digest===state.status.document_sha256&&s.left.id===colorItem()?.id&&s.left.source_sha256===colorItem()?.source_id&&s.right.id===$('creativeReference').value)}
function patchRegion(x,y,size){const half=Math.round(size*5000);const a=Math.round(x*1e6),b=Math.round(y*1e6);return {bounds_ppm:[Math.max(0,a-half),Math.max(0,b-half),Math.min(1e6,a+half),Math.min(1e6,b+half)]}}
function redrawCal(){if(!calibrationBound())return;const s=calibrationSession;
 for(const [k,id,proof]of [[0,'creativeLeft',s.left],[1,'creativeRight',s.right]]){drawSourceStill(id,proof.ppm_hex);const c=$(id),g=c.getContext('2d');const outline=(r,color)=>{const [x,y,X,Y]=r.bounds_ppm;g.strokeStyle=color;g.lineWidth=1;g.strokeRect(x*c.width/1e6,y*c.height/1e6,(X-x)*c.width/1e6,(Y-y)*c.height/1e6)};for(const p of s.pairs)outline(k?p.reference:p.source,p.validation?'#ffc04d':'#54ee9f');if(s.points[k])outline(s.points[k],'#fff')}
 $('calPairs').replaceChildren(...s.pairs.map((p,i)=>{const row=document.createElement('div');row.className='color-point';const label=document.createElement('span');label.textContent=p.name+(p.validation?' · validación':' · ajuste');const del=document.createElement('button');del.textContent='×';del.onclick=()=>{s.pairs.splice(i,1);invalidateCalibration();redrawCal()};row.append(label,del);return row}));
}
function invalidateCalibration(){invalidate();calibrationFit=null;$('calApply').disabled=true;$('calReport').textContent='';$('brandReport').textContent=''}
for(const [k,id]of [[0,'creativeLeft'],[1,'creativeRight']])$(id).onclick=e=>{
 if(!calibrationBound()||busy)return;const c=$(id),b=c.getBoundingClientRect(),size=Number($('calPatchSize').value);if(!Number.isFinite(size)||size<2||size>20){say('Tamaño entre 2 y 20%');return}
 calibrationSession.points[k]=patchRegion(Math.max(0,Math.min(1,(e.clientX-b.left)/b.width)),Math.max(0,Math.min(1,(e.clientY-b.top)/b.height)),size);invalidateCalibration();redrawCal()
};
$('calAdd').onclick=()=>{if(!calibrationBound()||calibrationSession.points.some(p=>!p)){say('Marca un parche en cada cámara');return}const s=calibrationSession;if(s.pairs.length>=64){say('Máximo 64 pares');return}let n=1;while(s.pairs.some(p=>p.name==='Parche '+n))n++;s.pairs.push({name:'Parche '+n,source:s.points[0],reference:s.points[1],validation:$('calHoldout').checked});s.points=[null,null];invalidateCalibration();redrawCal()};
$('calClear').onclick=()=>{if(calibrationBound()){calibrationSession.pairs=[];calibrationSession.points=[null,null];invalidateCalibration();redrawCal()}};
$('calFit').onclick=()=>work(async()=>{
 if(!calibrationBound())throw Error('Compara fuentes primero');const s=calibrationSession;invalidateCalibration();const epoch=formEpoch;
 const v=await rpc({method:'calibration_fit',revision:s.revision,document_sha256:s.digest,id:s.left.id,reference:s.right.id,local:s.left.frame_local,reference_local:s.right.frame_local,pairs:s.pairs});
 if(epoch!==formEpoch||s!==calibrationSession||!calibrationBound()||v.id!==s.left.id||v.reference!==s.right.id||v.source_sha256!==s.left.source_sha256||v.reference_sha256!==s.right.source_sha256||v.revision!==s.revision||v.document_sha256!==s.digest)throw Error('Medición obsoleta');
 const f=v.fit;calibrationFit=v;$('calApply').disabled=!f.accepted;
 $('calReport').textContent=(f.accepted?'Matriz admitida':'No mejora los parches reservados')+'\nAjuste: '+f.training+' · validación: '+f.validation+'\nΔE00 medio reservado: '+f.before_mean.toFixed(3)+' → '+f.after_mean.toFixed(3)+'\nMáximo: '+f.before_max.toFixed(3)+' → '+f.after_max.toFixed(3)+'\nCota de condición: '+f.condition_bound.toFixed(2)+'\n'+f.scores.map(p=>p.name+(p.validation?' [V]':' [A]')+': '+p.before.toFixed(2)+' → '+p.after.toFixed(2)).join('\n')+'\n'+v.scope;
});
function insertCalibration(p,matrix){
 const q=structuredClone(p),g={...neutralGrade(),calibration_origin:true,matrix_ppm:matrix};
 const ids=q.nodes.map((n,i)=>n.op==='visual'&&n.grade.calibration_origin?i:-1).filter(i=>i>=0);
 if(ids.length){if(ids.length!==1||ids[0]!==0||q.nodes[0].input!==0)throw Error('Calibración existente no inicial; edítala manualmente');q.nodes[0].grade=g;return q}
 if(q.nodes.length>=32)throw Error('Grafo completo');q.nodes=q.nodes.map(n=>n.op==='mix'?{...n,a:n.a+1,b:n.b+1}:{...n,input:n.input+1});q.nodes.unshift({op:'visual',input:0,grade:g});q.output++;return q
}
$('calApply').onclick=()=>work(async()=>{
 if(!calibrationBound()||!calibrationFit?.fit.accepted||!colorBound())throw Error('Carga el grafo y una matriz vigente');
 if($('gradeProgram').value!==JSON.stringify(colorDraft.program))throw Error('Vuelve a cargar el color del clip');
 colorDraft.program=insertCalibration(colorDraft.program,calibrationFit.fit.matrix_ppm);colorNode=0;colorChanged();drawColorNodes();await previewColor()
});
$('brandTarget').oninput=()=>{invalidate();$('brandReport').textContent=''};
$('brandMeasure').onclick=()=>work(async()=>{
 if(!calibrationBound()||!calibrationSession.points[0]||!colorBound())throw Error('Carga el grafo, compara y marca región izquierda');
 if($('gradeProgram').value!==JSON.stringify(colorDraft.program))throw Error('Vuelve a cargar el color del clip');
 const s=calibrationSession,d=colorDraft,target=$('brandTarget').value,target_srgb=[1,3,5].map(i=>parseInt(target.slice(i,i+2),16));invalidate();const epoch=formEpoch;
 const v=await rpc({method:'brand_measure',revision:s.revision,document_sha256:s.digest,id:s.left.id,local:s.left.frame_local,roi:s.points[0],target_srgb,program:d.program});
 if(epoch!==formEpoch||s!==calibrationSession||d!==colorDraft||!calibrationBound()||v.id!==s.left.id||v.source_sha256!==s.left.source_sha256||v.revision!==s.revision||v.document_sha256!==s.digest)throw Error('Medición de producto obsoleta');
 $('brandReport').textContent='ΔE00 frente a '+target+': '+v.delta_e00_before.toFixed(3)+' → '+v.delta_e00_after.toFixed(3)+'\nPíxeles: '+v.after.samples+' · dispersión ΔE76: '+v.after.spread_de76.toFixed(2)+'\nCercanos a límites RGB: '+(100*v.after.near_clip_fraction).toFixed(2)+'%\n'+v.scope
});
function validateGraph(p){if(!p||p.domain!=='sdr'||!Array.isArray(p.nodes)||p.nodes.length>32||!Number.isInteger(p.output)||p.output<0||p.output>p.nodes.length)return false;return p.nodes.every((n,i)=>{const ok=k=>Number.isInteger(k)&&k>=0&&k<=i;return n.op==='mix'?ok(n.a)&&ok(n.b)&&Number.isInteger(n.weight_ppm)&&n.weight_ppm>=0&&n.weight_ppm<=1000000:['visual','grade'].includes(n.op)&&ok(n.input)})}
function drawProfessionalGraph(){const root=$('gradeGraph');root.replaceChildren();$('graphMixAdd').disabled=!colorBound()||colorDraft.program.nodes.length>=32;if(!colorBound())return;const p=colorDraft.program;
 const inputs=(n,max,key)=>{const e=document.createElement('select');e.setAttribute('aria-label','Entrada '+key);e.replaceChildren(...Array.from({length:max+1},(_,i)=>option(i,i===0?'Fuente':String(i))));e.value=n[key];e.onchange=()=>{n[key]=Number(e.value);colorChanged();drawColorNodes()};return e};
 for(const [i,n]of p.nodes.entries()){const row=document.createElement('div');row.className='color-point';const select=document.createElement('button');select.textContent=(i+1)+' · '+n.op;select.onclick=()=>{colorNode=i;drawColorNodes()};row.append(select);for(const k of n.op==='mix'?['a','b']:['input'])row.append(inputs(n,i,k));root.append(row)}
 const row=document.createElement('label'),out=document.createElement('select');row.textContent='Salida del grafo';out.replaceChildren(...Array.from({length:p.nodes.length+1},(_,i)=>option(i,i===0?'Fuente':String(i))));out.value=p.output;out.onchange=()=>{p.output=Number(out.value);colorChanged();drawColorNodes()};row.append(out);root.append(row)
}
$('graphMixAdd').onclick=()=>{if(!colorBound())return;const p=colorDraft.program;if(p.nodes.length>=32)return;p.nodes.push({op:'mix',a:0,b:p.output,weight_ppm:500000});p.output=p.nodes.length;colorNode=p.nodes.length-1;colorChanged();drawColorNodes()};
function drawWarper(g){const root=$('gradeWarper');g.warper??=[];const c=document.createElement('canvas');c.width=224;c.height=224;c.setAttribute('aria-label','Plano cromático OKLab');root.append(c);const ctx=c.getContext('2d'),toPx=v=>(v/800000+.5)*224;
 ctx.fillStyle='#171b23';ctx.fillRect(0,0,224,224);ctx.strokeStyle='#78808e';ctx.beginPath();ctx.moveTo(112,0);ctx.lineTo(112,224);ctx.moveTo(0,112);ctx.lineTo(224,112);ctx.stroke();
 for(const p of g.warper){const x=toPx(p.center_ppm[0]),y=224-toPx(p.center_ppm[1]),r=p.radius_ppm/800000*224;ctx.strokeStyle='#8ca8d0';ctx.beginPath();ctx.arc(x,y,r,0,Math.PI*2);ctx.stroke();ctx.strokeStyle='#ffc35a';ctx.beginPath();ctx.moveTo(x,y);ctx.lineTo(toPx(p.center_ppm[0]+p.delta_ppm[0]),224-toPx(p.center_ppm[1]+p.delta_ppm[1]));ctx.stroke();ctx.fillStyle='#fff';ctx.fillRect(x-2,y-2,4,4)}
 c.onclick=e=>{if(g.warper.length>=16){say('Máximo 16 anclas');return}const b=c.getBoundingClientRect(),v=(x)=>Math.max(-400000,Math.min(400000,Math.round(x*800000)));g.warper.push({center_ppm:[v((e.clientX-b.left)/b.width-.5),v(.5-(e.clientY-b.top)/b.height)],delta_ppm:[0,0],radius_ppm:100000});colorChanged();drawColorFields()};
 for(const [i,p]of g.warper.entries()){const row=document.createElement('div');row.className='color-point';for(const [label,k,n,min,max]of [['Centro a','center_ppm',0,-.4,.4],['Centro b','center_ppm',1,-.4,.4],['Desplazar a','delta_ppm',0,-.2,.2],['Desplazar b','delta_ppm',1,-.2,.2]])numberControl(row,label,p[k][n]/1e6,min,max,.005,v=>{p[k][n]=Math.round(v*1e6);drawColorFields()});numberControl(row,'Radio',p.radius_ppm/1e6,.01,.4,.01,v=>{p.radius_ppm=Math.round(v*1e6);drawColorFields()});const del=document.createElement('button');del.textContent='Quitar ancla';del.onclick=()=>{g.warper.splice(i,1);colorChanged();drawColorFields()};row.append(del);root.append(row)}
}


const filmSpecs=[['grain_ppm','Grano',0,0.2,0.01,1e6,0],['bloom_ppm','Bloom',0,1,.05,1e6,0],['halation_ppm','Halation',0,1,.05,1e6,0],['threshold_ppm','Umbral',0,1,.05,1e6,.65],['radius','Radio (px)',1,64,1,1,12],['seed','Semilla',0,2147483647,1,1,42]];
const hdrSpecs=[['exposure','Exposición EV',-4,4,.1,0],['shadow','Sombras EV',-3,3,.1,0],['mid','Medios EV',-3,3,.1,0],['high','Luces EV',-3,3,.1,0],['sat','Saturación',0,2,.05,1]];
let hdrGradeBinding=null;
function makeFields(root,specs,prefix){for(const [k,name,min,max,step,...rest]of specs){const label=document.createElement('label'),e=document.createElement('input');e.id=prefix+k;e.type='number';e.min=min;e.max=max;e.step=step;e.value=rest.at(-1);e.oninput=invalidate;label.textContent=name;label.append(e);$(root).append(label)}}
makeFields('filmControls',filmSpecs,'filmParam');makeFields('hdrGradeControls',hdrSpecs,'hdrParam');
function boundedField(id,min,max){const e=$(id),v=Number(e.value);if(e.value===''||!Number.isFinite(v)||v<min||v>max)throw Error('Control fuera de rango: '+id);return v}
function loadFilm(){const f=state?.film_finish||{};for(const [k,_,min,max,step,scale,d]of filmSpecs) $('filmParam'+k).value=f[k]===undefined?d:k==='radius'&&f[k]===0?12:f[k]/scale}
$('filmLoad').onclick=()=>{invalidate();loadFilm()};
async function previewProfessional(request,frame,method='color_preview'){
 invalidate();const epoch=formEpoch,stamp=state.status;
 const v=await rpc(method==='color_preview'?{method,request,frame,visual:true}:{method,request,frame});
 if(epoch!==formEpoch||v.revision!==stamp.revision||v.document_sha256!==stamp.document_sha256||v.frame!==frame)throw Error('Prueba profesional obsoleta');
 const before=decodeColorProof(v.before_ppm_hex),after=decodeColorProof(v.after_ppm_hex),impact=await rpc({method:'preview_impact',request});
 if(epoch!==formEpoch||impact.receipt.document_sha256!==v.proposed_document_sha256)throw Error('Prueba y transacción no coinciden');
 colorProof={before,after,scopes:{before:v.before,after:v.after}};colorSide='after';$('gradeCompare').hidden=false;drawColorProof();
 prepared=request;preparedImpact=impact;$('receipt').textContent=JSON.stringify(impact,null,2);$('commit').disabled=false;$('cancelEdit').disabled=false;drawImpact(impact);return v
}
$('filmPreview').onclick=()=>work(async()=>{
 if(!state)throw Error('No hay secuencia');const finish={};for(const [k,_,min,max,step,scale]of filmSpecs){const v=boundedField('filmParam'+k,min,max);if(step===1&&!Number.isInteger(v))throw Error('Valor entero requerido');finish[k]=Math.round(v*scale)}
 const frame=integer('frame'),request=req({action:'edit',ops:[{op:'set_film_finish',finish}]});await previewProfessional(request,frame);$('gradeReport').textContent='Acabado SDR de secuencia · prueba real; confirma para guardar';say('Acabado comparado')
});
$('hdrGradeLoad').onclick=()=>work(async()=>{
 const item=colorItem();if(!item)throw Error('Selecciona un clip desbloqueado');invalidate();hdrGradeBinding=null;const stamp=state.status,epoch=formEpoch,v=await rpc({method:'color_read',revision:stamp.revision,document_sha256:stamp.document_sha256,id:item.id});
 if(epoch!==formEpoch||v.id!==item.id||v.source_sha256!==item.source_id||v.revision!==stamp.revision||v.document_sha256!==stamp.document_sha256)throw Error('Lectura HDR obsoleta');
 if(v.program?.domain==='sdr')throw Error('No se convierte ni sustituye automáticamente un grafo SDR');
 const p=v.program||{domain:'hdr_advanced',exposure_milli_ev:0,zone_milli_ev:[0,0,0],saturation_ppm:1000000,exposure_keys:[],region:null};const z=p.zone_milli_ev||[0,0,0];
 for(const [k,x]of [['exposure',p.exposure_milli_ev/1000],['shadow',z[0]/1000],['mid',z[1]/1000],['high',z[2]/1000],['sat',(p.saturation_ppm??1000000)/1e6]])$('hdrParam'+k).value=x;
 hdrGradeBinding={id:item.id,source:item.source_id,rev:stamp.revision,digest:stamp.document_sha256,base:p};$('hdrGradeReport').textContent='Ruta HDR explícita; no se altera el grafo SDR. Se conservan región y keyframes existentes.'
});
$('hdrGradePreview').onclick=()=>work(async()=>{
 const h=hdrGradeBinding,item=colorItem();if(!h||!item||h.id!==item.id||h.source!==item.source_id||h.rev!==state.status.revision||h.digest!==state.status.document_sha256)throw Error('Carga la corrección HDR vigente');
 const v={};for(const [k,_,min,max]of hdrSpecs)v[k]=boundedField('hdrParam'+k,min,max);
 const program={domain:'hdr_advanced',exposure_milli_ev:Math.round(v.exposure*1000),zone_milli_ev:[v.shadow,v.mid,v.high].map(x=>Math.round(x*1000)),saturation_ppm:Math.round(v.sat*1e6),exposure_keys:h.base.exposure_keys||[],region:h.base.region||null};
 const request=req({action:'edit',ops:[{op:'set_color_program',id:item.id,source_sha256:item.source_id,program}]}),frame=Math.max(item.start,Math.min(item.end-1,integer('frame')));
 const result=await previewProfessional(request,frame,'hdr_color_preview');$('hdrGradeReport').textContent='PQ10 antes: '+result.pq10_before_sha256+'\nPQ10 después: '+result.pq10_after_sha256+'\n'+result.scope;
 $('gradeReport').textContent='Prueba HDR tone-mapped · scopes SDR, no nits físicos. Confirma solo si trabajas en HDR; la vista SDR ordinaria no admite estos nodos.';
 say('Prueba HDR lista; confirma para guardar')
});

$('semanticClass').onchange=()=>{if(spatialBound())spatialInvalidate();else invalidate()};
$('semanticSelect').onclick=()=>work(async()=>{
 if(!spatialBound())throw Error('Carga el fotograma original');if($('spatialSpan').value==='track')throw Error('Proveedor estático: elige fotograma o mantenimiento explícito');
 const s=spatialSession;invalidate();spatialCandidate=null;const epoch=formEpoch,v=await rpc({method:'semantic_select',revision:s.rev,document_sha256:s.digest,id:s.id,local:s.local,class:$('semanticClass').value,point:s.point||[500000,500000],hold:$('spatialSpan').value==='hold',invert:$('spatialInvert').checked});
 if(epoch!==formEpoch||!spatialBound()||s!==spatialSession||v.id!==s.id||v.source_sha256!==s.source||v.revision!==s.rev||v.document_sha256!==s.digest||v.frame_local!==s.local)throw Error('Máscara semántica obsoleta');
 acceptSpatial(v.selection,'Objetivo solicitado: '+v.requested_class+' · '+v.scope)
});

async function proposeRegional(useBrand){
 if(!calibrationBound()||!calibrationSession.points[0]||!colorBound()||(!useBrand&&!calibrationSession.points[1]))throw Error('Carga el grafo y marca las regiones correspondientes');
 if($('gradeProgram').value!==JSON.stringify(colorDraft.program))throw Error('Vuelve a cargar el color del clip');
 const s=calibrationSession,d=colorDraft,target=$('brandTarget').value,target_srgb=useBrand?[1,3,5].map(i=>parseInt(target.slice(i,i+2),16)):null;
 invalidate();const epoch=formEpoch,v=await rpc({method:'regional_match',revision:s.revision,document_sha256:s.digest,id:s.left.id,local:s.left.frame_local,roi:s.points[0],reference:s.right.id,reference_local:s.right.frame_local,reference_roi:useBrand?null:s.points[1],target_srgb,program:d.program});
 if(epoch!==formEpoch||s!==calibrationSession||d!==colorDraft||!calibrationBound()||v.id!==s.left.id||v.source_sha256!==s.left.source_sha256||v.revision!==s.revision||v.document_sha256!==s.digest)throw Error('Igualación obsoleta');
 const p=v.proposal;$('brandReport').textContent=(p.accepted?'Propuesta admitida':'Sin mejora segura')+'\nΔE00 regional: '+p.before_de00.toFixed(3)+' → '+p.after_de00.toFixed(3)+'\n'+v.scope;
 if(!p.accepted)return;d.program=normalizeVisual(p.program);colorNode=d.program.nodes.length-1;colorChanged();drawColorNodes();setMonitorFrame(colorItem().start+s.left.frame_local);await previewColor()
}
$('brandMatch').onclick=()=>work(()=>proposeRegional(true));
$('regionMatch').onclick=()=>work(()=>proposeRegional(false));


let lastColorDelivery=null,intelligenceDraft=null;
function drawCameraGroups(){const e=$('cameraGroup'),old=e.value,groups=state?.camera_groups||[];e.replaceChildren(option('','Nuevo grupo'),...groups.map(g=>option(g.id,g.name+' · '+g.sources.length+' fuentes')));if([...e.options].some(x=>x.value===old))e.value=old;$('cameraRemove').disabled=!e.value;const item=colorItem(),g=groups.find(g=>g.sources.includes(item?.source_id));$('cameraReport').textContent=g?'Normalización compartida: '+g.name:'Clip sin grupo de cámara'}
$('cameraGroup').onchange=()=>{invalidate();const g=(state?.camera_groups||[]).find(g=>g.id===$('cameraGroup').value);if(g)$('cameraName').value=g.name;$('cameraRemove').disabled=!g};
$('cameraName').oninput=invalidate;
$('cameraShare').onclick=()=>work(async()=>{
 if(!calibrationBound()||!calibrationFit?.fit.accepted)throw Error('Primero evalúa una matriz válida en los parches reservados');
 const selected=(state?.tracks||[]).filter(t=>t.role==='video').flatMap(t=>t.items).filter(i=>selection.has(i.id));
 if(!selected.length||selected.length!==selection.size||selected.some(i=>i.locked))throw Error('Selecciona clips de vídeo desbloqueados');
 const sources=[...new Set(selected.map(i=>i.source_id))];if(!sources.includes(calibrationSession.left.source_sha256))throw Error('Incluye la fuente calibrada en la selección');
 if(sources.includes(calibrationSession.right.source_sha256))throw Error('No incluyas la fuente de referencia en el grupo que se transforma');
 const name=$('cameraName').value.trim();if(!name||name.length>80)throw Error('Nombre de grupo inválido');
 const old=(state.camera_groups||[]).find(g=>g.id===$('cameraGroup').value);
 if(old&&!confirm('Actualizar la matriz y reemplazar la membresía del grupo '+old.name+'?'))return;
 const group={id:old?.id||crypto.randomUUID(),name,sources,matrix_ppm:calibrationFit.fit.matrix_ppm};
 const frame=Math.max(selected[0].start,Math.min(selected[0].end-1,integer('frame')));
 await previewProfessional(req({action:'edit',ops:[{op:'set_camera_group',group}]}),frame);$('cameraReport').textContent='Propuesta: '+sources.length+' fuentes; todas sus instancias reciben la matriz antes de los nodos del clip. Confirma para guardar.'
});
$('cameraRemove').onclick=()=>work(async()=>{const id=$('cameraGroup').value;if(!id)throw Error('Selecciona un grupo');await previewProfessional(req({action:'edit',ops:[{op:'remove_camera_group',id}]}),integer('frame'));$('cameraReport').textContent='Propuesta de eliminación · confirma para guardar'});
async function runIntelligence(temporal){
 if(!colorBound())await loadColor();if(!colorBound())throw Error('Carga clip SDR desbloqueado');if($('gradeProgram').value!==JSON.stringify(colorDraft.program))throw Error('Actualiza el color del clip primero');
 const d=colorDraft,item=colorItem(),current=JSON.stringify(d.program),base=intelligenceDraft?.draft===d&&intelligenceDraft.result===current?intelligenceDraft.base:structuredClone(d.program);
 const start=Math.max(0,Math.min(item.end-item.start-1,integer('frame')-item.start)),count=temporal?integer('temporalCount'):0;
 if(temporal&&(count<3||count>12||start+count>item.end-item.start))throw Error('Ventana temporal fuera del clip');
 const recipe=temporal?null:readRecipe(),reference=temporal?null:($('gradeReference').value||null);
 invalidate();const epoch=formEpoch,t=performance.now(),v=await rpc({method:'color_intelligence',revision:d.rev,document_sha256:d.digest,id:item.id,reference,base,recipe,window:temporal?[start,count]:null,strength:1000000});
 if(epoch!==formEpoch||d!==colorDraft||!colorBound()||v.id!==item.id||v.source_sha256!==item.source_id||v.revision!==d.rev||v.document_sha256!==d.digest)throw Error('Propuesta integrada obsoleta');
 const p=v.proposal;const report=temporal?'RMS variación EV: '+p.before_ev_rms.toFixed(4)+' → '+p.after_ev_rms.toFixed(4)+'\n'+p.reason:'Balance: '+p.balance_accepted+' · look: '+p.creative_accepted+'\nVariación EV muestreada: '+p.before.temporal_ev_span.toFixed(3)+' → '+p.after.temporal_ev_span.toFixed(3);
 $('intelligenceReport').textContent=(p.accepted?'Propuesta admitida':'Sin mejora admitida')+'\n'+report+'\nAnálisis: '+Math.round(performance.now()-t)+' ms\n'+v.scope;
 if(!p.accepted)return;d.program=normalizeVisual(p.program);intelligenceDraft={draft:d,base,result:JSON.stringify(d.program)};colorNode=d.program.nodes.length-1;colorChanged();drawColorNodes();if(temporal)setMonitorFrame(item.start+start+Math.floor(count/2));await previewColor()
}
$('intelligenceRun').onclick=()=>work(()=>runIntelligence(false));
$('temporalRun').onclick=()=>work(()=>runIntelligence(true));
$('temporalCount').oninput=invalidate;
$('deliveryColorAudit').onclick=()=>work(async()=>{const d=lastColorDelivery;if(!d||d.revision!==state.status.revision||d.document_sha256!==state.status.document_sha256)throw Error('Exporta la revisión vigente antes de auditar');$('deliveryColorReport').textContent='Comparando archivo decodificado con render comprometido…';const a=await rpc({method:'color_audit_delivery',...d});if(a.delivery_sha256!==d.sha256||a.document_sha256!==d.document_sha256)throw Error('Auditoría obsoleta');$('deliveryColorReport').textContent=a.passed===true?'Color de entrega verificado':a.passed===false?'Revisa el color de la exportación':'Comparación terminada. Revisa la exportación.'});

$('spatialPropagate').onclick=()=>work(async()=>{
 if(!spatialBound()||!spatialCandidate)throw Error('Revisa una máscara primero');
 const s=spatialSession,sel=spatialCandidate.selection,count=integer('spatialCount');
 if(sel.hold||sel.start_frame!==s.local||sel.masks.length!==1||count<3||count>12||s.local+count>colorItem().end-colorItem().start)throw Error('Usa una máscara de un fotograma y una ventana válida');
 if(!confirm('¿Seguir esta máscara revisada? Se detendrá si pierde evidencia.'))return;
 invalidate();const epoch=formEpoch,v=await rpc({method:'spatial_propagate',revision:s.rev,document_sha256:s.digest,id:s.id,local:s.local,count,seed_sha256:s.seed,mask:sel.masks[0],invert:sel.invert});
 if(epoch!==formEpoch||s!==spatialSession||!spatialBound()||v.id!==s.id||v.source_sha256!==s.source||v.revision!==s.rev||v.document_sha256!==s.digest||v.seed_sha256!==s.seed)throw Error('Seguimiento obsoleto');
 const p=v.proposal;acceptSpatial(p.selection,'Alfa revisado conservado · '+p.selection.masks.length+'/'+p.requested+' cuadros válidos · '+(p.stopped_at===null?'ventana completada':'detenido en '+p.stopped_at)+'\n'+v.scope)
});

function ce2Build(){
 let prior={};try{prior=ce2Read()}catch{};
 const mode=$('ce2Preset').value,strength=Number($('ce2Strength').value),mid=Number($('ce2Mid').value),interpolation=$('ce2Interp').value;
 const detail=Number($('ce2Detail').value);const controls=[];let influence={kind:'all'},operations=[];
 if(mode==='light'){influence={kind:'shadows',end:0,feather:2};operations=[{kind:'exposure',ev:.7},{kind:'color_boost',amount:.1,threshold:.3}]}
 if(mode==='contrast')operations=[{kind:'contrast',pivot:.18,slope:1.15,toe:.12,shoulder:.08,axis:'luminance'}];
 if(mode==='color')operations=[{kind:'perceptual_saturation',factor:1.08},{kind:'color_boost',amount:.15,threshold:.3}];
 if(operations.length)controls.push({influence,strength,operations});
 const curve={points:[[0,0],[.5,mid],[1,1]],interpolation,extrapolation:'linear',periodic:false,monotone:true,no_overshoot:true,tangents:interpolation==='hermite'?[1,1,1]:[]};
 $('ce2Json').value=JSON.stringify({...prior,detail:detail===0?null:{filter:{amount:detail,influence:{kind:'window',low:-2,high:2,feather:1},scale:.18},radius:4},primaries:{controls},curves:[{axis:'rgb',coordinates:'linear',curve,strength,keys:[],region:null}]},null,2);
 invalidate();
}
function ce2Read(){return JSON.parse($('ce2Json').value)}

let ce2ProtectedTrack=[],ce2TrackStamp=null;
let ce2LiveResult=null,ce2LiveBusy=false,ce2LivePending=false,ce2LiveSerial=0,ce2LiveTimer=null,ce2Undo=[],ce2Redo=[],ce2HistoryBase=null,ce2WheelBase=null;
function ce2LiveDraw(){
 const q=ce2LiveResult;if(!q)return;const c=$('ce2LiveView');if(c.width!==q.width||c.height!==q.height){c.width=q.width;c.height=q.height}const ctx=c.getContext('2d'),img=ctx.createImageData(q.width,q.height),split=Number($('ce2Split').value)/100;
 for(let i=0;i<q.width*q.height;i++){const a=i%q.width<q.width*split?q.before:q.after;img.data[i*4]=a[i*3];img.data[i*4+1]=a[i*3+1];img.data[i*4+2]=a[i*3+2];img.data[i*4+3]=255}ctx.putImageData(img,0,0);ctx.strokeStyle='#ffffff';ctx.beginPath();ctx.moveTo(q.width*split,0);ctx.lineTo(q.width*split,q.height);ctx.stroke();
 const hist=$('ce2LiveScopes'),h=hist.getContext('2d');h.clearRect(0,0,hist.width,hist.height);const max=Math.max(1,...q.histogram.flat());q.histogram.forEach((a,k)=>{h.strokeStyle=['#ff6868','#63d68a','#78aaff'][k];h.beginPath();a.forEach((v,i)=>{const x=i/255*hist.width,y=hist.height-v/max*hist.height;if(i===0)h.moveTo(x,y);else h.lineTo(x,y)});h.stroke()});
}
function ce2Queue(){if(!$('ce2Live').checked||!state||playing||closed)return;ce2LiveSerial++;ce2LivePending=true;clearTimeout(ce2LiveTimer);ce2LiveTimer=setTimeout(ce2LivePump,35)}
async function ce2LivePump(){
 if(ce2LiveBusy||busy||playing||closed){if(ce2LivePending&&!closed&&!playing)ce2LiveTimer=setTimeout(ce2LivePump,50);return}if(!ce2LivePending||!$('ce2Live').checked||!state)return;
 ce2LiveBusy=true;ce2LivePending=false;const serial=ce2LiveSerial,epoch=formEpoch,frame=Number($('frame').value),stamp=state.status;
 try{const program=ce2Read();if($('ce2Hdr').checked||Object.keys(program.camera_sources??{}).length||Object.keys(program.raw_sources??{}).length)throw Error('Vista rápida SDR; usa prueba HDR nativa');
 const t=performance.now();const buffer=await rpc({method:'scene_interactive',revision:stamp.revision,document_sha256:stamp.document_sha256,frame,side:Number($('ce2Quality').value),program,gpu:$('ce2Gpu').checked},true);const data=new Uint8Array(buffer),dv=new DataView(buffer);if(data.length<8||String.fromCharCode(...data.subarray(0,4))!=='SCV1')throw Error('Respuesta de visor inválida');const len=dv.getUint32(4,true);if(len>65536||8+len>data.length)throw Error('Metadatos inválidos');const r=JSON.parse(new TextDecoder().decode(data.subarray(8,8+len)));const n=r.preview.width*r.preview.height*3;if(!Number.isSafeInteger(n)||n<=0||n>768*768*3||8+len+2*n!==data.length)throw Error('Geometría de visor inválida');r.preview.before=data.subarray(8+len,8+len+n);r.preview.after=data.subarray(8+len+n);
 if(!$('ce2Live').checked||serial!==ce2LiveSerial||epoch!==formEpoch||!state||r.revision!==state.status.revision||r.document_sha256!==state.status.document_sha256||frame!==Number($('frame').value))return;

 ce2LiveResult=r.preview;ce2LiveDraw();$('ce2LiveStatus').textContent='Vista actualizada · arrastra el divisor para comparar';
 }catch(e){$('ce2LiveStatus').textContent=e.message}finally{ce2LiveBusy=false;if(ce2LivePending)ce2LiveTimer=setTimeout(ce2LivePump,0)}
}
function ce2Remember(){const old=$('ce2Json').value;if(ce2Undo.at(-1)!==old){ce2Undo.push(old);if(ce2Undo.length>32)ce2Undo.shift()}ce2Redo=[]}
function ce2Draft(p){$('ce2Json').value=JSON.stringify(p,null,2);invalidate();ce2Queue()}
function ce2History(from,to){if(!from.length)return;to.push($('ce2Json').value);$('ce2Json').value=from.pop();ce2WheelBase=null;invalidate();ce2Queue()}
$('ce2LocalUndo').onclick=()=>ce2History(ce2Undo,ce2Redo);
$('ce2LocalRedo').onclick=()=>ce2History(ce2Redo,ce2Undo);
function ce2WheelPaint(x=0,y=0){const c=$('ce2Wheel'),ctx=c.getContext('2d'),cx=c.width/2,cy=c.height/2,r=cx-5;ctx.clearRect(0,0,c.width,c.height);for(let i=0;i<360;i+=2){ctx.beginPath();ctx.moveTo(cx,cy);ctx.arc(cx,cy,r,i*Math.PI/180,(i+2.3)*Math.PI/180);ctx.closePath();ctx.fillStyle='hsl('+i+' 85% 53%)';ctx.fill()}const g=ctx.createRadialGradient(cx,cy,0,cx,cy,r);g.addColorStop(0,'#aaa');g.addColorStop(1,'#aaa0');ctx.fillStyle=g;ctx.beginPath();ctx.arc(cx,cy,r,0,2*Math.PI);ctx.fill();ctx.beginPath();ctx.arc(cx+x*r,cy+y*r,6,0,2*Math.PI);ctx.strokeStyle='white';ctx.lineWidth=2;ctx.stroke()}
function ce2WheelApply(){
 const vals=['ce2TintR','ce2TintG','ce2TintB'].map(id=>Number($(id).value)),ev=Number($('ce2LiveEV').value);
 if(vals.some(x=>!Number.isFinite(x)||Math.abs(x)>.5)||!Number.isFinite(ev)||Math.abs(ev)>4)return;
 const p=ce2Read();p.primaries??={controls:[]};p.primaries.controls??=[];const marker=ce2WheelBase;
 if(marker&&JSON.stringify(p.primaries.controls[marker.index])===marker.signature)p.primaries.controls.splice(marker.index,1);
 if(ev!==0||vals.some(x=>x!==0)){const c={influence:{kind:'all'},strength:1,operations:[{kind:'wheel',ev,tint:vals}]};p.primaries.controls.push(c);ce2WheelBase={index:p.primaries.controls.length-1,signature:JSON.stringify(c)}}else ce2WheelBase=null;
 ce2Draft(p);
}
const wheel=$('ce2Wheel');let wheelDrag=false;
function wheelAt(e){const b=wheel.getBoundingClientRect();let x=(e.clientX-b.left)/b.width*2-1,y=(e.clientY-b.top)/b.height*2-1;const len=Math.max(1,Math.hypot(x,y));x/=len;y/=len;const a=Math.atan2(y,x),r=Math.hypot(x,y)*.15;['ce2TintR','ce2TintG','ce2TintB'].forEach((id,i)=>$(id).value=(Math.cos(a-i*2*Math.PI/3)*r).toFixed(4));ce2WheelPaint(x,y);ce2WheelApply()}
wheel.onpointerdown=e=>{ce2Remember();wheelDrag=true;wheel.setPointerCapture(e.pointerId);wheelAt(e)};wheel.onpointermove=e=>{if(wheelDrag)wheelAt(e)};wheel.onpointerup=wheel.onpointercancel=()=>{wheelDrag=false};
for(const id of ['ce2LiveEV','ce2TintR','ce2TintG','ce2TintB']){$(id).onfocus=ce2Remember;$(id).oninput=ce2WheelApply}
$('ce2WheelReset').onclick=()=>{ce2Remember();for(const id of ['ce2LiveEV','ce2TintR','ce2TintG','ce2TintB'])$(id).value=0;ce2WheelPaint();ce2WheelApply()};
$('ce2Split').oninput=ce2LiveDraw;
let viewerStart=null;const view=$('ce2LiveView');const uv=e=>{const b=view.getBoundingClientRect();return [Math.max(0,Math.min(1,(e.clientX-b.left)/b.width)),Math.max(0,Math.min(1,(e.clientY-b.top)/b.height))]};
view.onpointerdown=e=>{viewerStart=uv(e);view.setPointerCapture(e.pointerId);if($('ce2ViewerTool').value==='split'){$('ce2Split').value=viewerStart[0]*100;ce2LiveDraw()}};
view.onpointermove=e=>{if(viewerStart&&$('ce2ViewerTool').value==='split'){$('ce2Split').value=uv(e)[0]*100;ce2LiveDraw()}};
view.onpointerup=e=>{if(viewerStart&&$('ce2ViewerTool').value==='protect'){const b=uv(e),a=viewerStart,w=Math.abs(a[0]-b[0]),h=Math.abs(a[1]-b[1]);if(w>.01&&h>.01){$('ce2KeepRegion').value=[Math.min(a[0],b[0]),Math.min(a[1],b[1]),w,h].map(x=>x.toFixed(4)).join(',');invalidate();$('ce2LiveStatus').textContent='Región seleccionada para Intelligent Color Constraints'}}viewerStart=null};view.onpointercancel=()=>{viewerStart=null};
for(const id of ['ce2Live','ce2Gpu','ce2Quality'])$(id).onchange=ce2Queue;
$('ce2Refresh').onclick=()=>work(async()=>{await rpc({method:'scene_interactive_clear'});ce2Queue()});
$('ce2ShowScopes').onchange=()=>{$('ce2LiveScopes').hidden=!$('ce2ShowScopes').checked};
$('ce2ShowWheel').onchange=()=>{$('ce2WheelPanel').hidden=!$('ce2ShowWheel').checked};
ce2WheelPaint();

let ce2Inspection=null;
async function ce2Plot(){
 const p=ce2Read(),curve=p.curves?.[0]?.curve;if(!curve)throw Error('Añade una curva primero');
 const signature=$('ce2Json').value;
 const control=p.curves[0],frame=Number($('frame').value)||0;const r=await rpc({method:'scene_effective_samples',control,frame,u:.5,v:.5,lo:0,hi:1,count:281});if(signature!==$('ce2Json').value)return;
 const c=$('ce2Plot'),ctx=c.getContext('2d');ctx.clearRect(0,0,c.width,c.height);if(ce2Inspection&&state&&ce2Inspection.revision===state.status.revision&&ce2Inspection.document_sha256===state.status.document_sha256&&ce2Inspection.frame===integer('frame')&&p.curves[0].coordinates==='linear'){const peak=Math.max(1,...ce2Inspection.histogram.flat());ce2Inspection.histogram.forEach((h,k)=>{ctx.fillStyle=['#ff555530','#55ff5530','#5555ff40'][k];ctx.beginPath();ctx.moveTo(0,c.height);h.forEach((n,i)=>ctx.lineTo(i*c.width/255,c.height*(1-n/peak)));ctx.lineTo(c.width,c.height);ctx.fill()})}ctx.strokeStyle='#6e7888';ctx.beginPath();ctx.moveTo(0,c.height);ctx.lineTo(c.width,0);ctx.stroke();ctx.strokeStyle='#8eb8e7';ctx.beginPath();
 r.samples.forEach(([x,y],i)=>{const px=x*c.width,py=(1-y)*c.height;if(i===0)ctx.moveTo(px,py);else ctx.lineTo(px,py)});ctx.stroke();$('ce2Status').textContent='Transferencia efectiva Rust (centro del cuadro): '+r.samples.length;
}
for(const id of ['ce2Preset','ce2Strength','ce2Mid','ce2Interp','ce2Detail'])$(id).oninput=()=>{ce2Build();ce2WheelBase=null;ce2Queue();if(!$('ce2Live').checked)work(ce2Plot)};
$('ce2Json').oninput=()=>{ce2WheelBase=null;invalidate();ce2Queue()};
async function ce2Inspect(u=.5,v=.5){
 if(!state)throw Error('Sin sesión');const stamp=state.status,frame=integer('frame');const r=await rpc({method:'scene_inspect',revision:stamp.revision,document_sha256:stamp.document_sha256,frame,u,v});if(state.status.revision!==r.revision||state.status.document_sha256!==r.document_sha256||frame!==integer('frame'))throw Error('Muestra obsoleta');
 ce2Inspection=r;const f=decodeColorProof(r.ppm_hex),c=$('ce2Image');c.width=f.w;c.height=f.h;const ctx=c.getContext('2d'),img=ctx.createImageData(f.w,f.h);for(let i=0,j=0;i<img.data.length;i+=4,j+=3){img.data[i]=f.rgb[j];img.data[i+1]=f.rgb[j+1];img.data[i+2]=f.rgb[j+2];img.data[i+3]=255}ctx.putImageData(img,0,0);await ce2Plot();$('ce2Status').textContent='RGB lineal '+r.rgb.map(x=>x.toFixed(4)).join(' · ')+' | fuera de escala '+r.under.join('/')+' / '+r.over.join('/');
}
$('ce2Inspect').onclick=()=>work(()=>ce2Inspect());
$('ce2Image').onclick=e=>{const b=e.currentTarget.getBoundingClientRect();work(()=>ce2Inspect(Math.max(0,Math.min(1,(e.clientX-b.left)/b.width)),Math.max(0,Math.min(1,(e.clientY-b.top)/b.height))))};
$('ce2Protect').onclick=()=>work(async()=>{if(!state||!ce2Inspection||ce2Inspection.revision!==state.status.revision||ce2Inspection.document_sha256!==state.status.document_sha256||ce2Inspection.frame!==integer('frame'))throw Error('Selecciona una muestra vigente');const p=ce2Read(),c=p.curves?.[0];if(!c||c.coordinates!=='linear')throw Error('Protección visual requiere curva lineal');const x=ce2Inspection.rgb;c.axis='luminance';c.protection=[...(c.protection??[]),{center:.212639*x[0]+.7151687*x[1]+.0721923*x[2],radius:.08}];$('ce2Json').value=JSON.stringify(p,null,2);invalidate();await ce2Plot();});
$('ce2Key').onclick=()=>work(async()=>{const p=ce2Read(),c=p.curves?.[0];if(!state||!c)throw Error('Sin curva');const frame=integer('frame');if(frame>=state.frames)throw Error('Fuera de secuencia');const k={frame,value:Number($('ce2Strength').value),ease:'smooth'};c.keys=[...(c.keys??[]).filter(x=>x.frame!==frame),k].sort((a,b)=>a.frame-b.frame);$('ce2Json').value=JSON.stringify(p,null,2);invalidate();await ce2Plot()});
$('ce2PlotButton').onclick=()=>work(ce2Plot);
$('ce2Load').onclick=()=>work(async()=>{if(!state)throw Error('Sin sesión');if(state.scene_program)$('ce2Json').value=JSON.stringify(state.scene_program,null,2);else ce2Build();invalidate();ce2Surfaces();ce2Geometry();await ce2Plot()});
$('ce2Preview').onclick=()=>work(async()=>{if(!state)throw Error('Sin sesión');invalidate();const program=ce2Read(),epoch=formEpoch;await ce2Plot();const request=req({action:'edit',ops:[{op:'set_scene_program',program}]}),frame=integer('frame');const hdr=$('ce2Hdr').checked||Object.keys(program.camera_sources??{}).length>0||Object.keys(program.raw_sources??{}).length>0;const result=await rpc(hdr?{method:'hdr_color_preview',request,frame}:{method:'color_preview',request,frame,visual:true});if(epoch!==formEpoch||result.revision!==state.status.revision||result.document_sha256!==state.status.document_sha256)throw Error('Controles cambiaron');const impact=await rpc({method:'preview_impact',request});if(epoch!==formEpoch||impact.receipt.document_sha256!==result.proposed_document_sha256)throw Error('Prueba obsoleta');colorProof={before:decodeColorProof(result.before_ppm_hex),after:decodeColorProof(result.after_ppm_hex),scopes:{before:result.before,after:result.after}};colorSide='after';$('gradeCompare').hidden=false;drawColorProof();prepared=request;preparedImpact=impact;$('receipt').textContent=JSON.stringify(impact,null,2);$('commit').disabled=false;$('cancelEdit').disabled=false;drawImpact(impact);$('ce2Status').textContent='Vista lista. Confirma para guardar el ajuste.';});
$('ce2Remove').onclick=()=>work(async()=>{await previewOps([{op:'set_scene_program',program:null}])});

function ce2Geometry(){
 const p=ce2Read(),c=p.curves?.[0];if(!c)return;
 const container=$('ce2Geometry');container.replaceChildren();
 const k=(c.geometry_keys??[]).find(k=>k.frame===Number($('frame').value));const points=k?.points??c.curve.points,tangents=k?.tangents??c.curve.tangents;
 points.forEach(([x,y],i)=>{const row=document.createElement('div');row.dataset.point=i;for(const [name,value]of [['x',x],['y',y],...(c.curve.interpolation==='hermite'?[['tangent',tangents[i]]]:[])]){const label=document.createElement('label');label.textContent=name+' '+i;const input=document.createElement('input');input.type='number';input.step='any';input.value=value;input.dataset.param=name;label.append(input);row.append(label)}container.append(row)});
}
$('ce2CameraApply').onclick=()=>work(async()=>{const item=colorItem();if(!item||!item.source_id)throw Error('Selecciona un clip de color');const p=ce2Read();p.camera_sources??={};const v=$('ce2Camera').value;if(v){p.camera_sources[item.source_id]=v;$('ce2Hdr').checked=true}else delete p.camera_sources[item.source_id];$('ce2Json').value=JSON.stringify(p,null,2);invalidate();$('ce2Status').textContent='Interpretación explícita registrada en propuesta; verifica HDR antes de confirmar.'});
$('ce2RawBind').onclick=()=>work(async()=>{const item=colorItem();if(!item||!item.source_id)throw Error('Selecciona clip');const profile=$('ce2RawCalibration').files[0];if(!profile||profile.size>65536)throw Error('Selecciona un perfil de cámara de hasta 64 KB');let raw;try{raw=JSON.parse(await profile.text())}catch{throw Error('El perfil de cámara no es válido')}if(colorItem()?.source_id!==item.source_id)throw Error('Vuelve a seleccionar el clip');if(!raw.pattern||!raw.black||!raw.white||!raw.gain||!raw.camera_to_xyz_d65)throw Error('Calibración completa requerida');const p=ce2Read();p.raw_sources??={};p.raw_sources[item.source_id]=raw;if(p.camera_sources)delete p.camera_sources[item.source_id];$('ce2Hdr').checked=true;$('ce2Json').value=JSON.stringify(p,null,2);invalidate();$('ce2Status').textContent='Calibración RAW propuesta, pendiente de prueba nativa.'});
$('ce2RawRemove').onclick=()=>work(async()=>{const item=colorItem();if(!item||!item.source_id)throw Error('Selecciona clip');const p=ce2Read();if(p.raw_sources)delete p.raw_sources[item.source_id];$('ce2Json').value=JSON.stringify(p,null,2);invalidate()});
$('ce2Hdr').onchange=invalidate;
$('ce2GeoRead').onclick=()=>work(async()=>ce2Geometry());
$('ce2GeoKey').onclick=()=>work(async()=>{const p=ce2Read(),c=p.curves?.[0],frame=integer('frame');if(!state||frame>=state.frames||!c)throw Error('Selecciona frame válido');const rows=[...$('ce2Geometry').children];if(rows.length!==c.curve.points.length)throw Error('Carga geometría primero');const val=(r,n)=>{const e=r.querySelector('[data-param="'+n+'"]');if(!e||e.value.trim()===''||!Number.isFinite(Number(e.value)))throw Error('Coordenada inválida');return Number(e.value)};const key={frame,points:rows.map(r=>[val(r,'x'),val(r,'y')]),tangents:c.curve.interpolation==='hermite'?rows.map(r=>val(r,'tangent')):[]};c.geometry_keys=[...(c.geometry_keys??[]).filter(k=>k.frame!==frame),key].sort((a,b)=>a.frame-b.frame);await rpc({method:'scene_effective_samples',control:c,frame,u:.5,v:.5,lo:0,hi:1,count:32});$('ce2Json').value=JSON.stringify(p,null,2);invalidate();await ce2Plot()});
$('ce2GeoRemove').onclick=()=>work(async()=>{const p=ce2Read(),c=p.curves[0];c.geometry_keys=(c.geometry_keys??[]).filter(k=>k.frame!==integer('frame'));$('ce2Json').value=JSON.stringify(p,null,2);invalidate();ce2Geometry();await ce2Plot()});
function ce2GridFields(s){
 $('ce2SurfaceX').value=s.x_axis;$('ce2SurfaceY').value=s.y_axis;$('ce2SurfaceTarget').value=s.target;$('ce2SurfaceExtra').value=s.grid.extrapolation;$('ce2SurfaceStrength').value=s.strength;
 $('ce2GridX').value=s.grid.x.join(',');$('ce2GridY').value=s.grid.y.join(',');
 const table=document.createElement('table');for(let j=0;j<s.grid.y.length;j++){const row=document.createElement('tr');for(let i=0;i<s.grid.x.length;i++){const cell=document.createElement('td'),input=document.createElement('input');input.type='number';input.step='any';input.value=s.grid.values[j*s.grid.x.length+i];input.style.width='72px';input.setAttribute('aria-label','X '+s.grid.x[i]+' Y '+s.grid.y[j]);cell.append(input);row.append(cell)}table.append(row)}$('ce2GridValues').replaceChildren(table)
}
function ce2Surfaces(i=0){const p=ce2Read(),s=p.surfaces??[];$('ce2SurfaceSelect').replaceChildren(...s.map((_,j)=>option(j,'Superficie '+(j+1))));if(s.length){i=Math.min(i,s.length-1);$('ce2SurfaceSelect').value=i;ce2GridFields(s[i])}else $('ce2GridValues').replaceChildren()}
function ce2GridAxis(id){const raw=$(id).value.split(',');const n=raw.map(Number);if(n.length<2||n.length>64||raw.some(x=>!x.trim())||n.some((x,i)=>!Number.isFinite(x)||(i&&x<=n[i-1])))throw Error('Eje debe ser creciente, 2–64 puntos');return n}
$('ce2SurfaceSelect').onchange=()=>work(async()=>ce2Surfaces(Number($('ce2SurfaceSelect').value)));
$('ce2SurfaceAdd').onclick=()=>work(async()=>{const p=ce2Read();p.surfaces??=[];if(p.surfaces.length>=16)throw Error('Máximo 16 superficies');p.surfaces.push({x_axis:'red',y_axis:'green',target:'luminance',strength:1,grid:{x:[0,.5,1],y:[0,.5,1],values:Array(9).fill(0),extrapolation:'linear'}});$('ce2Json').value=JSON.stringify(p,null,2);invalidate();ce2Surfaces(p.surfaces.length-1)});
$('ce2SurfaceRemove').onclick=()=>work(async()=>{const p=ce2Read();if(!p.surfaces?.length)return;p.surfaces.splice(Number($('ce2SurfaceSelect').value),1);$('ce2Json').value=JSON.stringify(p,null,2);invalidate();ce2Surfaces()});
$('ce2GridResize').onclick=()=>work(async()=>{const x=ce2GridAxis('ce2GridX'),y=ce2GridAxis('ce2GridY');ce2GridFields({x_axis:$('ce2SurfaceX').value,y_axis:$('ce2SurfaceY').value,target:$('ce2SurfaceTarget').value,strength:Number($('ce2SurfaceStrength').value),grid:{x,y,values:Array(x.length*y.length).fill(0),extrapolation:$('ce2SurfaceExtra').value}});invalidate()});
$('ce2SurfaceApply').onclick=()=>work(async()=>{const p=ce2Read(),i=Number($('ce2SurfaceSelect').value);if(!p.surfaces?.[i])throw Error('Añade superficie');const x=ce2GridAxis('ce2GridX'),y=ce2GridAxis('ce2GridY'),values=[...$('ce2GridValues').querySelectorAll('input')].map(e=>{if(!e.value.trim())throw Error('Valor vacío');return Number(e.value)});if(values.length!==x.length*y.length)throw Error('Actualiza malla');const s={x_axis:$('ce2SurfaceX').value,y_axis:$('ce2SurfaceY').value,target:$('ce2SurfaceTarget').value,strength:Number($('ce2SurfaceStrength').value),grid:{x,y,values,extrapolation:$('ce2SurfaceExtra').value}};if(!Number.isFinite(s.strength)||s.strength<0||s.strength>1)throw Error('Intensidad inválida');const r=await rpc({method:'scene_surface_samples',grid:s.grid,count:64});p.surfaces[i]=s;$('ce2Json').value=JSON.stringify(p,null,2);invalidate();const c=$('ce2SurfacePlot'),ctx=c.getContext('2d'),max=Math.max(1e-9,...r.samples.map(Math.abs));r.samples.forEach((v,j)=>{const k=Math.abs(v)/max;ctx.fillStyle=v<0?'rgba(48,112,240,'+(.2+.8*k)+')':'rgba(240,130,64,'+(.2+.8*k)+')';const x=j%64,y=Math.floor(j/64);ctx.fillRect(x*c.width/64,(63-y)*c.height/64,Math.ceil(c.width/64),Math.ceil(c.height/64))});$('ce2Status').textContent='Superficie Rust ±'+max.toFixed(4)});
$('ce2TrackRegion').onclick=()=>work(async()=>{if(!state||$('ce2Hdr').checked)throw Error('Seguimiento rápido SDR únicamente');const a=$('ce2KeepRegion').value.split(',').map(Number);if(a.length!==4||a.some(x=>!Number.isFinite(x))||a[2]<=0||a[3]<=0)throw Error('Selecciona región en visor');const stamp=state.status,start=integer('frame'),end=Number($('ce2TrackEnd').value),region=$('ce2KeepRegion').value;if(!Number.isSafeInteger(end)||end<start||end-start>60)throw Error('Ventana de hasta 61 fotogramas');const r=await rpc({method:'scene_track',revision:stamp.revision,document_sha256:stamp.document_sha256,start,end,seed:[a[0]+a[2]/2,a[1]+a[3]/2]});if(r.revision!==state.status.revision||r.document_sha256!==state.status.document_sha256||region!==$('ce2KeepRegion').value)throw Error('Seguimiento obsoleto');ce2ProtectedTrack=r.keys;ce2TrackStamp={revision:r.revision,document_sha256:r.document_sha256,region};invalidate();$('ce2SolveReport').textContent='Seguimiento '+r.keys.length+' fotogramas; '+(r.complete?'completo':'detenido en '+r.stopped_at)+'; fuera del intervalo no se aplica corrección.'});
$('ce2TrackClear').onclick=()=>{ce2ProtectedTrack=[];ce2TrackStamp=null;invalidate()};
$('ce2Solve').onclick=()=>work(async()=>{
 if(!state)throw Error('Sin sesión');const program=ce2Read(),epoch=formEpoch,stamp=state.status;
 const numbers=(id,n)=>{const v=$(id).value.trim();if(!v)return null;const a=v.split(',').map(s=>s.trim());if(a.some(s=>!s||!Number.isFinite(Number(s)))||(n&&a.length!==n))throw Error('Valores inválidos: '+id);return a.map(Number)};
 const region=id=>{const a=numbers(id,4);return a?{x:a[0],y:a[1],w:a[2],h:a[3]}:null};
 const frames=id=>{const a=numbers(id,0);if(!a||a.some(x=>!Number.isSafeInteger(x)||x<0||x>=state.frames))throw Error('Fotogramas inválidos');return a};
 const validTrack=ce2TrackStamp&&ce2TrackStamp.revision===stamp.revision&&ce2TrackStamp.document_sha256===stamp.document_sha256&&ce2TrackStamp.region===$('ce2KeepRegion').value;const goal={protected_track:validTrack?ce2ProtectedTrack:[],kind:$('ce2Goal').value,amount:Number($('ce2GoalAmount').value),region:region('ce2GoalRegion'),protected_region:region('ce2KeepRegion'),protected_color:numbers('ce2KeepColor',3),color_radius:.04,target_rgb:numbers('ce2TargetColor',3),protect_highlights:$('ce2KeepHighlights').checked};
 const hdr=$('ce2Hdr').checked||Object.keys(program.camera_sources??{}).length>0||Object.keys(program.raw_sources??{}).length>0;
 const result=await rpc({method:'scene_constraints',revision:stamp.revision,document_sha256:stamp.document_sha256,program,goal,train:frames('ce2Train'),holdout:frames('ce2Holdout'),hdr,fixed_camera:$('ce2FixedCamera').checked});
 if(epoch!==formEpoch||result.revision!==state.status.revision||result.document_sha256!==state.status.document_sha256)throw Error('Evidencia obsoleta');
 const q=result.proposal;$('ce2SolveReport').textContent=q.accepted?'Propuesta lista para comparar.':'Se conserva el ajuste actual. Prueba otra zona o intensidad.';
 if(q.accepted){$('ce2Json').value=JSON.stringify(q.program,null,2);invalidate();$('ce2Status').textContent='Propuesta segura sobre muestras independientes; prueba y confirma antes de guardar.'}
});
for(const id of ['ce2Goal','ce2GoalAmount','ce2KeepHighlights','ce2KeepRegion','ce2GoalRegion','ce2KeepColor','ce2TargetColor','ce2Train','ce2Holdout','ce2FixedCamera'])$(id).oninput=invalidate;
$('ce2Audit').onclick=()=>work(async()=>{const r=await rpc({method:'scene_audit',program:ce2Read(),frame:integer('frame'),lo:-1,hi:16,count:16384});$('ce2Status').textContent=r.analytic_sufficient_certificate?'Curva tonal creciente verificada.':'Revisa la curva y las transiciones entre tonos.'});

ce2Build();ce2Surfaces();

$('close').onclick=()=>work(async()=>{await rpc({method:'close'});closed=true;say('Sesión cerrada');document.querySelectorAll('button,input,select').forEach(x=>x.disabled=true)});
if(!/^[0-9a-f]{64}$/i.test(token)){say('Abre el enlace de sesión impreso por el motor Rust.');document.querySelectorAll('button,input,select').forEach(x=>x.disabled=true)}else work(refresh);

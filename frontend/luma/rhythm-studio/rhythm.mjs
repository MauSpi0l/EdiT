// Offline Rhythm Studio R0. Experimental transient and local-pulse estimator; not a semantic beat tracker.
export function analyzeRhythm(channels, rate) {
  if (!Array.isArray(channels) || !channels.length || channels.length>32 || !Number.isFinite(rate) || rate<8000 || rate>192000) throw Error("Audio inválido");
  const n=channels[0].length;
  if (!n || n/rate>600 || channels.some(c=>c.length!==n)) throw Error("Audio vacío, desigual o superior a 10 minutos");
  const hop=Math.round(rate*.02), energy=[], novelty=[];
  let previous=0;
  for(let p=0;p<n;p+=hop){
    let sum=0, high=0, count=0;
    for(const c of channels) for(let i=p;i<Math.min(n,p+hop);i++){
      const v=c[i]; if(!Number.isFinite(v))throw Error("PCM inválido");
      sum+=v*v; if(i) high+=(v-c[i-1])**2; count++;
    }
    const e=Math.sqrt(sum/count), h=Math.sqrt(high/count);
    const f=Math.log1p(20*e)+.5*Math.log1p(20*h);
    energy.push(e); novelty.push(Math.max(0,f-previous));previous=f;
  }
  const median=a=>{const b=[...a].sort((x,y)=>x-y);return b.length?b[Math.floor(b.length/2)]:0};
  const beats=[]; const step=hop/rate;
  for(let i=1;i<novelty.length-1;i++){
    const local=novelty.slice(Math.max(0,i-30),Math.min(novelty.length,i+31));
    const m=median(local), mad=median(local.map(x=>Math.abs(x-m)));
    if(novelty[i]<Math.max(.025,m+3*mad)||novelty[i]<novelty[i-1]||novelty[i]<=novelty[i+1])continue;
    const time=i*step;
    const point={time,strength:novelty[i],energy:energy[i]};
    if(beats.length&&time-beats.at(-1).time<.18){if(point.strength>beats.at(-1).strength)beats[beats.length-1]=point;}
    else beats.push(point);
  }
  const intervals=beats.slice(1).map((b,i)=>b.time-beats[i].time);
  const plausible=intervals.filter(x=>x>=.25&&x<=1.2);
  const period=median(plausible);
  const scale=Math.max(.001,median(beats.map(b=>b.strength)));
  for(let i=0;i<beats.length;i++){
    const nearby=intervals.slice(Math.max(0,i-4),i+4).filter(x=>x>=.25&&x<=1.2);
    const p=median(nearby);
    beats[i].bpm=p?60/p:null;
    beats[i].accent=Math.min(1,beats[i].strength/(2*scale));
    beats[i].period=p||period||null;
  }
  return {duration:n/rate,step,energy,beats,bpm:period?60/period:null};
}

export function planRhythm(analysis, {density=2, sensitivity=.35, mediaCount=0, mode="adaptive", fps=30}={}) {
  if(!Number.isInteger(fps)||fps<1||fps>120||!Number.isInteger(mediaCount)||mediaCount<1||mediaCount>64||![1,2,4,8].includes(density)||!Number.isFinite(sensitivity)||sensitivity<0||sensitivity>1||!["adaptive","cut","soft"].includes(mode))throw Error("Parámetros inválidos");
  const end=Math.floor(analysis.duration*fps);
  if(end<1)return [];
  const beats=analysis.beats.filter(b=>b.accent>=sensitivity&&b.time>0&&b.time<analysis.duration);
  const cuts=[{frame:0,transition:"cut",frames:0,reason:"inicio"}];
  let previousPeriod=null, previousEnergy=null;
  for(let i=0;i<beats.length;i++){
    const b=beats[i],frame=Math.round(b.time*fps),last=cuts.at(-1);
    const tempoChange=previousPeriod!==null&&b.period!==null&&Math.abs(b.period/previousPeriod-1)>.18;
    const energyChange=previousEnergy!==null&&Math.abs(b.energy-previousEnergy)>.13;
    const phrase=i>0&&i%4===0; // candidate, not semantic phrase detection
    if((i%density!==0&&!tempoChange&&!energyChange)||frame-last.frame<Math.max(2,Math.round(fps*.18))||frame>=end)continue;
    const transition=mode==="cut"?"cut":mode==="soft"?"dissolve":tempoChange?"wipe":energyChange&&b.accent>.65?"pulse":phrase?"dissolve":"cut";
    const frames=transition==="cut"?0:Math.min(Math.round(fps*.45),Math.max(1,Math.round((b.period||.5)*fps*(transition==="pulse"?.25:.5))),Math.floor((frame-last.frame)/2));
    cuts.push({frame,transition,frames,reason:tempoChange?"cambio de pulso estimado":energyChange?"cambio de energía":phrase?"límite de grupo estimado":"ataque",bpm:b.bpm});
    previousPeriod=b.period;previousEnergy=b.energy;
  }
  return cuts.map((c,i)=>({...c,source:i%mediaCount,endFrame:cuts[i+1]?.frame??end,frames:Math.min(c.frames,Math.floor(((cuts[i+1]?.frame??end)-c.frame)/2))}));
}

//! E16.2 region-aware incremental evaluator. Independent CPU workers, optional existing GPU merge.
use super::*;
use sha2::{Sha256,Digest};
use std::sync::Arc;
use crate::{gpu::Backend,tiles::Provider};
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq,Eq,PartialOrd,Ord)]
#[serde(deny_unknown_fields)]pub struct Rect{pub x:usize,pub y:usize,pub w:usize,pub h:usize}
impl Rect{fn n(self)->usize{self.w*self.h}fn valid(self,w:usize,h:usize)->bool{self.w>0&&self.h>0&&self.x.checked_add(self.w).is_some_and(|v|v<=w)&&self.y.checked_add(self.h).is_some_and(|v|v<=h)}}
#[derive(Clone,Debug,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
pub struct Template{pub ports:Vec<String>,pub nodes:Vec<Node>,pub output:String}
#[derive(Clone,Debug,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
pub struct Instance{pub id:String,pub template:String,pub bindings:BTreeMap<String,String>}
/// Templates are flat reusable image subgraphs. An input port is referenced by its name;
/// output must be an internal node. Instances can bind to earlier instances.
pub fn expand(g:&Graph,templates:&BTreeMap<String,Template>,instances:&[Instance])->Result<Graph>{
 if templates.len()>32||instances.len()>64{return Err("subgraph budget".into())}
 let mut g=g.clone();let mut existing:BTreeSet<String>=g.nodes.iter().map(|n|n.id.clone()).collect();
 for instance in instances{
  if !identifier(&instance.id)||existing.contains(&instance.id){return Err("duplicate/invalid instance".into())}
  let t=templates.get(&instance.template).ok_or("missing template")?;
  let ports:BTreeSet<_>=t.ports.iter().cloned().collect();
  if ports.len()!=t.ports.len()||ports.len()>16||ports.iter().any(|p|!identifier(p))||instance.bindings.keys().cloned().collect::<BTreeSet<_>>()!=ports||instance.bindings.values().any(|v|!existing.contains(v)){return Err("invalid template port binding".into())}
  let mut map=instance.bindings.clone();
  for n in &t.nodes{if !identifier(&n.id)||map.contains_key(&n.id){return Err("duplicate template local id".into())}let name=if n.id==t.output{instance.id.clone()}else{format!("{}-{}",instance.id,n.id)};if !identifier(&name)||!existing.insert(name.clone()){return Err("expanded node collision".into())}map.insert(n.id.clone(),name);}
  if !t.nodes.iter().any(|n|n.id==t.output&&n.op.kind()==Kind::Image){return Err("template output must be internal image".into())}
  let remap=|v:&mut String|->Result<()>{*v=map.get(v).ok_or("unbound template dependency")?.clone();Ok(())};
  for n in &t.nodes{let mut n=n.clone();n.id=map[&n.id].clone();match &mut n.op{
   Op::FrameSwitch{base,spatial,..}=>{remap(base)?;remap(spatial)?;},
   Op::Source{..}=>return Err("template sources must enter through ports".into()),
   Op::Grade{input,..}|Op::Alpha{input}|Op::Invert{input}|Op::Translate{input,..}|Op::PlanarWarp{input,..}=>remap(input)?,
   Op::ApplyMask{image,mask}=>{remap(image)?;remap(mask)?;},
   Op::Merge{background,foreground,mask,..}=>{remap(background)?;remap(foreground)?;if let Some(m)=mask{remap(m)?;}},
   Op::Mix{a,b,mask,..}=>{remap(a)?;remap(b)?;if let Some(m)=mask{remap(m)?;}},
   _=>{}
  }g.nodes.push(n);if g.nodes.len()>128{return Err("expanded node budget".into())}}
 }Ok(g)
}
fn hash_parts(parts:&[&[u8]])->[u8;32]{let mut h=Sha256::new();for p in parts{h.update((p.len()as u64).to_le_bytes());h.update(p);}h.finalize().into()}
type Digest32=[u8;32];
fn source_digest(p:&[Pixel])->Digest32{let mut h=Sha256::new();for p in p{for v in p.rgb.into_iter().chain(std::iter::once(p.a)){h.update(v.to_le_bytes());}}h.finalize().into()}
fn validate(g:&Graph,frame:u64)->Result<Vec<String>>{
 if g.schema!=1||g.width==0||g.height==0||g.width>8192||g.height>8192||g.nodes.is_empty()||g.nodes.len()>128{return Err("invalid graph extent".into())}
 let nodes=g.nodes();if nodes.len()!=g.nodes.len()||g.nodes.iter().any(|n|!identifier(&n.id)){return Err("invalid node IDs".into())}if nodes.get(g.output.as_str()).is_none_or(|n|n.op.kind()!=Kind::Image){return Err("image output required".into())}
 for n in &g.nodes{n.op.validate(g.domain,frame)?;for(d,k)in n.op.deps(){if nodes.get(d).is_none_or(|n|n.op.kind()!=k){return Err("missing/wrong port".into())}}}
 let mut marks=BTreeMap::new();let mut all=vec![];for id in nodes.keys(){visit(id,&nodes,&mut marks,&mut all)?;}let mut order=vec![];visit_active(&g.output,&nodes,&mut BTreeSet::new(),&mut order,frame)?;Ok(order)
}
fn signatures(g:&Graph,frame:u64,order:&[String],sources:&BTreeMap<String,Vec<Pixel>>)->Result<BTreeMap<String,Digest32>>{
 let nodes=g.nodes();let n=g.width*g.height;let mut ids=BTreeSet::new();for id in order{if let Op::Source{source}=&nodes[id.as_str()].op{ids.insert(source.clone());}}
 if ids.len()!=sources.len()||ids.iter().any(|id|sources.get(id).is_none_or(|x|x.len()!=n||x.iter().any(|&v|!pixel_valid(v)))){return Err("source set/pixel contract".into())}
 let sh:BTreeMap<_,_>=sources.iter().map(|(id,p)|(id.clone(),source_digest(p))).collect();let geometry=serde_json::to_vec(&(g.width,g.height,g.domain))?;let mut keys:BTreeMap<String,Digest32>=BTreeMap::new();
 for id in order{let op=&nodes[id.as_str()].op;let mut canonical=op.clone();
 // Canonicalize animated scalars/centers to their evaluated value; grade
 // uses frame conservatively when any scene program may be time-dependent.
 let mut f=0u64;match &mut canonical{
 Op::FrameSwitch{base,spatial,ranges}=>{let selected=if ranges.iter().any(|r|r[0]<=frame&&frame<r[1]){spatial.clone()}else{base.clone()};*base=selected.clone();*spatial=selected;ranges.clear();},Op::Mesh3d{mesh}=>mesh.canonical(frame)?,
 Op::Grade{program,..}=>{if !program.constraint_layers.is_empty()||program.curves.iter().any(|c|!c.keys.is_empty()||!c.geometry_keys.is_empty()){f=frame;}},
 Op::Shape{mask,centers}=>{mask.center=tracking::center(centers,frame,mask.center);centers.clear();},
 Op::Merge{opacity,keys,..}=>{*opacity=animated(keys,frame,*opacity);keys.clear();},
 Op::Translate{offset,x_keys,y_keys,..}=>{offset[0]=animated(x_keys,frame,offset[0]);offset[1]=animated(y_keys,frame,offset[1]);x_keys.clear();y_keys.clear();},
 // Máscaras animadas por frame: la firma lleva el frame, nunca se
 // sirve la máscara de otro cuadro desde caché.
 Op::RotoMask{..}|Op::TrackedMask{..}=>{f=frame;},_=>{}
 }
 let bytes=serde_json::to_vec(&canonical)?;let mut h=Sha256::new();h.update(hash_parts(&[b"edit-nodal-region-v2",&geometry,&bytes,&f.to_le_bytes()]));for(d,_)in op.active(frame){h.update(keys[d]);}if let Op::Source{source}=op{h.update(sh[source]);}keys.insert(id.clone(),h.finalize().into());
 }Ok(keys)
}
#[derive(Default,Clone,Debug,Serialize)]pub struct Stats{pub hits:u64,pub misses:u64,pub evaluated_pixels:u64,pub evictions:u64,pub cached_bytes:u64,pub gpu_dispatches:u64,pub gpu_fallbacks:u64,pub mesh_pixels:u64,pub mesh_candidate_tests:u64,pub per_node:BTreeMap<String,u64>}
impl Stats{fn add(&mut self,b:Stats){self.mesh_pixels+=b.mesh_pixels;self.mesh_candidate_tests+=b.mesh_candidate_tests;self.hits+=b.hits;self.misses+=b.misses;self.evaluated_pixels+=b.evaluated_pixels;self.evictions+=b.evictions;self.cached_bytes+=b.cached_bytes;self.gpu_dispatches+=b.gpu_dispatches;self.gpu_fallbacks+=b.gpu_fallbacks;for(k,v)in b.per_node{*self.per_node.entry(k).or_default()+=v;}}}
#[derive(Clone,Copy,PartialEq,Eq,PartialOrd,Ord)]struct CacheKey(Digest32,Rect);
struct Entry{value:Arc<Value>,tick:u64,bytes:u64}
struct Worker{cache:BTreeMap<CacheKey,Entry>,bytes:u64,tick:u64,limit:u64,backend:Backend,stats:Stats}
fn value_bytes(v:&Value)->u64{match v{Value::Image(x)=>x.len()as u64*16,Value::Mask(x)=>x.len()as u64*4}}
impl Worker{
 fn new(limit:u64,provider:Provider,capacity:usize)->Result<Self>{Ok(Self{cache:BTreeMap::new(),bytes:0,tick:0,limit,backend:Backend::new(provider,capacity)?,stats:Stats::default()})}
 fn insert(&mut self,k:CacheKey,v:Arc<Value>){let bytes=value_bytes(&v);if bytes>self.limit{return}while self.bytes+bytes>self.limit||self.cache.len()>=4096{if let Some(key)=self.cache.iter().min_by_key(|(_,e)|e.tick).map(|(k,_)|*k){self.bytes-=self.cache.remove(&key).unwrap().bytes;self.stats.evictions+=1;}else{break}}self.bytes+=bytes;self.cache.insert(k,Entry{value:v,tick:self.tick,bytes});}
}
fn iv(v:&Value)->Result<&[Pixel]>{if let Value::Image(x)=v{Ok(x)}else{Err("image port".into())}}
fn mv(v:&Value)->Result<&[f32]>{if let Value::Mask(x)=v{Ok(x)}else{Err("mask port".into())}}
fn uv(i:usize,r:Rect,g:&Graph)->(f32,f32){((r.x+i%r.w)as f32/g.width as f32+0.5/g.width as f32,(r.y+i/r.w)as f32/g.height as f32+0.5/g.height as f32)}
fn axis_bounds(start:usize,len:usize,full:usize,delta:f32)->Option<(usize,usize)>{
 let(mut lo,mut hi)=(full,0);for i in start..start+len{let u=i as f32/full as f32+0.5/full as f32-delta;if !(0.0..1.0).contains(&u){continue}let v=(u*full as f32-0.5).clamp(0.,(full-1)as f32);let a=v.floor()as usize;lo=lo.min(a);hi=hi.max((a+1).min(full-1));}if lo==full{None}else{Some((lo,hi-lo+1))}
}
fn region_sample(x:&[Pixel],r:Rect,g:&Graph,u:f32,v:f32)->Pixel{
 if !(0.0..1.0).contains(&u)||!(0.0..1.0).contains(&v){return Pixel::default()}
 let px=(u*g.width as f32-0.5).clamp(0.,(g.width-1)as f32);let py=(v*g.height as f32-0.5).clamp(0.,(g.height-1)as f32);let a=px.floor()as usize;let b=py.floor()as usize;let c=(a+1).min(g.width-1);let d=(b+1).min(g.height-1);
 let at=|x0:usize,y0:usize|x[(y0-r.y)*r.w+x0-r.x];at(a,b).mix(at(c,b),px-a as f32).mix(at(a,d).mix(at(c,d),px-a as f32),py-b as f32)
}
struct Eval<'a>{g:&'a Graph,nodes:BTreeMap<&'a str,&'a Node>,keys:&'a BTreeMap<String,Digest32>,sources:&'a BTreeMap<String,Vec<Pixel>>,frame:u64,cancel:&'a(dyn Fn()->bool+Sync)}
impl Eval<'_>{
 fn get(&self,id:&str,r:Rect,w:&mut Worker)->Result<Arc<Value>>{
  if (self.cancel)(){return Err("cancelled".into())}
  let k=CacheKey(self.keys[id],r);w.tick=w.tick.checked_add(1).ok_or("cache clock overflow")?;if let Some(e)=w.cache.get_mut(&k){e.tick=w.tick;w.stats.hits+=1;return Ok(e.value.clone())}
  w.stats.misses+=1;w.stats.evaluated_pixels+=r.n()as u64;*w.stats.per_node.entry(id.to_owned()).or_default()+=1;
  let op=&self.nodes[id].op;let g=self.g;let n=r.n();let cancel=self.cancel;let frame=self.frame;
  let value=match op{
   Op::FrameSwitch{..}=>{let d=op.active(frame)[0].0;let a=self.get(d,r,w)?;Value::Image(iv(&a)?.to_vec())},
   Op::Mesh3d{mesh}=>{let(p,t)=mesh.render(frame,g.width,g.height,r,cancel)?;w.stats.mesh_pixels+=n as u64;w.stats.mesh_candidate_tests+=t;Value::Image(p)},
   Op::Source{source}=>Value::Image(build(n,cancel,|i|Ok(self.sources[source][(r.y+i/r.w)*g.width+r.x+i%r.w]))?),
   Op::Solid{rgb,alpha}=>Value::Image(build(n,cancel,|_|Ok(Pixel::from_straight(*rgb,*alpha)))?),
   Op::Grade{input,program}=>{let x=self.get(input,r,w)?;let x=iv(&x)?;let p=program.prepare_gamut(frame,g.domain.gamut())?;if w.backend.enabled()&&p.resident_passes().is_some()&&x.iter().all(|v|v.a==1.){let mut canvas=crate::compositor::Canvas::region(g.width,g.height,r.x,r.y,r.w,r.h)?;canvas.pixels.copy_from_slice(x);crate::tiles::apply_interactive_scene(&mut canvas,&p,&mut w.backend)?;Value::Image(canvas.pixels)}else{Value::Image(build(n,cancel,|i|{let q=x[i];if q.a==0.{return Ok(q)}let(u,v)=uv(i,r,g);let a=ScenePixel::new(q.straight(),q.a,g.domain.gamut())?;let b=p.apply(a,u,v)?;Ok(if a==b{q}else{Pixel::from_straight(b.rgb(),b.alpha())})})?)}},
   Op::Shape{mask,centers}=>{let mut m=mask.clone();m.center=tracking::center(centers,frame,m.center);Value::Mask(build(n,cancel,|i|{let(u,v)=uv(i,r,g);Ok(m.coverage(u,v))})?)},
   Op::Alpha{input}=>{let x=self.get(input,r,w)?;let x=iv(&x)?;Value::Mask(build(n,cancel,|i|Ok(x[i].a))?)},
   Op::Invert{input}=>{let x=self.get(input,r,w)?;let x=mv(&x)?;Value::Mask(build(n,cancel,|i|Ok(1.-x[i]))?)},
   Op::ApplyMask{image,mask}=>{let x=self.get(image,r,w)?;let m=self.get(mask,r,w)?;let x=iv(&x)?;let m=mv(&m)?;Value::Image(build(n,cancel,|i|Ok(x[i].opacity(m[i])))?)},
   Op::Mix{a,b,weight,mask}=>{let a=self.get(a,r,w)?;let b=self.get(b,r,w)?;let m=mask.as_ref().map(|id|self.get(id,r,w)).transpose()?;let m=m.as_deref().map(mv).transpose()?;let a=iv(&a)?;let b=iv(&b)?;Value::Image(build(n,cancel,|i|Ok(a[i].mix(b[i],*weight*m.map_or(1.,|x|x[i]))))?)},
   Op::Merge{background,foreground,mask,opacity,keys}=>{let b=self.get(background,r,w)?;let f=self.get(foreground,r,w)?;let m=mask.as_ref().map(|id|self.get(id,r,w)).transpose()?;let m=m.as_deref().map(mv).transpose()?;let b=iv(&b)?;let f=iv(&f)?;let a=animated(keys,frame,*opacity);
    let fg=build(n,cancel,|i|Ok(f[i].opacity(a*m.map_or(1.,|x|x[i]))))?;let mut bg=b.to_vec();w.backend.blend(&fg,&mut bg,Blend::Normal)?;Value::Image(bg)},
   Op::Translate{input,offset,x_keys,y_keys}=>{let dx=animated(x_keys,frame,offset[0]);let dy=animated(y_keys,frame,offset[1]);if dx==0.&&dy==0.{let a=self.get(input,r,w)?;Value::Image(iv(&a)?.to_vec())}else if let (Some((x,rw)),Some((y,rh)))=(axis_bounds(r.x,r.w,g.width,dx),axis_bounds(r.y,r.h,g.height,dy)){let dep=Rect{x,y,w:rw,h:rh};let a=self.get(input,dep,w)?;let a=iv(&a)?;Value::Image(build(n,cancel,|i|{let(u,v)=uv(i,r,g);Ok(region_sample(a,dep,g,u-dx,v-dy))})?)}else{Value::Image(build(n,cancel,|_|Ok(Pixel::default()))?)}},
   Op::RotoMask{mask}=>{let opacity=mask.opacity as f32/1000.;Value::Mask(build(n,cancel,|i|{let(u,v)=uv(i,r,g);Ok(mask.coverage(frame,[u,v],[g.width,g.height])*opacity)})?)},
   Op::TrackedMask{mask}=>match mask.feather_mask_at(frame){
    Some(m)=>{let opacity=m.opacity as f32/1000.;Value::Mask(build(n,cancel,|i|{let(u,v)=uv(i,r,g);Ok(m.coverage(frame,[u,v],[g.width,g.height])*opacity)})?)},
    None=>Value::Mask(vec![0.;n])},
   Op::PlanarWarp{input,homography:h}=>{let full=Rect{x:0,y:0,w:g.width,h:g.height};let a=self.get(input,full,w)?;let a=iv(&a)?;
    Value::Image(build(n,cancel,|i|{let(u,v)=uv(i,r,g);let(u,v)=(u as f64,v as f64);
     let wgt=h[2][0]*u+h[2][1]*v+h[2][2];
     if wgt.abs()<1e-15{return Ok(Pixel::default())}
     let su=((h[0][0]*u+h[0][1]*v+h[0][2])/wgt) as f32;
     let sv=((h[1][0]*u+h[1][1]*v+h[1][2])/wgt) as f32;
     Ok(region_sample(a,full,g,su,sv))})?)}
  };
  if matches!(&value,Value::Image(x) if x.iter().any(|&p|!pixel_valid(p)))||matches!(&value,Value::Mask(x) if x.iter().any(|v|!(0.0..=1.).contains(v))){return Err("invalid regional output".into())}
  let v=Arc::new(value);w.insert(k,v.clone());Ok(v)
 }
}
#[derive(Clone,Debug,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
pub struct Options{pub tile:usize,pub workers:usize,pub cache_bytes:u64,pub pixel_budget_bytes:u64,pub provider:Provider}
pub struct Session{options:Options,workers:Vec<Worker>}
#[derive(Debug,Serialize)]pub struct Report{pub roi:Rect,pub tile_count:usize,pub workers:usize,pub logical_pixel_bound:u64,pub cache:Stats,pub elapsed_us:u128,pub physical_adapter:Option<serde_json::Value>}
impl Session{
 pub fn new(o:Options)->Result<Self>{
  if !(32..=512).contains(&o.tile)||!(1..=8).contains(&o.workers)||o.cache_bytes>1024*1024*1024||o.pixel_budget_bytes>2*1024*1024*1024||o.cache_bytes>=o.pixel_budget_bytes||(o.provider==Provider::Gpu&&o.workers!=1){return Err("invalid incremental options; explicit GPU requires one worker".into())}
  // Translation expands requests by at most one pixel per edge per operation.
  let capacity=(o.tile+256)*(o.tile+256);let mut workers=vec![];for _ in 0..o.workers{workers.push(Worker::new(o.cache_bytes/o.workers as u64,o.provider,capacity)?);}Ok(Self{options:o,workers})
 }
 pub fn render(&mut self,g:&Graph,frame:u64,roi:Rect,sources:&BTreeMap<String,Vec<Pixel>>,cancel:&(dyn Fn()->bool+Sync))->Result<(Vec<Pixel>,Report)>{
  let start=std::time::Instant::now();let order=validate(g,frame)?;if !roi.valid(g.width,g.height){return Err("ROI outside frame".into())}
  let o=&self.options;let edge=o.tile+2*order.len();let area=edge.min(g.width)*edge.min(g.height);
  // Conservative live recursion + copies + completed tile results + full sources + cache.
  let bound=o.cache_bytes+o.workers as u64*area as u64*16*(3*order.len()as u64+4)+roi.n()as u64*32+g.width as u64*g.height as u64*16*sources.len()as u64+if o.provider==Provider::Gpu{((o.tile+256)*(o.tile+256))as u64*192}else{0};
  if bound>o.pixel_budget_bytes{return Err(format!("incremental logical pixel budget {bound} exceeds {}",o.pixel_budget_bytes).into())}
  let keys=signatures(g,frame,&order,sources)?;let ev=Eval{g,nodes:g.nodes(),keys:&keys,sources,frame,cancel};
  let mut tiles=vec![];for y in (roi.y..roi.y+roi.h).step_by(o.tile){for x in (roi.x..roi.x+roi.w).step_by(o.tile){tiles.push(Rect{x,y,w:o.tile.min(roi.x+roi.w-x),h:o.tile.min(roi.y+roi.h-y)});}}
  let count=tiles.len();let nw=self.workers.len();
  let results=std::thread::scope(|scope|->Result<Vec<(Rect,Arc<Value>)>>{let mut handles=vec![];for(i,w)in self.workers.iter_mut().enumerate(){let ev=&ev;let tiles=&tiles;handles.push(scope.spawn(move||->Result<Vec<(Rect,Arc<Value>)>>{w.stats=Stats::default();let d=w.backend.dispatches;let f=w.backend.fallbacks;let mut result=vec![];for &r in tiles.iter().skip(i).step_by(nw){result.push((r,ev.get(&ev.g.output,r,w)?));}w.stats.gpu_dispatches=w.backend.dispatches-d;w.stats.gpu_fallbacks=w.backend.fallbacks-f;w.stats.cached_bytes=w.bytes;Ok(result)}));}
   let mut all=vec![];for h in handles{all.extend(h.join().map_err(|_|"nodal worker panic")??);}Ok(all)})?;
  let mut out=vec![Pixel::default();roi.n()];for(r,v)in results{let p=iv(&v)?;for y in 0..r.h{let a=(r.y-roi.y+y)*roi.w+r.x-roi.x;out[a..a+r.w].copy_from_slice(&p[y*r.w..(y+1)*r.w]);}}
  let mut stats=Stats::default();for w in &self.workers{stats.add(w.stats.clone());}let physical_adapter=self.workers.first().and_then(|w|w.backend.physical_adapter());
  Ok((out,Report{roi,tile_count:count,workers:nw,logical_pixel_bound:bound,cache:stats,elapsed_us:start.elapsed().as_micros(),physical_adapter}))
 }
}
#[cfg(test)]mod tests{
 use super::*;
 fn g()->Graph{serde_json::from_value(serde_json::json!({"schema":1,"width":95,"height":67,"domain":"linear2020","output":"out","nodes":[{"id":"src","op":"source","source":"a"},{"id":"bg","op":"solid","rgb":[0.1,0.2,0.3],"alpha":1.0},{"id":"shift","op":"translate","input":"src","offset":[0.037,-0.081]},{"id":"shape","op":"shape","mask":{"shape":"ellipse","center":[0.5,0.5],"size":[0.8,0.6],"feather":0.2}},{"id":"out","op":"merge","background":"bg","foreground":"shift","mask":"shape","opacity":0.6}]})).unwrap()}
 #[test]fn roi_parallel_cache_and_edit(){let mut g=g();let sources=BTreeMap::from([("a".into(),(0..g.width*g.height).map(|i|Pixel::from_straight([i as f32/1000.,-0.2,0.3],0.7)).collect())]);let mut s=Session::new(Options{tile:32,workers:2,cache_bytes:8*1024*1024,pixel_budget_bytes:64*1024*1024,provider:Provider::Cpu}).unwrap();let roi=Rect{x:3,y:5,w:77,h:59};
 let (x,a)=s.render(&g,0,roi,&sources,&||false).unwrap();let oracle=super::super::render(&g,0,&sources,64*1024*1024,&||false).unwrap().0;for y in 0..roi.h{assert_eq!(&x[y*roi.w..(y+1)*roi.w],&oracle[(roi.y+y)*g.width+roi.x..(roi.y+y)*g.width+roi.x+roi.w]);}
 let (_,b)=s.render(&g,1,roi,&sources,&||false).unwrap();assert_eq!(b.cache.misses,0);assert_eq!(b.cache.hits,a.tile_count as u64);
 if let Op::Merge{opacity,..}=&mut g.nodes[4].op{*opacity=0.4;}let (y,c)=s.render(&g,1,roi,&sources,&||false).unwrap();assert_ne!(x,y);assert_eq!(c.cache.per_node.len(),1);assert_eq!(c.cache.misses,a.tile_count as u64);
 }

 #[test]fn grade_mask_transform_and_source_invalidation(){
  let mut g=g();g.nodes.push(Node{id:"grade".into(),op:Op::Grade{input:"shift".into(),program:Box::new(SceneProgram::default())}});
  if let Op::Merge{foreground,..}=&mut g.nodes[4].op{*foreground="grade".into();}
  let mut sources=BTreeMap::from([("a".into(),(0..g.width*g.height).map(|i|Pixel::from_straight([i as f32/1000.,0.2,0.3],0.7)).collect())]);
  let opts=Options{tile:32,workers:2,cache_bytes:8*1024*1024,pixel_budget_bytes:64*1024*1024,provider:Provider::Cpu};let mut session=Session::new(opts).unwrap();let roi=Rect{x:3,y:5,w:77,h:59};
  let (_,cold)=session.render(&g,0,roi,&sources,&||false).unwrap();
  let check=|s:&mut Session,g:&Graph,src:&BTreeMap<String,Vec<Pixel>>|{let (y,r)=s.render(g,0,roi,src,&||false).unwrap();let x=super::super::render(g,0,src,64*1024*1024,&||false).unwrap().0;for j in 0..roi.h{assert_eq!(&y[j*roi.w..(j+1)*roi.w],&x[(roi.y+j)*g.width+roi.x..(roi.y+j)*g.width+roi.x+roi.w]);}r};
  if let Op::Grade{program,..}=&mut g.nodes[5].op{**program=serde_json::from_value(serde_json::json!({"primaries":{"controls":[{"influence":{"kind":"all"},"strength":1.0,"operations":[{"kind":"exposure","ev":0.5}]}]}})).unwrap();}
  let a=check(&mut session,&g,&sources);assert_eq!(a.cache.per_node.keys().map(String::as_str).collect::<Vec<_>>(),vec!["grade","out"]);
  if let Op::Shape{mask,..}=&mut g.nodes[3].op{mask.center=[0.35,0.6];}
  let b=check(&mut session,&g,&sources);assert_eq!(b.cache.per_node.keys().map(String::as_str).collect::<Vec<_>>(),vec!["out","shape"]);
  if let Op::Translate{offset,..}=&mut g.nodes[2].op{*offset=[-0.061,0.044];}
  let d=check(&mut session,&g,&sources);assert!(d.cache.per_node.contains_key("shift")&&d.cache.per_node.contains_key("grade")&&d.cache.per_node.contains_key("out"));assert!(!d.cache.per_node.contains_key("bg")&&!d.cache.per_node.contains_key("shape"));
  sources.get_mut("a").unwrap()[300]=Pixel::from_straight([0.4;3],0.7);let e=check(&mut session,&g,&sources);assert!(e.cache.per_node.contains_key("src")&&!e.cache.per_node.contains_key("bg")&&!e.cache.per_node.contains_key("shape"));
  assert!(a.cache.evaluated_pixels<cold.cache.evaluated_pixels&&b.cache.evaluated_pixels<cold.cache.evaluated_pixels);
 }

 #[test]fn roto_y_planar_roi_igual_a_cuadro_completo(){
  // Preview por región = export cuadro completo para los nodos
  // nuevos, y la caché no sirve la máscara de otro frame.
  let g:Graph=serde_json::from_value(serde_json::json!({"schema":1,"width":64,"height":48,"domain":"linear709","output":"out","nodes":[
   {"id":"src","op":"source","source":"a"},
   {"id":"warp","op":"planar_warp","input":"src","homography":[[1.0,0.05,-0.02],[0.0,1.0,0.01],[0.0004,0.0,1.0]]},
   {"id":"bg","op":"solid","rgb":[0.0,0.0,0.2],"alpha":1.0},
   {"id":"roto","op":"roto_mask","mask":{"shape":{"keys":[
     {"frame":0,"points":[[0.1,0.1],[0.6,0.1],[0.6,0.9],[0.1,0.9]]},
     {"frame":10,"points":[[0.4,0.1],[0.9,0.1],[0.9,0.9],[0.4,0.9]]}],"feather":0.0},
    "feather_milli_px":4000,"expand_milli_px":0,"opacity":900}},
   {"id":"out","op":"merge","background":"bg","foreground":"warp","mask":"roto","opacity":1.0}]})).unwrap();
  let sources=BTreeMap::from([("a".into(),(0..64*48).map(|i|Pixel::from_straight([(i%64)as f32/64.,(i/64)as f32/48.,0.3],1.)).collect())]);
  let mut s=Session::new(Options{tile:32,workers:2,cache_bytes:8*1024*1024,pixel_budget_bytes:64*1024*1024,provider:Provider::Cpu}).unwrap();
  let roi=Rect{x:5,y:7,w:50,h:33};
  for frame in [0u64,10]{
   let (x,_)=s.render(&g,frame,roi,&sources,&||false).unwrap();
   let oracle=super::super::render(&g,frame,&sources,64*1024*1024,&||false).unwrap().0;
   for y in 0..roi.h{assert_eq!(&x[y*roi.w..(y+1)*roi.w],&oracle[(roi.y+y)*64+roi.x..(roi.y+y)*64+roi.x+roi.w],"frame {frame} fila {y}");}
  }
 }
 #[test]fn subgraph(){let mut g=g();g.output="inst".into();let t=Template{ports:vec!["in".into()],nodes:vec![Node{id:"out".into(),op:Op::Translate{input:"in".into(),offset:[0.;2],x_keys:vec![],y_keys:vec![]}}],output:"out".into()};let h=expand(&g,&BTreeMap::from([("t".into(),t)]),&[Instance{id:"inst".into(),template:"t".into(),bindings:BTreeMap::from([("in".into(),"src".into())])}]).unwrap();assert_eq!(validate(&h,0).unwrap(),vec!["src","inst"]);}
}

/// Only active image sources are required, including temporal branch pruning.
pub fn active_sources(g:&Graph,frame:u64)->Result<Vec<String>>{let order=validate(g,frame)?;let nodes=g.nodes();Ok(order.iter().filter_map(|id|if let Op::Source{source}=&nodes[id.as_str()].op{Some(source.clone())}else{None}).collect::<BTreeSet<_>>().into_iter().collect())}

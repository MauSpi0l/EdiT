//! Replaceable GPU backend. CPU prepares transformed and graded layers; GPU blends tiles in f32.
use crate::{compositor::{Blend,Pixel},tiles::Provider};
use douno_core::Result;
pub struct Backend{#[cfg(feature="gpu")] device:Option<native::Gpu>,requested:Provider,pub fallbacks:u64,pub dispatches:u64}
impl Backend{
 pub fn cpu()->Self{Self{#[cfg(feature="gpu")]device:None,requested:Provider::Cpu,fallbacks:0,dispatches:0}}
 pub fn new(requested:Provider,capacity:usize)->Result<Self>{let mut b=Self::cpu();b.requested=requested;if requested==Provider::Cpu{return Ok(b)}
 #[cfg(feature="gpu")] {match native::Gpu::new(capacity){Ok(mut g)=>{if requested==Provider::Auto{match g.prefer_gpu(){Ok(true)=>b.device=Some(g),Ok(false)=>{b.fallbacks+=1;eprintln!("GPU blend/readback slower in startup probe; CPU selected");},Err(e)=>{b.fallbacks+=1;eprintln!("GPU benchmark failed: {e}; CPU selected");}}}else{b.device=Some(g)}},Err(e)=>{if requested==Provider::Gpu{return Err(e)}eprintln!("GPU unavailable: {e}; CPU fallback");b.fallbacks+=1;}}}
 #[cfg(not(feature="gpu"))] {let _=capacity;if requested==Provider::Gpu{return Err("compile with --features gpu to request GPU".into())}b.fallbacks+=1;eprintln!("GPU feature disabled; CPU fallback");}
 Ok(b)}
 pub fn physical_adapter(&self)->Option<serde_json::Value>{#[cfg(feature="gpu")] {self.device.as_ref().and_then(|g|{let r=g.adapter_report();matches!(r["device_type"].as_str(),Some("IntegratedGpu"|"DiscreteGpu")).then_some(r)})}#[cfg(not(feature="gpu"))]{None}}
 pub fn enabled(&self)->bool{#[cfg(feature="gpu")] {self.device.is_some()}#[cfg(not(feature="gpu"))]{false}}
 pub fn label(&self)->&'static str{if self.dispatches>0&&self.fallbacks>0{"hybrid_gpu_cpu_fallback"}else if self.dispatches>0{"hybrid_gpu_blend"}else{"linear_cpu_tiles"}}
 pub fn blend(&mut self,a:&[Pixel],b:&mut [Pixel],mode:Blend)->Result<()>{if a.len()!=b.len(){return Err("GPU blend size mismatch".into())}
 #[cfg(feature="gpu")] if let Some(g)=&mut self.device{match g.blend(a,b,mode){Ok(())=>{self.dispatches+=1;return Ok(())},Err(e)=>{if self.requested==Provider::Gpu{return Err(e)}self.device=None;self.fallbacks+=1;eprintln!("GPU blend failed: {e}; CPU fallback");}}}
 for (s,d) in a.iter().zip(b){*d=s.over(*d,mode)}Ok(())}
 /// Begin a tile with its background on device. Subsequent layers never read back until finish.
 pub fn resident_begin(&mut self,b:&[Pixel])->Result<()>{#[cfg(feature="gpu")] if let Some(g)=&mut self.device{return g.begin(b)}let _=b;Err("resident backend unavailable".into())}
 pub fn resident_push(&mut self,a:&[Pixel],mode:Blend)->Result<()>{#[cfg(feature="gpu")] if let Some(g)=&mut self.device{g.push(a,mode)?;self.dispatches+=1;return Ok(())}let _=(a,mode);Err("resident backend unavailable".into())}
 pub fn resident_exposure(&mut self,gain:f32,strength:f32)->Result<()>{#[cfg(feature="gpu")] if let Some(g)=&mut self.device{g.pointwise([6,gain.to_bits(),strength.to_bits(),0,0,0,0])?;self.dispatches+=1;return Ok(())}let _=(gain,strength);Err("resident backend unavailable".into())}
 pub(crate) fn strict(&self)->bool{self.requested==Provider::Gpu}
 pub(crate) fn resident_affine(&mut self,data:&[[f32;4];9],scale:f32,geometry:[u32;5])->Result<()>{#[cfg(feature="gpu")] if let Some(g)=&mut self.device{g.affine(data,scale,geometry)?;self.dispatches+=1;return Ok(())}let _=(data,scale,geometry);Err("resident backend unavailable".into())}
 pub(crate) fn resident_open_curve(&mut self,data:&[[f32;4]],axis:u32,strength:f32,scale:f32,extra:u32)->Result<()>{#[cfg(feature="gpu")] if let Some(g)=&mut self.device{g.open_curve(data,axis,strength,scale,extra)?;self.dispatches+=1;return Ok(())}let _=(data,axis,strength,scale,extra);Err("resident backend unavailable".into())}
 pub fn resident_open_exposure(&mut self,gain:f32,strength:f32)->Result<()>{#[cfg(feature="gpu")] if let Some(g)=&mut self.device{g.pointwise([8,gain.to_bits(),strength.to_bits(),0,0,0,0])?;self.dispatches+=1;return Ok(())}let _=(gain,strength);Err("resident backend unavailable".into())}
 pub fn resident_vignette(&mut self,geometry:[u32;5])->Result<()>{#[cfg(feature="gpu")] if let Some(g)=&mut self.device{g.vignette(geometry)?;self.dispatches+=1;return Ok(())}let _=geometry;Err("resident backend unavailable".into())}
 pub fn resident_lut(&mut self,lut:&douno_color::advanced::Lut3d)->Result<bool>{#[cfg(feature="gpu")] if let Some(g)=&mut self.device{if lut.data.len()+2>g.capacity(){return Ok(false)}g.lut(lut)?;self.dispatches+=1;return Ok(true)}let _=lut;Ok(false)}
 pub fn resident_finish(&mut self,b:&mut [Pixel])->Result<()>{#[cfg(feature="gpu")] if let Some(g)=&mut self.device{return g.finish(b)}let _=b;Err("resident backend unavailable".into())}
 pub fn abandon(&mut self,e:Box<dyn std::error::Error+Send+Sync>)->Result<()>{if self.requested==Provider::Gpu{return Err(e)}#[cfg(feature="gpu")] {self.device=None;}self.fallbacks+=1;eprintln!("resident tile failed; replaying tile on CPU: {e}");Ok(())}

}
#[cfg(feature="gpu")]
mod native{
 use super::*;use std::{future::Future,sync::Arc,task::{Context,Poll,Wake,Waker}};
 struct ThreadWake(std::thread::Thread);impl Wake for ThreadWake{fn wake(self:Arc<Self>){self.0.unpark()}}
 fn block_on<F:Future>(f:F)->F::Output{let mut f=std::pin::pin!(f);let w=Waker::from(Arc::new(ThreadWake(std::thread::current())));let mut c=Context::from_waker(&w);loop{match f.as_mut().poll(&mut c){Poll::Ready(v)=>return v,Poll::Pending=>std::thread::park()}}}
 pub struct Gpu{device:wgpu::Device,queue:wgpu::Queue,pipeline:wgpu::ComputePipeline,bind:wgpu::BindGroup,reverse:wgpu::BindGroup,flipped:bool,info:wgpu::AdapterInfo,a:wgpu::Buffer,b:wgpu::Buffer,out:wgpu::Buffer,params:wgpu::Buffer,read:wgpu::Buffer,capacity:usize,active:usize,raw_a:Vec<u8>,raw_b:Vec<u8>}
 fn pack(p:&[Pixel],out:&mut Vec<u8>){out.clear();for v in p{for x in [v.rgb[0],v.rgb[1],v.rgb[2],v.a]{out.extend(x.to_le_bytes());}}}
 // Resolve errors before using the returned object. In particular, never reflect an invalid pipeline.
 fn scoped<T>(device:&wgpu::Device,stage:&str,f:impl FnOnce()->T)->Result<T>{
   device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
   device.push_error_scope(wgpu::ErrorFilter::Validation);
   let value=f();
   let validation=block_on(device.pop_error_scope());
   let oom=block_on(device.pop_error_scope());
   if let Some(e)=validation.or(oom){return Err(format!("GPU {stage}: {e}").into())}
   Ok(value)
 }
 impl Gpu{
 pub fn new(capacity:usize)->Result<Self>{Self::new_with(capacity,include_str!("../shaders/tile_blend.wgsl"),false)}
 fn new_with(capacity:usize,source:&str,software_vulkan:bool)->Result<Self>{
 if capacity==0{return Err("zero GPU capacity".into())}
 let instance=if software_vulkan{wgpu::Instance::new(wgpu::InstanceDescriptor{backends:wgpu::Backends::VULKAN,..Default::default()})}else{wgpu::Instance::default()};
 let adapter=block_on(instance.request_adapter(&wgpu::RequestAdapterOptions{power_preference:wgpu::PowerPreference::LowPower,compatible_surface:None,force_fallback_adapter:software_vulkan})).ok_or("no compute adapter")?;
 let info=adapter.get_info();let limits=adapter.limits();let size=(capacity as u64).checked_mul(16).ok_or("GPU capacity overflow")?;if size>limits.max_storage_buffer_binding_size as u64||size>limits.max_buffer_size||capacity.div_ceil(64)>limits.max_compute_workgroups_per_dimension as usize{return Err("tile exceeds GPU limits".into())}let required=wgpu::Limits::downlevel_defaults().using_resolution(limits.clone());if size>required.max_storage_buffer_binding_size as u64||size>required.max_buffer_size||capacity.div_ceil(64)>required.max_compute_workgroups_per_dimension as usize{return Err("tile exceeds portable GPU limits".into())}
 let (device,queue)=block_on(adapter.request_device(&wgpu::DeviceDescriptor{label:Some("BY MAUCHRYS tile compute"),required_features:wgpu::Features::empty(),required_limits:required},None))?;

 let shader=scoped(&device,"shader module",||device.create_shader_module(wgpu::ShaderModuleDescriptor{label:Some("tile blend"),source:wgpu::ShaderSource::Wgsl(source.into())}))?;
 let storage=|binding,read_only|wgpu::BindGroupLayoutEntry{binding,visibility:wgpu::ShaderStages::COMPUTE,ty:wgpu::BindingType::Buffer{ty:wgpu::BufferBindingType::Storage{read_only},has_dynamic_offset:false,min_binding_size:wgpu::BufferSize::new(16)},count:None};
 let uniform=wgpu::BindGroupLayoutEntry{binding:3,visibility:wgpu::ShaderStages::COMPUTE,ty:wgpu::BindingType::Buffer{ty:wgpu::BufferBindingType::Uniform,has_dynamic_offset:false,min_binding_size:wgpu::BufferSize::new(32)},count:None};
 let layout=scoped(&device,"bind layout",||device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor{label:Some("tile bindings"),entries:&[storage(0,true),storage(1,true),storage(2,false),uniform]}))?;
 let pipeline_layout=scoped(&device,"pipeline layout",||device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor{label:Some("tile pipeline layout"),bind_group_layouts:&[&layout],push_constant_ranges:&[]}))?;
 let pipeline=scoped(&device,"compute pipeline",||device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor{label:Some("tile blend"),layout:Some(&pipeline_layout),module:&shader,entry_point:"main"}))?;
 use wgpu::BufferUsages as U;
 let (a,b,out,params,read)=scoped(&device,"tile allocation",||{
   let buffer=|label,usage,size|device.create_buffer(&wgpu::BufferDescriptor{label:Some(label),size,usage,mapped_at_creation:false});
   let accum=U::STORAGE|U::COPY_DST|U::COPY_SRC;
   (buffer("source",U::STORAGE|U::COPY_DST,size),buffer("accumulator A",accum,size),buffer("accumulator B",accum,size),buffer("params",U::UNIFORM|U::COPY_DST,32),buffer("readback",U::COPY_DST|U::MAP_READ,size))
 })?;
 let (bind,reverse)=scoped(&device,"tile bind groups",||{
   let make=|input:&wgpu::Buffer,output:&wgpu::Buffer|device.create_bind_group(&wgpu::BindGroupDescriptor{label:Some("persistent tile buffers"),layout:&layout,entries:&[wgpu::BindGroupEntry{binding:0,resource:a.as_entire_binding()},wgpu::BindGroupEntry{binding:1,resource:input.as_entire_binding()},wgpu::BindGroupEntry{binding:2,resource:output.as_entire_binding()},wgpu::BindGroupEntry{binding:3,resource:params.as_entire_binding()}]});
   (make(&b,&out),make(&out,&b))
 })?;
 let mut g=Self{device,queue,pipeline,bind,reverse,flipped:false,info,a,b,out,params,read,capacity,active:0,raw_a:Vec::new(),raw_b:Vec::new()};

 // Real operation, not just adapter presence. Test every supported mode against CPU.
 let src=[Pixel::from_straight([0.2,0.8,0.5],0.4)];let bg=Pixel::from_straight([0.6,0.3,0.1],0.7);for mode in [Blend::Normal,Blend::Multiply,Blend::Screen,Blend::Overlay,Blend::Add]{let mut got=[bg];g.blend(&src,&mut got,mode)?;let expected=src[0].over(bg,mode);if (got[0].a-expected.a).abs()>1e-5||(0..3).any(|i|(got[0].rgb[i]-expected.rgb[i]).abs()>1e-5){return Err("GPU self-test mismatch".into())}}let mut batch=[bg];g.begin(&batch)?;g.push(&src,Blend::Normal)?;g.push(&src,Blend::Screen)?;g.finish(&mut batch)?;let expected=src[0].over(src[0].over(bg,Blend::Normal),Blend::Screen);if (batch[0].a-expected.a).abs()>1e-5||(0..3).any(|i|(batch[0].rgb[i]-expected.rgb[i]).abs()>1e-5){return Err("resident GPU self-test mismatch".into())}let mut v=[bg];g.begin(&v)?;g.vignette([1,0,0,2,2])?;g.finish(&mut v)?;if (0..3).any(|i|(v[0].rgb[i]-bg.rgb[i]*0.875).abs()>1e-5){return Err("resident vignette self-test mismatch".into())}let mut v=[Pixel{rgb:[0.6,0.2,0.1],a:1.}];let old=v[0];g.begin(&v)?;g.pointwise([6,2f32.to_bits(),0.75f32.to_bits(),0,0,0,0])?;g.finish(&mut v)?;let expect=crate::looks::gamut(old.rgb.map(|x|x*2.));if (0..3).any(|i|(v[0].rgb[i]-(old.rgb[i]+0.75*(expect[i]-old.rgb[i]))).abs()>1e-5){return Err("resident exposure self-test mismatch".into())}if g.capacity>=10{let l=douno_color::advanced::Lut3d{size:2,min:[0.;3],max:[1.;3],data:(0..8).map(|i|[(i&1)as f32*0.8,((i>>1)&1)as f32*0.6,((i>>2)&1)as f32*0.9]).collect()};let old=Pixel{rgb:[0.2,0.4,0.7],a:1.};let mut v=[old];g.begin(&v)?;g.lut(&l)?;g.finish(&mut v)?;let expected=l.sample(old.rgb.map(crate::compositor::encode709)).map(|x|douno_color::Transfer::Bt709.decode(x.clamp(0.,1.)));if (0..3).any(|i|(v[0].rgb[i]-expected[i]).abs()>1e-4){return Err("GPU LUT parity failed".into())}}Ok(g)}
 pub fn affine(&mut self,data:&[[f32;4];9],scale:f32,geometry:[u32;5])->Result<()>{if self.capacity<9||!scale.is_finite()||scale<=0.||geometry[0]==0||geometry[3]==0||geometry[4]==0||data.iter().flatten().any(|v|!v.is_finite()){return Err("GPU affine admission".into())}let mut data=*data;data[8][1]=scale;self.raw_a.clear();for row in data{for v in row{self.raw_a.extend(v.to_le_bytes());}}scoped(&self.device,"affine coefficients",||self.queue.write_buffer(&self.a,0,&self.raw_a))?;self.pointwise([10,geometry[0],geometry[1],geometry[2],geometry[3],geometry[4],0])}
 pub fn open_curve(&mut self,data:&[[f32;4]],axis:u32,strength:f32,scale:f32,extra:u32)->Result<()>{if data.len()<3||data.len()>self.capacity||(data.len()-1)%2!=0||axis>4||extra>1||!(0.0..=1.).contains(&strength)||!scale.is_finite()||scale<=0.||data.iter().flatten().any(|x|!x.is_finite()){return Err("GPU curve admission".into())}self.raw_a.clear();for row in data{for v in row{self.raw_a.extend(v.to_le_bytes());}}scoped(&self.device,"curve coefficients",||self.queue.write_buffer(&self.a,0,&self.raw_a))?;self.pointwise([9,((data.len()-1)/2)as u32,axis,strength.to_bits(),scale.to_bits(),extra,0])}
 pub fn capacity(&self)->usize{self.capacity}
 pub fn adapter_report(&self)->serde_json::Value{serde_json::json!({"name":self.info.name,"backend":format!("{:?}",self.info.backend),"device_type":format!("{:?}",self.info.device_type),"driver":self.info.driver})}
 pub fn lut(&mut self,l:&douno_color::advanced::Lut3d)->Result<()>{if !(2..=65).contains(&l.size)||l.data.len()!=l.size*l.size*l.size||(0..3).any(|i|!l.min[i].is_finite()||!l.max[i].is_finite()||l.min[i]>=l.max[i])||l.data.iter().flatten().any(|v|!v.is_finite()){return Err("invalid GPU LUT".into())}if l.data.len()+2>self.capacity{return Err("GPU LUT exceeds buffer capacity".into())}self.raw_a.clear();for rgb in std::iter::once(&l.min).chain(std::iter::once(&l.max)).chain(l.data.iter()){for v in rgb.iter().copied().chain(std::iter::once(0.)){self.raw_a.extend(v.to_le_bytes());}}scoped(&self.device,"LUT upload",||self.queue.write_buffer(&self.a,0,&self.raw_a))?;self.pointwise([7,l.size as u32,0,0,0,0,0])}
 pub fn prefer_gpu(&mut self)->Result<bool>{let n=self.capacity.min(65536);let a=vec![Pixel::from_straight([0.25,0.55,0.8],0.4);n];let background=Pixel::from_straight([0.1,0.3,0.7],1.);let mut b=vec![background;n];self.blend(&a,&mut b,Blend::Normal)?;let t=std::time::Instant::now();for _ in 0..3{b.fill(background);for (s,d) in a.iter().zip(&mut b){*d=s.over(*d,Blend::Normal);}std::hint::black_box(&b);}let cpu=t.elapsed();let t=std::time::Instant::now();for _ in 0..3{b.fill(background);self.blend(&a,&mut b,Blend::Normal)?;}let gpu=t.elapsed();eprintln!("blend startup probe {n} pixels: cpu={:.3}ms gpu+transfer={:.3}ms",cpu.as_secs_f64()*1000.,gpu.as_secs_f64()*1000.);Ok(gpu<cpu)}
 pub fn begin(&mut self,b:&[Pixel])->Result<()>{if b.is_empty()||b.len()>self.capacity{return Err("invalid resident tile size".into())}self.active=0;self.flipped=false;pack(b,&mut self.raw_b);scoped(&self.device,"resident upload",||self.queue.write_buffer(&self.b,0,&self.raw_b))?;self.active=b.len();Ok(())}
 pub fn push(&mut self,a:&[Pixel],mode:Blend)->Result<()>{let n=self.active;if n==0||a.len()!=n{return Err("resident layer size mismatch".into())}pack(a,&mut self.raw_a);self.device.push_error_scope(wgpu::ErrorFilter::Validation);self.queue.write_buffer(&self.a,0,&self.raw_a);let mode=match mode{Blend::Normal=>0u32,Blend::Multiply=>1,Blend::Screen=>2,Blend::Overlay=>3,Blend::Add=>4,_=>return Err("Blend mode requires CPU".into())};let mut params=[0u8;32];params[..4].copy_from_slice(&(n as u32).to_le_bytes());params[4..8].copy_from_slice(&mode.to_le_bytes());self.queue.write_buffer(&self.params,0,&params);let mut enc=self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor{label:None});{let mut pass=enc.begin_compute_pass(&wgpu::ComputePassDescriptor{label:None,timestamp_writes:None});pass.set_pipeline(&self.pipeline);pass.set_bind_group(0,if self.flipped{&self.reverse}else{&self.bind},&[]);pass.dispatch_workgroups(n.div_ceil(64)as u32,1,1);}self.queue.submit(Some(enc.finish()));if let Some(e)=block_on(self.device.pop_error_scope()){return Err(format!("resident dispatch: {e}").into())}self.flipped=!self.flipped;Ok(())}
 pub fn vignette(&mut self,g:[u32;5])->Result<()>{let n=self.active;if n==0||g[0]==0||g[3]==0||g[4]==0||g[1] as u64+g[0] as u64>g[3] as u64||g[2] as u64+(n as u64).div_ceil(g[0] as u64)>g[4] as u64{return Err("invalid GPU geometry".into())}return self.pointwise([5,g[0],g[1],g[2],g[3],g[4],0]);}
 pub fn pointwise(&mut self,args:[u32;7])->Result<()>{let n=self.active;if n==0{return Err("empty resident tile".into())}let mut params=[0u8;32];for(i,v)in std::iter::once(n as u32).chain(args).enumerate(){params[4*i..4*i+4].copy_from_slice(&v.to_le_bytes());}self.device.push_error_scope(wgpu::ErrorFilter::Validation);self.queue.write_buffer(&self.params,0,&params);let mut enc=self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor{label:None});{let mut pass=enc.begin_compute_pass(&wgpu::ComputePassDescriptor{label:None,timestamp_writes:None});pass.set_pipeline(&self.pipeline);pass.set_bind_group(0,if self.flipped{&self.reverse}else{&self.bind},&[]);pass.dispatch_workgroups(n.div_ceil(64)as u32,1,1);}self.queue.submit(Some(enc.finish()));if let Some(e)=block_on(self.device.pop_error_scope()){return Err(format!("resident pointwise: {e}").into())}self.flipped=!self.flipped;Ok(())}
 pub fn finish(&mut self,b:&mut [Pixel])->Result<()>{if self.active!=b.len()||b.is_empty(){return Err("resident output size mismatch".into())}let len=b.len()as u64*16;self.device.push_error_scope(wgpu::ErrorFilter::Validation);let mut enc=self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor{label:None});enc.copy_buffer_to_buffer(if self.flipped{&self.out}else{&self.b},0,&self.read,0,len);self.queue.submit(Some(enc.finish()));let slice=self.read.slice(..len);let(tx,rx)=std::sync::mpsc::sync_channel(1);slice.map_async(wgpu::MapMode::Read,move|r|{let _=tx.send(r);});let _=self.device.poll(wgpu::Maintain::Wait);let mapped=rx.recv();let error=block_on(self.device.pop_error_scope());mapped??;if let Some(e)=error{self.read.unmap();return Err(format!("resident readback: {e}").into())}let data=slice.get_mapped_range();let good=data.chunks_exact(4).all(|v|f32::from_le_bytes(v.try_into().unwrap()).is_finite());if good{for(d,c)in b.iter_mut().zip(data.chunks_exact(16)){let f=|i|f32::from_le_bytes(c[i..i+4].try_into().unwrap());*d=Pixel{rgb:[f(0),f(4),f(8)],a:f(12)}}}drop(data);self.read.unmap();self.active=0;self.flipped=false;if !good{return Err("non-finite resident tile".into())}Ok(())}
 pub fn blend(&mut self,a:&[Pixel],b:&mut [Pixel],mode:Blend)->Result<()>{let n=a.len();if n==0{return Ok(())}if n>self.capacity||n!=b.len(){return Err("GPU tile capacity exceeded".into())}pack(a,&mut self.raw_a);pack(b,&mut self.raw_b);self.device.push_error_scope(wgpu::ErrorFilter::Validation);self.queue.write_buffer(&self.a,0,&self.raw_a);self.queue.write_buffer(&self.b,0,&self.raw_b);let mode=match mode{Blend::Normal=>0u32,Blend::Multiply=>1,Blend::Screen=>2,Blend::Overlay=>3,Blend::Add=>4,_=>return Err("Blend mode requires CPU".into())};let mut params=[0u8;32];params[..4].copy_from_slice(&(n as u32).to_le_bytes());params[4..8].copy_from_slice(&mode.to_le_bytes());self.queue.write_buffer(&self.params,0,&params);let mut enc=self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor{label:None});{let mut pass=enc.begin_compute_pass(&wgpu::ComputePassDescriptor{label:None,timestamp_writes:None});pass.set_pipeline(&self.pipeline);pass.set_bind_group(0,&self.bind,&[]);pass.dispatch_workgroups(n.div_ceil(64)as u32,1,1);}let len=n as u64*16;enc.copy_buffer_to_buffer(&self.out,0,&self.read,0,len);self.queue.submit(Some(enc.finish()));let slice=self.read.slice(..len);let(tx,rx)=std::sync::mpsc::sync_channel(1);slice.map_async(wgpu::MapMode::Read,move|r|{let _=tx.send(r);});let _=self.device.poll(wgpu::Maintain::Wait);let mapped=rx.recv();let error=block_on(self.device.pop_error_scope());mapped??;if let Some(e)=error{self.read.unmap();return Err(format!("GPU dispatch: {e}").into())}let data=slice.get_mapped_range();let mut good=true;for chunk in data.chunks_exact(16){if chunk.chunks_exact(4).any(|v|!f32::from_le_bytes(v.try_into().unwrap()).is_finite()){good=false;break}}if good{for (d,c) in b.iter_mut().zip(data.chunks_exact(16)){let f=|i|f32::from_le_bytes(c[i..i+4].try_into().unwrap());*d=Pixel{rgb:[f(0),f(4),f(8)],a:f(12)}}}drop(data);self.read.unmap();if !good{return Err("GPU returned non-finite pixels".into())}Ok(())}
 }

 #[cfg(test)]
 mod tests{
 use super::*;
 fn compare(a:&[Pixel],b:&[Pixel],tol:f32)->f32{assert_eq!(a.len(),b.len());let max=a.iter().zip(b).map(|(x,y)|(x.a-y.a).abs().max((0..3).map(|i|(x.rgb[i]-y.rgb[i]).abs()).fold(0f32,f32::max))).fold(0f32,f32::max);assert!(max<=tol,"GPU parity {max} > {tol}");max}
 #[test]
 #[ignore="requires physical GPU; run locally in release mode"]
 fn ce2_physical_gpu_bench(){
  use crate::scene_program::SceneProgram;
  use douno_color::{authority::scene::{ScenePixel,primary::{PrimaryStack,Control,Influence,Primary}},craft_full::Gamut};
  let n=65536usize;let mut gpu=Gpu::new(n).unwrap();assert!(matches!(gpu.info.device_type,wgpu::DeviceType::IntegratedGpu|wgpu::DeviceType::DiscreteGpu),"physical GPU required");
  let input=(0..n).map(|i|Pixel::from_straight([(i as f32%4096.-2048.)/128.,0.18,16.],1.)).collect::<Vec<_>>();
  let program=SceneProgram{primaries:PrimaryStack{controls:vec![Control{influence:Influence::All,strength:0.37,operations:vec![Primary::Exposure{ev:1.}]}]},..Default::default()};let p=program.prepare(0).unwrap();
  let cpu=||input.iter().map(|v|{let x=p.apply(ScenePixel::new(v.rgb,1.,Gamut::Bt709).unwrap(),0.5,0.5).unwrap();Pixel::from_straight(x.rgb(),1.)}).collect::<Vec<_>>();
  let mut ct=vec![];let mut gt=vec![];let mut error=0f32;
  for i in 0..65{let start=std::time::Instant::now();let want=cpu();let a=start.elapsed().as_secs_f64()*1000.;let mut got=input.clone();let start=std::time::Instant::now();gpu.begin(&input).unwrap();gpu.pointwise([8,2f32.to_bits(),0.37f32.to_bits(),0,0,0,0]).unwrap();gpu.finish(&mut got).unwrap();let b=start.elapsed().as_secs_f64()*1000.;error=error.max(compare(&got,&want,1e-4));if i>=5{ct.push(a);gt.push(b)}}
  fn stats(mut v:Vec<f64>)->serde_json::Value{v.sort_by(f64::total_cmp);serde_json::json!({"n":v.len(),"median_ms":v[v.len()/2],"p99_ms":v[((v.len()as f64*0.99).ceil()as usize).min(v.len())-1]})}
  println!("CE2_PHYSICAL_KERNEL {}",serde_json::json!({"adapter":gpu.adapter_report(),"physical_adapter":true,"monitor_measured":false,"pixels":n,"cpu":stats(ct),"gpu_including_upload_readback":stats(gt),"max_abs_error":error,"scope":"single tile exposure only; not full timeline FPS"}));
 }
 #[test]
 #[ignore="requires a Vulkan software adapter; dedicated GPU CI"]
 fn software_dispatch_parity(){
   let invalid=Gpu::new_with(256,"this is not valid WGSL",true);
   match invalid {Err(e)=>assert!(e.to_string().contains("shader module"),"unexpected error: {e}"),Ok(_)=>panic!("invalid shader accepted")}
   let mut g=Gpu::new_with(4096,include_str!("../shaders/tile_blend.wgsl"),true).unwrap();
   assert_eq!(g.info.device_type,wgpu::DeviceType::Cpu,"CI must not mistake physical GPU for software");
   let mut max=0f32;
   let make=|i:usize,k:usize|Pixel::from_straight([((i*17+k)%101)as f32/100.,((i*37+k)%101)as f32/100.,((i*61+k)%101)as f32/100.],((i*7+k)%101)as f32/100.);
   for n in [1,63,64,65,257,4096]{
    let a=(0..n).map(|i|make(i,11)).collect::<Vec<_>>();let b=(0..n).map(|i|make(i,23)).collect::<Vec<_>>();
    for mode in [Blend::Normal,Blend::Multiply,Blend::Screen,Blend::Overlay,Blend::Add]{
     let mut result=b.clone();g.blend(&a,&mut result,mode).unwrap();let want=a.iter().zip(&b).map(|(s,d)|s.over(*d,mode)).collect::<Vec<_>>();max=max.max(compare(&result,&want,1e-5));
    }
    for passes in [1,2,3,4,9]{let mut want=b.clone();g.begin(&b).unwrap();for k in 0..passes{let mode=[Blend::Normal,Blend::Multiply,Blend::Screen,Blend::Overlay,Blend::Add][k%5];g.push(&a,mode).unwrap();for (s,d) in a.iter().zip(&mut want){*d=s.over(*d,mode);}}let mut got=b.clone();g.finish(&mut got).unwrap();max=max.max(compare(&got,&want,1e-5));}
   }
   // HDR normal blend uses the same resident shader but must retain values above 1.
   let a=[Pixel::from_straight([1.8,0.4,-0.1],0.5),Pixel::from_straight([3.,2.,1.],1.)];
   let b=[Pixel::from_straight([0.8,0.2,0.1],1.);2];
   let mut got=b;g.begin(&b).unwrap();g.push(&a,Blend::Normal).unwrap();g.finish(&mut got).unwrap();
   let want=[a[0].over(b[0],Blend::Normal),a[1].over(b[1],Blend::Normal)];
   compare(&got,&want,1e-5);assert!(got[0].rgb[0]>1.&&got[1].rgb[0]>1.);
   // Actual shader dispatch: signed and extended scene exposure, with alpha.
   let a=(0..4096).map(|i|Pixel::from_straight([(i as f32-2048.)/64.,0.18,32.],(i%101)as f32/100.)).collect::<Vec<_>>();
   let mut got=a.clone();g.begin(&a).unwrap();g.pointwise([8,2f32.to_bits(),0.37f32.to_bits(),0,0,0,0]).unwrap();g.finish(&mut got).unwrap();
   let want=a.iter().map(|p|Pixel{rgb:p.rgb.map(|v|v*(1.-0.37)+v*2.*0.37),a:p.a}).collect::<Vec<_>>();
   let ce2_error=compare(&got,&want,1e-5);println!("CE2_GPU_EXPOSURE_PARITY max_abs_error={ce2_error}");
   // Real GPU polynomial dispatch compared with independent FP64 prepared curve.
   use douno_color::authority::scene::{Extrapolation,curves::{CurveSpec,Interpolation}};
   for interpolation in [Interpolation::Linear,Interpolation::Cubic,Interpolation::Hermite,Interpolation::Pchip]{
    for extra in [Extrapolation::Linear,Extrapolation::Hold]{
     let spec=CurveSpec{points:vec![[0.,0.],[0.5,0.3],[1.,1.]],interpolation,extrapolation:extra,tangents:if interpolation==Interpolation::Hermite{vec![0.5,1.,1.5]}else{vec![]},periodic:false,monotone:true,no_overshoot:true};
     let c=spec.prepare().unwrap();let(mut data,extra)=c.gpu_pack().unwrap();data.insert(0,[0.212639,0.7151687,0.0721923,0.]);
     let a=(0..4096).map(|i|Pixel::from_straight([-1.+i as f32/256.,0.18,2.],1.)).collect::<Vec<_>>();let mut got=a.clone();
     g.begin(&a).unwrap();g.open_curve(&data,0,0.67,1.,extra).unwrap();g.finish(&mut got).unwrap();
     let want=a.iter().map(|p|Pixel{rgb:p.rgb.map(|v|v*(1.-0.67)+c.sample(v as f64).unwrap()as f32*0.67),a:1.}).collect::<Vec<_>>();let error=compare(&got,&want,2e-5);println!("CE2_GPU_CURVE_PARITY {:?} {} max_abs_error={error}",interpolation,extra);
    }
   }
   // Real affine dispatch with regional mask; CPU reference for each sample.
   let a=(0..4096).map(|i|Pixel::from_straight([0.12+i as f32/65536.,0.18,0.25],1.)).collect::<Vec<_>>();
   let data=[[1.2,0.,0.,0.01],[0.,1.2,0.,0.],[0.,0.,1.2,-0.01],[0.212639,0.7151687,0.0721923,1.],[0.,0.,0.,1.],[0.,0.,-1.,-1.],[0.25,0.25,0.5,0.5],[0.,0.,0.,-1.],[0.,1.,0.,0.]];
   let mut got=a.clone();g.begin(&a).unwrap();g.affine(&data,1.,[64,0,0,64,64]).unwrap();g.finish(&mut got).unwrap();
   let want=a.iter().enumerate().map(|(i,p)|{let u=(i%64)as f32/64.+0.5/64.;let v=(i/64)as f32/64.+0.5/64.;let dx=(0.25-u).max(u-0.75).max(0.);let dy=(0.25-v).max(v-0.75).max(0.);let t=(dx.hypot(dy)/0.02).clamp(0.,1.);let w=t*t*(3.-2.*t);Pixel{rgb:std::array::from_fn(|k|p.rgb[k]*(1.-w)+(p.rgb[k]*1.2+[0.01,0.,-0.01][k])*w),a:1.}}).collect::<Vec<_>>();
   let error=compare(&got,&want,2e-5);println!("CE2_GPU_AFFINE_MASK_PARITY max_abs_error={error}");
   // Nontrivial cube: every tetrahedron, non-identity channel interaction, domain endpoints.
   let l=douno_color::advanced::Lut3d{size:3,min:[0.;3],max:[1.;3],data:(0..27).map(|i|{let x=(i%3)as f32/2.;let y=(i/3%3)as f32/2.;let z=(i/9)as f32/2.;[0.1+0.6*x+0.2*y*z,0.05+0.7*y+0.2*x*z,0.1+0.6*z+0.2*x*y]}).collect()};
   let bg=(0..4096).map(|i|Pixel{rgb:[(i%17)as f32/16.,(i/17%17)as f32/16.,(i/289%17)as f32/16.],a:1.}).collect::<Vec<_>>();
   let want=bg.iter().map(|p|Pixel{rgb:l.sample(p.rgb.map(crate::compositor::encode709)).map(|v|douno_color::Transfer::Bt709.decode(v.clamp(0.,1.))),a:p.a}).collect::<Vec<_>>();
   g.begin(&bg).unwrap();g.lut(&l).unwrap();let mut got=bg.clone();g.finish(&mut got).unwrap();let lut_error=compare(&got,&want,1e-4);
   // Exercise the actual tiled compositor (not just an isolated blend kernel).
   let info=g.adapter_report();
   let mut backend=Backend{device:Some(g),requested:Provider::Gpu,fallbacks:0,dispatches:0};
   use crate::compositor::{Image,Layer,Style,transfer_table};
   let (w,h)=(97usize,69usize);let table=transfer_table(douno_color::Transfer::Bt709);
   let mut raw=Vec::new();for i in 0..w*h{for v in [(i*17%65536)as u16,(i*29%65536)as u16,(i*61%65536)as u16,65535]{raw.extend(v.to_le_bytes());}}
   let l1=Layer::default();let l2=Layer{blend:Blend::Screen,rotation_deg:13.,..Default::default()};
   let inputs=[crate::tiles::Input{image:Image{raw:&raw,width:w,height:h,transfer:&table},layer:&l1,local_frame:0,group:&[]},crate::tiles::Input{image:Image{raw:&raw,width:w,height:h,transfer:&table},layer:&l2,local_frame:0,group:&[]}];
   let style=Style{vignette:true,..Default::default()};
   let mut cpu=Vec::new();let mut actual=Vec::new();
   crate::tiles::render(w,h,32,&inputs,&style,Some(&l),0,&mut Backend::cpu(),false,&mut cpu,&||false).unwrap();
   crate::tiles::render(w,h,32,&inputs,&style,Some(&l),0,&mut backend,false,&mut actual,&||false).unwrap();
   let max_code=cpu.chunks_exact(2).zip(actual.chunks_exact(2)).map(|(a,b)|u16::from_le_bytes([a[0],a[1]]).abs_diff(u16::from_le_bytes([b[0],b[1]]))).max().unwrap();
   assert_eq!(cpu.len(),actual.len());assert!(max_code<=12,"RGB48 code parity: {max_code}");assert!(backend.dispatches>0);assert_eq!(backend.fallbacks,0);
   println!("GPU_OPERATIONAL_ACCEPTANCE {}",serde_json::json!({"adapter":info,"rgb48_max_code_error":max_code,"dispatches":backend.dispatches,"blend_max_abs_error":max,"lut_max_abs_error":lut_error,"resident_passes":[1,2,3,4,9],"tile_sizes":[1,63,64,65,257,4096],"invalid_shader_rejected":true,"physical_gpu":false}));
 }
 }

}

/// Operational test exposed independently of media import. Explicit GPU rejects fallback.
pub fn check(requested:Provider)->Result<serde_json::Value>{let mut b=Backend::new(requested,256)?;let a=vec![Pixel::from_straight([0.2,0.7,0.4],0.6);256];let mut d=vec![Pixel::from_straight([0.8,0.1,0.3],0.9);256];let expected=a[0].over(d[0],Blend::Overlay);b.blend(&a,&mut d,Blend::Overlay)?;let max=d.iter().map(|v|(v.a-expected.a).abs().max((0..3).map(|i|(v.rgb[i]-expected.rgb[i]).abs()).fold(0f32,f32::max))).fold(0f32,f32::max);if max>1e-5{return Err("backend parity failed".into())}let mut report=serde_json::json!({"provider":b.label(),"dispatches":b.dispatches,"fallbacks":b.fallbacks,"max_abs_error":max});
#[cfg(feature="gpu")] if let Some(g)=&b.device{report["adapter"]=g.adapter_report();}
Ok(report)}

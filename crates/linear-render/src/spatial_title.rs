//! E22.4: bounded nonzero-winding extrusion, reusable E17 calibrated mesh rasterizer.
use crate::{nodal::mesh3d::{Mesh,Vertex},spatial_geometry::{Intrinsics,Pose},compositor::decode_srgb,title_keyframes::{Sample,TitleKeyframes}};
use douno_motion_graphics::{Layer,Shape};
use serde::{Deserialize,Serialize};
use std::collections::BTreeMap;
type Result<T>=crate::Result<T>;
type P=[f64;2];type V=[f64;3];
#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
pub struct Config{#[serde(default="camera_default")]pub camera_distance:u16,#[serde(default)]pub smooth_orientation:bool,pub depth:u16,pub yaw:[i16;2],pub pitch:[i16;2],pub roll:[i16;2],pub light_azimuth:i16,pub light_elevation:i16,pub ambient:u16,pub intensity:u16,pub metallic:u16,pub roughness:u16,pub side:[u8;3],pub back:[u8;3]}
fn camera_default()->u16{2500}
impl Default for Config{fn default()->Self{Self{camera_distance:2500,smooth_orientation:false,depth:45,yaw:[-25,25],pitch:[-8,-8],roll:[0,0],light_azimuth:-35,light_elevation:35,ambient:300,intensity:850,metallic:150,roughness:450,side:[115,102,180],back:[80,80,80]}}}
impl Config{pub fn valid(&self)->bool{(2500..=6000).contains(&self.camera_distance)&&(1..=250).contains(&self.depth)&&self.yaw.iter().chain(&self.pitch).all(|v|(-70..=70).contains(v))&&self.roll.iter().all(|v|(-180..=180).contains(v))&&(-180..=180).contains(&self.light_azimuth)&&(0..=90).contains(&self.light_elevation)&&self.ambient<=1000&&self.intensity<=2000&&self.metallic<=1000&&(50..=1000).contains(&self.roughness)}}
#[derive(Clone,Debug,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
struct Face{p:[V;3],n:V,kind:u8}
/// Keyframes de título compuestos con la malla espacial: las pistas
/// aprobadas y τ(t) del clip dueño por frame local, en milli-frames
/// enteros (τ entero en las claves ⇒ valor exacto en las claves).
#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
pub struct Animation{pub keys:TitleKeyframes,pub tau_milli:Vec<i64>}
#[derive(Clone,Debug,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
pub struct Title{pub id:String,pub start:u64,pub end:u64,pub opacity:u16,pub config:Config,pub front:[u8;3],center:P,faces:Vec<Face>,#[serde(default,skip_serializing_if="Option::is_none")]pub animation:Option<Animation>}
fn cross(a:P,b:P,c:P)->f64{(b[0]-a[0])*(c[1]-a[1])-(b[1]-a[1])*(c[0]-a[0])}
fn unit(v:V)->V{let n=v.iter().map(|x|x*x).sum::<f64>().sqrt();if n>1e-12{v.map(|x|x/n)}else{[0.;3]}}
fn dot(a:V,b:V)->f64{a.iter().zip(b).map(|(a,b)|a*b).sum()}
fn wind(edges:&[(P,P)],p:P)->i32{edges.iter().map(|&(a,b)|if a[1]<=p[1]&&b[1]>p[1]&&cross(a,b,p)>0.{1}else if a[1]>p[1]&&b[1]<=p[1]&&cross(a,b,p)<0.{-1}else{0}).sum()}
fn extrude(paths:&[Vec<P>],depth:f64,out:&mut Vec<Face>)->Result<()>{
 let mut edges=vec![];let mut ys=vec![];for path in paths{for (&a,&b) in path.iter().zip(path.iter().cycle().skip(1)){if (a[0]-b[0]).hypot(a[1]-b[1])>1e-9{edges.push((a,b));ys.push(a[1]);ys.push(b[1]);}}}
 if edges.len()<3||edges.len()>512{return Err("glyph extrusion edge budget".into())}
 // Disallow proper crossings/overlapping outlines; shared endpoints within a contour are allowed.
 for i in 0..edges.len(){let(a,b)=edges[i];for &(c,d) in &edges[..i]{let s=cross(a,b,c);let t=cross(a,b,d);let u=cross(c,d,a);let v=cross(c,d,b);if s*t< -1e-20&&u*v< -1e-20{return Err("intersecting glyph contours require union tessellation".into())}if s.abs()<1e-12&&t.abs()<1e-12&&u.abs()<1e-12&&v.abs()<1e-12{let axis=usize::from((b[1]-a[1]).abs()>(b[0]-a[0]).abs());let overlap=a[axis].max(b[axis]).min(c[axis].max(d[axis]))-a[axis].min(b[axis]).max(c[axis].min(d[axis]));if overlap>1e-9{return Err("overlapping glyph edges".into())}}}}
 ys.sort_by(f64::total_cmp);ys.dedup_by(|a,b|(*a-*b).abs()<1e-10);
 let x_at=|a:P,b:P,y:f64|a[0]+(y-a[1])*(b[0]-a[0])/(b[1]-a[1]);
 let mut face=|p:[V;3],n:V,kind:u8|->Result<()>{if out.len()>=2048{return Err("title exceeds 2048 triangle budget".into())}out.push(Face{p,n,kind});Ok(())};
 let z=|p:P,z:f64|[p[0],p[1],z];
 for y in ys.windows(2){let (lo,hi)=(y[0],y[1]);if hi-lo<1e-10{continue}let mid=(lo+hi)*0.5;let mut hit:Vec<_>=edges.iter().copied().filter(|(a,b)|mid>a[1].min(b[1])&&mid<a[1].max(b[1])).map(|(a,b)|(x_at(a,b,mid),a,b,if b[1]>a[1]{1}else{-1})).collect();hit.sort_by(|a,b|a.0.total_cmp(&b.0));
 let mut winding=0;let mut left=None;for (_,a,b,s) in hit{let prev=winding;winding+=s;if prev==0&&winding!=0{left=Some((a,b));}else if prev!=0&&winding==0{let(l,r)=left.take().ok_or("invalid winding interval")?;let p=[[x_at(l,r,lo),lo],[x_at(a,b,lo),lo],[x_at(a,b,hi),hi],[x_at(l,r,hi),hi]];for t in [[p[0],p[1],p[2]],[p[0],p[2],p[3]]]{if cross(t[0],t[1],t[2]).abs()>1e-12{face(t.map(|p|z(p,0.)),[0.,0.,-1.],0)?;face(t.map(|p|z(p,depth)),[0.,0.,1.],2)?;}}}}if winding!=0{return Err("unclosed contour".into())}}
 for &(a,b) in &edges{let d=unit([b[1]-a[1],a[0]-b[0],0.]);let m=[(a[0]+b[0])*0.5,(a[1]+b[1])*0.5];let e=1e-7;let plus=wind(&edges,[m[0]+d[0]*e,m[1]+d[1]*e])!=0;let minus=wind(&edges,[m[0]-d[0]*e,m[1]-d[1]*e])!=0;if plus==minus{continue}let n=if plus{d.map(|x|-x)}else{d};face([z(a,0.),z(b,0.),z(b,depth)],n,1)?;face([z(a,0.),z(b,depth),z(a,depth)],n,1)?;}
 Ok(())
}
#[derive(Clone)]struct MeshEntry{key:Vec<u64>,faces:Vec<Face>,bytes:usize}
thread_local!{static EXTRUSIONS:std::cell::RefCell<std::collections::VecDeque<MeshEntry>>=const{std::cell::RefCell::new(std::collections::VecDeque::new())};}
const MESH_CACHE_LIMIT:usize=8*1024*1024;
fn extrude_cached(paths:&[Vec<P>],depth:f64,out:&mut Vec<Face>)->Result<()>{
 let mut key=vec![depth.to_bits(),paths.len()as u64];for p in paths{key.push(p.len()as u64);for v in p{key.extend(v.map(f64::to_bits));}}
 let cached=EXTRUSIONS.with(|c|{let mut c=c.borrow_mut();let i=c.iter().position(|e|e.key==key)?;let v=c.remove(i)?;let faces=v.faces.clone();c.push_front(v);Some(faces)});
 let faces=if let Some(v)=cached{v}else{let mut faces=vec![];extrude(paths,depth,&mut faces)?;let bytes=key.capacity()*8+faces.capacity()*std::mem::size_of::<Face>()+128;if bytes<=MESH_CACHE_LIMIT{EXTRUSIONS.with(|c|{let mut c=c.borrow_mut();while c.len()>=64||c.iter().map(|e|e.bytes).sum::<usize>()+bytes>MESH_CACHE_LIMIT{c.pop_back();}c.push_front(MeshEntry{key,faces:faces.clone(),bytes});});}faces};
 if out.len()+faces.len()>2048{return Err("title exceeds 2048 triangle budget".into())}out.extend(faces);Ok(())
}
impl Title{
 pub fn from_layers(layers:&[Layer],cfg:&Config,rgb:[u8;3],opacity:u16)->Result<Self>{
 if !cfg.valid()||layers.is_empty()||opacity>1000{return Err("invalid spatial title".into())}let start=layers[0].start;let end=layers[0].end;let mut faces=vec![];let(mut lo,mut hi)=([f64::INFINITY;2],[f64::NEG_INFINITY;2]);
 for l in layers{let Shape::WindingPath{contours}=&l.shape else{return Err("3D requires solid outline glyphs only".into())};if l.start!=start||l.end!=end{return Err("3D title range mismatch".into())}let t=(end-start)as f64*0.5;let center=[l.x.at(t)as f64,l.y.at(t)as f64];let size=[l.width.at(t)as f64,l.height.at(t)as f64];let paths:Vec<Vec<P>>=contours.iter().map(|p|p.iter().map(|q|[center[0]+q[0]as f64*size[0],center[1]+q[1]as f64*size[1]]).collect()).collect();for p in paths.iter().flatten(){for j in 0..2{lo[j]=lo[j].min(p[j]);hi[j]=hi[j].max(p[j]);}}extrude_cached(&paths,cfg.depth as f64/1000.,&mut faces)?;}
 let t=Self{id:layers[0].id.clone(),start,end,opacity,config:cfg.clone(),front:rgb,center:[(lo[0]+hi[0])*0.5,(lo[1]+hi[1])*0.5],faces,animation:None};if !t.valid(){return Err("invalid extruded geometry".into())}Ok(t)
 }
 pub fn valid(&self)->bool{!self.id.is_empty()&&self.start<self.end&&self.end-self.start<=600&&self.opacity<=1000&&self.config.valid()&&(1..=2048).contains(&self.faces.len())&&self.animation.as_ref().is_none_or(|a|a.keys.valid(Some(self.end-self.start))&&a.tau_milli.len() as u64==self.end-self.start&&a.tau_milli.iter().all(|t|t.unsigned_abs()<=(self.end-self.start)*8000))&&self.center.iter().all(|v|v.is_finite()&&v.abs()<=4.)&&self.faces.iter().all(|f|f.kind<3&&f.p.iter().flatten().all(|v|v.is_finite()&&v.abs()<=8.)&&f.n.iter().all(|v|v.is_finite())&&(dot(f.n,f.n)-1.).abs()<1e-6)}
 pub fn mesh(&self,frame:u64,w:usize,h:usize)->Result<Option<(Mesh,f32)>>{
 if frame<self.start||frame>=self.end{return Ok(None)}if !self.valid()||w==0||h==0{return Err("invalid spatial title request".into())}let t=(frame-self.start)as f64/(self.end-self.start-1).max(1)as f64;let t=if self.config.smooth_orientation{t*t*(3.-2.*t)}else{t};let distance=self.config.camera_distance as f64/1000.;let angle=|a:[i16;2]|(a[0]as f64+(a[1]as f64-a[0]as f64)*t).to_radians();let(sy,cy)=angle(self.config.yaw).sin_cos();let(sx,cx)=angle(self.config.pitch).sin_cos();let(sz,cz)=angle(self.config.roll).sin_cos();
 let rotate=|p:V|{let p=[cy*p[0]+sy*p[2],p[1],-sy*p[0]+cy*p[2]];let p=[p[0],cx*p[1]-sx*p[2],sx*p[1]+cx*p[2]];[cz*p[0]-sz*p[1],sz*p[0]+cz*p[1],p[2]]};let az=(self.config.light_azimuth as f64).to_radians();let el=(self.config.light_elevation as f64).to_radians();let light=[az.sin()*el.cos(),-el.sin(),-az.cos()*el.cos()];let half=unit([light[0],light[1],light[2]-1.]);let metal=self.config.metallic as f64/1000.;let rough=self.config.roughness as f64/1000.;let power=(2./(rough*rough)-2.).max(1.);let intensity=self.config.intensity as f64/1000.;let ambient=self.config.ambient as f64/1000.;
 let anim=self.sample_at(frame);let shift=[anim.and_then(|s|s.x_milli).unwrap_or(0.)/1000.,anim.and_then(|s|s.y_milli).unwrap_or(0.)/1000.];let scale=anim.and_then(|s|s.scale_milli).unwrap_or(1000.)/1000.;let mut vertices=vec![];let mut triangles=vec![];let mut indices=BTreeMap::<([u64;3],[u32;3]),usize>::new();for f in &self.faces{let n=rotate(f.n);let color=match f.kind{0=>self.front,1=>self.config.side,_=>self.config.back};let diffuse=dot(n,light).max(0.);let spec=if diffuse>0.{dot(n,half).max(0.).powf(power)}else{0.};let rgb=color.map(|v|{let base=f64::from(decode_srgb(v as f32/255.));(base*(ambient+(1.-metal)*intensity*diffuse)+intensity*spec*(0.04*(1.-metal)+metal*base)).clamp(0.,4.)as f32});let mut triangle=[0;3];for (j,p) in f.p.into_iter().enumerate(){let q=rotate([(p[0]-self.center[0])*scale,(p[1]-self.center[1])*scale,p[2]-self.config.depth as f64/2000.]);let world=[q[0]+self.center[0]+shift[0],q[1]+self.center[1]+shift[1],q[2]+distance];let key=(world.map(f64::to_bits),rgb.map(f32::to_bits));triangle[j]=*indices.entry(key).or_insert_with(||{let i=vertices.len();vertices.push(Vertex{world,rgb});i});}if triangle[0]!=triangle[1]&&triangle[1]!=triangle[2]&&triangle[0]!=triangle[2]{triangles.push(triangle);}}
 let mesh=Mesh{intrinsics:Intrinsics{fx:h as f64*distance,fy:h as f64*distance,cx:w as f64/2.,cy:h as f64/2.},pose:Some(Pose{rotation:[[1.,0.,0.],[0.,1.,0.],[0.,0.,1.]],translation:[0.;3]}),poses:BTreeMap::new(),vertices,triangles,texture:None,occlusion:None};if !mesh.valid(){return Err("E17 mesh budget".into())}let fade=11u64.min((self.end-self.start)/3).max(1);let alpha=((frame-self.start)as f32/fade as f32).min((self.end-frame)as f32/fade as f32).min(1.)*self.opacity as f32/1000.*(anim.and_then(|s|s.opacity_milli).unwrap_or(1000.)/1000.)as f32;Ok(Some((mesh,alpha)))
 }
}
impl Title{
 /// Compone keyframes aprobados con la malla: `tau_of` mapea frame
 /// local del título a τ del clip dueño (freeze congela, reverse
 /// retrocede). La transformada entra en `mesh`: x/y desplazan el
 /// centro extruido, la escala multiplica el contorno sobre el centro
 /// (la profundidad de extrusión no escala) y la opacidad multiplica
 /// el alpha, todo evaluado en τ(frame).
 pub fn with_keyframes(self,keys:TitleKeyframes,tau_of:impl Fn(u64)->f64)->Result<Self>{
  let duration=self.end-self.start;
  let taus:Vec<f64>=(0..duration).map(tau_of).collect();
  if taus.iter().any(|t|!t.is_finite()){return Err("τ(t) no finito para keyframes espaciales".into())}
  let tau_milli:Vec<i64>=taus.iter().map(|t|(t*1000.).round() as i64).collect();
  self.with_tau(keys,tau_milli)
 }
 pub fn with_tau(mut self,keys:TitleKeyframes,tau_milli:Vec<i64>)->Result<Self>{
  self.animation=Some(Animation{keys,tau_milli});
  if !self.valid(){return Err("keyframes de título espacial fuera de cotas o de duración".into())}
  Ok(self)
 }
 /// Muestra de keyframes en un frame de timeline; `None` sin animación
 /// o fuera del título. En τ entero sobre una clave, valor exacto.
 pub fn sample_at(&self,frame:u64)->Option<Sample>{
  let a=self.animation.as_ref()?;
  let local=frame.checked_sub(self.start)?;
  let tau=*a.tau_milli.get(local as usize)?;
  Some(a.keys.at_tau(tau as f64/1000.))
 }
}
#[cfg(test)]mod tests{use super::*;use douno_motion_graphics::{Layer,Scalar,Paint};use crate::nodal::incremental::Rect;
 #[test]fn hole_extrusion_and_e17_roi(){let c=vec![vec![[-0.5,-0.5],[0.5,-0.5],[0.5,0.5],[-0.5,0.5]],vec![[-0.2,-0.2],[-0.2,0.2],[0.2,0.2],[0.2,-0.2]]];let layer=Layer{id:"O".into(),start:0,end:30,shape:Shape::WindingPath{contours:c},paint:Paint::Solid{rgb:[1.;3]},x:Scalar::Constant(0.),y:Scalar::Constant(0.),width:Scalar::Constant(0.8),height:Scalar::Constant(0.8),rotation:Scalar::Constant(0.),opacity:Scalar::Constant(1.),blend:Default::default()};let mut cfg=Config::default();cfg.yaw=[0;2];cfg.pitch=[0;2];let t=Title::from_layers(&[layer],&cfg,[255;3],1000).unwrap();let (mesh,_)=t.mesh(15,96,96).unwrap().unwrap();let(full,_)=mesh.render(15,96,96,Rect{x:0,y:0,w:96,h:96},&||false).unwrap();assert_eq!(full[48*96+48].a,0.);assert_eq!(full[48*96+20].a,1.);let(tile,_)=mesh.render(15,96,96,Rect{x:12,y:36,w:32,h:24},&||false).unwrap();for y in 0..24{assert_eq!(&tile[y*32..(y+1)*32],&full[(y+36)*96+12..(y+36)*96+44]);}cfg.yaw=[35;2];let mut t=t;t.config=cfg;let(m,_)=t.mesh(15,96,96).unwrap().unwrap();assert_ne!(m.render(15,96,96,Rect{x:0,y:0,w:96,h:96},&||false).unwrap().0,full);assert!(t.mesh(30,96,96).unwrap().is_none());}
}

#[cfg(test)]mod e233_mesh_cache{use super::*;#[test]fn exact_mesh_cache_and_depth_invalidation(){let p=vec![vec![[0.,0.],[1.,0.],[1.,1.],[0.,1.]]];let mut a=vec![];extrude_cached(&p,0.04,&mut a).unwrap();let mut b=vec![];extrude_cached(&p,0.04,&mut b).unwrap();assert_eq!(serde_json::to_vec(&a).unwrap(),serde_json::to_vec(&b).unwrap());EXTRUSIONS.with(|c|assert_eq!(c.borrow().len(),1));let mut z=vec![];extrude_cached(&p,0.08,&mut z).unwrap();assert_ne!(serde_json::to_vec(&a).unwrap(),serde_json::to_vec(&z).unwrap());EXTRUSIONS.with(|c|assert_eq!(c.borrow().len(),2));}}

#[cfg(test)]
mod tests_keyframes {
    use super::*;
    use crate::nodal::incremental::Rect;
    use crate::title_keyframes::{Interp, ParamKey};
    use douno_motion_graphics::{Paint, Scalar};

    fn titulo() -> Title {
        let c = vec![vec![[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]]];
        let layer = Layer {
            id: "O".into(),
            start: 10,
            end: 40,
            shape: Shape::WindingPath { contours: c },
            paint: Paint::Solid { rgb: [1.; 3] },
            x: Scalar::Constant(0.),
            y: Scalar::Constant(0.),
            width: Scalar::Constant(0.8),
            height: Scalar::Constant(0.8),
            rotation: Scalar::Constant(0.),
            opacity: Scalar::Constant(1.),
            blend: Default::default(),
        };
        let mut cfg = Config::default();
        cfg.yaw = [0; 2];
        cfg.pitch = [0; 2];
        Title::from_layers(&[layer], &cfg, [255; 3], 1000).unwrap()
    }

    fn key(frame: u64, value_milli: i32) -> ParamKey {
        ParamKey { frame, value_milli, interp: Interp::Linear }
    }

    #[test]
    fn keyframes_en_malla_espacial_exactos_y_render_difiere() {
        let keys = TitleKeyframes {
            x: vec![key(0, -300), key(29, 300)],
            y: vec![key(0, 0), key(29, 100)],
            opacity: vec![key(0, 1000), key(29, 0)],
            scale: vec![key(0, 500), key(29, 1500)],
        };
        // τ = frame local (sin retime): en las claves, exacto.
        let t = titulo().with_keyframes(keys.clone(), |f| f as f64).unwrap();
        assert!(t.valid());
        let s0 = t.sample_at(10).unwrap();
        assert_eq!(s0.x_milli, Some(-300.));
        assert_eq!(s0.scale_milli, Some(500.));
        assert_eq!(s0.opacity_milli, Some(1000.));
        let s29 = t.sample_at(39).unwrap();
        assert_eq!(s29.x_milli, Some(300.));
        assert_eq!(s29.y_milli, Some(100.));
        assert_eq!(s29.opacity_milli, Some(0.));
        assert_eq!(s29.scale_milli, Some(1500.));
        assert_eq!(t.sample_at(9), None, "fuera del título");
        assert_eq!(t.sample_at(40), None);
        // Render difiere entre tiempos y contra el título sin animar:
        // la transformada entra en la malla, no se descarta.
        let render = |t: &Title, frame: u64| {
            let (mesh, alpha) = t.mesh(frame, 96, 96).unwrap().unwrap();
            let (pixels, _) = mesh
                .render(frame, 96, 96, Rect { x: 0, y: 0, w: 96, h: 96 }, &|| false)
                .unwrap();
            (pixels, alpha)
        };
        let (p10, a10) = render(&t, 20);
        let (p30, a30) = render(&t, 30);
        assert_ne!(p10, p30, "la malla se mueve/escala con los keyframes");
        let (base, _) = render(&titulo(), 20);
        assert_ne!(p10, base, "animado difiere del espacial sin keyframes");
        // Opacidad animada: alpha baja hacia la clave 0.
        assert!(a30 < a10, "alpha {a10} -> {a30}");
        let (_, a39) = render(&t, 39);
        assert_eq!(a39, 0., "opacidad 0 en la clave final apaga la malla");
        eprintln!(
            "SPATIAL-KF alpha f20={a10:.3} f30={a30:.3} f39={a39:.3} x(0)={:?} x(29)={:?}",
            s0.x_milli, s29.x_milli
        );
        // Freeze: τ constante congela la transformada espacial.
        let frozen = titulo().with_keyframes(keys.clone(), |_| 0.).unwrap();
        assert_eq!(frozen.sample_at(39).unwrap().x_milli, Some(-300.));
        // Fuera de cotas: clave fuera de duración y τ desbordado rechazan.
        let mut fuera = keys.clone();
        fuera.x[1].frame = 30;
        assert!(titulo().with_keyframes(fuera, |f| f as f64).is_err());
        assert!(titulo().with_keyframes(keys, |f| f as f64 * 100.).is_err());
        // Sin animación, el JSON no gana campos (compatibilidad).
        let json = serde_json::to_string(&titulo()).unwrap();
        assert!(!json.contains("animation"), "{json}");
        let back: Title = serde_json::from_str(&json).unwrap();
        assert!(back.animation.is_none() && back.valid());
        // Con animación, roundtrip exacto.
        let json = serde_json::to_string(&t).unwrap();
        let back: Title = serde_json::from_str(&json).unwrap();
        assert_eq!(back.animation, t.animation);
    }
}

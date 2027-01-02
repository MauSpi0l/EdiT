//! Reference RGB operations, normalized domains. LUT input/output is explicitly specified by caller.
use serde::{Serialize,Deserialize};
#[derive(Clone,Debug,Serialize,Deserialize)]pub struct Lut3d{pub size:usize,pub min:[f32;3],pub max:[f32;3],pub data:Vec<[f32;3]>}
impl Lut3d{
 pub fn parse(text:&str)->Result<Self,String>{let(mut size,mut min,mut max,mut data)=(0,[0.;3],[1.;3],Vec::new());for raw in text.lines(){let line=raw.split('#').next().unwrap_or("").trim();if line.is_empty()||line.starts_with("TITLE"){continue}let t:Vec<_>=line.split_whitespace().collect();match t[0]{"LUT_3D_SIZE" if t.len()==2=>{size=t[1].parse::<usize>().map_err(|_|"bad size")?;if !(2..=65).contains(&size){return Err("LUT size outside 2..65".into())}},"DOMAIN_MIN"|"DOMAIN_MAX" if t.len()==4=>{let v=triple(&t[1..])?;if t[0]=="DOMAIN_MIN"{min=v}else{max=v}},_ if t.len()==3=>{if size==0||data.len()>=size*size*size{return Err("LUT data overflow or missing size".into())}data.push(triple(&t)?);},_=>return Err("unsupported CUBE statement".into())}}if size<2||data.len()!=size*size*size||(0..3).any(|i|min[i]>=max[i]){return Err("invalid LUT domain or count".into())}Ok(Self{size,min,max,data})}
 pub fn sample(&self,x:[f32;3])->[f32;3]{let normalizado=std::array::from_fn(|i|(x[i]-self.min[i])/(self.max[i]-self.min[i]));douno_nucleos::color::lut_tetraedrica(&self.data,self.size,normalizado)}
 /// Lote in-place por tiras en paralelo (zero-copy sobre el fotograma).
 /// Ruta rápida tetraédrica con escala/desplazamiento precalculados
 /// (sin divisiones ni validación por píxel): difiere de `sample`
 /// como mucho en el último ulp por la escala multiplicativa.
 pub fn aplicar_lote(&self,pixeles:&mut [[f32;3]],hilos:usize){
  let hilos=if hilos==0{std::thread::available_parallelism().map(|v|v.get()).unwrap_or(1)}else{hilos};
  let n=self.size;
  if n<2||self.data.len()!=n*n*n{for p in pixeles.iter_mut(){*p=self.sample(*p);}return;}
  let escala:[f32;3]=std::array::from_fn(|i|(n-1)as f32/(self.max[i]-self.min[i]));
  let desplaza:[f32;3]=std::array::from_fn(|i|-self.min[i]*escala[i]);
  let datos=&self.data;
  let procesa=|trozo:&mut [[f32;3]]|{
   for p in trozo.iter_mut(){
    let mut q=[0usize;3];let mut f=[0f32;3];
    for i in 0..3{let v=(p[i]*escala[i]+desplaza[i]).clamp(0.,(n-1)as f32);q[i]=(v.floor()as usize).min(n-2);f[i]=v-q[i]as f32;}
    let mut ejes=[0usize,1,2];
    for(a,b)in[(0,1),(1,2),(0,1)]{if f[ejes[a]]<f[ejes[b]]{ejes.swap(a,b);}}
    let base=q[0]+q[1]*n+q[2]*n*n;
    let pasos=[1usize,n,n*n];
    let mut idx=base;let mut previo=datos[idx];let mut out=previo;
    for eje in ejes{idx+=pasos[eje];let siguiente=datos[idx];for c in 0..3{out[c]+=f[eje]*(siguiente[c]-previo[c]);}previo=siguiente;}
    *p=out;
   }
  };
  if hilos<=1||pixeles.len()<=65536{procesa(pixeles);return;}
  let tira=pixeles.len().div_ceil(hilos*4).max(1);
  std::thread::scope(|ambito|{for trozo in pixeles.chunks_mut(tira){let procesa=&procesa;ambito.spawn(move||procesa(trozo));}});
 }
 /// Exact `.cube` text via the single writer in `craft_full::lut`:
 /// `Lut3d::parse(&lut.to_cube())` reproduces size, domain and data bit for bit.
 pub fn to_cube(&self)->String{crate::craft_full::lut::Lut::from_cube(crate::craft_full::lut::Lut3d{title:String::new(),size:self.size,domain_min:self.min,domain_max:self.max,data:self.data.clone()}).to_cube()}
}
fn triple(t:&[&str])->Result<[f32;3],String>{let mut v=[0.;3];for i in 0..3{v[i]=t[i].parse::<f32>().map_err(|_|"bad LUT float")?;if !v[i].is_finite()||v[i].abs()>64.{return Err("invalid LUT value".into())}}Ok(v)}
#[derive(Clone,Copy,Debug,Serialize,Deserialize)]#[serde(rename_all="snake_case")]pub enum Primaries{Rec709,Rec2020,P3D65}
/// Linear RGB to XYZ D65, standard primary matrices, no clipping.
pub fn to_xyz(p:Primaries,x:[f32;3])->[f32;3]{let m=match p{Primaries::Rec709=>[[0.4123908,0.3575843,0.1804808],[0.212639,0.7151687,0.0721923],[0.0193308,0.1191948,0.9505322]],Primaries::Rec2020=>[[0.636958,0.1446169,0.1688809],[0.2627002,0.6779981,0.0593017],[0.,0.0280727,1.0609851]],Primaries::P3D65=>[[0.4865709,0.2656677,0.1982173],[0.2289746,0.6917385,0.0792869],[0.,0.0451134,1.0439444]]};douno_nucleos::color::Matriz3x3(m).aplicar(x)}
pub fn xyz_to_709(x:[f32;3])->[f32;3]{douno_nucleos::color::Matriz3x3([[3.24097,-1.537383,-0.498611],[-0.969244,1.875968,0.041555],[0.055630,-0.203977,1.056972]]).aplicar(x)}
/// SMPTE ST 2084 EOTF, normalized 0..1 -> absolute cd/m². Not a display tone map.
pub fn pq_nits(v:f32)->f32{douno_nucleos::color::pq_eotf(v)}
/// HLG inverse OETF (scene relative); system gamma/display adaptation is separate.
pub fn hlg_scene(v:f32)->f32{douno_nucleos::color::hlg_inversa_oetf(v)}
#[derive(Clone,Debug,Serialize,Deserialize)]pub struct Match{pub gain:[f32;3],pub offset:[f32;3],pub strength:f32}
fn stats(p:&[[f32;3]])->Option<([f32;3],[f32;3])>{if p.len()<16||p.iter().flatten().any(|v|!v.is_finite()){return None}let mut center=[0.;3];let mut spread=[0.;3];for i in 0..3{let mut a:Vec<_>=p.iter().map(|v|v[i]).collect();a.sort_by(f32::total_cmp);center[i]=a[a.len()/2];spread[i]=(a[a.len()*9/10]-a[a.len()/10]).max(0.);}Some((center,spread))}
pub fn fit(source:&[[f32;3]],target:&[[f32;3]],strength:f32)->Option<Match>{let (a,da)=stats(source)?;let(b,db)=stats(target)?;if !strength.is_finite()||(0..3).any(|i|da[i]<0.005){return None}let mut g=[1.;3];let mut o=[0.;3];for i in 0..3{g[i]=(db[i]/da[i]).clamp(0.5,2.);o[i]=(b[i]-a[i]*g[i]).clamp(-0.25,0.25);}Some(Match{gain:g,offset:o,strength:strength.clamp(0.,1.)})}
impl Match{pub fn apply(&self,x:[f32;3])->[f32;3]{std::array::from_fn(|i|x[i]+self.strength*(x[i]*self.gain[i]+self.offset[i]-x[i]))}}
#[cfg(test)]mod tests{use super::*;#[test]fn lote_paralelo_iguala_muestra_a_muestra(){let n=33;let datos:Vec<[f32;3]>=(0..n*n*n).map(|i|{let(r,g,b)=((i%n)as f32/(n-1)as f32,((i/n)%n)as f32/(n-1)as f32,(i/(n*n))as f32/(n-1)as f32);[r*r,g,b*(1.-r)]}).collect();let lut=Lut3d{size:n,min:[0.;3],max:[1.;3],data:datos};let base:Vec<[f32;3]>=(0..200_000).map(|i|[((i*37)%101)as f32/100.,((i*53)%97)as f32/96.,((i*29)%89)as f32/88.]).collect();let mut lote=base.clone();lut.aplicar_lote(&mut lote,4);for(i,p)in base.iter().enumerate(){let esperado=lut.sample(*p);assert!((0..3).all(|c|(lote[i][c]-esperado[c]).abs()<1e-6),"píxel {i}");}}#[test]fn identity_cube(){let mut t=String::from("LUT_3D_SIZE 2\n");for b in 0..2{for g in 0..2{for r in 0..2{t+=&format!("{r} {g} {b}\n");}}}let l=Lut3d::parse(&t).unwrap();for x in [[0.2,0.7,0.3],[1.,0.,1.],[0.8,0.1,0.6]]{let y=l.sample(x);assert!((0..3).all(|i|(x[i]-y[i]).abs()<1e-6));}}#[test]fn cube_roundtrip_exact(){let l=Lut3d{size:3,min:[-0.12345679,0.,-1./3.],max:[1./3.,1.5,2.],data:(0..27).map(|i|[i as f32/7.,-0.0,1./3.]).collect()};let b=Lut3d::parse(&l.to_cube()).unwrap();assert_eq!(b.size,l.size);assert_eq!(b.min.map(f32::to_bits),l.min.map(f32::to_bits));assert_eq!(b.max.map(f32::to_bits),l.max.map(f32::to_bits));assert!(b.data.iter().zip(&l.data).all(|(x,y)|x.map(f32::to_bits)==y.map(f32::to_bits)));}#[test]fn transfer(){assert!((pq_nits(1.)-10000.).abs()<1.);assert!((hlg_scene(1.)-1.).abs()<0.0001);let x=[0.2,0.3,0.5];let y=xyz_to_709(to_xyz(Primaries::Rec709,x));assert!((0..3).all(|i|(x[i]-y[i]).abs()<0.00001));}}
/// Generate the same transform for preview and export via a tetrahedral cube; Rec.709 output transfer.
pub fn grade_cube(g:&super::PreviewGrade,size:usize)->Option<String>{if !g.validate()||!(2..=65).contains(&size){return None}use std::fmt::Write;let mut s=format!("LUT_3D_SIZE {size}\nDOMAIN_MIN 0 0 0\nDOMAIN_MAX 1 1 1\n");let encode=|v:f32|{let v=v.clamp(0.,1.);if v<0.018{4.5*v}else{1.099*v.powf(0.45)-0.099}};for b in 0..size{for green in 0..size{for r in 0..size{let mut x=g.grade.apply(super::aplicar_matriz(&g.matriz,[r,green,b].map(|v|g.input.decode(v as f32/(size-1)as f32))));for (i,xi) in x.iter_mut().enumerate(){*xi=encode(g.curve_at((*xi+g.lift[i]).max(0.).powf(1./g.gamma[i])*g.gain[i]));}writeln!(&mut s,"{:.8} {:.8} {:.8}",x[0],x[1],x[2]).ok()?;}}}Some(s)}

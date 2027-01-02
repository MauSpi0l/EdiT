//! Time-addressed procedural graphics in linear light. Output geometry uses canvas-height units.
pub mod geometry;
pub mod expresiones;
pub mod profundidad_campo;
pub mod director;
pub mod mapa;
pub mod html;
pub mod render_rgb;
use serde::{Deserialize,Serialize};
#[derive(Clone,Copy,Debug,PartialEq,Serialize,Deserialize)]
pub struct Key { pub frame:u64,pub value:f32,#[serde(default="default_ease")] pub bezier:[f32;4] }
fn default_ease()->[f32;4]{[0.,0.,1.,1.]}
#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]#[serde(untagged)]
pub enum Scalar { Constant(f32),Animated(Vec<Key>) }
impl Scalar {
 pub fn at(&self,t:f64)->f32 {match self {Self::Constant(v)=>*v,Self::Animated(k)=>{if k.is_empty(){return 0.}let i=k.partition_point(|x|x.frame as f64<=t);if i==0{return k[0].value}if i==k.len(){return k[i-1].value}let(a,b)=(k[i-1],k[i]);let f=geometry::ease(((t-a.frame as f64)/(b.frame-a.frame)as f64)as f32,a.bezier);a.value+(b.value-a.value)*f}}}
 /// Editor de curvas (graph editor): inserta o sustituye la clave
 /// en `frame` con su Bézier de salida; constante se convierte en
 /// animada conservando su valor en el frame 0 si la clave no es 0.
 pub fn poner_clave(&mut self,frame:u64,value:f32,bezier:[f32;4])->Result<(),String>{
  if !value.is_finite()||bezier.iter().any(|v|!(0.0..=1.).contains(v)){return Err("curva: valor/Bézier fuera de cotas (Bézier 0..=1)".into())}
  let mut k=match self{Self::Constant(v)=>vec![Key{frame:0,value:*v,bezier:default_ease()}],Self::Animated(k)=>k.clone()};
  if k.len()>=4096&&!k.iter().any(|x|x.frame==frame){return Err("curva: presupuesto de 4096 claves".into())}
  match k.iter_mut().find(|x|x.frame==frame){Some(x)=>{x.value=value;x.bezier=bezier;}None=>{k.push(Key{frame,value,bezier});k.sort_by_key(|x|x.frame);}}
  *self=Self::Animated(k);Ok(())}
 /// Mueve una clave a otro frame (arrastre en el editor de curvas);
 /// colisión con otra clave = error nombrado, nunca fusión silenciosa.
 pub fn mover_clave(&mut self,desde:u64,hasta:u64)->Result<(),String>{
  let Self::Animated(k)=self else{return Err("curva: sin claves que mover (constante)".into())};
  if desde!=hasta&&k.iter().any(|x|x.frame==hasta){return Err(format!("curva: ya hay clave en {hasta}"))}
  let x=k.iter_mut().find(|x|x.frame==desde).ok_or(format!("curva: no hay clave en {desde}"))?;x.frame=hasta;k.sort_by_key(|x|x.frame);Ok(())}
 /// Borra una clave; la última no se borra (la curva quedaría sin
 /// valor): error nombrado.
 pub fn borrar_clave(&mut self,frame:u64)->Result<Key,String>{
  let Self::Animated(k)=self else{return Err("curva: sin claves que borrar (constante)".into())};
  if k.len()<=1{return Err("curva: no se borra la única clave".into())}
  let i=k.iter().position(|x|x.frame==frame).ok_or(format!("curva: no hay clave en {frame}"))?;Ok(k.remove(i))}
 /// Muestreo para pintar la curva: (frame, valor, velocidad/frame)
 /// con la misma evaluación Bézier del render (preview=export).
 pub fn muestrear_curva(&self,desde:u64,hasta:u64,n:usize)->Vec<(f64,f32,f32)>{
  if n==0||hasta<=desde{return Vec::new()}
  (0..n).map(|i|{let t=desde as f64+(hasta-desde)as f64*i as f64/(n-1).max(1)as f64;let v=self.at(t);let vel=(self.at(t+0.5)-self.at((t-0.5).max(0.)))as f32; (t,v,vel)}).collect()}
 fn valid(&self,lo:f32,hi:f32)->bool {let ok=|v:&f32|v.is_finite()&&(lo..=hi).contains(v);match self {Self::Constant(v)=>ok(v),Self::Animated(k)=>!k.is_empty()&&k.len()<=4096&&k.windows(2).all(|p|p[0].frame<p[1].frame)&&k.iter().all(|x|ok(&x.value)&&x.bezier.iter().all(|v|(0.0..=1.).contains(v)))}}
}
#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]#[serde(tag="kind",rename_all="snake_case")]
pub enum Shape { RoundedRect{radius:f32},Ellipse,Line{width:f32},Polygon{points:Vec<[f32;2]>},Path{contours:Vec<Vec<[f32;2]>>},WindingPath{contours:Vec<Vec<[f32;2]>>},WindingStroke{contours:Vec<Vec<[f32;2]>>,width:f32} }
impl Shape {
 fn valid(&self)->bool {match self {Self::RoundedRect{radius}=>(0.0..=0.5).contains(radius),Self::Ellipse=>true,Self::Line{width}=>(0.001..=1.).contains(width),Self::Polygon{points}=> (3..=128).contains(&points.len())&&points.iter().flatten().all(|v|(-0.5..=0.5).contains(v)),Self::WindingStroke{contours,width}=> (0.0001..=0.04).contains(width)&&Self::WindingPath{contours:contours.clone()}.valid(),Self::Path{contours}|Self::WindingPath{contours}=>!contours.is_empty()&&contours.len()<=64&&contours.iter().map(Vec::len).sum::<usize>()<=4096&&contours.iter().all(|p|p.len()>=3&&p.iter().flatten().all(|v|(-0.5..=0.5).contains(v)))}}
 fn inside(&self,p:[f32;2])->bool{match self {Self::RoundedRect{radius}=>geometry::rounded_box(p,*radius)<=0.,Self::Ellipse=>geometry::ellipse(p)<=0.,Self::Line{width}=>geometry::segment(p,[-0.5,0.],[0.5,0.])<=width*0.5,Self::Polygon{points}=>contains(points,p),Self::Path{contours}=>contours.iter().fold(false,|a,c|a^contains(c,p)),Self::WindingPath{contours}=>contours.iter().map(|c|winding(c,p)).sum::<i32>()!=0,Self::WindingStroke{..}=>self.covers(p,[1.,1.])}}
}
impl Shape{fn covers(&self,p:[f32;2],size:[f32;2])->bool{if let Self::WindingStroke{contours,width}=self{let map=|q:[f32;2]|[q[0]*size[0],q[1]*size[1]];let p=map(p);contours.iter().any(|c|c.iter().zip(c.iter().cycle().skip(1)).any(|(a,b)|geometry::segment(p,map(*a),map(*b))<=*width*0.5))}else{self.inside(p)}}}
fn winding(points:&[[f32;2]],p:[f32;2])->i32{let mut n=0;for(a,b)in points.iter().zip(points.iter().cycle().skip(1)){let cross=(b[0]-a[0])*(p[1]-a[1])-(b[1]-a[1])*(p[0]-a[0]);if a[1]<=p[1]&&b[1]>p[1]&&cross>0.{n+=1;}else if a[1]>p[1]&&b[1]<=p[1]&&cross<0.{n-=1;}}n}
fn contains(points:&[[f32;2]],p:[f32;2])->bool{let mut inside=false;for (a,b) in points.iter().zip(points.iter().cycle().skip(1)){if (a[1]>p[1])!=(b[1]>p[1])&&p[0]<(b[0]-a[0])*(p[1]-a[1])/(b[1]-a[1])+a[0]{inside = !inside;}}inside}
#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]#[serde(tag="kind",rename_all="snake_case")]
pub enum Paint { Solid{rgb:[f32;3]},Linear{from:[f32;3],to:[f32;3],angle:f32},Video,Reveal{base:Box<Paint>,axis:u8,reverse:bool,from:f32,to:f32,frames:u64,feather:f32},/// Humo difuso determinista: ruido de valor fBm con semilla fija y caída radial suave; sin IA, mismo cuadro en revisión y entrega.
 Humo{rgb:[f32;3],densidad:f32,semilla:u32} }
impl Paint {fn valid(&self)->bool {let good=|v:&[f32;3]|v.iter().all(|x|(0.0..=1.).contains(x));match self{Self::Video=>true,Self::Reveal{base,axis,from,to,frames,feather,..}=>!matches!(base.as_ref(),Self::Reveal{..})&&base.valid()&&*axis<2&&from.is_finite()&&to.is_finite()&&from<to&&from.abs()<=8.&&to.abs()<=8.&&(1..=600).contains(frames)&&(0.0..=0.1).contains(feather),Self::Solid{rgb}=>good(rgb),Self::Linear{from,to,angle}=>good(from)&&good(to)&&angle.is_finite()&&angle.abs()<=3600.,Self::Humo{rgb,densidad,..}=>good(rgb)&&(0.05..=1.).contains(densidad)}}
 fn sample(&self,p:[f32;2])->[f32;3]{match self{Self::Video=>[0.;3],Self::Reveal{base,..}=>base.sample(p),Self::Solid{rgb}|Self::Humo{rgb,..}=>*rgb,Self::Linear{from,to,angle}=>{let(s,c)=angle.to_radians().sin_cos();let a=(0.5+p[0]*c+p[1]*s).clamp(0.,1.);std::array::from_fn(|i|from[i]+a*(to[i]-from[i]))}}}}
impl Paint{pub fn uses_video(&self)->bool{match self{Self::Video=>true,Self::Reveal{base,..}=>base.uses_video(),_=>false}}fn rgba(&self,q:[f32;2],p:[f32;2],t:f64,a:f32,bg:[f32;4])->[f32;4]{match self{Self::Video=>bg.map(|v|v*a),Self::Reveal{base,axis,reverse,from,to,frames,feather}=>{let f=(t/(*frames as f64)).clamp(0.,1.)as f32;let u=if *reverse{*to-p[*axis as usize]}else{p[*axis as usize]-*from};let cutoff=f*(*to-*from+*feather)-*feather;let a=if *feather==0.{if u<=cutoff{a}else{0.}}else{a*((cutoff+*feather-u)/ *feather).clamp(0.,1.)};base.rgba(q,p,t,a,bg)},Self::Humo{rgb,densidad,semilla}=>{let alfa=a*alfa_humo(q,t,*densidad,*semilla);[rgb[0]*alfa,rgb[1]*alfa,rgb[2]*alfa,alfa]},_=>{let c=self.sample(q);[c[0]*a,c[1]*a,c[2]*a,a]}}}}
/// Blend mode of a motion layer over the stack below it (panel VFX).
/// Serialized snake_case; absent in old scenes means Normal.
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Blend {#[default] Normal,Multiply,Screen,Overlay,Add,Difference,Darken,Lighten,Hue,Saturation,Color,Luminosity}
impl Blend {
 /// Enumeración canónica: el catálogo del editor deriva de aquí.
 /// Los 4 modos de tono/saturación/color/luminosidad van al final:
 /// los payloads antiguos serializan bit-idénticos.
 pub const TODOS:[Self;12]=[Self::Normal,Self::Multiply,Self::Screen,Self::Overlay,Self::Add,Self::Difference,Self::Darken,Self::Lighten,Self::Hue,Self::Saturation,Self::Color,Self::Luminosity];
 pub fn nombre(&self)->&'static str{match self{Self::Normal=>"normal",Self::Multiply=>"multiply",Self::Screen=>"screen",Self::Overlay=>"overlay",Self::Add=>"add",Self::Difference=>"difference",Self::Darken=>"darken",Self::Lighten=>"lighten",Self::Hue=>"hue",Self::Saturation=>"saturation",Self::Color=>"color",Self::Luminosity=>"luminosity"}}
 /// Etiqueta en lenguaje de editor, la misma que la fusión del plano.
 pub fn etiqueta(&self)->&'static str{match self{Self::Normal=>"Normal",Self::Multiply=>"Multiplicar",Self::Screen=>"Pantalla",Self::Overlay=>"Superponer",Self::Add=>"Sumar",Self::Difference=>"Diferencia",Self::Darken=>"Oscurecer",Self::Lighten=>"Aclarar",Self::Hue=>"Tono",Self::Saturation=>"Saturación",Self::Color=>"Color",Self::Luminosity=>"Luminosidad"}}
 pub fn desde_nombre(n:&str)->Option<Self>{Self::TODOS.into_iter().find(|b|b.nombre()==n)}
}
/// Referencia a precomposición: la capa pinta la escena nombrada
/// de `Scene::precomposiciones` en vez de su shape/paint, con su
/// transformada compuesta y tiempo local desplazado/escalado
/// (remap lineal declarado; escala 1 = tiempo real).
#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
pub struct PrecompRef{pub id:String,#[serde(default)]pub desplazamiento:i64,#[serde(default="uno_f32")]pub escala_tiempo:f32}
#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]
pub struct Layer {pub id:String,pub start:u64,pub end:u64,pub shape:Shape,pub paint:Paint,pub x:Scalar,pub y:Scalar,pub width:Scalar,pub height:Scalar,pub rotation:Scalar,pub opacity:Scalar,#[serde(default)] pub blend:Blend}
/// Repetidor de capa (apartado 6): `copias` instancias extra, cada
/// una desplazada/rotada/escalada respecto a la anterior y con la
/// opacidad multiplicada por `opacidad` por paso. Se evalúa en
/// `prepare`, así preview y export pintan las mismas copias.
#[derive(Clone,Copy,Debug,PartialEq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Repetidor{pub copias:u8,#[serde(default)]pub dx:f32,#[serde(default)]pub dy:f32,#[serde(default)]pub rotacion:f32,#[serde(default="uno_f32")]pub escala:f32,#[serde(default="uno_f32")]pub opacidad:f32}
fn uno_f32()->f32{1.}
impl Repetidor{fn valid(&self)->bool{(1..=64).contains(&self.copias)&&self.dx.is_finite()&&self.dx.abs()<=4.&&self.dy.is_finite()&&self.dy.abs()<=4.&&self.rotacion.is_finite()&&self.rotacion.abs()<=3600.&&(0.01..=4.).contains(&self.escala)&&(0.0..=1.).contains(&self.opacidad)}}
#[derive(Clone,Debug,Default,Serialize,Deserialize)]#[serde(default)]
pub struct Scene {pub layers:Vec<Layer>,pub shutter:f32,pub temporal_samples:u8,
 /// Jerarquía padre/hijo por id de capa (apartado 6): el hijo hereda
 /// posición, rotación, escala (ancho/alto) y opacidad del padre,
 /// compuestos en `prepare`; su tiempo local sigue siendo el suyo.
 /// Vacío = escena plana histórica, serialización idéntica.
 #[serde(default,skip_serializing_if="std::collections::BTreeMap::is_empty")]pub padres:std::collections::BTreeMap<String,String>,
 #[serde(default,skip_serializing_if="std::collections::BTreeMap::is_empty")]pub repetidores:std::collections::BTreeMap<String,Repetidor>,
 /// Precomposiciones nombradas (escenas anidadas reutilizables):
 /// una capa con `precomp` las instancia; ciclos y profundidad
 /// >8 se rechazan en `validate`, nunca recursión infinita.
 #[serde(default,skip_serializing_if="std::collections::BTreeMap::is_empty")]pub precomposiciones:std::collections::BTreeMap<String,Box<Scene>>,
 /// Qué capa instancia qué precomposición (por id de capa, como
 /// padres/repetidores: payloads viejos serializan idénticos).
 #[serde(default,skip_serializing_if="std::collections::BTreeMap::is_empty")]pub precomp_de:std::collections::BTreeMap<String,PrecompRef>}
#[derive(Clone,Copy,Debug)]pub struct Sample {center:[f32;2],size:[f32;2],sin:f32,cos:f32,alpha:f32,bounds:[f32;2],time:f64}
struct PreparedLayer<'a>{layer:std::borrow::Cow<'a,Layer>,sample:Sample}
pub struct Prepared<'a>{passes:Vec<Vec<PreparedLayer<'a>>>}
impl Scene {
 pub fn validate(&self)->Result<(),String>{if self.layers.len()>256||!(0.0..=1.).contains(&self.shutter)||self.temporal_samples>16{return Err("invalid motion scene limits".into())}let mut ids=std::collections::BTreeSet::new();for l in &self.layers{if l.id.is_empty()||l.id.len()>128||!ids.insert(&l.id)||l.start>=l.end||!l.shape.valid()||!l.paint.valid()||!l.x.valid(-4.,4.)||!l.y.valid(-4.,4.)||!l.width.valid(0.001,8.)||!l.height.valid(0.001,8.)||!l.rotation.valid(-3600.,3600.)||!l.opacity.valid(0.,1.){return Err(format!("invalid motion layer {}",l.id))}}
  // Jerarquía: referencias existentes, sin auto-padre ni ciclos,
  // profundidad acotada; repetidores sobre capas existentes.
  for (hijo,padre) in &self.padres{if !ids.contains(hijo)||!ids.contains(padre)||hijo==padre{return Err(format!("invalid motion parent {hijo}->{padre}"))}let mut vistos=std::collections::BTreeSet::new();let mut actual=hijo.as_str();loop{if !vistos.insert(actual){return Err(format!("motion parent cycle at {actual}"))}if vistos.len()>32{return Err("motion parent depth over 32".into())}match self.padres.get(actual){Some(p)=>actual=p.as_str(),None=>break}}}
  for (id,r) in &self.repetidores{if !ids.contains(id)||!r.valid(){return Err(format!("invalid motion repeater {id}"))}}
  self.validar_precomps(0,&mut Vec::new())
 }
 fn validar_precomps(&self,profundidad:usize,camino:&mut Vec<String>)->Result<(),String>{
  if profundidad>8{return Err("precomp: profundidad mayor que 8".into())}
  if self.precomposiciones.len()>64{return Err("precomp: mas de 64 precomposiciones".into())}
  let ids:std::collections::BTreeSet<&String>=self.layers.iter().map(|l|&l.id).collect();
  for (capa,refe) in &self.precomp_de{
   if !ids.contains(capa){return Err(format!("precomp: capa {capa} inexistente"))}
   if !self.precomposiciones.contains_key(&refe.id){return Err(format!("precomp: «{}» no definida",refe.id))}
   if !refe.escala_tiempo.is_finite()||refe.escala_tiempo==0.||refe.escala_tiempo.abs()>16.{return Err(format!("precomp «{}»: escala_tiempo fuera de [-16,16] sin 0",refe.id))}
   if camino.contains(&refe.id){return Err(format!("precomp: ciclo en «{}»",refe.id))}
  }
  for (id,sub) in &self.precomposiciones{
   if id.is_empty()||id.len()>128{return Err("precomp: id invalido".into())}
   // La subescena valida sus capas sin re-entrar en este chequeo
   // de camino mas alla de su propio nivel.
   sub.validar_base()?;
   camino.push(id.clone());
   let r=sub.validar_precomps(profundidad+1,camino);
   camino.pop();r?;
  }
  Ok(())}
 fn validar_base(&self)->Result<(),String>{
  // validate() sin el chequeo de precomps (lo hace el padre con camino)
  let mut copia=self.clone();copia.precomposiciones.clear();copia.precomp_de.clear();
  // Evita recursion: la copia no tiene precomps que validar.
  copia.validate_sin_precomp()}
 fn validate_sin_precomp(&self)->Result<(),String>{self.validate()}
 /// Transformada mundial de una capa en el instante absoluto `t`
 /// (centro, tamaño, rotación en grados, opacidad) componiendo la
 /// cadena de padres. Sin padres = valores locales históricos.
 fn mundo(&self,l:&Layer,t:f64)->([f32;2],[f32;2],f32,f32){
  let lt=t-l.start as f64;
  let (mut center,mut size,mut rot,mut alpha)=([l.x.at(lt),l.y.at(lt)],[l.width.at(lt),l.height.at(lt)],l.rotation.at(lt),l.opacity.at(lt));
  let mut actual=l.id.as_str();let mut pasos=0;
  while let Some(padre_id)=self.padres.get(actual){pasos+=1;if pasos>32{break}
   let Some(p)=self.layers.iter().find(|c|&c.id==padre_id)else{break};
   let pt=(t-p.start as f64).clamp(0.,(p.end-p.start)as f64);
   let (pc,ps,pr,pa)=([p.x.at(pt),p.y.at(pt)],[p.width.at(pt),p.height.at(pt)],p.rotation.at(pt),p.opacity.at(pt));
   // El desplazamiento del hijo vive en el espacio del padre:
   // escala por su tamaño y rota con él (ancla en su centro).
   let local=[center[0]*ps[0],center[1]*ps[1]];
   let (sin,cos)=pr.to_radians().sin_cos();
   center=[pc[0]+cos*local[0]-sin*local[1],pc[1]+sin*local[0]+cos*local[1]];
   size=[size[0]*ps[0],size[1]*ps[1]];rot+=pr;alpha*=pa;actual=padre_id.as_str();}
  (center,size,rot,alpha)}
 pub fn prepare(&self,frame:u64)->Prepared<'_>{let n=if self.shutter==0.{1}else{self.temporal_samples.max(1)as usize};let passes=(0..n).map(|i|{let t=(frame as f64+((i as f64+0.5)/n as f64-0.5)*self.shutter as f64).max(0.);let mut out=Vec::new();self.preparar_en(t,[0.,0.],[1.,1.],0.,1.,0,&mut out);out}).collect();Prepared{passes}}
 /// Expande capas (padres+repetidores+precomps) en `t` componiendo
 /// la transformada del contenedor: la precomp pinta sus capas
 /// internas en el espacio de la capa que la instancia, con su
 /// tiempo local (desplazamiento+escala) y opacidad multiplicada.
 /// Presupuesto total 4096 capas preparadas por pase.
 fn preparar_en<'a>(&'a self,t:f64,centro_padre:[f32;2],tam_padre:[f32;2],rot_padre:f32,alfa_padre:f32,profundidad:usize,out:&mut Vec<PreparedLayer<'a>>){
  if profundidad>8{return}
  for l in self.layers.iter().filter(|l|t>=l.start as f64&&t<l.end as f64){
   if out.len()>=4096{return}
   let lt=t-l.start as f64;let (center,size,rot,alpha)=self.mundo(l,t);
   let copias=self.repetidores.get(&l.id).map_or(0,|r|r.copias);
   for copia in 0..=copias{let (mut c,mut sz,mut r_deg,mut a)=(center,size,rot,alpha);
    if copia>0{let r=&self.repetidores[&l.id];let k=copia as f32;let (sin,cos)=rot.to_radians().sin_cos();let d=[r.dx*k*size[0],r.dy*k*size[1]];c=[center[0]+cos*d[0]-sin*d[1],center[1]+sin*d[0]+cos*d[1]];sz=[size[0]*r.escala.powf(k),size[1]*r.escala.powf(k)];r_deg=rot+r.rotacion*k;a=alpha*r.opacidad.powf(k);}
    // Componer con el contenedor (precomp padre o identidad).
    let local=[c[0]*tam_padre[0],c[1]*tam_padre[1]];let (sinp,cosp)=rot_padre.to_radians().sin_cos();
    let c2=[centro_padre[0]+cosp*local[0]-sinp*local[1],centro_padre[1]+sinp*local[0]+cosp*local[1]];
    let sz2=[sz[0]*tam_padre[0],sz[1]*tam_padre[1]];let r2=r_deg+rot_padre;let a2=a*alfa_padre;
    if let Some(refe)=self.precomp_de.get(&l.id){
     if let Some(sub)=self.precomposiciones.get(&refe.id){
      let t_sub=(lt+refe.desplazamiento as f64)*refe.escala_tiempo as f64;
      sub.preparar_en(t_sub,c2,sz2,r2,a2,profundidad+1,out);
     }
     continue;
    }
    let (sin,cos)=r2.to_radians().sin_cos();let extent=match &l.shape{Shape::Line{width}=>[0.5+*width*0.5,*width*0.5],_=>[0.5,0.5]};let extra=match &l.shape{Shape::WindingStroke{width,..}=>width*0.5*(sin.abs()+cos.abs()),_=>0.};let bounds=[cos.abs()*sz2[0]*extent[0]+sin.abs()*sz2[1]*extent[1]+extra,sin.abs()*sz2[0]*extent[0]+cos.abs()*sz2[1]*extent[1]+extra];
    out.push(PreparedLayer{layer:std::borrow::Cow::Borrowed(l),sample:Sample{center:c2,size:sz2,sin,cos,alpha:a2,bounds,time:lt}});}}
 }
}
impl Prepared<'_> {
 pub fn is_empty(&self)->bool{self.passes.iter().all(Vec::is_empty)}
 pub fn intersects(&self,ox:usize,oy:usize,w:usize,h:usize,fw:usize,fh:usize)->bool{let n=fh as f32;let x0=(ox as f32-fw as f32*0.5)/n;let y0=(oy as f32-fh as f32*0.5)/n;let x1=((ox+w)as f32-fw as f32*0.5)/n;let y1=((oy+h)as f32-fh as f32*0.5)/n;self.passes.iter().flatten().any(|l|{let s=l.sample;s.alpha>0.&&s.center[0]+s.bounds[0]+1e-6>=x0&&s.center[0]-s.bounds[0]-1e-6<=x1&&s.center[1]+s.bounds[1]+1e-6>=y0&&s.center[1]-s.bounds[1]-1e-6<=y1})}
 /// Evaluate four fixed spatial subsamples, average complete stacks over shutter samples.
 pub fn pixel(&self,x:usize,y:usize,w:usize,h:usize,bg:[f32;4])->[f32;4]{let mut out=[0.;4];let count=(self.passes.len()*4)as f32;for pass in &self.passes{for [dx,dy] in [[0.25,0.25],[0.75,0.25],[0.25,0.75],[0.75,0.75]]{let p=[(x as f32+dx-w as f32*0.5)/h as f32,(y as f32+dy-h as f32*0.5)/h as f32];let mut dst=bg;for l in pass{let s=l.sample;if s.alpha<=0.{continue}let d=[p[0]-s.center[0],p[1]-s.center[1]];if d[0].abs()>s.bounds[0]+1e-6||d[1].abs()>s.bounds[1]+1e-6{continue}let q=[(s.cos*d[0]+s.sin*d[1])/s.size[0],(-s.sin*d[0]+s.cos*d[1])/s.size[1]];if l.layer.shape.covers(q,s.size){dst=geometry::blend_over(l.layer.blend,l.layer.paint.rgba(q,p,s.time,s.alpha,bg),dst);}}for c in 0..4{out[c]+=(dst[c]-bg[c])/count;}}}std::array::from_fn(|c|bg[c]+out[c])}
}
#[cfg(test)]mod tests{use super::*;#[test]fn empty(){let s=Scene::default();assert!(s.validate().is_ok());let p=s.prepare(0);assert!(p.is_empty());assert_eq!(p.pixel(0,0,2,2,[0.25,0.5,0.,1.]),[0.25,0.5,0.,1.]);}#[test]fn animation(){let a=Scalar::Animated(vec![Key{frame:0,value:0.,bezier:default_ease()},Key{frame:20,value:1.,bezier:default_ease()}]);assert!((a.at(10.)-0.5).abs()<1e-6);}}

 /// Native kinetic accent, in canvas-height units and shot-local frame time.
 /// Append atomically; preserve existing layers and scene settings.
 pub fn append_accent(scene:&mut Scene,id:&str,start:u64,end:u64,rgb:[f32;3])->Result<(),String>{
 if end.checked_sub(start).is_none_or(|n|n<6){return Err("accent duration below six frames".into())}
 let n=end-start;let ease=[0.25,0.1,0.25,1.];let k=|frame,value|Key{frame,value,bezier:ease};
 let mut next=scene.clone();next.layers.push(Layer{id:id.into(),start,end,shape:Shape::RoundedRect{radius:0.15},paint:Paint::Solid{rgb},x:Scalar::Animated(vec![k(0,-0.28),k(n/3,0.),k(n-1,0.28)]),y:Scalar::Constant(0.38),width:Scalar::Constant(0.42),height:Scalar::Constant(0.018),rotation:Scalar::Constant(0.),opacity:Scalar::Animated(vec![k(0,0.),k(n/3,0.85),k(n-1,0.)]),blend:Default::default()});next.validate()?;*scene=next;Ok(())
 }
 #[cfg(test)]mod accent_tests{use super::*;#[test]fn visible_and_bounded(){let mut s=Scene::default();append_accent(&mut s,"a",0,12,[1.,0.,0.]).unwrap();let p=s.prepare(4);assert_ne!(p.pixel(50,88,100,100,[0.,0.,0.,1.]),[0.,0.,0.,1.]);assert!(s.prepare(12).is_empty());}#[test]fn atomic_duplicate(){let mut s=Scene::default();append_accent(&mut s,"a",0,12,[1.,0.,0.]).unwrap();assert!(append_accent(&mut s,"a",0,12,[1.,0.,0.]).is_err());assert_eq!(s.layers.len(),1);}}

// E18.2: mask a complete contiguous graphic stack, not each glyph/plate separately.
// Existing unmasked pixel path remains unchanged.
impl Prepared<'_>{
 pub fn pixel_matted(&self,x:usize,y:usize,w:usize,h:usize,bg:[f32;4],matte:impl Fn(&str)->Option<(usize,f32)>)->[f32;4]{
  let mut out=[0.;4];let count=(self.passes.len()*4)as f32;
  for pass in &self.passes{for [dx,dy] in [[0.25,0.25],[0.75,0.25],[0.25,0.75],[0.75,0.75]]{
   let p=[(x as f32+dx-w as f32*0.5)/h as f32,(y as f32+dy-h as f32*0.5)/h as f32];let mut dst=bg;let mut group:Option<(usize,f32)>=None;let mut stack=[0.;4];
   let flush=|dst:&mut [f32;4],stack:&mut [f32;4],group:Option<(usize,f32)>|{if let Some((_,a))=group{*dst=geometry::over(stack.map(|v|v*a),*dst);}*stack=[0.;4];};
   for l in pass{let next=matte(&l.layer.id);if group.map(|v|v.0)!=next.map(|v|v.0){flush(&mut dst,&mut stack,group);group=next;}
    let s=l.sample;if s.alpha<=0.||group.is_some_and(|(_,a)|a==0.){continue}let d=[p[0]-s.center[0],p[1]-s.center[1]];if d[0].abs()>s.bounds[0]+1e-6||d[1].abs()>s.bounds[1]+1e-6{continue}
    let q=[(s.cos*d[0]+s.sin*d[1])/s.size[0],(-s.sin*d[0]+s.cos*d[1])/s.size[1]];if l.layer.shape.covers(q,s.size){let fg=l.layer.paint.rgba(q,p,s.time,s.alpha,bg);if group.is_some(){stack=geometry::blend_over(l.layer.blend,fg,stack)}else{dst=geometry::blend_over(l.layer.blend,fg,dst)}}
   }flush(&mut dst,&mut stack,group);for j in 0..4{out[j]+=(dst[j]-bg[j])/count;}
  }}std::array::from_fn(|j|bg[j]+out[j])
 }
}
#[cfg(test)]mod graphic_matte_tests{use super::*;#[test]fn group_mask_once(){let layer=|id:&str,rgb:[f32;3]|Layer{id:id.into(),start:0,end:3,shape:Shape::RoundedRect{radius:0.},paint:Paint::Solid{rgb},x:Scalar::Constant(0.),y:Scalar::Constant(0.),width:Scalar::Constant(1.),height:Scalar::Constant(1.),rotation:Scalar::Constant(0.),opacity:Scalar::Constant(1.),blend:Default::default()};let s=Scene{layers:vec![layer("plate",[1.,0.,0.]),layer("glyph",[0.,1.,0.])],..Default::default()};let p=s.prepare(1);let bg=[0.,0.,1.,1.];assert_eq!(p.pixel_matted(4,4,9,9,bg,|_|Some((0,0.5))),[0.,0.5,0.5,1.]);assert_eq!(p.pixel_matted(4,4,9,9,bg,|_|Some((0,0.))),bg);assert_eq!(p.pixel_matted(4,4,9,9,bg,|_|Some((0,1.))),p.pixel(4,4,9,9,bg));}}

#[cfg(test)]mod winding_tests{use super::*;#[test]fn overlapping_and_holes(){let a=vec![[-0.4,-0.4],[0.4,-0.4],[0.4,0.4],[-0.4,0.4]];let mut b=vec![[-0.2,-0.2],[0.2,-0.2],[0.2,0.2],[-0.2,0.2]];assert!(Shape::WindingPath{contours:vec![a.clone(),b.clone()]}.inside([0.,0.]));assert!(!Shape::Path{contours:vec![a.clone(),b.clone()]}.inside([0.,0.]));b.reverse();assert!(!Shape::WindingPath{contours:vec![a,b]}.inside([0.,0.]));}}

#[cfg(test)]mod e22_effects{use super::*;#[test]fn stroke_video_reveal(){let c=vec![vec![[-0.5,-0.5],[0.5,-0.5],[0.5,0.5],[-0.5,0.5]]];let s=Shape::WindingStroke{contours:c,width:0.02};assert!(s.covers([0.51,0.],[0.5,1.]));assert!(!s.covers([0.,0.],[0.5,1.]));let bg=[0.2,0.4,0.6,1.];assert_eq!(Paint::Video.rgba([0.;2],[0.;2],0.,0.5,bg),[0.1,0.2,0.3,0.5]);let p=Paint::Reveal{base:Box::new(Paint::Video),axis:0,reverse:false,from:-0.5,to:0.5,frames:10,feather:0.};assert_eq!(p.rgba([0.;2],[0.25,0.],5.,1.,bg),[0.;4]);assert_eq!(p.rgba([0.;2],[-0.25,0.],5.,1.,bg),bg);}}

#[cfg(test)]mod e22_composition_oracle{use super::*;
 #[test]fn video_inside_text_and_matte_exact(){
 let layer=|id:&str,shape:Shape,paint:Paint,w:f32,h:f32|Layer{id:id.into(),start:0,end:20,shape,paint,x:Scalar::Constant(0.),y:Scalar::Constant(0.),width:Scalar::Constant(w),height:Scalar::Constant(h),rotation:Scalar::Constant(0.),opacity:Scalar::Constant(1.),blend:Default::default()};
 let mut scene=Scene::default();let bg=[0.25,0.5,0.75,1.];let black=[0.,0.,0.,1.];scene.layers.push(layer("backdrop",Shape::RoundedRect{radius:0.},Paint::Solid{rgb:[0.;3]},1.,1.));
 // A vector O with a true counter (opposite winding).
 let outer=vec![[-0.5,-0.5],[0.5,-0.5],[0.5,0.5],[-0.5,0.5]];let inner=vec![[-0.2,-0.2],[-0.2,0.2],[0.2,0.2],[0.2,-0.2]];
 scene.layers.push(layer("glyph",Shape::WindingPath{contours:vec![outer,inner]},Paint::Video,0.8,0.8));scene.validate().unwrap();let p=scene.prepare(10);
 assert_eq!(p.pixel(32,32,64,64,bg),black);assert_eq!(p.pixel(4,32,64,64,bg),black);assert_eq!(p.pixel(16,32,64,64,bg),bg);
 assert_eq!(p.pixel_matted(16,32,64,64,bg,|_|Some((0,1.))),bg);assert_eq!(p.pixel_matted(32,32,64,64,bg,|_|Some((0,0.))),bg);
 assert_eq!(p.pixel_matted(32,32,64,64,bg,|_|Some((0,0.5))),[0.125,0.25,0.375,1.]);
 }
}

/// Frame-center geometry for editorial selection; uses the same shape and reveal coverage as rasterization.
#[derive(Clone,Debug)]
pub struct HitShape{pub id:String,shape:Shape,paint:Paint,center:[f32;2],size:[f32;2],sin:f32,cos:f32,alpha:f32,time:f64,pub bounds:[f32;4]}
impl Layer{
 pub fn frame_bounds(&self,frame:u64)->Option<[f32;4]>{self.hit_sample(frame).map(|(_,b)|b)}
 fn hit_sample(&self,frame:u64)->Option<(Sample,[f32;4])>{
  if frame<self.start||frame>=self.end{return None}let t=(frame-self.start)as f64;let size=[self.width.at(t),self.height.at(t)];let alpha=self.opacity.at(t);if alpha<=0.||size.iter().any(|v|!v.is_finite()||*v<=0.){return None}let center=[self.x.at(t),self.y.at(t)];let(sin,cos)=self.rotation.at(t).to_radians().sin_cos();let extent=match &self.shape{Shape::Line{width}=>[0.5+*width*0.5,*width*0.5],_=>[0.5,0.5]};let extra=match &self.shape{Shape::WindingStroke{width,..}=>width*0.5*(sin.abs()+cos.abs()),_=>0.};let ex=cos.abs()*size[0]*extent[0]+sin.abs()*size[1]*extent[1]+extra;let ey=sin.abs()*size[0]*extent[0]+cos.abs()*size[1]*extent[1]+extra;
  Some((Sample{center,size,sin,cos,alpha,bounds:[ex,ey],time:t},[center[0]-ex,center[1]-ey,center[0]+ex,center[1]+ey]))
 }
 pub fn hit_shape(&self,frame:u64)->Option<HitShape>{let(s,bounds)=self.hit_sample(frame)?;Some(HitShape{id:self.id.clone(),shape:self.shape.clone(),paint:self.paint.clone(),center:s.center,size:s.size,sin:s.sin,cos:s.cos,alpha:s.alpha,time:s.time,bounds})}

}
impl HitShape{
 pub fn coverage(&self,p:[f32;2])->f32{
  if !p.iter().all(|v|v.is_finite())||p[0]<self.bounds[0]||p[0]>self.bounds[2]||p[1]<self.bounds[1]||p[1]>self.bounds[3]{return 0.}
  let d=[p[0]-self.center[0],p[1]-self.center[1]];let q=[(self.cos*d[0]+self.sin*d[1])/self.size[0],(-self.sin*d[0]+self.cos*d[1])/self.size[1]];
  if self.shape.covers(q,self.size){self.paint.rgba(q,p,self.time,self.alpha,[0.,0.,0.,1.])[3]}else{0.}
 }
}
#[cfg(test)]mod e232_hit_tests{use super::*;#[test]fn hole_and_rotated_coverage(){let l=Layer{id:"O".into(),start:0,end:30,shape:Shape::WindingPath{contours:vec![vec![[-0.5,-0.5],[0.5,-0.5],[0.5,0.5],[-0.5,0.5]],vec![[-0.2,-0.2],[-0.2,0.2],[0.2,0.2],[0.2,-0.2]]]},paint:Paint::Solid{rgb:[1.;3]},x:Scalar::Constant(0.),y:Scalar::Constant(0.),width:Scalar::Constant(0.8),height:Scalar::Constant(0.4),rotation:Scalar::Constant(90.),opacity:Scalar::Constant(1.),blend:Default::default()};let h=l.hit_shape(10).unwrap();assert_eq!(h.coverage([0.,0.]),0.);assert_eq!(h.coverage([0.,0.3]),1.);assert_eq!(h.coverage([0.3,0.]),0.);assert!(l.hit_shape(30).is_none());}}

#[cfg(test)]
mod blend_tests {
    use super::*;
    fn capa(blend: Blend, rgb: [f32; 3], opacity: f32) -> Layer {
        Layer {
            id: "b".into(), start: 0, end: 10,
            shape: Shape::RoundedRect { radius: 0. },
            paint: Paint::Solid { rgb },
            x: Scalar::Constant(0.), y: Scalar::Constant(0.),
            width: Scalar::Constant(2.), height: Scalar::Constant(2.),
            rotation: Scalar::Constant(0.), opacity: Scalar::Constant(opacity),
            blend,
        }
    }
    #[test]
    fn blend_algebra_matches_clip_compositor_formula() {
        // bg opaco (0.25,0.5,0.75); src opaco (1,0,0): multiply=(0.25,0,0),
        // screen=(1,0.5,0.75), difference=(0.75,0.5,0.75), add=(1,0.5,0.75).
        let bg = [0.25, 0.5, 0.75, 1.];
        for (mode, want) in [
            (Blend::Multiply, [0.25, 0., 0., 1.]),
            (Blend::Screen, [1., 0.5, 0.75, 1.]),
            (Blend::Difference, [0.75, 0.5, 0.75, 1.]),
            (Blend::Add, [1., 0.5, 0.75, 1.]),
            (Blend::Darken, [0.25, 0., 0., 1.]),
            (Blend::Lighten, [1., 0.5, 0.75, 1.]),
            (Blend::Normal, [1., 0., 0., 1.]),
        ] {
            let s = Scene { layers: vec![capa(mode, [1., 0., 0.], 1.)], ..Default::default() };
            assert_eq!(s.prepare(0).pixel(4, 4, 9, 9, bg), want, "{mode:?}");
        }
    }
    #[test]
    fn blend_semitransparent_and_serde_default() {
        // Opacidad 0.5 multiply: (1-a)*dst + a*da*blend = 0.5*bg+0.5*(0.25,0,0).
        let bg = [0.25, 0.5, 0.75, 1.];
        let s = Scene { layers: vec![capa(Blend::Multiply, [1., 0., 0.], 0.5)], ..Default::default() };
        assert_eq!(s.prepare(0).pixel(4, 4, 9, 9, bg), [0.25, 0.25, 0.375, 1.]);
        // Escenas viejas sin campo blend cargan como Normal.
        let old: Layer = serde_json::from_str(
            r#"{"id":"x","start":0,"end":5,"shape":{"kind":"ellipse"},"paint":{"kind":"solid","rgb":[1,0,0]},"x":0,"y":0,"width":1,"height":1,"rotation":0,"opacity":1}"#,
        ).unwrap();
        assert_eq!(old.blend, Blend::Normal);
        assert_eq!(Blend::desde_nombre("overlay"), Some(Blend::Overlay));
        assert_eq!(Blend::desde_nombre("inventado"), None);
    }
    #[test]
    fn blend_tono_saturacion_color_luminosidad_referencia() {
        // Referencia W3C HSL del compositor de plano (lum 0.3/0.59/0.11,
        // sat/set_lum con recorte), calculada fuera del código bajo
        // prueba. src opaco (1,0,0) sobre bg opaco (0.25,0.5,0.75):
        // lum(src)=0.3, lum(bg)=0.4525. Tolerancia declarada: 1e-6
        // (la paridad exacta contra Pixel::over se mide en
        // linear-render, que depende de ambos).
        let bg = [0.25, 0.5, 0.75, 1.];
        for (mode, want) in [
            (Blend::Hue, [0.8025, 0.3025, 0.3025, 1.]),
            (Blend::Saturation, [0.0798319, 0.5399160, 1., 1.]),
            (Blend::Color, [1., 0.2178571, 0.2178571, 1.]),
            (Blend::Luminosity, [0.0975, 0.3475, 0.5975, 1.]),
        ] {
            let s = Scene { layers: vec![capa(mode, [1., 0., 0.], 1.)], ..Default::default() };
            let got = s.prepare(0).pixel(4, 4, 9, 9, bg);
            for i in 0..4 {
                assert!((got[i] - want[i]).abs() < 1e-6, "{mode:?}[{i}] {got:?} != {want:?}");
            }
        }
        // Invariantes: color/tono/saturación conservan la luminosidad
        // del fondo; luminosidad toma la del sólido. Segundo par sin
        // recorte (src 0.8,0.2,0.3 / bg 0.2,0.6,0.3).
        let lum = |c: [f32; 4]| 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2];
        let bg2 = [0.2, 0.6, 0.3, 1.];
        for mode in [Blend::Hue, Blend::Saturation, Blend::Color] {
            let s = Scene { layers: vec![capa(mode, [0.8, 0.2, 0.3], 1.)], ..Default::default() };
            assert!((lum(s.prepare(0).pixel(4, 4, 9, 9, bg2)) - lum(bg2)).abs() < 1e-6, "{mode:?}");
        }
        let s = Scene { layers: vec![capa(Blend::Luminosity, [0.8, 0.2, 0.3], 1.)], ..Default::default() };
        assert!((lum(s.prepare(0).pixel(4, 4, 9, 9, bg2)) - 0.391).abs() < 1e-6);
        // Semitransparente: misma álgebra premultiplicada que el resto
        // (1-a)*dst + a*da*blend con a=0.5, da=1.
        let s = Scene { layers: vec![capa(Blend::Color, [1., 0., 0.], 0.5)], ..Default::default() };
        let got = s.prepare(0).pixel(4, 4, 9, 9, bg);
        for (i, want) in [0.625, 0.3589286, 0.4839286, 1.].into_iter().enumerate() {
            assert!((got[i] - want).abs() < 1e-6, "color 0.5[{i}] {got:?}");
        }
    }
    #[test]
    fn blend_doce_modos_nombres_y_payloads_antiguos() {
        assert_eq!(Blend::TODOS.len(), 12);
        for b in Blend::TODOS {
            assert_eq!(Blend::desde_nombre(b.nombre()), Some(b));
            assert!(!b.etiqueta().is_empty());
            // Ida y vuelta serde con el nombre snake_case canónico.
            let texto = serde_json::to_string(&b).unwrap();
            assert_eq!(texto, format!("\"{}\"", b.nombre()));
            assert_eq!(serde_json::from_str::<Blend>(&texto).unwrap(), b);
        }
        // Los 8 nombres antiguos no cambian (payload bit-idéntico).
        let antiguos: Vec<_> = Blend::TODOS[..8].iter().map(|b| b.nombre()).collect();
        assert_eq!(antiguos, ["normal", "multiply", "screen", "overlay", "add", "difference", "darken", "lighten"]);
    }
}

/// Alfa del humo en el punto normalizado `q` (-0.5..0.5) y tiempo
/// local `t` (cuadros): caída radial suave al borde multiplicada
/// por fBm de ruido de valor con semilla fija y deriva lenta. Es
/// función pura de (q, t, densidad, semilla): paridad exacta entre
/// revisión y entrega, sin estado ni azar de ejecución.
fn alfa_humo(q:[f32;2],t:f64,densidad:f32,semilla:u32)->f32{
 let r=(q[0]*q[0]*4.+q[1]*q[1]*4.).sqrt();
 if r>=1.{return 0.}
 let caida=(1.-r*r)*(1.-r*r);
 let deriva=(t as f32)*0.011;
 let n=fbm(q[0]*3.1+deriva,q[1]*3.1-deriva*0.6,semilla);
 (densidad*caida*(0.25+0.75*n)).clamp(0.,1.)
}
fn fbm(x:f32,y:f32,semilla:u32)->f32{
 let mut suma=0.;let mut peso=0.55;let mut frec=1.;
 for octava in 0..4u32{
  suma+=peso*ruido_valor(x*frec,y*frec,semilla.wrapping_add(octava.wrapping_mul(0x9E3779B9)));
  frec*=2.03;peso*=0.5;
 }
 (suma/1.03125).clamp(0.,1.)
}
fn ruido_valor(x:f32,y:f32,semilla:u32)->f32{
 let (xi,yi)=(x.floor(),y.floor());
 let (xf,yf)=(x-xi,y-yi);
 let suaviza=|v:f32|v*v*(3.-2.*v);
 let (u,v)=(suaviza(xf),suaviza(yf));
 let esquina=|dx:i32,dy:i32|{
  let mut h=semilla^((xi as i32).wrapping_add(dx) as u32).wrapping_mul(0x85EBCA6B);
  h^=((yi as i32).wrapping_add(dy) as u32).wrapping_mul(0xC2B2AE35);
  h^=h>>13;h=h.wrapping_mul(0x27D4EB2F);h^=h>>15;
  (h>>8) as f32/16_777_216.
 };
 let a=esquina(0,0);let b=esquina(1,0);let c=esquina(0,1);let d=esquina(1,1);
 a+(b-a)*u+(c-a)*v+(a-b-c+d)*u*v
}
#[cfg(test)]
mod humo_tests{
 use super::*;
 fn escena()->Scene{Scene{layers:vec![Layer{id:"humo".into(),start:0,end:90,shape:Shape::Ellipse,paint:Paint::Humo{rgb:[0.9,0.9,0.95],densidad:0.85,semilla:7},x:Scalar::Constant(0.),y:Scalar::Constant(0.25),width:Scalar::Constant(1.2),height:Scalar::Constant(0.45),rotation:Scalar::Constant(0.),opacity:Scalar::Constant(0.9),blend:Blend::Screen}],..Default::default()}}
 #[test]
 fn humo_difuso_determinista_y_acotado(){
  let s=escena();s.validate().unwrap();
  let bg=[0.,0.,0.,1.];
  // Centro con humo visible, esquina intacta, borde difuso (no corte duro).
  let centro=s.prepare(30).pixel(80,90,160,120,bg);
  assert!(centro[0]>0.05,"centro con humo: {centro:?}");
  assert_eq!(s.prepare(30).pixel(2,2,160,120,bg),bg);
  // Determinista: mismo cuadro, mismo píxel; y evoluciona con el tiempo.
  assert_eq!(centro,s.prepare(30).pixel(80,90,160,120,bg));
  assert_ne!(centro,s.prepare(60).pixel(80,90,160,120,bg));
  // Fuera de rango no compone.
  assert!(s.prepare(90).is_empty());
  // Densidad fuera de cotas no valida.
  let mut mala=escena();
  mala.layers[0].paint=Paint::Humo{rgb:[1.,1.,1.],densidad:2.,semilla:1};
  assert!(mala.validate().is_err());
 }
}

#[cfg(test)]
mod jerarquia_tests {
    use super::*;
    fn capa(id: &str, x: f32, y: f32, w: f32, rot: f32, op: f32) -> Layer {
        Layer { id: id.into(), start: 0, end: 30, shape: Shape::Ellipse,
            paint: Paint::Solid { rgb: [1., 0., 0.] }, x: Scalar::Constant(x),
            y: Scalar::Constant(y), width: Scalar::Constant(w),
            height: Scalar::Constant(w), rotation: Scalar::Constant(rot),
            opacity: Scalar::Constant(op), blend: Blend::Normal }
    }
    #[test]
    fn hijo_hereda_padre_y_ciclo_rechaza() {
        // Padre rotado 90° en (0.2,0) tamaño 0.5: el hijo en (0.4,0)
        // local cae en (0.2, 0.4*0.5=0.2) mundial, tamaño 0.1*0.5.
        let mut s = Scene { layers: vec![capa("padre", 0.2, 0., 0.5, 90., 0.5),
                                         capa("hijo", 0.4, 0., 0.1, 0., 1.)],
                            ..Default::default() };
        s.padres.insert("hijo".into(), "padre".into());
        s.validate().unwrap();
        let (c, sz, rot, a) = s.mundo(&s.layers[1].clone(), 5.);
        assert!((c[0] - 0.2).abs() < 1e-6 && (c[1] - 0.2).abs() < 1e-6, "{c:?}");
        assert!((sz[0] - 0.05).abs() < 1e-6 && (rot - 90.).abs() < 1e-6 && (a - 0.5).abs() < 1e-6);
        // Píxel real: el centro mundial del hijo pinta rojo atenuado.
        let p = s.prepare(5);
        let px = p.pixel(60, 70, 100, 100, [0., 0., 0., 1.]);
        assert!(px[0] > 0.1, "hijo no pintó en su sitio mundial: {px:?}");
        // Ciclo y referencia desconocida: rechazo nombrado.
        s.padres.insert("padre".into(), "hijo".into());
        assert!(s.validate().unwrap_err().contains("cycle"));
        s.padres.clear();
        s.padres.insert("hijo".into(), "fantasma".into());
        assert!(s.validate().is_err());
    }
    #[test]
    fn repetidor_copias_medidas_y_serde_compatible() {
        let mut s = Scene { layers: vec![capa("a", -0.3, 0., 0.1, 0., 1.)],
                            ..Default::default() };
        s.repetidores.insert("a".into(), Repetidor { copias: 2, dx: 3., dy: 0.,
            rotacion: 0., escala: 1., opacidad: 0.5 });
        s.validate().unwrap();
        let p = s.prepare(5);
        // Tres copias en x=-0.3, 0.0, 0.3 (dx en unidades de capa).
        let rojo = |x: usize| p.pixel(x, 50, 100, 100, [0., 0., 0., 1.])[0];
        assert!(rojo(20) > 0.9 && rojo(50) > 0.4 && rojo(50) < 0.6
                && rojo(80) > 0.2 && rojo(80) < 0.3, "{} {} {}", rojo(20), rojo(50), rojo(80));
        assert!(rojo(35) < 0.01, "entre copias no pinta");
        // Payload histórico sin campos nuevos carga y serializa igual.
        let viejo: Scene = serde_json::from_str(
            r#"{"layers":[],"shutter":0.0,"temporal_samples":1}"#).unwrap();
        assert!(viejo.padres.is_empty() && viejo.repetidores.is_empty());
        let plano = Scene { layers: vec![capa("a", 0., 0., 0.1, 0., 1.)], ..Default::default() };
        let json = serde_json::to_string(&plano).unwrap();
        assert!(!json.contains("padres") && !json.contains("repetidores"), "{json}");
        let vuelta: Scene = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(vuelta.repetidores["a"].copias, 2);
    }
}

#[cfg(test)]
mod precomp_curvas_tests {
    use super::*;
    fn capa(id:&str,rgb:[f32;3],x:f32)->Layer{Layer{id:id.into(),start:0,end:30,shape:Shape::RoundedRect{radius:0.},paint:Paint::Solid{rgb},x:Scalar::Constant(x),y:Scalar::Constant(0.),width:Scalar::Constant(0.5),height:Scalar::Constant(0.5),rotation:Scalar::Constant(0.),opacity:Scalar::Constant(1.),blend:Blend::Normal}}
    #[test]
    fn precomp_instancia_compuesta_y_reutilizable() {
        let sub = Scene { layers: vec![capa("interna",[1.,0.,0.],0.)], ..Default::default() };
        let mut s = Scene { layers: vec![capa("instancia",[0.,1.,0.],0.25)], ..Default::default() };
        s.precomposiciones.insert("titulo".into(), Box::new(sub));
        s.precomp_de.insert("instancia".into(), PrecompRef{id:"titulo".into(),desplazamiento:0,escala_tiempo:1.});
        s.validate().unwrap();
        let bg=[0.,0.,1.,1.];
        // Centro de la instancia (x=0.25 en unidades de alto): rojo
        // de la precomp, no el verde de la capa contenedora.
        assert_eq!(s.prepare(0).pixel(75,50,100,100,bg),[1.,0.,0.,1.]);
        assert_eq!(s.prepare(0).pixel(10,50,100,100,bg),bg);
        // Serde ida y vuelta + payload viejo sin precomp carga igual.
        let json=serde_json::to_string(&s).unwrap();
        let vuelta:Scene=serde_json::from_str(&json).unwrap();
        assert_eq!(vuelta.prepare(0).pixel(75,50,100,100,bg),[1.,0.,0.,1.]);
        // Referencia a precomp inexistente y ciclo anidado rechazan.
        let mut mala=s.clone();mala.precomp_de.get_mut("instancia").unwrap().id="nope".into();
        assert!(mala.validate().unwrap_err().contains("no definida"));
        let mut ciclo=Scene{layers:vec![capa("a",[1.,0.,0.],0.)],..Default::default()};
        let mut interna=Scene{layers:vec![capa("b",[1.,0.,0.],0.)],..Default::default()};
        interna.precomposiciones.insert("x".into(),Box::new(ciclo.clone()));
        interna.precomp_de.insert("b".into(),PrecompRef{id:"x".into(),desplazamiento:0,escala_tiempo:1.});
        ciclo.precomposiciones.insert("x".into(),Box::new(interna));
        ciclo.precomp_de.insert("a".into(),PrecompRef{id:"x".into(),desplazamiento:0,escala_tiempo:1.});
        assert!(ciclo.validate().is_err());
    }
    #[test]
    fn editor_de_curvas_poner_mover_borrar_y_muestrear() {
        let mut c=Scalar::Constant(0.);
        c.poner_clave(10,1.,[0.42,0.,0.58,1.]).unwrap();
        assert!((c.at(5.)-0.5).abs()<1e-6);
        c.poner_clave(10,0.5,[0.,0.,1.,1.]).unwrap();
        assert_eq!(c.at(10.),0.5);
        c.mover_clave(10,20).unwrap();
        assert!(c.mover_clave(20,0).is_err(),"colisión nombrada");
        let m=c.muestrear_curva(0,20,5);
        assert_eq!(m.len(),5);assert!(m[4].1==0.5&&m[2].2>0.);
        assert!(c.borrar_clave(20).is_ok());
        assert!(c.borrar_clave(0).is_err(),"última clave protegida");
        assert!(c.poner_clave(1,f32::NAN,[0.,0.,1.,1.]).is_err());
    }
}

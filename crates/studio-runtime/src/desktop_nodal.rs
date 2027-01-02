//! Native E16 audition workspace, pinned read-only journal source and persistent cache.
use douno_studio::{self as studio,Result,Runner};
use douno_linear_render::{nodal::{Graph,Op,incremental::{Session,Options,Rect}},compositor::encode_srgb,tiles::Provider};
use eframe::egui::{self,Color32,Pos2,Vec2};
use std::{path::PathBuf,collections::BTreeMap,sync::mpsc};
fn preset(w:usize,h:usize)->Result<Graph>{Ok(serde_json::from_value(serde_json::json!({"schema":1,"width":w,"height":h,"domain":"linear709","output":"out","nodes":[{"id":"source","op":"source","source":"journal"},{"id":"grade","op":"grade","input":"source","program":{}},{"id":"shift","op":"translate","input":"grade","offset":[0.,0.]},{"id":"perspectiva","op":"planar_warp","input":"shift","homography":[[1.,0.,0.],[0.,1.,0.],[0.,0.,1.]]},{"id":"mask","op":"shape","mask":{"shape":"ellipse","center":[0.5,0.5],"size":[0.75,0.75],"feather":0.1}},{"id":"out","op":"merge","background":"source","foreground":"perspectiva","mask":"mask","opacity":1.}]}))?)}
enum Request{Render(Graph),Stop}
struct Reply{size:[usize;2],rgb:Vec<u8>,report:String}
struct App{journal:PathBuf,revision:u64,digest:String,frame:u64,graph:Graph,exposure:f32,saturation:f32,perspectiva:studio::controles_nativos::ControlPerspectivaPlana,plugin:studio::controles_nativos::ControlPluginWasm,selected:String,status:String,tex:Option<egui::TextureHandle>,tx:mpsc::Sender<Request>,rx:mpsc::Receiver<Result<Reply>>,busy:bool,runner:Runner}
impl App{
 fn new(journal:PathBuf,frame:u64,side:u32)->Result<Self>{
  let st=studio::commands::status(&journal)?;let runner=Runner::default();let(w,h,pixels,_)=studio::sequence::nodal_source(&journal,st.revision,&st.document_sha256,frame,side,&runner)?;let graph=preset(w as usize,h as usize)?;
  let sources=BTreeMap::from([("journal".into(),pixels)]);let mut session=Session::new(Options{tile:128,workers:4,cache_bytes:128*1024*1024,pixel_budget_bytes:512*1024*1024,provider:Provider::Cpu})?;
  let(tx,rx_work)=mpsc::channel();let(tx_reply,rx)=mpsc::channel();let j=journal.clone();let rev=st.revision;let digest=st.document_sha256.clone();let r=runner.clone();
  std::thread::spawn(move||{while let Ok(req)=rx_work.recv(){match req{Request::Stop=>break,Request::Render(g)=>{let result=(||->Result<Reply>{let now=studio::commands::status(&j)?;if now.revision!=rev||now.document_sha256!=digest{return Err("El proyecto cambió; reabre la ventana".into())}if g.width!=w as usize||g.height!=h as usize||!matches!(g.domain,douno_linear_render::nodal::Domain::Linear709){return Err("Conserva el tamaño y el espacio de color del proyecto".into())}let(p,_report)=session.render(&g,frame,Rect{x:0,y:0,w:g.width,h:g.height},&sources,&||r.check().is_err())?;let now=studio::commands::status(&j)?;if now.revision!=rev||now.document_sha256!=digest{return Err("El proyecto cambió durante render".into())}let rgb=p.iter().flat_map(|p|p.rgb.map(|v|(encode_srgb(v)*255.).round()as u8)).collect();Ok(Reply{size:[g.width,g.height],rgb,report:"Vista actualizada".into()})})();if tx_reply.send(result).is_err(){break}}}}});
  Ok(Self{journal,revision:st.revision,digest:st.document_sha256,frame,graph,exposure:0.,saturation:1.,perspectiva:Default::default(),plugin:Default::default(),selected:"grade".into(),status:"Ajusta la imagen para comparar".into(),tex:None,tx,rx,busy:false,runner})
 }
 fn render(&mut self){if !self.busy{self.runner.cancel.store(false,std::sync::atomic::Ordering::Relaxed);match self.tx.send(Request::Render(self.graph.clone())){Ok(())=>{self.busy=true;self.status="Renderizando…".into();},Err(e)=>self.status=e.to_string()}}}
}
impl Drop for App{fn drop(&mut self){self.runner.cancel.store(true,std::sync::atomic::Ordering::Relaxed);let _=self.tx.send(Request::Stop);}}
impl eframe::App for App{fn update(&mut self,ctx:&egui::Context,_:&mut eframe::Frame){
 if self.busy{match self.rx.try_recv(){Ok(res)=>{self.busy=false;match res{Ok(mut v)=>{if self.plugin.activo{match self.plugin.cargar(){Ok((plugin,nombre))=>match studio::controles_nativos::aplicar_plugin_a_pixeles(&plugin,&mut v.rgb){Ok(informe)=>v.report=format!("{} · plugin {nombre}: {} instrucciones",v.report,informe.instrucciones),Err(e)=>v.report=format!("Plugin abstendido, cuadro intacto: {e}")},Err(e)=>v.report=format!("Plugin no cargado, cuadro intacto: {e}")}}self.tex=Some(ctx.load_texture("nodal-frame",egui::ColorImage::from_rgb(v.size,&v.rgb),Default::default()));self.status=v.report;},Err(e)=>self.status=e.to_string()}},Err(mpsc::TryRecvError::Disconnected)=>{self.busy=false;self.status="Vista previa detenida".into()},Err(mpsc::TryRecvError::Empty)=>ctx.request_repaint_after(std::time::Duration::from_millis(25))}}
 egui::TopBottomPanel::top("nodal_header").show(ctx,|ui|{ui.heading("Composición nodal · prueba SDR");ui.label(format!("Cuadro {} · vista previa sin modificar el montaje",self.frame));ui.horizontal(|ui|{if ui.add_enabled(!self.busy,egui::Button::new("Actualizar vista")).clicked(){self.render()}if ui.add_enabled(self.busy,egui::Button::new("Cancelar")).clicked(){self.runner.cancel.store(true,std::sync::atomic::Ordering::Relaxed);}ui.label(&self.status);});});
 egui::SidePanel::right("nodal_inspector").default_width(320.).resizable(true).show(ctx,|ui|{ui.heading("Inspector");let mut changed=false;ui.add_enabled_ui(!self.busy,|ui|{
 if let Some(n)=self.graph.nodes.iter_mut().find(|n|n.id==self.selected){ui.label(node_name(&n.id));match &mut n.op{Op::Merge{opacity,keys,..} if keys.is_empty()=>changed|=ui.add(egui::Slider::new(opacity,0.0..=1.0).text("Opacidad")).changed(),Op::Translate{offset,x_keys,y_keys,..} if x_keys.is_empty()&&y_keys.is_empty()=>{changed|=ui.add(egui::Slider::new(&mut offset[0],-1.0..=1.0).text("Horizontal")).changed();changed|=ui.add(egui::Slider::new(&mut offset[1],-1.0..=1.0).text("Vertical")).changed();},Op::Shape{mask,centers} if centers.is_empty()=>{for i in 0..2{changed|=ui.add(egui::Slider::new(&mut mask.center[i],0.0..=1.0).text(if i==0{"Centro X"}else{"Centro Y"})).changed();}changed|=ui.add(egui::Slider::new(&mut mask.feather,0.0..=1.0).text("Difusión")).changed();},Op::Grade{program,..}=>{
   changed |= ui.add(egui::Slider::new(&mut self.exposure,-3.0..=3.0).text("Luz")).changed();
   changed |= ui.add(egui::Slider::new(&mut self.saturation,0.0..=2.0).text("Saturación")).changed();
   if ui.button("Restablecer color").clicked(){self.exposure=0.;self.saturation=1.;changed=true;}
   if changed { match grade(self.exposure,self.saturation){Ok(p)=>**program=p,Err(_)=>{changed=false;self.status="No se pudo aplicar el color".into()}} }
 },Op::PlanarWarp{homography,..}=>{
   changed |= ui.add(egui::Slider::new(&mut self.perspectiva.inclinacion_x,-1.0..=1.0).text("Inclinación horizontal")).changed();
   changed |= ui.add(egui::Slider::new(&mut self.perspectiva.inclinacion_y,-1.0..=1.0).text("Inclinación vertical")).changed();
   changed |= ui.add(egui::Slider::new(&mut self.perspectiva.escala,0.25..=4.0).text("Escala")).changed();
   changed |= ui.add(egui::Slider::new(&mut self.perspectiva.giro_grados,-180.0..=180.0).text("Giro °")).changed();
   if ui.button("Restablecer perspectiva").clicked(){self.perspectiva=Default::default();changed=true;}
   if changed { match self.perspectiva.homografia(){Ok(h)=>*homography=h,Err(e)=>{changed=false;self.status=e.to_string()}} }
 },_=>{ui.small("Imagen original. Elige Luz y color, Posición, Perspectiva plana o Zona para editar.");}}}
 if ui.button("Guardar una copia del ajuste").clicked(){
  let path=self.journal.with_extension(format!("ajuste-{}-{}.edit",self.frame,std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis()));
  match studio::nodal_runtime::save_audition(&self.journal,self.revision,&self.digest,self.frame,&self.graph,&path){Ok(())=>self.status="Copia guardada junto al proyecto".into(),Err(_)=>self.status="No se pudo guardar la copia. Revisa el proyecto y los permisos.".into()}
 }
 ui.separator();ui.heading("Efecto plugin aislado");
 ui.checkbox(&mut self.plugin.activo,"Aplicar a la vista");
 ui.horizontal(|ui|{ui.label("Archivo (vacío = ejemplo)");ui.text_edit_singleline(&mut self.plugin.archivo);});
 ui.small("Corre aislado sobre los píxeles, sin acceso a tus archivos; si falla, el cuadro queda intacto.");
 });if changed{self.render();}
 });
 egui::CentralPanel::default().show(ctx,|ui|{if let Some(t)=&self.tex{let scale=(ui.available_width()/t.size_vec2().x).min(1.).min(340./t.size_vec2().y);ui.image((t.id(),t.size_vec2()*scale));}ui.separator();ui.label("Selecciona un ajuste");let count=self.graph.nodes.len();let cols=3usize;let rows=count.div_ceil(cols).max(1);let (rect,_)=ui.allocate_exact_size(Vec2::new(ui.available_width(),rows as f32*78.+16.),egui::Sense::hover());let cell=(rect.width()/cols as f32).max(10.);let mut positions=BTreeMap::new();for(i,n)in self.graph.nodes.iter().enumerate(){let p=Pos2::new(rect.left()+cell*(i%cols)as f32+cell*0.5,rect.top()+i.div_euclid(cols)as f32*78.+32.);positions.insert(n.id.clone(),p);}
 for(a,b)in self.graph.connections(){if let(Some(p),Some(q))=(positions.get(&a),positions.get(&b)){ui.painter().line_segment([*p,*q],egui::Stroke::new(2.,Color32::from_rgb(130,130,150)));}}
 for n in &self.graph.nodes{let p=positions[&n.id];let rr=egui::Rect::from_center_size(p,Vec2::new((cell-12.).max(8.),44.));let response=ui.interact(rr,ui.id().with(&n.id),egui::Sense::click());if response.clicked(){self.selected=n.id.clone();}ui.painter().rect_filled(rr,5.,if self.selected==n.id{Color32::from_rgb(88,78,140)}else{Color32::from_rgb(42,45,55)});ui.painter().text(p,egui::Align2::CENTER_CENTER,node_name(&n.id),egui::FontId::proportional(13.),Color32::WHITE);}
 });
}}
pub fn run(j:PathBuf,frame:u64,side:u32)->Result<()>{let mut app=App::new(j,frame,side)?;app.render();eframe::run_native("EdiT · Nodal Studio",eframe::NativeOptions{viewport:egui::ViewportBuilder::default().with_inner_size([1180.,760.]),..Default::default()},Box::new(move|cc|{crate::desktop_ui::apply(&cc.egui_ctx);Ok(Box::new(app))})).map_err(|e|std::io::Error::other(e.to_string()).into())}

fn node_name(id:&str)->&str{
 match id{"grade"=>"Luz y color","source"=>"Original","shift"=>"Posición","perspectiva"=>"Perspectiva plana","mask"=>"Zona","out"=>"Mezcla",_=>"Ajuste"}
}
fn grade(ev:f32,factor:f32)->Result<douno_linear_render::scene_program::SceneProgram>{
 if ev==0. && factor==1. {return Ok(Default::default())}
 let mut ops=vec![];
 if ev!=0. {ops.push(serde_json::json!({"kind":"exposure","ev":ev}));}
 if factor!=1. {ops.push(serde_json::json!({"kind":"perceptual_saturation","factor":factor}));}
 Ok(serde_json::from_value(serde_json::json!({"primaries":{"controls":[{"influence":{"kind":"all"},"strength":1.0,"operations":ops}]}}))?)
}
#[cfg(test)]
#[test]
fn editor_color_range_is_renderable(){
 for ev in [-3.,0.,3.]{for sat in [0.,1.,2.]{grade(ev,sat).unwrap().prepare(0).unwrap();}}
}

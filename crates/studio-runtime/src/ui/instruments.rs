//! Native display adapters for existing FilmCraft scopes. Analysis is explicit,
/// bounded and off the UI thread; no decode, disk, readback or journal operation.
use douno_linear_render::{filmcraft_scopes as fc, compositor::{decode_srgb,encode709}};
use eframe::egui::{self, Color32, Ui};
use std::{sync::mpsc,time::{Duration,Instant}};

const MAX_W:usize=128;
const MAX_H:usize=72;
const ROWS:usize=64;
const VECTOR:usize=63;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct Stamp { epoch:u64, frame:u64 }
struct Image { size:[usize;2], rgba:Vec<u8> }
impl From<(usize,usize,Vec<u8>)> for Image {
    fn from((w,h,rgba):(usize,usize,Vec<u8>))->Self { Self{size:[w,h],rgba} }
}
struct ResultSet { stamp:Stamp, samples:usize, images:[Image;5], elapsed:Duration, exposicion:Exposicion }
/// Lectura de exposición de la muestra: recorte alto/bajo e IRE
/// medio, con denominador (muestras) en la superficie.
#[derive(Clone,Copy,Default)]
struct Exposicion { recorte_alto:usize, recorte_bajo:usize, ire_medio:f64 }
/// Falso color por luma de código: morado sombras, azul, verde
/// medios, rosa piel, amarillo, rojo recorte. Bandas declaradas.
fn falso_color(luma:f64)->[u8;3]{
    match luma {
        x if x<16. => [128,0,255],
        x if x<64. => [0,64,255],
        x if x<112. => [0,160,64],
        x if x<160. => [255,160,180],
        x if x<224. => [255,220,0],
        _ => [255,0,0],
    }
}

fn snapshot(rgb:&[u8], [w,h]:[usize;2])->Option<([usize;2],Vec<u8>)> {
    if w==0||h==0||w.checked_mul(h)?.checked_mul(3)?!=rgb.len(){return None}
    let sx=w.div_ceil(MAX_W);let sy=h.div_ceil(MAX_H);
    let ow=w.div_ceil(sx);let oh=h.div_ceil(sy);
    let mut out=Vec::with_capacity(ow*oh*3);
    for y in (0..h).step_by(sy) {
        for x in (0..w).step_by(sx) {
            let k=(y*w+x)*3;out.extend_from_slice(&rgb[k..k+3]);
        }
    }
    Some(([ow,oh],out))
}

fn analyze(stamp:Stamp,[w,h]:[usize;2],rgb:&[u8])->ResultSet {
    let start=Instant::now();
    // Same transfer as the Studio visual proof scope; only nearest-sample
    // decimation changes. These are normalized SDR code values, not nits.
    let lut:[f32;256]=std::array::from_fn(|i|encode709(decode_srgb(i as f32/255.)));
    let s=fc::Signal::from_fn(w,h,|x,y|{let k=(y*w+x)*3;std::array::from_fn(|i|lut[rgb[k+i] as usize])});
    let p=fc::Params{rows:ROWS,vector_size:VECTOR,..Default::default()};
    let hist=fc::histogram(&s,&p);
    let mut pixels=vec![0u8;256*ROWS*4];
    let counts=[&hist.r,&hist.g,&hist.b];
    let peak=counts.iter().flat_map(|c|c.iter()).copied().max().unwrap_or(1).max(1);
    for (k,c) in counts.into_iter().enumerate(){
        for (x,&n) in c.iter().enumerate(){
            if n==0{continue}
            let height=((n as f64/peak as f64)*ROWS as f64).ceil() as usize;
            for y in ROWS-height..ROWS {
                let at=(y*256+x)*4;pixels[at+k]=220;pixels[at+3]=255;
            }
        }
    }
    let wave=fc::waveform(&s,fc::WaveformType::Luma,&p);
    let luma=fc::paint::grids(&[(&wave.traces[0],[0.35,0.9,0.65])],fc::paint::waveform_reference(h),1.);
    let parade=fc::parade(&s,fc::ParadeType::Rgb,&p);
    let mut joined=vec![0u8;w*3*ROWS*4];
    for (k,g) in parade.traces.iter().enumerate() {
        let mut col=[0.;3];col[k]=1.;
        let (_,_,rgba)=fc::paint::grids(&[(g,col)],fc::paint::waveform_reference(h),1.);
        for y in 0..ROWS {
            joined[(y*w*3+k*w)*4..(y*w*3+(k+1)*w)*4].copy_from_slice(&rgba[y*w*4..(y+1)*w*4]);
        }
    }
    let v=fc::vectorscope_yuv(&s,&p);
    let vector=fc::paint::vectorscope(&v,[0.35,0.9,0.65],1.,true);
    let mut falso=vec![0u8;w*h*4];
    let mut exposicion=Exposicion::default();
    for i in 0..w*h{
        let k=i*3;
        let luma=0.2126*rgb[k] as f64+0.7152*rgb[k+1] as f64+0.0722*rgb[k+2] as f64;
        exposicion.ire_medio+=luma/255.*100.;
        exposicion.recorte_alto+=usize::from(rgb[k..k+3].iter().any(|&c|c>=250));
        exposicion.recorte_bajo+=usize::from(rgb[k..k+3].iter().all(|&c|c<=5));
        falso[i*4..i*4+3].copy_from_slice(&falso_color(luma));
        falso[i*4+3]=255;
    }
    if w*h>0{exposicion.ire_medio/=(w*h) as f64;}
    ResultSet{stamp,samples:w*h,images:[Image{size:[256,ROWS],rgba:pixels},luma.into(),Image{size:[w*3,ROWS],rgba:joined},vector.into(),Image{size:[w,h],rgba:falso}],elapsed:start.elapsed(),exposicion}
}

/// Alto del gráfico protagonista: todo el alto disponible del
/// panel (sin techos de 100/145/180 px), acotado solo por el
/// ancho para no deformar la lectura. En scroll, donde el alto
/// disponible no es el del panel, manda la proporción del ancho.
fn alto_grafico(ancho:f32,disponible:f32,modo:usize)->f32{
    let proporcion=if modo==5{ancho*0.5625}else if modo==3{ancho}else{ancho*0.85};
    if disponible.is_finite()&&disponible>40.{
        disponible.clamp(72.,proporcion.max(72.))
    }else{proporcion.clamp(72.,520.)}
}
/// Celda del mosaico 2×2: mitad del ancho real del panel y
/// mitad del alto real, sin el techo anterior de 255×145.
fn celda_mosaico(ancho:f32,disponible:f32)->egui::Vec2{
    let w=((ancho-6.)*0.5).max(36.);
    let h=if disponible.is_finite()&&disponible>40.{
        ((disponible-6.)*0.5).clamp(56.,(w*1.2).max(56.))
    }else{(w*0.95).clamp(56.,340.)};
    egui::vec2(w,h)
}
/// Alto real para el gráfico: el del panel cuando egui lo acota;
/// en scroll sin acotar (infinito o mayor que la ventana) se
/// limita a una fracción de pantalla para no pintar un lienzo
/// sin fin.
fn disponible_grafico(ui:&Ui)->f32{
    let pantalla=ui.ctx().screen_rect().height();
    let disponible=ui.available_height();
    if disponible.is_finite()&&disponible<=pantalla{disponible}else{pantalla*0.46}
}
/// Fuente y aire de la única fila de controles: ceden antes que
/// envolver a una segunda fila, recortar una etiqueta o solapar
/// el grupo derecho (Auto · refresco · HDR) con los instrumentos
/// en paneles estrechos como el de Señal (~304 px). El aire no
/// escala con la fuente: se descuenta antes de resolverla.
fn fila_controles(ui:&Ui,etiquetas:&[&str])->(f32,f32){
    let base=11.5;
    let disponible=ui.available_width();
    let aire=if disponible<400.{5.}else{9.};
    let texto:f32=etiquetas.iter().map(|e|ui.painter().layout_no_wrap((*e).to_owned(),egui::FontId::proportional(base),Color32::WHITE).size().x+2.).sum();
    // Huecos entre etiquetas y con el refresco de 24 px.
    let fijo=aire*etiquetas.len()as f32+28.;
    if texto+fijo<=disponible{(base,aire)}
    else{((base*(disponible-fijo).max(60.)/texto).clamp(8.5,base),aire)}
}
/// Refresco discreto de 24 px dibujado con vectores: sustituye al
/// botón azul grande; el nombre accesible y la ayuda dicen qué hace.
fn boton_refresco(ui:&mut Ui,enabled:bool,ayuda:&str)->egui::Response{
    use crate::desktop_ui::tokens as ink;
    let (rect,response)=ui.allocate_exact_size(egui::vec2(24.,26.),if enabled{egui::Sense::click()}else{egui::Sense::hover()});
    response.widget_info(||egui::WidgetInfo::labeled(egui::WidgetType::Button,enabled,"Medir ahora"));
    let color=if !enabled{ink::DISABLED}else if response.hovered()||response.has_focus(){ink::TEXT}else{ink::MUTED};
    let p=ui.painter();let c=rect.center();let r=6.5;
    let puntos:Vec<egui::Pos2>=(0..=20).map(|i|{let a=-0.6+i as f32/20.*4.9;c+egui::vec2(a.cos()*r,a.sin()*r)}).collect();
    p.add(egui::Shape::line(puntos,egui::Stroke::new(1.6,color)));
    let punta=c+egui::vec2((-0.6f32).cos()*r,(-0.6f32).sin()*r);
    p.add(egui::Shape::convex_polygon(vec![punta+egui::vec2(1.,-4.5),punta+egui::vec2(4.5,1.5),punta+egui::vec2(-2.5,1.)],color,egui::Stroke::NONE));
    if response.has_focus(){p.rect_stroke(rect.shrink(1.),4.,egui::Stroke::new(1.5,ink::ACCENT_TEXT),egui::StrokeKind::Inside);}
    response.on_hover_text(ayuda)
}
/// Etiqueta y estado sobre el propio gráfico, sin fila de texto:
/// nombre del instrumento a la izquierda y punto de frescura a
/// la derecha (lima al día, coral captura anterior/error).
fn rotulo_grafico(ui:&Ui,rect:egui::Rect,nombre:&str,al_dia:bool){
    use crate::desktop_ui::tokens as ink;
    let p=ui.painter();
    p.rect_filled(egui::Rect::from_min_size(rect.min+egui::vec2(6.,6.),egui::vec2(10.+nombre.len()as f32*6.2,18.)),4.,Color32::from_rgba_unmultiplied(10,10,10,190));
    p.text(rect.min+egui::vec2(11.,15.),egui::Align2::LEFT_CENTER,nombre,egui::FontId::proportional(11.),ink::MUTED);
    p.circle_filled(egui::pos2(rect.right()-12.,rect.top()+15.),4.,if al_dia{ink::SIGNAL_LIME}else{ink::CORAL});
}

#[derive(Default)]
pub struct Scopes {
    /// El panel muestra los instrumentos HDR en vez de los SDR.
    pub hdr:bool,
    job:Option<mpsc::Receiver<ResultSet>>,
    textures:Option<[egui::TextureHandle;5]>,
    exposicion:Exposicion,
    stamp:Option<Stamp>,
    samples:usize,
    mode:usize,
    error:Option<&'static str>,
    auto:bool,last_start:Option<Instant>,last_requested:Option<Stamp>,last_cost:Duration,
    copy_us:u128,upload_us:u128,texture_bytes:usize,copy_bytes:usize,completed:u64,
}

impl Scopes {
    pub fn begin_grading(&mut self){
        if !self.auto && self.completed==0 { self.mode=4; }
        self.auto=true;
    }
    fn poll(&mut self,ctx:&egui::Context) {
        match self.job.as_ref().map(|rx|rx.try_recv()) {
            Some(Ok(r))=>{
                self.job=None;self.stamp=Some(r.stamp);self.samples=r.samples;self.exposicion=r.exposicion;self.last_cost=r.elapsed;
                self.completed=self.completed.saturating_add(1);self.texture_bytes=r.images.iter().map(|i|i.rgba.len()).sum();let upload=Instant::now();
                if let Some(textures)=&mut self.textures{
                    for (t,i) in textures.iter_mut().zip(r.images){t.set(egui::ColorImage::from_rgba_premultiplied(i.size,&i.rgba),egui::TextureOptions::NEAREST);}
                }else{self.textures=Some(r.images.map(|i|ctx.load_texture("native-sdr-scope",egui::ColorImage::from_rgba_premultiplied(i.size,&i.rgba),egui::TextureOptions::NEAREST)));}
                self.upload_us=upload.elapsed().as_micros();self.error=None;
            },
            Some(Err(mpsc::TryRecvError::Disconnected))=>{self.job=None;self.error=Some("Análisis de scopes detenido");},
            _=>{}
        }
    }

    /// Superficie de scopes: el gráfico manda. Una sola fila
    /// mínima de 26 px (instrumento · Auto · refresco · HDR) y
    /// todo el resto del panel para la señal; sin filas de texto
    /// ni botón azul grande. Cuadro, muestras, IRE, recortes y
    /// rendimiento viven en la ayuda del propio gráfico y el
    /// estado se lee en el punto sobre la esquina.
    pub fn show(&mut self,ui:&mut Ui,epoch:u64,shown:Option<u64>,current:u64,rgb:&[u8],dims:[usize;2],ready:bool) {
        self.poll(ui.ctx());
        let stamp=shown.map(|frame|Stamp{epoch,frame});
        let can=ready&&shown==Some(current)&&self.job.is_none()&&!rgb.is_empty();
        let etiquetas=["Mosaico","Hist.","Luma","Parade","Vector","Falso","Auto","HDR"];
        let (fuente,aire)=fila_controles(ui,&etiquetas);
        let manual=ui.horizontal(|ui|{
            ui.spacing_mut().item_spacing.x=aire;
            for (i,name) in [(4,"Mosaico"),(0,"Hist."),(1,"Luma"),(2,"Parade"),(3,"Vector"),(5,"Falso")]{
                if crate::desktop_components::pestana_texto(ui,self.mode==i,name,26.,fuente,false).clicked(){self.mode=i;}
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                ui.spacing_mut().item_spacing.x=aire;
                if crate::desktop_components::pestana_texto(ui,false,"HDR",26.,fuente,false)
                    .on_hover_text("Instrumentos HDR PQ10").clicked(){self.hdr=true;}
                let click=boton_refresco(ui,can,"Medir ahora el cuadro del visor").clicked();
                if crate::desktop_components::pestana_texto(ui,self.auto,"Auto",26.,fuente,false)
                    .on_hover_text("Actualizar al cambiar de cuadro").clicked(){self.auto=!self.auto;}
                click
            }).inner
        }).inner;
        let total=self.last_cost.saturating_add(Duration::from_micros(self.copy_us.min(u64::MAX as u128)as u64)).saturating_add(Duration::from_micros(self.upload_us.min(u64::MAX as u128)as u64));let interval=adaptive_interval(total);

        let changed=stamp.is_some()&&stamp!=self.last_requested;
        let due=self.last_start.is_none_or(|t|t.elapsed()>=interval);
        if manual||(self.auto&&can&&changed&&due){
            let copy=Instant::now();
            if let (Some(stamp),Some((size,data)))=(stamp,snapshot(rgb,dims)){
                self.copy_us=copy.elapsed().as_micros();self.copy_bytes=data.len();
                let (tx,rx)=mpsc::channel();
                let ctx=ui.ctx().clone();
                match std::thread::Builder::new().name("edit-sdr-scopes".into()).spawn(move||{
                    let _=tx.send(analyze(stamp,size,&data));ctx.request_repaint();
                }){
                    Ok(_)=>{self.job=Some(rx);self.error=None;self.last_start=Some(Instant::now());self.last_requested=Some(stamp);},
                    Err(_)=>self.error=Some("No se pudo iniciar el análisis"),
                }
            }else{self.error=Some("Imagen del visor no disponible");}
        }
        if self.auto&&can&&changed&&!due{if let Some(t)=self.last_start{ui.ctx().request_repaint_after(interval.saturating_sub(t.elapsed()));}}
        // Detalle que antes eran filas de texto: ahora es la ayuda
        // del gráfico (y el punto de frescura sobre su esquina).
        let pct=|n:usize|if self.samples>0{n as f64*100./self.samples as f64}else{0.};
        let ayuda=format!(
            "Visor SDR · Rec.709 reconstruido · escala relativa{}\nCuadro {} · {} muestras · IRE medio {:.1} · recorte alto {:.2} % · negro {:.2} %\n{}Alt sobre el visor · muestrear RGB\nIntervalo mínimo {} ms · muestra {} B · copia {} µs · análisis {} µs · texturas {} B · envío {} µs · {} resultados",
            if self.job.is_some(){" · calculando…"}else{""},
            self.stamp.map_or(0,|s|s.frame),self.samples,self.exposicion.ire_medio,
            pct(self.exposicion.recorte_alto),pct(self.exposicion.recorte_bajo),
            match self.mode{5=>"Morado sombras · azul · verde medios · rosa piel · amarillo · rojo recorte\n",0=>"R / G / B · bins 0–255\n",3=>"Cb/Cr · 100 % en los blancos objetivo\n",_=>"Nivel normalizado 0–100 · posición horizontal\n"},
            interval.as_millis(),self.copy_bytes,self.copy_us,self.last_cost.as_micros(),
            self.texture_bytes,self.upload_us,self.completed);
        let ancho=ui.available_width().max(80.);
        let disponible=disponible_grafico(ui);
        if let (Some(t),Some(s))=(&self.textures,self.stamp){
            let fresh=ready&&stamp==Some(s)&&shown==Some(current)&&self.error.is_none();
            if self.mode==4{
                if let Some(i)=scope_mosaic(ui,t,disponible,fresh,&ayuda){self.mode=i;}
                return;
            }
            let nombre=["Histograma RGB","Luma","Parade RGB","Vector YUV","","Falso color"][self.mode];
            let tex=&t[if self.mode==5{4}else{self.mode}];
            let h=alto_grafico(ancho,disponible,self.mode);
            let (rect,response)=ui.allocate_exact_size(egui::vec2(ancho,h),egui::Sense::hover());
            let p=ui.painter();
            p.rect_filled(rect,4.,crate::desktop_ui::tokens::CANVAS);
            // Vector cuadrado y centrado; el resto llena el panel.
            let plot=if self.mode==3{egui::Rect::from_center_size(rect.center(),egui::Vec2::splat(rect.width().min(rect.height())))}else{rect};
            p.image(tex.id(),plot,egui::Rect::from_min_max(egui::Pos2::ZERO,egui::pos2(1.,1.)),Color32::WHITE);
            if self.mode!=3{
                for l in [0.25,0.5,0.75]{p.hline(plot.x_range(),plot.top()+plot.height()*l,egui::Stroke::new(1.,Color32::from_rgba_unmultiplied(245,245,237,28)));}
            }else{
                let guide=egui::Stroke::new(1.,Color32::from_rgba_unmultiplied(245,245,237,36));
                for f in [0.25,0.48]{p.circle_stroke(plot.center(),plot.height()*f,guide);}
                p.vline(plot.center().x,plot.y_range(),guide);
                p.hline(plot.x_range(),plot.center().y,guide);
            }
            rotulo_grafico(ui,rect,nombre,fresh);
            if let Some(error)=self.error{
                p.text(rect.min+egui::vec2(11.,rect.height()-12.),egui::Align2::LEFT_CENTER,error,egui::FontId::proportional(11.),crate::desktop_ui::tokens::CORAL);
            }
            response.on_hover_text(ayuda);
        }else{
            // Sin captura todavía: lienzo protagonista vacío, no
            // una línea de texto perdida en el panel.
            let h=alto_grafico(ancho,disponible,4);
            let (rect,response)=ui.allocate_exact_size(egui::vec2(ancho,h),egui::Sense::hover());
            let p=ui.painter();
            p.rect_filled(rect,4.,crate::desktop_ui::tokens::CANVAS);
            for l in [0.25,0.5,0.75]{p.hline(rect.x_range(),rect.top()+rect.height()*l,egui::Stroke::new(1.,Color32::from_rgba_unmultiplied(245,245,237,20)));}
            p.text(rect.center(),egui::Align2::CENTER_CENTER,if self.job.is_some(){"Calculando…"}else{"Sin señal"},egui::FontId::proportional(12.5),crate::desktop_ui::tokens::MUTED);
            rotulo_grafico(ui,rect,"Scopes SDR",false);
            response.on_hover_text(format!("{ayuda}\nSin captura: prepara un cuadro en Programa y pulsa el refresco, o activa Auto."));
        }
    }
}

/// The four views come from the same sample, stamp and background
/// job. Mosaico protagonista: las cuatro celdas llenan el panel
/// (sin banda de título de 20 px por celda ni techos de tamaño);
/// el nombre y la frescura van sobre el propio gráfico.
fn scope_mosaic(ui:&mut Ui,textures:&[egui::TextureHandle;5],disponible:f32,al_dia:bool,ayuda:&str)->Option<usize>{
    use crate::desktop_ui::tokens as ink;
    let mut selected=None;
    let celda=celda_mosaico(ui.available_width().max(80.),disponible);
    for row in 0..2 {
        ui.horizontal(|ui|{
            ui.spacing_mut().item_spacing.x=6.;
            for i in row*2..row*2+2 {
                let (rect,r)=ui.allocate_exact_size(celda,egui::Sense::click());
                let p=ui.painter();
                p.rect_filled(rect,5.,ink::CANVAS);
                let area=rect.shrink(2.);
                let size=if i==3{egui::Vec2::splat(area.height().min(area.width()))}else{area.size()};
                let plot=egui::Rect::from_center_size(area.center(),size);
                p.image(textures[i].id(),plot,egui::Rect::from_min_max(egui::Pos2::ZERO,egui::pos2(1.,1.)),Color32::WHITE);
                if i!=3{
                    for l in [0.25,0.5,0.75]{
                        p.hline(plot.x_range(),plot.top()+plot.height()*l,egui::Stroke::new(1.,Color32::from_rgba_premultiplied(23,29,37,65)));
                    }
                }
                if i==3{
                    let guide=egui::Stroke::new(1.,Color32::from_rgba_premultiplied(38,45,54,88));
                    for f in [0.25,0.48]{p.circle_stroke(plot.center(),plot.height()*f,guide);}
                    p.vline(plot.center().x,plot.y_range(),guide);
                    p.hline(plot.x_range(),plot.center().y,guide);
                }
                let name=["Histograma RGB","Luma","Parade RGB","Vector YUV"][i];
                rotulo_grafico(ui,rect,name,al_dia);
                p.rect_stroke(rect,4.,egui::Stroke::new(1.,if r.hovered()||r.has_focus(){ink::ACCENT_BORDER}else{ink::BORDER}),egui::StrokeKind::Inside);
                if r.on_hover_text(format!("Ampliar {name}\n{ayuda}")).clicked(){selected=Some(i);}
            }
        });
    }
    selected
}

fn adaptive_interval(cost:Duration)->Duration{cost.saturating_mul(8).clamp(Duration::from_millis(125),Duration::from_secs(2))}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]fn desktop_sequence_scope_adaptive_limits(){assert_eq!(adaptive_interval(Duration::ZERO),Duration::from_millis(125));assert_eq!(adaptive_interval(Duration::from_millis(50)),Duration::from_millis(400));assert_eq!(adaptive_interval(Duration::from_secs(3)),Duration::from_secs(2));}
    #[test]
    fn scopes_graficos_protagonistas_sin_techos(){
        // Panel de instrumentos ancho/alto: el gráfico usa todo el
        // alto disponible, no los 100/145/180 px anteriores.
        assert_eq!(alto_grafico(520.,300.,1),300.);
        assert!(alto_grafico(520.,300.,1)>180.);
        // En scroll (alto no acotado) manda la proporción del ancho.
        assert!((alto_grafico(400.,f32::INFINITY,1)-340.).abs()<0.1);
        assert!((alto_grafico(400.,f32::INFINITY,5)-225.).abs()<0.1);
        // Mosaico: celdas de mitad de panel real, por encima del
        // techo anterior de 255×145 cuando el panel lo permite.
        let celda=celda_mosaico(560.,360.);
        assert_eq!(celda.x,277.);assert_eq!(celda.y,177.);
        assert!(celda.x>255.&&celda.y>145.);
        // Panel bajo: las dos filas caben en el alto disponible.
        let baja=celda_mosaico(384.,240.);
        assert!(baja.y*2.+6.<=240.1,"{baja:?}");
    }
    #[test]
    fn scopes_superficie_sin_filas_de_texto_ni_boton_azul(){
        // Superficie real pintada en egui headless a 520×360:
        // una fila mínima y el lienzo ocupando el resto.
        let ctx=egui::Context::default();
        crate::desktop_ui::apply(&ctx);
        let mut scopes=Scopes::default();
        scopes.begin_grading();
        let salida=ctx.run(
            egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(520.,360.))),..Default::default()},
            |ctx|{
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx,|ui|{
                    scopes.show(ui,0,None,0,&[],[0,0],false);
                });
            },
        );
        let textos:Vec<String>=salida.shapes.iter().filter_map(|c|match &c.shape{
            egui::Shape::Text(t)=>Some(t.galley.text().to_owned()),_=>None,
        }).collect();
        for prohibido in ["Medir ahora","Visor SDR · Rec.709 reconstruido · Escala relativa","Rendimiento","Calculando captura…"]{
            assert!(!textos.iter().any(|t|t.contains(prohibido)),"{prohibido} sigue pintado: {textos:?}");
        }
        assert!(!textos.iter().any(|t|t.starts_with("Cuadro ")),"{textos:?}");
        for esperado in ["Mosaico","Hist.","Luma","Parade","Vector","Falso","Auto","HDR","Sin señal"]{
            assert!(textos.iter().any(|t|t==esperado),"falta {esperado}: {textos:?}");
        }
        // El lienzo del scope es protagonista: casi todo el alto
        // del panel tras la única fila de 26 px.
        let alto_max=salida.shapes.iter().filter_map(|c|match &c.shape{
            egui::Shape::Rect(r)=>Some(r.rect.height()),_=>None,
        }).fold(0.,f32::max);
        assert!(alto_max>300.,"lienzo de solo {alto_max} px en panel de 360");
        // Panel estrecho tipo Señal (320 px): la fila única no
        // solapa instrumentos con Auto/refresco/HDR.
        let mut estrecho=Scopes::default();
        estrecho.begin_grading();
        let salida=ctx.run(
            egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(320.,360.))),..Default::default()},
            |ctx|{
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx,|ui|{
                    estrecho.show(ui,0,None,0,&[],[0,0],false);
                });
            },
        );
        let mut fila:Vec<(f32,f32,String)>=salida.shapes.iter().filter_map(|c|match &c.shape{
            egui::Shape::Text(t) if t.pos.y<26.=>Some((t.pos.x,t.pos.x+t.galley.size().x,t.galley.text().to_owned())),
            _=>None,
        }).collect();
        fila.sort_by(|a,b|a.0.total_cmp(&b.0));
        assert_eq!(fila.len(),8,"{fila:?}");
        for par in fila.windows(2){
            assert!(par[0].1<=par[1].0+0.5,"solape en la fila: {fila:?}");
        }
        assert!(fila.last().unwrap().1<=320.,"{fila:?}");
    }
    #[test]
    fn desktop_sequence_instruments_snapshot_is_bounded_and_validated(){
        assert!(snapshot(&[],[1,1]).is_none());
        assert!(snapshot(&[],[usize::MAX,2]).is_none());
        let px=vec![17;1920*1080*3];
        let (size,data)=snapshot(&px,[1920,1080]).unwrap();
        assert_eq!(size,[128,72]);assert_eq!(data.len(),128*72*3);
        assert!(data.iter().all(|&v|v==17));
    }
    #[test]
    fn desktop_sequence_instruments_real_scope_images_for_flat_signal(){
        let out=analyze(Stamp{epoch:2,frame:19},[8,4],&[128;8*4*3]);
        assert_eq!(out.samples,32);assert_eq!(out.stamp.frame,19);
        for (im,dim) in out.images.iter().zip([[256,64],[8,64],[24,64],[63,63],[8,4]]){
            assert_eq!(im.size,dim);assert_eq!(im.rgba.len(),dim[0]*dim[1]*4);
            assert!(im.rgba.chunks_exact(4).any(|px|px[3]>0));
        }
    }
}

// Explicit high-depth reference capture. Not the SDR proof, nor a resident
// swapchain readback: the packed output is the existing HDR compositor route.
const HDR_COLS:usize=64;
const HDR_ROWS:usize=64;
pub struct HdrReport{pub full_reduction:Option<(u64,f64)>,pub timing:Option<[Option<u64>;5]>,pub resident_draft:bool,pub revision:u64,pub digest:String,pub frame:u64,pub samples:usize,pub dims:[usize;2],pub max:f64,pub mean:f64,pub channel_max:[f64;3],pub above_100:usize,pub above_400:usize,pub above_1000:usize,grid:Vec<u16>,hist:[u32;HDR_ROWS],images:Option<[Image;4]>}
fn hdr_row(n:f64)->usize{((n.max(0.).ln_1p()/10000f64.ln_1p())*(HDR_ROWS-1)as f64).round().clamp(0.,(HDR_ROWS-1)as f64)as usize}
fn hdr_report(revision:u64,digest:String,frame:u64,dims:[usize;2],bytes:&[u8])->douno_studio::Result<HdrReport>{
 let [w,h]=dims;if w==0||h==0||w.checked_mul(h).and_then(|n|n.checked_mul(4))!=Some(bytes.len()){return Err("Invalid PQ10 instrument frame".into())}
 let lut:[f64;1024]=std::array::from_fn(|i|douno_linear_render::hdr::pq_decode(i as f64/1023.));
 let mut r=HdrReport{full_reduction:None,timing:None,resident_draft:false,revision,digest,frame,samples:0,dims,max:0.,mean:0.,channel_max:[0.;3],above_100:0,above_400:0,above_1000:0,grid:vec![0;HDR_COLS*HDR_ROWS],hist:[0;HDR_ROWS],images:None};
 let sx=w.div_ceil(MAX_W);let sy=h.div_ceil(MAX_H);
 let sw=w.div_ceil(sx);let sh=h.div_ceil(sy);let mut codes=Vec::with_capacity(sw*sh);
 for y in (0..h).step_by(sy){for x in (0..w).step_by(sx){
  let k=(y*w+x)*4;let p=u32::from_le_bytes(bytes[k..k+4].try_into()?);
  if p>>30!=3{return Err("Invalid PQ10 alpha tag".into())}
  let code:[usize;3]=std::array::from_fn(|c|((p>>(10*c))&1023)as usize);
  codes.push(code.map(|x|x as f32/1023.));
  let rgb=code.map(|c|lut[c]);
  for (dst,v) in r.channel_max.iter_mut().zip(rgb){*dst=dst.max(v);}
  let l=0.2627*rgb[0]+0.6780*rgb[1]+0.0593*rgb[2];
  r.max=r.max.max(l);r.mean+=l;r.samples+=1;
  r.above_100+=usize::from(l>100.);r.above_400+=usize::from(l>400.);r.above_1000+=usize::from(l>1000.);
  let row=hdr_row(l);let col=(x*HDR_COLS/w).min(HDR_COLS-1);r.grid[row*HDR_COLS+col]+=1;r.hist[row]+=1;
 }}
 r.mean/=r.samples as f64;
 r.images=Some(hdr_images(&r,fc::Signal{w:sw,h:sh,rgb:codes}));Ok(r)
}
pub fn capture_hdr(journal:std::path::PathBuf,revision:u64,digest:String,frame:u64,runner:&douno_studio::Runner)->douno_studio::Result<HdrReport>{
 let worker=douno_studio::preview::Session::new();
 worker.request_sequence(journal,revision,digest.clone(),frame,douno_studio::preview::Mode::HdrPq10);
 let started=Instant::now();
 loop{
  if let Err(e)=runner.check(){worker.clear();return Err(e)}
  if started.elapsed()>Duration::from_secs(120){worker.clear();return Err("HDR scope capture timed out".into())}
  if let Some(result)=worker.take(){let f=result?;
   if f.frame!=frame||f.mode!=douno_studio::preview::Mode::HdrPq10{return Err("HDR scope frame mismatch".into())}
   let report=hdr_report(revision,digest,frame,[f.width,f.height],&f.rgb);worker.clear();return report
  }
  std::thread::sleep(Duration::from_millis(15));
 }
}
fn hdr_images(r:&HdrReport,signal:fc::Signal)->[Image;4]{
 let mut wave=vec![0u8;HDR_COLS*HDR_ROWS*4];let peak=r.grid.iter().copied().max().unwrap_or(1).max(1)as f32;
 for (i,&n) in r.grid.iter().enumerate(){if n==0{continue}let x=i%HDR_COLS;let y=i/HDR_COLS;let strength=(n as f32/peak).sqrt();let k=((HDR_ROWS-1-y)*HDR_COLS+x)*4;wave[k..k+4].copy_from_slice(&[(40.*strength)as u8,(230.*strength)as u8,(145.*strength)as u8,255]);}
 let mut hist=vec![0u8;HDR_ROWS*HDR_ROWS*4];let peak=r.hist.iter().copied().max().unwrap_or(1).max(1);
 for(x,&v)in r.hist.iter().enumerate(){let height=((v as f64/peak as f64)*HDR_ROWS as f64).ceil()as usize;for y in HDR_ROWS-height..HDR_ROWS{let k=(y*HDR_ROWS+x)*4;hist[k..k+4].copy_from_slice(&[242,177,52,255]);}}
 let p=fc::Params{matrix:fc::Matrix::Bt2020Ncl,rows:64,vector_size:63,..Default::default()};
 let parade=fc::parade(&signal,fc::ParadeType::Rgb,&p);let w=signal.w;let mut joined=vec![0u8;w*3*p.rows*4];
 for(k,g)in parade.traces.iter().enumerate(){let mut col=[0.;3];col[k]=1.;let (_,_,rgba)=fc::paint::grids(&[(g,col)],fc::paint::waveform_reference(signal.h),1.);for y in 0..p.rows{joined[(y*w*3+k*w)*4..(y*w*3+(k+1)*w)*4].copy_from_slice(&rgba[y*w*4..(y+1)*w*4]);}}
 let v=fc::vectorscope_yuv(&signal,&p);
 [Image{size:[HDR_COLS,HDR_ROWS],rgba:wave},Image{size:[HDR_ROWS,HDR_ROWS],rgba:hist},Image{size:[w*3,p.rows],rgba:joined},fc::paint::vectorscope(&v,[0.35,0.9,0.65],1.,true).into()]
}
#[derive(Default)]
pub struct HdrDisplay{report:Option<HdrReport>,textures:Option<[egui::TextureHandle;4]>,mode:usize,resident_job:Option<mpsc::Receiver<douno_studio::Result<HdrReport>>>}
impl HdrDisplay{
 pub fn queue_resident(&mut self,ctx:&egui::Context,value:&serde_json::Value){self.queue_sample(ctx,value,&value["presented"]["scope_sample"],true);}
 pub fn queue_committed(&mut self,ctx:&egui::Context,value:&serde_json::Value){self.queue_sample(ctx,value,&value["scope_sample"],false);}
 fn queue_sample(&mut self,ctx:&egui::Context,value:&serde_json::Value,v:&serde_json::Value,draft:bool){
  if self.resident_job.is_some(){return}
  if v["ready"]!=true||v["draft"]!=draft{return}
  let (Some(rev),Some(digest),Some(frame),Some(words))=(value["revision"].as_u64(),value["document_sha256"].as_str(),v["frame"].as_u64(),v["words"].as_array())else{return};
  if v["width"]!=64||v["height"]!=36||v["readback_bytes"]!=10244||words.len()!=64*36{return}
  let (Some(bins),Some(pixels),Some(max))=(v["full_histogram"].as_array(),v["full_pixels"].as_u64(),v["full_max_nits"].as_f64())else{return};if bins.len()!=256||pixels==0||pixels>3840*2160||!max.is_finite()||!(0.0..=10001.).contains(&max){return}let mut hist=[0u32;64];for(i,b)in bins.iter().enumerate(){let Some(n)=b.as_u64().and_then(|n|u32::try_from(n).ok())else{return};let Some(sum)=hist[i/4].checked_add(n)else{return};hist[i/4]=sum;}if hist.iter().map(|n|u64::from(*n)).sum::<u64>()!=pixels{return}
  let mut raw=Vec::with_capacity(9216);for x in words{let Some(word)=x.as_u64().and_then(|n|u32::try_from(n).ok())else{return};raw.extend_from_slice(&word.to_le_bytes());}
  let timing=["compile_and_setup_us","issue_us","map_us","dispatch_gpu_ns","pipe_roundtrip_us"].map(|key|v[key].as_u64());
  let hash=digest.to_owned();let(tx,rx)=mpsc::channel();let ctx=ctx.clone();
  if std::thread::Builder::new().name("edit-resident-scope".into()).spawn(move||{let result=hdr_report(rev,hash,frame,[64,36],&raw).map(|mut r|{r.resident_draft=draft;r.timing=Some(timing);r.full_reduction=Some((pixels,max));if let Some(images)=&mut r.images{let peak=hist.iter().copied().max().unwrap_or(1).max(1);let mut rgba=vec![0u8;64*64*4];for(x,&n)in hist.iter().enumerate(){let h=(u64::from(n)*64).div_ceil(u64::from(peak))as usize;for y in 64-h..64{let k=(y*64+x)*4;rgba[k..k+4].copy_from_slice(&[242,177,52,255]);}}images[1]=Image{size:[64,64],rgba};}r});let _=tx.send(result);ctx.request_repaint();}).is_ok(){self.resident_job=Some(rx);}
 }
 pub fn poll_resident(&mut self,ctx:&egui::Context){match self.resident_job.as_ref().map(|r|r.try_recv()){Some(Ok(Ok(report)))=>{self.resident_job=None;self.install(ctx,report);},Some(Ok(Err(_)))|Some(Err(mpsc::TryRecvError::Disconnected))=>{self.resident_job=None;},_=>{}}}
 pub fn install(&mut self,ctx:&egui::Context,mut report:HdrReport){
  self.resident_job=None;
  if let Some(images)=report.images.take(){
   if let Some(t)=&mut self.textures{for (t,i) in t.iter_mut().zip(images){t.set(egui::ColorImage::from_rgba_premultiplied(i.size,&i.rgba),egui::TextureOptions::NEAREST);}}
   else{self.textures=Some(images.map(|i|ctx.load_texture("native-pq10-scope",egui::ColorImage::from_rgba_premultiplied(i.size,&i.rgba),egui::TextureOptions::NEAREST)));}
  }
  self.report=Some(report);
 }
 pub fn show(&mut self,ui:&mut Ui,revision:Option<(u64,&str)>,frame:u64,ready:bool,volver:&mut bool)->bool{
  // Misma superficie que los scopes SDR: una fila mínima y el
  // gráfico llenando el panel; cifras y coste en la ayuda del
  // gráfico, frescura en el punto de la esquina. Sin filas de
  // texto ni botón azul grande de análisis.
  let etiquetas=["Wave","Hist.","Parade","Vector","SDR"];
  let (fuente,aire)=fila_controles(ui,&etiquetas);
  let request=ui.horizontal(|ui|{
   ui.spacing_mut().item_spacing.x=aire;
   for (i,name) in [(0,"Wave"),(1,"Hist."),(2,"Parade"),(3,"Vector")]{
    if crate::desktop_components::pestana_texto(ui,self.mode==i,name,26.,fuente,false).clicked(){self.mode=i;}
   }
   ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
    ui.spacing_mut().item_spacing.x=aire;
    if crate::desktop_components::pestana_texto(ui,false,"SDR",26.,fuente,false)
     .on_hover_text("Scopes SDR").clicked(){*volver=false;}
    boton_refresco(ui,ready,"Analizar cuadro HDR (PQ10) con el montaje detenido").clicked()
   }).inner
  }).inner;
  let ancho=ui.available_width().max(80.);
  let disponible=disponible_grafico(ui);
  let nombre=["Waveform Y","Histograma Y","Parade PQ","Vector Cb/Cr"][self.mode];
  if let (Some(r),Some(t))=(&self.report,&self.textures){
   let fresh=!r.resident_draft&&revision==Some((r.revision,r.digest.as_str()))&&frame==r.frame;
   let coste=r.timing.map(|t|{
    let f=|v:Option<u64>|v.map_or("no disponible".to_owned(),|v|v.to_string());
    format!("\nCoste · compilación/configuración {} µs · emisión CPU {} µs · map/copia {} µs · dispatch GPU {} ns · IPC {} µs",f(t[0]),f(t[1]),f(t[2]),f(t[3]),f(t[4]))
   }).unwrap_or_default();
   let ayuda=format!(
    "PQ10 Rec.2020 · {} · no medición física de pantalla\nRev {} · cuadro {} · {}×{} · {} muestras{}\n{}Y muestra máximo {:.1} / promedio {:.1} nits · RGB máximo {:.1} / {:.1} / {:.1} nits\nMuestras >100 / >400 / >1000 nits: {} / {} / {} ({:.2} % / {:.2} % / {:.2} % de {})\n{}\nMuestreo espacial acotado; no calibración física.{}",
    if r.resident_draft{"superficie residente D3D11 · muestra de borrador anterior 64×36 · no cuadro comprometido"}else if r.timing.is_some(){"superficie residente D3D11 · muestra comprometida 64×36"}else{"captura del compositor de referencia · después del mapeo"},
    r.revision,r.frame,r.dims[0],r.dims[1],r.samples,if fresh{""}else{" · captura anterior"},
    r.full_reduction.map_or(String::new(),|(pixels,max)|format!("Y máximo GPU {max:.2} nits · {pixels} píxeles · histograma completo\n")),
    r.max,r.mean,r.channel_max[0],r.channel_max[1],r.channel_max[2],
    r.above_100,r.above_400,r.above_1000,
    r.above_100 as f64*100./r.samples.max(1) as f64,r.above_400 as f64*100./r.samples.max(1) as f64,r.above_1000 as f64*100./r.samples.max(1) as f64,r.samples,
    match self.mode{0=>"Y absoluta · eje vertical log(1+nits), 0–10,000 nits",1=>"Y absoluta · eje horizontal log(1+nits), 0–10,000 nits",2=>"R′G′B′ PQ · código normalizado, no eje lineal de nits",_=>"Cb/Cr derivado de R′G′B′ PQ BT.2020 NCL · no diagrama CIE de gamut"},
    coste);
   let h=alto_grafico(ancho,disponible,if self.mode==3{3}else{1});
   let (rect,response)=ui.allocate_exact_size(egui::vec2(ancho,h),egui::Sense::hover());
   let p=ui.painter();p.rect_filled(rect,4.,crate::desktop_ui::tokens::CANVAS);
   let plot=if self.mode==3{egui::Rect::from_center_size(rect.center(),egui::Vec2::splat(rect.width().min(rect.height())))}else{rect};
   p.image(t[self.mode].id(),plot,egui::Rect::from_min_max(egui::Pos2::ZERO,egui::pos2(1.,1.)),Color32::WHITE);
   rotulo_grafico(ui,rect,nombre,fresh);
   response.on_hover_text(ayuda);
  }else{
   let h=alto_grafico(ancho,disponible,4);
   let (rect,response)=ui.allocate_exact_size(egui::vec2(ancho,h),egui::Sense::hover());
   let p=ui.painter();p.rect_filled(rect,4.,crate::desktop_ui::tokens::CANVAS);
   for l in [0.25,0.5,0.75]{p.hline(rect.x_range(),rect.top()+rect.height()*l,egui::Stroke::new(1.,Color32::from_rgba_unmultiplied(245,245,237,20)));}
   p.text(rect.center(),egui::Align2::CENTER_CENTER,"Sin captura HDR",egui::FontId::proportional(12.5),crate::desktop_ui::tokens::MUTED);
   rotulo_grafico(ui,rect,nombre,false);
   response.on_hover_text("PQ10 Rec.2020 · referencia o muestra de superficie residente. No medición física de pantalla.\nSin captura HDR: analiza un cuadro con el montaje detenido (refresco).");
  }
  request
 }
}
#[test]fn desktop_sequence_hdr_instruments_decode_actual_pq10(){
 let code=(douno_linear_render::hdr::pq_encode(100.)*1023.).round()as u32;
 let word=(3u32<<30)|code|(code<<10)|(code<<20);let bytes=word.to_le_bytes().repeat(8);
 let r=hdr_report(7,"digest".into(),19,[4,2],&bytes).unwrap();
 let expected=douno_linear_render::hdr::pq_decode(code as f64/1023.);
 assert!((r.mean-expected).abs()<1e-8);assert_eq!(r.samples,8);assert_eq!(r.hist.iter().sum::<u32>(),8);assert_eq!(r.grid.iter().map(|n|u32::from(*n)).sum::<u32>(),8);
 let images=r.images.unwrap();assert_eq!(images[2].size,[12,64]);assert_eq!(images[3].size,[63,63]);
 assert!(hdr_report(0,String::new(),0,[1,1],&[0;4]).is_err());
}

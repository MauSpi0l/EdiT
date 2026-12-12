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
struct ResultSet { stamp:Stamp, samples:usize, images:[Image;4], elapsed:Duration }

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
    ResultSet{stamp,samples:w*h,images:[Image{size:[256,ROWS],rgba:pixels},luma.into(),Image{size:[w*3,ROWS],rgba:joined},vector.into()],elapsed:start.elapsed()}
}

#[derive(Default)]
pub struct Scopes {
    job:Option<mpsc::Receiver<ResultSet>>,
    textures:Option<[egui::TextureHandle;4]>,
    stamp:Option<Stamp>,
    samples:usize,
    mode:usize,
    error:Option<&'static str>,
    auto:bool,last_start:Option<Instant>,last_requested:Option<Stamp>,last_cost:Duration,
}

impl Scopes {
    fn poll(&mut self,ctx:&egui::Context) {
        match self.job.as_ref().map(|rx|rx.try_recv()) {
            Some(Ok(r))=>{
                self.job=None;self.stamp=Some(r.stamp);self.samples=r.samples;self.last_cost=r.elapsed;
                self.textures=Some(r.images.map(|i|ctx.load_texture("native-sdr-scope",egui::ColorImage::from_rgba_premultiplied(i.size,&i.rgba),egui::TextureOptions::NEAREST)));
                self.error=None;
            },
            Some(Err(mpsc::TryRecvError::Disconnected))=>{self.job=None;self.error=Some("Análisis de scopes detenido");},
            _=>{}
        }
    }

    pub fn show(&mut self,ui:&mut Ui,epoch:u64,shown:Option<u64>,current:u64,rgb:&[u8],dims:[usize;2],ready:bool) {
        self.poll(ui.ctx());
        ui.small("Scopes de la imagen SDR del visor · Rec.709 reconstruido · escala normalizada, no IRE calibrado ni nits");
        let stamp=shown.map(|frame|Stamp{epoch,frame});
        let can=ready&&shown==Some(current)&&self.job.is_none()&&!rgb.is_empty();
        ui.checkbox(&mut self.auto,"Refresco adaptativo (cuadros estables)");
        let interval=adaptive_interval(self.last_cost);
        let manual=crate::desktop_components::action(ui,can,"Analizar cuadro visible",true).clicked();
        let changed=stamp.is_some()&&stamp!=self.last_requested;
        let due=self.last_start.is_none_or(|t|t.elapsed()>=interval);
        if manual||(self.auto&&can&&changed&&due){
            if let (Some(stamp),Some((size,data)))=(stamp,snapshot(rgb,dims)){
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
        if self.auto{ui.small(format!("Intervalo mínimo {} ms · sin cola de cuadros",interval.as_millis()));}
        if self.job.is_some(){ui.small("Calculando captura…");}
        if let Some(error)=self.error {ui.label(error);}
        ui.horizontal_wrapped(|ui|{
            for (i,name) in ["Histograma","Luma","Parade RGB","Vector YUV"].iter().enumerate(){ui.selectable_value(&mut self.mode,i,*name);}
        });
        if let (Some(t),Some(s))=(&self.textures,self.stamp){
            let fresh=ready&&stamp==Some(s)&&shown==Some(current);
            ui.label(format!("Cuadro {} · {} muestras{}",s.frame,self.samples,if fresh{""}else{" · captura anterior"}));
            let tex=&t[self.mode];
            let width=ui.available_width().clamp(16.,440.);
            let h=if self.mode==3{width.min(180.)}else{100.};
            let size=if self.mode==3{egui::vec2(h,h)}else{egui::vec2(width,h)};
            let (rect,_)=ui.allocate_exact_size(size,egui::Sense::hover());
            ui.painter().rect_filled(rect,4.,Color32::from_rgb(9,11,15));
            ui.painter().image(tex.id(),rect,egui::Rect::from_min_max(egui::Pos2::ZERO,egui::pos2(1.,1.)),Color32::WHITE);
            if self.mode!=3{ui.small(if self.mode==0{"R / G / B · bins 0–255"}else{"Nivel normalizado 0–100 · posición horizontal"});}
        }else{ui.small("Sin captura de scopes. Analiza un cuadro preparado.");}
    }
}

fn adaptive_interval(cost:Duration)->Duration{cost.saturating_mul(8).clamp(Duration::from_millis(125),Duration::from_secs(2))}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]fn desktop_sequence_scope_adaptive_limits(){assert_eq!(adaptive_interval(Duration::ZERO),Duration::from_millis(125));assert_eq!(adaptive_interval(Duration::from_millis(50)),Duration::from_millis(400));assert_eq!(adaptive_interval(Duration::from_secs(3)),Duration::from_secs(2));}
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
        for (im,dim) in out.images.iter().zip([[256,64],[8,64],[24,64],[63,63]]){
            assert_eq!(im.size,dim);assert_eq!(im.rgba.len(),dim[0]*dim[1]*4);
            assert!(im.rgba.chunks_exact(4).any(|px|px[3]>0));
        }
    }
}

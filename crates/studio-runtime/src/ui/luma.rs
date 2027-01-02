//! Native LUMA presentation primitives. No webview, media writes or journal authority.
//! Catalog identity comes directly from the Rust compositor, not a parallel HTML index.
use eframe::egui::{self, Color32, RichText, Ui};
pub(crate) use crate::{desktop_components as components, desktop_shell as shell};
use douno_linear_render::{clip_fx, compositor::Pixel, dissolve};
const W:usize=64;
const H:usize=36;
pub fn transition_help(k:dissolve::Kind)->&'static str {
    use dissolve::Kind::*;
    match k {
        Dissolve=>"Mezcla gradualmente dos tomas. Útil para continuidad suave.",
        Wipe|Push|Slide=>"Desplaza o revela la toma siguiente mediante una dirección espacial.",
        LumaWipe=>"Revela la toma siguiente ordenada por la luminancia de la saliente: primero las sombras (o las luces, espejado).",
        Geodesic=>"Frente de revelado a velocidad propia constante desde el centro: acelera hacia los bordes (Corriente Geodésica).",
        Black=>"Pasa por negro para separar escenas.",
        Ink|Metaballs|Melt|Fog|Frost|Rain|Paper|Burn|Dust=>"Revela la siguiente toma con un patrón procedural. Ajusta diseño e intensidad.",
        Shatter|Drop|Hex|Strips=>"Divide la imagen en piezas y revela la toma siguiente.",
        Hole|Eclipse|Planet|Bokeh|Pane|Shock|Drum|Droste=>"Transformación óptica estilizada. Revisa el resultado sobre tus clips.",
        Morphing=>"Transforma la forma saliente en la entrante con malla y zonas de cambio.",
        Slit|Echo|Ramp|Flow=>"Utiliza información temporal o análisis de movimiento. Requiere previsualización con medios reales.",
    }
}
pub fn effect_help(k:clip_fx::Kind)->&'static str {
    use clip_fx::Kind::*;
    match k {
        Blur|Sharpen|Vignette|Grain=>"Control de detalle o textura. Ajusta mezcla e intensidad.",
        Bloom|Shadow|Outline|Flare|Rays|Leak|Neon=>"Modela luz, contornos o resplandor.",
        Mosaic|Mirror|Kaleido|Aberration|Tilt|Barrel|Wave|Heat|Displace|Swirl|Pinch|Glass=>"Transformación espacial de imagen; ajusta su intensidad y centro cuando corresponda.",
        Rain|Snow|Ash=>"Partículas procedurales animadas.",
        Mosh=>"Efecto temporal: necesita una fuente de vídeo real.",
        Glitch|Vhs|Crt=>"Estilización digital o analógica.",
        Oil|Watercolor|Comic|Sketch|Ascii=>"Estilización gráfica de la imagen.",
        Solid|Gradient|Bars=>"Generador de imagen. Ajusta color y mezcla.",
    }
}
fn scene(t:f32,alternate:bool)->Vec<Pixel>{
    (0..W*H).map(|i|{
        let x=(i%W) as f32/W as f32;let y=(i/W) as f32/H as f32;
        let cx=if alternate{0.68}else{0.3}+0.08*(t*std::f32::consts::TAU).sin();
        let d=(x-cx).hypot(y-0.48);
        let rgb=if d<0.19{if alternate{[0.75,0.22,0.05]}else{[0.15,0.65,0.9]}}
            else if alternate{[0.22+0.2*y,0.07+0.12*x,0.14]}else{[0.04,0.14+0.2*y,0.22+0.2*x]};
        Pixel::from_straight(rgb,1.)
    }).collect()
}
fn paint_sample(ui:&mut Ui,pixels:&[Pixel]){
    let rgb:Vec<u8>=pixels.iter().flat_map(|p|p.rgb.map(|v|(v.clamp(0.,1.).sqrt()*255.).round() as u8)).collect();
    let id=ui.id().with("luma-sample");
    let image=egui::ColorImage::from_rgb([W,H],&rgb);
    let mut texture=ui.ctx().data_mut(|d|d.get_temp::<egui::TextureHandle>(id))
        .unwrap_or_else(||ui.ctx().load_texture("luma-sample",image.clone(),egui::TextureOptions::LINEAR));
    texture.set(image,egui::TextureOptions::LINEAR);
    ui.ctx().data_mut(|d|d.insert_temp(id,texture.clone()));
    ui.image((texture.id(),egui::vec2(128.,72.)));
}
fn phase(ui:&Ui)->f32{
    if crate::desktop_ui::reduced_motion(){return 0.5;}
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(83));
    (ui.ctx().input(|i|i.time) as f32/2.).rem_euclid(1.)
}
pub fn transition_tile(ui:&mut Ui,k:dissolve::Kind,name:&str,selected:bool)->bool{
    let response=ui.add(egui::Button::new(name).selected(selected));
    let clicked=response.clicked();
    response.on_hover_ui(|ui|{
        ui.label(RichText::new(name).strong());ui.label(transition_help(k));
        let spec=dissolve::Spec{kind:k,duration:24,..Default::default()};
        let req=spec.requirements();
        if req.analysis||req.retime||req.neighbors!=[0;2]{ui.small("Muestra temporal: utiliza el visor de clips reales.");return;}
        let t=phase(ui);let a=scene(t,false);let b=scene(t,true);let mut out=a.clone();
        if dissolve::compose(spec,(t*23.).round() as u64,W,H,&a,&b,&mut out,&mut Default::default(),&||false).is_ok(){
            paint_sample(ui,&out);ui.small("Muestra sintética · compositor Rust");
        }
    });clicked
}
pub fn effect_tile(ui:&mut Ui,k:clip_fx::Kind,name:&str)->bool{
    let response=ui.button(name);let clicked=response.clicked();
    response.on_hover_ui(|ui|{
        ui.label(RichText::new(name).strong());ui.label(effect_help(k));
        if k==clip_fx::Kind::Mosh{ui.small("Requiere fuente real; no se simula.");return;}
        let t=phase(ui);let mut p=scene(t,false);
        let fx=clip_fx::Fx{kind:k,..Default::default()};
        if clip_fx::Scratch::default().apply(&[fx],&mut p,W,H,(t*24.) as u64,t,&||false).is_ok(){
            paint_sample(ui,&p);ui.small("Muestra sintética · compositor Rust");
        }
    });clicked
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Family { All, Detail, Light, Spatial, Atmosphere, Style, Generator, Temporal }
impl Family {
    const MENU:[(Self,&'static str);8]=[(Self::All,"Todos"),(Self::Detail,"Detalle"),(Self::Light,"Luz"),(Self::Spatial,"Óptica"),(Self::Atmosphere,"Atmósfera"),(Self::Style,"Estilo"),(Self::Generator,"Generadores"),(Self::Temporal,"Temporal")];
    fn of(k:clip_fx::Kind)->Self {
        use clip_fx::Kind::*;
        match k {
            Blur|Sharpen|Vignette|Grain=>Self::Detail,
            Bloom|Shadow|Outline|Flare|Rays|Leak|Neon=>Self::Light,
            Mosaic|Mirror|Kaleido|Aberration|Tilt|Barrel|Wave|Heat|Displace|Swirl|Pinch|Glass=>Self::Spatial,
            Rain|Snow|Ash=>Self::Atmosphere,
            Glitch|Vhs|Crt|Oil|Watercolor|Comic|Sketch|Ascii=>Self::Style,
            Solid|Gradient|Bars=>Self::Generator,
            Mosh=>Self::Temporal,
        }
    }
}
pub fn effect_library(ui:&mut Ui, enabled:bool,pinned:bool)->Option<clip_fx::Kind>{
    let mut chosen=None;
    let id=ui.id().with("luma-library-search");
    let mut search=ui.ctx().data(|d|d.get_temp::<String>(id)).unwrap_or_default();
    ui.add(egui::TextEdit::singleline(&mut search).hint_text("Buscar en efectos"));
    ui.ctx().data_mut(|d|d.insert_temp(id,search.clone()));
    let family_id=ui.id().with("luma-family");
    let mut family=ui.ctx().data(|d|d.get_temp::<Family>(family_id)).unwrap_or(Family::All);
    ui.horizontal_wrapped(|ui|{
        for (f,label) in Family::MENU {
            if ui.selectable_label(family==f,label).clicked(){family=f;}
        }
    });
    ui.ctx().data_mut(|d|d.insert_temp(family_id,family));
    ui.add_enabled_ui(enabled,|ui|{
        ui.horizontal_wrapped(|ui|{
            for &(kind,name) in clip_fx::MENU{
                if family!=Family::All&&Family::of(kind)!=family{continue;}
                if (kind==clip_fx::Kind::Mosh&&pinned)||!name.to_lowercase().contains(&search.to_lowercase()){continue;}
                if effect_tile(ui,kind,name){chosen=Some(kind);}
            }
        });
    });
    chosen
}
pub fn decision(ui:&mut Ui,label:&str,ready:bool,can_reject:bool)->(bool,bool){
    let mut keep=false;let mut reject=false;
    ui.horizontal_wrapped(|ui|{
        ui.label(RichText::new(label).strong().color(crate::desktop_ui::tokens::ACCENT_TEXT));
        keep=crate::desktop_components::action(ui,ready,"Sí, conservar",true).clicked();
        reject=ui.add_enabled(can_reject,egui::Button::new("No, deshacer")).clicked();
        if !ready{ui.colored_label(Color32::GRAY,"Mostrando el resultado…");}
    });(keep,reject)
}
#[test]fn catalogs_are_native(){
    assert_eq!(dissolve::MENU.len(),33);assert_eq!(clip_fx::MENU.len(),38);
    assert!(clip_fx::MENU.iter().all(|(k,_)|Family::of(*k)!=Family::All));
}

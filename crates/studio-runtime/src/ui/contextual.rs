//! Presentation-only classification of the real inspector sections.
//! No new command, editor state or transaction authority.
use eframe::egui::Ui;
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub enum Section{#[default] All,Edit,Color,Graphics,Mask,Motion}
impl Section{pub fn shows(self,section:Self)->bool{self==Self::All||self==section}}
pub fn tabs(ui:&mut Ui,section:&mut Section){
 ui.horizontal_wrapped(|ui|{ui.spacing_mut().item_spacing.x=1.;for (v,label) in [(Section::All,"Todo"),(Section::Edit,"Clip"),(Section::Color,"Color"),(Section::Graphics,"Gráficos"),(Section::Mask,"Máscara"),(Section::Motion,"Mover")]{ui.selectable_value(section,v,label);}});
}
pub fn group(ui:&mut Ui,tab:Section,section:Section,label:&str,body:impl FnOnce(&mut Ui)){
 if tab.shows(section){ui.collapsing(label,body);}
}
#[test]fn desktop_sequence_contextual_visibility(){for tab in [Section::Edit,Section::Color,Section::Graphics,Section::Mask,Section::Motion]{assert!(Section::All.shows(tab));assert!(tab.shows(tab));assert!(!tab.shows(Section::All));}assert!(!Section::Color.shows(Section::Motion));}

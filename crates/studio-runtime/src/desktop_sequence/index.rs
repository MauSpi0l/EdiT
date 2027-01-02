use super::*;
use studio::roles::{Label, Roles};
struct Row {
    frame: u64,
    kind: usize,
    id: String,
    track: String,
    label: String,
    search: String,
    role: String,
}
#[derive(Default)]
pub struct Index {
    hash: String,
    roles: Roles,
    rows: Vec<Row>,
    filtered: Vec<usize>,
    query: String,
    kind: usize,
    filter: String,
    draft: Option<(String, Label)>,
    marker: String,
    pub markers: std::collections::BTreeMap<u64, String>,
    drag: Option<String>,
    group: bool,
}
fn color([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}
fn edit(op: Edit) -> Action {
    Action::Edit { ops: vec![op] }
}
impl Index {
    pub fn refresh(&mut self, v: &View) -> Result<()> {
        if self.hash == v.status.document_sha256 {
            return Ok(());
        }
        let d = &v.document;
        self.roles = Roles::load(d)?;
        let records = studio::media_ingestion::list(d)?;
        self.rows.clear();
        self.draft = None;
        self.drag = None;
        for t in &d.sequence.tracks {
            for i in &t.items {
                let role = self.roles.id(&i.id, &t.role);
                let name = match &i.source {
                    Source::Composition(k) => {
                        d.sequence.compositions.get(k).map(|v| v.text.clone())
                    }
                    Source::Loop(k) | Source::Media(k) => d.sequence.assets.get(k).and_then(|a| {
                        PathBuf::from(records.get(k).map_or(&a.path, |m| &m.source_path))
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                    }),
                }
                .unwrap_or_default();
                let label = format!("{} · {} · {}", t.id, name, self.roles.path(role));
                self.rows.push(Row {
                    frame: i.timeline.start.ticks as u64,
                    kind: match t.role {
                        Role::Video => 1,
                        Role::Graphics => 2,
                        _ => 3,
                    },
                    id: i.id.clone(),
                    track: t.id.clone(),
                    search: format!("{} {}", label, i.id).to_lowercase(),
                    label,
                    role: role.into(),
                });
            }
        }
        self.markers=studio::roles::markers(d)?;
        self.markers.retain(|frame,_| *frame < d.sequence.frames as u64);
        for (&frame, label) in &self.markers {
                self.rows.push(Row {
                    frame,
                    kind: 4,
                    id: String::new(),
                    track: String::new(),
                    search: label.to_lowercase(),
                    label:label.clone(),
                    role: String::new(),
                });
        }
        self.hash = v.status.document_sha256.clone();
        self.filter_rows();
        Ok(())
    }
    fn filter_rows(&mut self) {
        let q = self.query.trim().to_lowercase();
        self.filtered = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                (self.kind == 0 || self.kind == r.kind)
                    && r.search.contains(&q)
                    && (self.filter.is_empty()
                        || self.roles.ancestors(&r.role).any(|p| p == self.filter))
            })
            .map(|(i, _)| i)
            .collect();
        self.filtered.sort_by_key(|&i| {
            let r = &self.rows[i];
            (self.group.then_some(&r.role), r.frame)
        });
    }
    pub fn tint(&self, id: &str, kind: &Role) -> Option<Color32> {
        let k = self.roles.id(id, kind);
        self.roles.labels.get(k).map(|v| {
            if self.roles.enabled(id, kind) {
                color(v.color)
            } else {
                Color32::DARK_GRAY
            }
        })
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        v: &View,
        frame: u64,
        selected: Option<&str>,
    ) -> (Option<Action>, Option<(u64, String, usize)>) {
        let mut op = None;
        let mut jump = None;
        ui.scope(|ui|{
 let mut changed=ui.add(egui::TextEdit::singleline(&mut self.query).hint_text("Buscar clip, rol o marcador")).changed();
 ui.horizontal_wrapped(|ui|{for (i,s) in ["Todo","Video","Gráficos","Audio","Marcas"].iter().enumerate(){changed|=ui.selectable_value(&mut self.kind,i,*s).changed();}});
 changed|=ui.checkbox(&mut self.group,"Agrupar por rol").changed();
 egui::ComboBox::from_id_salt("filter-role").selected_text(self.roles.labels.get(&self.filter).map_or("Todos los roles",|x|&x.name)).show_ui(ui,|ui| components::menu_acotado(ui, |ui| {
 changed|=ui.selectable_value(&mut self.filter,String::new(),"Todos los roles").changed();
 for k in self.roles.labels.keys(){changed|=ui.selectable_value(&mut self.filter,k.clone(),self.roles.path(k)).changed();}
 }));
 if changed{self.filter_rows()}
 let released=ui.input(|i|i.pointer.any_released());
 egui::ScrollArea::vertical().id_salt("index-rows").max_height(230.).show_rows(ui,23.,self.filtered.len(),|ui,range|{
 for &i in &self.filtered[range]{let row=&self.rows[i];
 let text=RichText::new(format!("{:06}   {}",row.frame,row.label)).color(self.roles.labels.get(&row.role).map_or(Color32::GOLD,|x|color(x.color)));
 let resp=ui.add_sized([ui.available_width(),23.],egui::Label::new(text).truncate().sense(egui::Sense::click_and_drag()));
 if resp.clicked(){jump=Some((row.frame,row.id.clone(),row.kind));if row.kind==4{self.marker=row.label.clone();}}
 if row.kind==1&&resp.drag_started(){self.drag=Some(row.id.clone())}
 if released&&resp.contains_pointer()&&row.kind==1{if let Some(id)=&self.drag{if let Some(t)=v.document.sequence.tracks.iter().find(|t|t.id==row.track){
 if let (Some(a),Some(b))=(t.items.iter().position(|x|x.id==*id),t.items.iter().position(|x|x.id==row.id)){
 if a!=b&&a.abs_diff(b)<128{let ids:Vec<_>=t.items[a.min(b)..=a.max(b)].iter().map(|x|x.id.clone()).collect();let mut order=ids.clone();if a<b{order.rotate_left(1)}else{order.rotate_right(1)}
 op=Some(edit(Edit::PermuteVideo{track:t.id.clone(),ids,order}));}
 }
 }}}
 }
 });
 if released{self.drag=None}
 ui.small("Arrastra video sobre otro clip de la misma pista. Se mueve también respecto a filas filtradas.");
 ui.horizontal(|ui|{ui.add(egui::TextEdit::singleline(&mut self.marker).desired_width(110.).hint_text("Marcador"));if ui.button("+").clicked(){op=Some(edit(Edit::IndexMarker{frame,text:Some(self.marker.clone())}))}if ui.button("−").clicked(){op=Some(edit(Edit::IndexMarker{frame,text:None}))}});
 ui.collapsing("Editar roles · afecta reproducción y entrega",|ui|{
 for (k,label) in &self.roles.labels{
 ui.push_id(k,|ui|{ui.horizontal_wrapped(|ui|{
 let mut l=label.clone();if ui.checkbox(&mut l.enabled,"").changed(){op=Some(edit(Edit::DefineRole{id:k.clone(),label:l}))}
 if ui.button(RichText::new(self.roles.path(k)).color(color(label.color))).clicked(){self.draft=Some((k.clone(),label.clone()))}
 if ui.small_button("+ hijo").clicked(){self.draft=Some((format!("r{}-{}",v.status.revision,self.roles.labels.len()),Label{name:"Nuevo rol".into(),color:label.color,parent:Some(k.clone()),enabled:true}))}
 if let Some(id)=selected{if ui.small_button("Asignar").clicked(){op=Some(edit(Edit::AssignRole{id:id.into(),role:k.clone()}))}}
 });});
 }
 if let Some((k,l))=&mut self.draft{ui.text_edit_singleline(&mut l.name);ui.color_edit_button_srgb(&mut l.color);if ui.button("Guardar rol").clicked(){op=Some(edit(Edit::DefineRole{id:k.clone(),label:l.clone()}))}}
 });
 });
        (op, jump)
    }
}
impl Index {
    pub fn stem(&self, ui: &mut egui::Ui, stem: &mut Option<String>) {
        egui::ComboBox::from_id_salt("stem-role")
            .selected_text(
                stem.as_ref()
                    .and_then(|k| self.roles.labels.get(k))
                    .map_or("WAV · mezcla completa", |r| &r.name),
            )
            .show_ui(ui, |ui| components::menu_acotado(ui, |ui| {
                ui.selectable_value(stem, None, "WAV · mezcla completa");
                for k in self.roles.labels.keys() {
                    if self
                        .rows
                        .iter()
                        .any(|r| r.kind == 3 && self.roles.ancestors(&r.role).any(|p| p == k))
                    {
                        ui.selectable_value(stem, Some(k.clone()), self.roles.path(k));
                    }
                }
            }));
    }
}

impl Index {
    pub(super) fn audio_bus(&self,ui:&mut egui::Ui,id:&str)->Option<String>{
        let current=self.roles.bus(id,&Role::Dialogue);
        let mut next=None;
        ui.horizontal_wrapped(|ui|{
            for (key,name) in [("dialogue","Diálogo"),("music","Música"),("effects","Efectos")]{
                if ui.selectable_label(key==current,name).on_hover_text("Enviar este clip al bus y guardar el rol en la secuencia").clicked() && key!=current{
                    next=Some(key.into());
                }
            }
        });
        next
    }
}

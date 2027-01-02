//! PR-004: transactional authoring of the schema-2 document. No media mutation.
//! Rendering edited v2 remains deliberately unsupported by the Compatible adapter.
use super::{err, key, migration, parent, save_new, Result};
use douno_core::project_v2::{Role, Source, Track};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, fs, io::Write, path::{Path, PathBuf}};

mod splice;
mod assembly;
mod ranges;
mod structure;
pub use splice::Splice;
/// Eventos por segmento entre checkpoints. Al llegar aquí, el
/// siguiente commit escribe un checkpoint (documento actual +
/// pilas undo/redo + recibos archivados) y retira los eventos del
/// segmento: el journal ya no se llena ni congela la edición, la
/// revisión sigue contando y deshacer cruza el checkpoint.
const MAX_EVENTS: usize = 256;
const CHECKPOINT_AT: usize = 192;
const MAX_CHECKPOINT: u64 = 48 * 1024 * 1024;
/// Ventana de idempotencia archivada (recibos tras el checkpoint).
const MAX_ARCHIVED: usize = 1024;
const MAX_OPS: usize = 64;
const MAX_DOCUMENT: u64 = 2 * 1024 * 1024;
const MAX_HISTORY: usize = 32 * 1024 * 1024;
// Una propuesta aprobada (estilo con LUT 17³, corrientes con cues) no cabe
// en 64 KiB; los presupuestos siguen acotados y los journals previos se
// leen igual (solo se admiten registros mayores, nunca se reinterpretan).
const MAX_RECORD: u64 = 1024 * 1024;
const MAX_REQUEST: u64 = 256 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    SetTransition{a:String,b:String,spec:Option<douno_linear_render::dissolve::Spec>,#[serde(default,skip_serializing_if="Option::is_none")]morph:Option<Box<douno_linear_render::morphing::Morph>>},
    IndexMarker{frame:u64,text:Option<String>},
    DefineRole{id:String,label:crate::roles::Label}, AssignRole{id:String,role:String},
    Assembly { prefix:String, cuts:Vec<i64>, remove:Vec<[i64;2]> },
    Splice { plan: Splice },
    /// Varios splices en una sola transacción (ripple/overwrite
    /// multi-segmento): se aplican en orden, con `at` estrictamente
    /// creciente y la misma política sync; puede seguirle solo
    /// `SetTransition` entre los segmentos colocados.
    SpliceBatch { plans: Vec<Splice> },
    SetSequenceRate { num:u32, den:u32, #[serde(default)] floor_boundaries:bool },
    RegisterMedia { media: super::media_ingestion::Record },
    ReplaceWithDerivative { id:String, media:super::media_ingestion::Record },
    InsertAudio { id:String, asset:String, track:String, start_frame:i64, frames:i64, source_start:i64 },
    RemoveAudio { id:String },
    AddVideoTrack { id: String },
    AddDialogueTrack { id: String },
    ReorderVideoTrack { id: String, position: usize },
    MoveDialogueTrack { video_id: String, track: String },
    InsertMedia { id: String, asset: String, video_track: String, dialogue_track: Option<String>, start_frame: i64, frames: i64, source_start: i64 },
    RemoveMedia { id: String },
    SetProjectivePlacement { id:String, source_sha256:String, source_start:i64, reference_id:String, reference_sha256:String, reference_start:i64, track_id:u64, evidence_sha256:String, quad:douno_linear_render::projective_placement::TemporalQuad },
    CreateTitle { id:String,owner:String,text:String,start_frame:i64,frames:i64,font_sha256:String },
    MoveTitle { id:String,start_frame:i64,frames:i64 },
    DeleteTitle { id:String },
    SetTitleStyle { id:String,style:super::typography::kinetic::Style },
    RemoveTitleStyle { id:String },
    SetTitleText { id:String,text:String,template:String },
    SetGraphicMatte { id:String, reference_id:String, source_sha256:String, source_start:i64,first:u64, evidence_sha256:String, mask:douno_linear_render::raster_mask::TemporalMask, inside:bool },
    RemoveGraphicMatte { id:String },
    SetTemporalMask { id:String, source_sha256:String, source_start:i64, track_id:u64, association:String, evidence_sha256:String, mask:douno_linear_render::raster_mask::TemporalMask },
    SetCameraGroup { group:super::timeline_color::CameraGroup },
    RemoveCameraGroup { id:String },
    SetFilmFinish { finish:super::timeline_color::FilmFinish },
    SetSceneProgram { program:Option<serde_json::Value> },
    /// Grafo nodal de color (serial/paralelo/capa) de la secuencia.
    SetNodalColor { grafo:Option<serde_json::Value> },
    /// Pipeline de color (trim HDR→SDR, reducción temporal+bilateral,
    /// ACES/OCIO ΔE2000, precisión FP16/FP32) de la secuencia.
    SetColorPipeline { pipeline:Option<serde_json::Value> },
    /// Mezcla de escritorio (`sequence_audio::Mix` canónico) en el
    /// documento: undo/redo exacto, preview/export la leen del
    /// journal. `None` (o la de defecto) retira el registro.
    SetMix { mezcla:Option<serde_json::Value> },
    /// Cues de subtítulos del panel (cuadros + desfase) en el
    /// documento: undo/redo exacto y pista `mov_text` en el MP4.
    /// `None` (o vacío) retira el registro.
    SetSubtitleCues { cues:Option<serde_json::Value> },
    /// Param ECAP del proyecto (`domain|target|name`, misma clave y
    /// semántica que el puente v1: intención/memoria/evaluación/…):
    /// `value` num|str|bool|[nums], `None`/null borra. Undo exacto;
    /// una variable protegida (intent.set prot) abstiene en apply.
    SetParam { domain:String, target:String, name:String, value:Option<serde_json::Value> },
    /// Candidatos medidos del montaje semántico declarados en el
    /// documento (sin timeline paralelo: la secuencia manda).
    SetCandidatosMontaje { candidatos:serde_json::Value },
    /// Evento del historial de ramas de montaje
    /// (`RamaMontaje`/`HistorialTimeline`): entra por el journal,
    /// undo/redo exacto del documento lo revierte/restaura.
    EventoRamaMontaje { evento:serde_json::Value },
    SetTimelineColor { adjustment:super::timeline_color::Adjustment },
    RemoveTimelineColor { id:String },
    MoveTimelineColor { id:String, position:usize },
    DuplicateTimelineColor { id:String, new_id:String },
    /// Versiones de grade: guardar foto de la pila, activarla o
    /// borrarla (journal, undo exacto).
    SaveColorVersion { id:String, name:String },
    ActivateColorVersion { id:String },
    RemoveColorVersion { id:String },
    SetPrimitive { registro:super::primitivas::Registro },
    /// Aplica de verdad un plan aprobado de estilo/corrientes (cortes +
    /// LUT/grade + ganancia de mezcla) en una sola transacción; si no
    /// califica, abstención sin publicar nada parcial.
    ApplyPrimitivePlan { registro:super::primitivas::Registro },
    RemovePrimitive { id:String },
    MovePrimitive { id:String, position:usize },
    DuplicatePrimitive { id:String, new_id:String },
    SetPrimitiveEnabled { id:String, enabled:bool },
    SetColorProgram { id:String, source_sha256:String, program:douno_linear_render::color_program::Program },
    SetMotion { id:String, source_sha256:String, motion:super::timeline_effects::Motion },
    SetContourMask { id:String, source_sha256:String, loops_ppm:Vec<Vec<[u32;2]>> },
    SetRasterMask { id:String, source_sha256:String, width:usize, height:usize, runs_hex:String },
    SetRotoMask { id:String, source_sha256:String, points_ppm:Vec<[u32;2]>, feather_ppm:u32 },
    MoveVideo { id: String, track: String, start_frame: i64 },
    SetLocked { id: String, locked: bool },
    TrimVideo { id: String, start_frame: i64, end_frame: i64 },
    SplitVideo { id: String, at_frame: i64, new_id: String },
    SlipVideo { id: String, delta_frames: i64 },
    RollVideo { left: String, right: String, delta_frames: i64 },
    SlideVideo { id: String, delta_frames: i64 },
    RippleVideo { id: String, delta_frames: i64 },
    RippleStartVideo { id: String, delta_frames: i64 },
    ReplaceVideo { id:String, asset:String, source_start:i64 },
    SetTrackLocked { track:String, locked:bool },
    RippleRange { prefix:String, start:i64, end:i64, tracks:Vec<String> },
    CompactTrack { track:String },
    CreateSubclip { id:String, asset:String, name:String, source_in:i64, source_out:i64 },
    RemoveSubclip { id:String },
    DuplicateSequence { id:String },
    ActivateSequence { id:String },
    PermuteVideo { track:String, ids:Vec<String>, order:Vec<String> },
    StackVideo { id:String, new_track:String },
    CameraCuts { prefix:String, start:i64, end:i64, angles:Vec<String>, cuts:Vec<super::organization::CameraCut> },
    ChangeCamera { id:String, angle:String },
    SetPrimaryStoryline { track:Option<String> },
    PositionVideo { id:String, track:String, start_frame:i64, prefix:String },
    SetConnection { child:String, parent:Option<String>, offset:i64 },
    MoveVideoPolicy { id:String, track:String, start_frame:i64, policy:super::editorial_tools::Policy, sync:Vec<String>, prefix:String },
    /// Lift de rango multipista (`ed.lift`): quita [start,end) en las
    /// pistas nombradas dejando hueco; parte clips en los bordes
    /// (derecha con id `{prefix}:v:{n}`), diálogo enlazado y títulos
    /// del clip siguen al clip. Extract es `RippleRange` (cierra).
    LiftRange { prefix:String, start:i64, end:i64, tracks:Vec<String> },
    /// Duplicar clip (`ed.dup`) en destino libre: copia vídeo +
    /// diálogo enlazado (`a:{new_id}`) + títulos propios y efectos
    /// color/motion/roto/título re-ligados al nuevo id; la copia
    /// nace desbloqueada. Matte/projective abstienen nombrados.
    DuplicateVideo { id:String, new_id:String, track:String, start_frame:i64 },
    /// Quitar pista con sus clips (`ed.trk-`): títulos propios se van
    /// con su clip, el compañero enlazado superviviente se desenlaza
    /// (declarado), bloqueados/storyline/conexiones abstienen.
    RemoveTrack { track:String },
    /// Renombrar pista (`ed.rename`): nombre visible en el documento
    /// (`Track.name`), identidad `id` intacta; `None` lo retira.
    RenameTrack { track:String, name:Option<String> },
    /// Selección/playhead compartidos (`ed.sel`): params
    /// `proyecto|proyecto|selection|playhead` journalados (misma
    /// clave que el puente), leídos en status/percepción.
    SetSelection { #[serde(default)] selection:Option<String>, #[serde(default)] clear_selection:bool, #[serde(default)] playhead:Option<i64> },
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action { Edit { ops: Vec<Edit> }, Undo, Redo }
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Request { pub expected_revision: u64, pub request_id: String, pub change: Action }
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub revision: u64,
    pub request_id: String,
    pub previous_sha256: String,
    pub document_sha256: String,
    pub affected_items: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Event { request: Request, receipt: Receipt, event_sha256: String }
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Baseline { document: migration::Document, sha256: String }
/// Recibo archivado en el checkpoint: repetir el mismo request_id
/// con la misma petición devuelve el recibo original aunque el
/// evento ya no esté en disco.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Archived { request_sha256: String, receipt: Receipt }
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Checkpoint {
    revision: u64,
    previous_sha256: String,
    current: migration::Document,
    undo: Vec<migration::Document>,
    redo: Vec<migration::Document>,
    /// Tamaños serializados cubiertos por el digest: replay no
    /// re-serializa cada documento histórico para medirlo.
    current_bytes: usize,
    undo_bytes: Vec<usize>,
    redo_bytes: Vec<usize>,
    archived: Vec<Archived>,
    sha256: String,
}
impl Checkpoint {
    fn digest(&self) -> Result<String> {
        key(&(
            self.revision,
            &self.previous_sha256,
            &self.current,
            &self.undo,
            &self.redo,
            self.current_bytes,
            &self.undo_bytes,
            &self.redo_bytes,
            &self.archived,
        ))
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct Status { pub revision: u64, pub document_sha256: String, pub undo_depth: usize, pub redo_depth: usize, pub compatible_projection: bool }

fn valid_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_: .".contains(&b))
}
fn bytes_limited(path: &Path, limit: u64) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut data = Vec::new();
    fs::File::open(path)?.take(limit + 1).read_to_end(&mut data)?;
    if data.len() as u64 > limit { return Err(err("Journal record exceeds budget")); }
    Ok(data)
}
fn read_limited<T: serde::de::DeserializeOwned>(path: &Path, limit: u64) -> Result<T> {
    Ok(serde_json::from_slice(&bytes_limited(path,limit)?)?)
}
pub fn read_request(path: &Path) -> Result<Request> { read_limited(path, MAX_REQUEST) }
fn bounded_write(path: &Path, value: &impl Serialize, limit: u64) -> Result<()> {
    if serde_json::to_vec_pretty(value)?.len() as u64 > limit { return Err(err("Serialized record exceeds journal budget")); }
    save_new(path,value)
}
fn locate(d: &migration::Document, id: &str) -> Result<(usize, usize)> {
    d.sequence.tracks.iter().enumerate().find_map(|(t, track)| {
        if track.role != Role::Video { return None; }
        track.items.iter().position(|i| i.id == id).map(|i| (t,i))
    }).ok_or_else(|| err(format!("Unknown video item: {id}")))
}
fn locate_graphic(d:&migration::Document,id:&str)->Result<(usize,usize)>{d.sequence.tracks.iter().enumerate().filter(|(_,t)|t.role==Role::Graphics).find_map(|(t,track)|track.items.iter().position(|i|i.id==id).map(|i|(t,i))).ok_or_else(||err(format!("Unknown graphic item: {id}")))}
fn related(d: &migration::Document, id: &str) -> Result<HashSet<String>> {
    let (t, i) = locate(d,id)?;
    let group = &d.sequence.tracks[t].items[i].linked_group;
    let mut ids = HashSet::from([id.to_string()]);
    for track in &d.sequence.tracks { for item in &track.items {
        let linked = group.is_some() && &item.linked_group == group;
        let owned = match &item.source { Source::Composition(c) => d.sequence.compositions.get(c).is_some_and(|v| v.owner == id), _ => false };
        if linked || owned { ids.insert(item.id.clone()); }
    }}
    Ok(ids)
}
/// Apply on an isolated copy. Validate only the final geometry, so a batch may swap positions.
pub fn apply(document: &migration::Document, ops: &[Edit]) -> Result<migration::Document> {
    if ops.is_empty() || ops.len() > MAX_OPS { return Err(err("Transaction must contain 1–64 operations")); }
    if ops.len() != 1 && ops.iter().any(|o| matches!(o, Edit::SetLocked { .. }|Edit::SetTrackLocked{..}|Edit::SetRotoMask{..}|Edit::SetRasterMask{..}|Edit::SetContourMask{..})) { return Err(err("Lock/unlock must be its own transaction")); }
    let splice_batch_transitions=matches!(ops.first(),Some(Edit::SpliceBatch{..}))
        && ops[1..].iter().all(|op|matches!(op,Edit::SetTransition{..}));
    if ops.len()!=1 && !splice_batch_transitions && !super::editorial::parallel_cut(ops) && ops.iter().any(|op|matches!(op,Edit::Assembly{..}|Edit::Splice{..}|Edit::SpliceBatch{..}|Edit::SetSequenceRate{..}|Edit::SplitVideo{..}|Edit::SlipVideo{..}|Edit::RollVideo{..}|Edit::SlideVideo{..}|Edit::RippleVideo{..}|Edit::RippleStartVideo{..}|Edit::ReplaceVideo{..}|Edit::ReplaceWithDerivative{..}|Edit::RippleRange{..}|Edit::CompactTrack{..}|Edit::MoveVideoPolicy{..}|Edit::ActivateSequence{..}|Edit::DuplicateSequence{..}|Edit::PermuteVideo{..}|Edit::StackVideo{..}|Edit::CameraCuts{..}|Edit::ChangeCamera{..}|Edit::SetPrimaryStoryline{..}|Edit::SetConnection{..}|Edit::PositionVideo{..}|Edit::ApplyPrimitivePlan{..}|Edit::LiftRange{..}|Edit::DuplicateVideo{..}|Edit::RemoveTrack{..})){return Err(err("Advanced trim must be its own transaction"))}
    document.check_edit()?;
    // Protegidos ECAP en TODA ruta nativa (como el puente): un lote
    // que toca una variable protegida abstiene entero, sin revisión.
    // Cambiar la propia lista (intent|proyecto|protegidos) es la
    // única excepción, vía intent.set.
    if ops.iter().any(|o| matches!(o, Edit::SetParam{..}|Edit::SetSelection{..})) {
        let params = super::params_ecap::params(document)?;
        for op in ops {
            let claves: Vec<(&str,&str,&str)> = match op {
                Edit::SetParam{domain,target,name,..} => vec![(domain,target,name)],
                Edit::SetSelection{selection,clear_selection,playhead} => {
                    let mut v = vec![];
                    if selection.is_some() || *clear_selection { v.push(("proyecto","proyecto","selection")); }
                    if playhead.is_some() { v.push(("proyecto","proyecto","playhead")); }
                    v
                }
                _ => vec![],
            };
            for (domain,target,name) in claves {
                if douno_core::ecap::toca_protegida(&params, domain, target, name) {
                    return Err(err(format!("abstención declarada: {domain}|{target}|{name} está protegida (intent.set prot)")));
                }
            }
        }
    }
    let mut d = document.clone();
    for op in ops {mutate(&mut d,op)?;}
    crate::roles::reconcile(&mut d,ops)?;
    let switching=matches!(ops,[Edit::ActivateSequence{..}]);
    if !switching{structure::reconcile_connections(document,&mut d,ops)?;}
    for t in &mut d.sequence.tracks { t.items.sort_by_key(|i| i.timeline.start.ticks); }
    // Reject any move that changes exact source-sample duration at fractional rates.
    // A future resampling/retime command must handle that explicitly.
    if d.native_start() {
        // Simple trims, lifts and moves in a new project follow the last occupied frame.
        let end=d.sequence.tracks.iter().flat_map(|t| &t.items)
            .map(|i|i.timeline.end_exclusive.ticks).max().unwrap_or(1);
        super::timebase::Clock::new(d.sequence.profile.fps)?.check_duration(end.try_into()?)?;
        d.sequence.frames=end;
        d.sequence.samples=d.sequence.profile.checked_samples_at(end.try_into()?)?;
    }
    d.check_edit()?;
    crate::transitions::plan(&d)?;
    if !switching{ranges::validate_locks(document,&d)?;}
    super::organization::validate_active(&d)?;
    super::primitivas::validate_all(&d)?;
    super::mezcla_cues::validar_documento(&d)?;
    super::params_ecap::validar_documento(&d)?;
    super::timeline_color::read(&d)?;super::timeline_color::scene(&d)?;super::timeline_color::nodal(&d)?;super::timeline_color::pipeline(&d)?;validar_montaje(&d)?;super::timeline_color::film(&d)?;super::timeline_color::apply_cameras(&d,&mut douno_linear_render::compositor::Style::default())?;
    for fx in d.effects.values().filter(|e|e.domain=="title_style_v1"){let op:Edit=serde_json::from_value(fx.parameters.clone())?;let Edit::SetTitleStyle{id,style}=op else{return Err(err("Invalid title style"))};title_style_binding(&d,&id,&style)?;}
    for fx in d.effects.values().filter(|e|e.domain=="graphic_matte_v1"){let op:Edit=serde_json::from_value(fx.parameters.clone())?;graphic_matte_binding(&d,&op)?;}
    for fx in d.effects.values().filter(|e|e.domain=="projective_placement_v1"){let op:Edit=serde_json::from_value(fx.parameters.clone())?;projective_binding(&d,&op)?;}
    if &d == document { return Err(err("No change")); }
    Ok(d)
}
fn advanced_rate(d:&migration::Document)->Result<()> {
    super::timebase::Clock::new(d.sequence.profile.fps)?;
    Ok(())
}
pub(crate) fn mask_roto(points:&[[u32;2]],feather:u32)->Result<douno_linear_render::vfx::Roto>{
 if !(3..=64).contains(&points.len())||feather>250000||points.iter().flatten().any(|v|*v>1000000){return Err(err("Invalid mask coordinate budget"))}
 let p:Vec<_>=points.iter().map(|v|v.map(|x|x as f32/1000000.)).collect();
 if !douno_linear_render::tracking::polygon_valid(&p){return Err(err("Invalid source-space polygon topology"))}
 Ok(douno_linear_render::vfx::Roto{keys:vec![douno_linear_render::vfx::RotoKey{frame:0,points:p}],feather:feather as f32/1000000.,invert:false})
}
/// Full-span paired clip binding. Reference must remain untransformed and
/// below the overlay. A later edit invalidating the binding is rejected.
pub(crate) fn projective_binding(d:&migration::Document,op:&Edit)->Result<()>{
 let Edit::SetProjectivePlacement{id,source_sha256,source_start,reference_id,reference_sha256,reference_start,track_id,evidence_sha256,quad}=op else{return Err(err("Expected projective placement"))};
 let(t,i)=locate(d,id)?;let(rt,ri)=locate(d,reference_id)?;let item=&d.sequence.tracks[t].items[i];let reference=&d.sequence.tracks[rt].items[ri];
 if t<=rt||id==reference_id||!matches!(&item.source,Source::Media(s) if s==source_sha256)||!matches!(&reference.source,Source::Media(s) if s==reference_sha256)||item.source_range.start.ticks!=*source_start||reference.source_range.start.ticks!=*reference_start||item.timeline.start.ticks!=reference.timeline.start.ticks||item.timeline.end_exclusive.ticks!=reference.timeline.end_exclusive.ticks||!reference.effects.is_empty()||item.effects.iter().any(|x|x!=&format!("projective:{id}"))||*track_id==0||evidence_sha256.len()!=64||!evidence_sha256.bytes().all(|x|x.is_ascii_digit()||(b'a'..=b'f').contains(&x))||!quad.valid()||quad.frames.len()as i64!=item.timeline.end_exclusive.ticks-item.timeline.start.ticks{return Err(err("Invalid paired projective clip binding or geometry"))}Ok(())
}
const CANDIDATOS_KEY:&str="_edit_candidatos_montaje_v1";
const RAMAS_KEY:&str="_edit_ramas_montaje_v1";
/// Candidatos medidos declarados en el documento.
pub fn candidatos_montaje(d:&migration::Document)->Result<std::collections::BTreeMap<u64,douno_estabilidad::timeline_semantico::Candidato>>{
    match d.settings.get(CANDIDATOS_KEY){
        Some(v)=>douno_estabilidad::timeline_semantico::candidatos_desde_json(v).map_err(|e|err(e.0)),
        None=>Ok(Default::default()),
    }
}
/// Historial de ramas de montaje del documento (vacío si no hay).
pub fn historial_ramas(d:&migration::Document)->Result<douno_estabilidad::timeline_semantico::HistorialTimeline>{
    match d.settings.get(RAMAS_KEY){
        Some(v)=>douno_estabilidad::timeline_semantico::HistorialTimeline::desde_json(v).map_err(|e|err(e.0)),
        None=>Ok(douno_estabilidad::timeline_semantico::HistorialTimeline::nuevo()),
    }
}
/// Vínculo con el documento: cada candidato y cada clip de rama
/// declara una pista existente de la secuencia y cada rama valida
/// contra los candidatos declarados. La secuencia sigue siendo la
/// única timeline; seleccionar una rama no la muta en silencio.
fn validar_montaje(d:&migration::Document)->Result<()>{
    let candidatos=candidatos_montaje(d)?;
    let pistas=d.sequence.tracks.len();
    for c in candidatos.values(){
        if c.pista as usize>=pistas{return Err(err(format!("Candidato {} declara pista {} inexistente en la secuencia",c.id,c.pista)))}
    }
    let historial=historial_ramas(d)?;
    for rama in historial.estado().ramas.values(){
        rama.validar(&candidatos).map_err(|e|err(e.0))?;
        for clip in &rama.clips{
            if clip.pista as usize>=pistas{return Err(err(format!("Rama {} declara pista {} inexistente en la secuencia",rama.id,clip.pista)))}
        }
    }
    Ok(())
}
fn set_candidatos_montaje(d:&mut migration::Document,v:&serde_json::Value)->Result<()>{
    let candidatos=douno_estabilidad::timeline_semantico::candidatos_desde_json(v).map_err(|e|err(e.0))?;
    let s=d.settings.as_object_mut().ok_or("Invalid settings")?;
    if candidatos.is_empty(){s.remove(CANDIDATOS_KEY);}else{s.insert(CANDIDATOS_KEY.into(),douno_estabilidad::timeline_semantico::candidatos_a_json(&candidatos));}
    validar_montaje(d)
}
fn aplicar_evento_rama(d:&mut migration::Document,v:&serde_json::Value)->Result<()>{
    let evento=douno_estabilidad::timeline_semantico::EventoTimeline::desde_json(v).map_err(|e|err(e.0))?;
    let mut historial=historial_ramas(d)?;
    historial.anexar(evento).map_err(|e|err(e.0))?;
    let s=d.settings.as_object_mut().ok_or("Invalid settings")?;
    s.insert(RAMAS_KEY.into(),historial.a_json());
    validar_montaje(d)
}
fn mutate(d:&mut migration::Document,op:&Edit)->Result<()> {
    match op {
            Edit::SetSequenceRate{num,den,floor_boundaries}=>{if super::timeline_color::scene(d)?.is_some()||!super::timeline_color::read(d)?.is_empty(){return Err(err("Remove timeline color intervals before changing sequence rate"))}super::timebase::change(d,*num,*den,*floor_boundaries)?;},
            Edit::Assembly{prefix,cuts,remove}=>assembly::apply_plan(d,prefix,cuts,remove)?,
            Edit::Splice{plan}=>splice::apply_splice(d,plan)?,
            Edit::SpliceBatch{plans}=>splice::apply_splice_batch(d,plans)?,
            Edit::SetTrackLocked{track,locked}=>ranges::set_lock(d,track,*locked)?,
            Edit::RippleRange{prefix,start,end,tracks}=>ranges::ripple_range(d,prefix,*start,*end,tracks)?,
            Edit::LiftRange{prefix,start,end,tracks}=>ranges::lift_range(d,prefix,*start,*end,tracks)?,
            Edit::DuplicateVideo{id,new_id,track,start_frame}=>ranges::duplicate_video(d,id,new_id,track,*start_frame)?,
            Edit::RemoveTrack{track}=>ranges::remove_track(d,track)?,
            Edit::RenameTrack{track,name}=>{
                let name = match name {
                    Some(n) => {
                        let n = n.trim().to_string();
                        if n.is_empty() || n.chars().count() > 128 || n.chars().any(char::is_control) {
                            return Err(err("rename_track: nombre 1..128 sin controles (null retira el nombre)"));
                        }
                        Some(n)
                    }
                    None => None,
                };
                let t = d.sequence.tracks.iter_mut().find(|t| &t.id == track)
                    .ok_or_else(|| err(format!("rename_track: pista desconocida {track}")))?;
                t.name = name;
            }
            Edit::SetSelection{selection,clear_selection,playhead}=>{
                if selection.is_none() && !clear_selection && playhead.is_none() {
                    return Err(err("set_selection necesita selection, clear_selection o playhead"));
                }
                if selection.is_some() && *clear_selection {
                    return Err(err("set_selection: selection y clear_selection se excluyen"));
                }
                if let Some(id) = selection {
                    if !d.sequence.tracks.iter().any(|t| t.items.iter().any(|i| &i.id == id)) {
                        return Err(err(format!("set_selection: clip desconocido {id}")));
                    }
                    super::params_ecap::escribir(d, "proyecto", "proyecto", "selection",
                        Some(&douno_core::ParamValue::Text{v:id.clone()}))?;
                } else if *clear_selection {
                    super::params_ecap::escribir(d, "proyecto", "proyecto", "selection", None)?;
                }
                if let Some(f) = playhead {
                    if !(0..=d.sequence.frames).contains(f) {
                        return Err(err(format!("set_selection: playhead {f} fuera de 0..={}", d.sequence.frames)));
                    }
                    super::params_ecap::escribir(d, "proyecto", "proyecto", "playhead",
                        Some(&douno_core::ParamValue::Num{v:*f as f64}))?;
                }
            }
            Edit::CompactTrack{track}=>ranges::compact(d,track)?,
            Edit::CreateSubclip{id,asset,name,source_in,source_out}=>super::organization::create_subclip(d,id,asset,name,*source_in,*source_out)?,
            Edit::RemoveSubclip{id}=>super::organization::remove_subclip(d,id)?,
            Edit::DuplicateSequence{id}=>structure::duplicate(d,id)?,
            Edit::ActivateSequence{id}=>structure::activate(d,id)?,
            Edit::PermuteVideo{track,ids,order}=>structure::permute(d,track,ids,order)?,
            Edit::IndexMarker{frame,text}=>crate::roles::mark(d,*frame,text.as_deref())?,
            Edit::SetTransition{a,b,spec,morph}=>crate::transitions::set_morph(d,a,b,*spec,morph.clone())?,
            Edit::DefineRole{id,label}=>crate::roles::define(d,id,label)?, Edit::AssignRole{id,role}=>crate::roles::assign(d,id,role)?,
            Edit::StackVideo{id,new_track}=>structure::stack(d,id,new_track)?,
            Edit::CameraCuts{prefix,start,end,angles,cuts}=>structure::camera_cuts(d,prefix,*start,*end,angles,cuts)?,
            Edit::ChangeCamera{id,angle}=>structure::change_camera(d,id,angle)?,
            Edit::PositionVideo{id,track,start_frame,prefix}=>structure::position(d,id,track,*start_frame,prefix)?,
            Edit::SetPrimaryStoryline{track}=>super::organization::set_primary(d,track.as_deref())?,
            Edit::SetConnection{child,parent,offset}=>super::organization::set_connection(d,child,parent.as_deref(),*offset)?,
            Edit::MoveVideoPolicy{id,track,start_frame,policy,sync,prefix}=>ranges::move_policy(d,id,track,*start_frame,*policy,sync,prefix)?,
            Edit::RegisterMedia{media}=>super::media_ingestion::register(d,media)?,
            Edit::ReplaceWithDerivative{id,media}=>{
                if media.kind!=super::media_ingestion::Kind::Video{return Err(err("Expected video derivative"))}
                if !d.sequence.assets.contains_key(&media.media_sha256){
                    super::media_ingestion::register(d,media)?;
                }else if super::media_ingestion::list(d)?.get(&media.media_sha256)!=Some(media){
                    return Err(err("Derivative identity conflicts with existing media"));
                }
                mutate(d,&Edit::ReplaceVideo{id:id.clone(),asset:media.media_sha256.clone(),source_start:0})?;
            },
            Edit::InsertAudio{id,asset,track,start_frame,frames,source_start}=>super::media_ingestion::insert_audio(d,id,asset,track,*start_frame,*frames,*source_start)?,
            Edit::RemoveAudio{id}=>super::media_ingestion::remove_audio(d,id)?,
            Edit::SetProjectivePlacement{id,..}=>{
                projective_binding(d,op)?;let(t,i)=locate(d,id)?;let item=&mut d.sequence.tracks[t].items[i];if item.locked{return Err(err("Locked overlay"))}
                let fx=format!("projective:{id}");let parameters=serde_json::to_value(op)?;let digest=key(&parameters)?;d.effects.insert(fx.clone(),migration::Effect{owner:id.clone(),domain:"projective_placement_v1".into(),digest,parameters});if !item.effects.contains(&fx){item.effects.push(fx);}
            }
            Edit::CreateTitle{id,owner,text,start_frame,frames,font_sha256}=>{create_title(d,id,owner,text,*start_frame,*frames,font_sha256)?;}
            Edit::MoveTitle{id,start_frame,frames}=>{move_title(d,id,*start_frame,*frames)?;}
            Edit::DeleteTitle{id}=>{let(t,i)=locate_graphic(d,id)?;let item=d.sequence.tracks[t].items[i].clone();if item.locked{return Err(err("Locked title"))}let Source::Composition(comp)=item.source else{return Err(err("Expected title"))};d.sequence.tracks[t].items.remove(i);for e in item.effects{d.effects.remove(&e);}d.sequence.compositions.remove(&comp);if d.sequence.tracks[t].items.is_empty()&&d.sequence.tracks[t].id.starts_with("graphic-track:"){d.sequence.tracks.remove(t);}}
            Edit::SetTitleStyle{id,style}=>{if let Some(old)=title_style(d,id)?{if old.font_sha256.is_some()&&style.font_sha256!=old.font_sha256{return Err(err("Created title font binding must be preserved"))}}title_style_binding(d,id,style)?;let(t,i)=locate_graphic(d,id)?;let item=&mut d.sequence.tracks[t].items[i];if item.locked{return Err(err("Locked title"))}let fx=format!("title-style:{id}");let parameters=serde_json::to_value(op)?;let digest=key(&parameters)?;d.effects.insert(fx.clone(),migration::Effect{owner:id.clone(),domain:"title_style_v1".into(),digest,parameters});if !item.effects.contains(&fx){item.effects.push(fx);}}
            Edit::RemoveTitleStyle{id}=>{if title_style(d,id)?.is_some_and(|s|s.font_sha256.is_some()){return Err(err("Reset bound title with default style, not remove"))}let(t,i)=locate_graphic(d,id)?;let graphics=d.sequence.tracks[t].role==Role::Graphics;let item=&mut d.sequence.tracks[t].items[i];let fx=format!("title-style:{id}");if item.locked||!graphics{return Err(err("Unlocked title required"))}item.effects.retain(|e|e!=&fx);d.effects.remove(&fx).ok_or("No title style")?;}
            Edit::SetTitleText{id,text,template}=>{let(t,i)=locate_graphic(d,id)?;let item=&d.sequence.tracks[t].items[i];let Source::Composition(comp)=&item.source else{return Err(err("Expected vector title"))};let n:u64=(item.timeline.end_exclusive.ticks-item.timeline.start.ticks).try_into()?;if d.sequence.tracks[t].role!=Role::Graphics||item.locked||text.trim().is_empty()||text.chars().count()>80||text.chars().any(char::is_control)||!matches!(template.as_str(),"rise"|"slide"|"center")||if title_style(d,id)?.is_some(){!(3..=600).contains(&n)}else{n<super::read_frames(text)||n>super::read_frames(text).max(135)}{return Err(err("Title text or template does not fit existing duration"))}let comp=d.sequence.compositions.get_mut(comp).ok_or("Missing title")?;comp.text=text.clone();comp.template=template.clone();}
            Edit::SetGraphicMatte{id,..}=>{graphic_matte_binding(d,op)?;let (t,i)=locate_graphic(d,id)?;let item=&mut d.sequence.tracks[t].items[i];if item.locked{return Err(err("Locked title"))}let fx=format!("graphic-matte:{id}");let parameters=serde_json::to_value(op)?;let digest=key(&parameters)?;d.effects.insert(fx.clone(),migration::Effect{owner:id.clone(),domain:"graphic_matte_v1".into(),digest,parameters});if !item.effects.contains(&fx){item.effects.push(fx);}}
            Edit::RemoveGraphicMatte{id}=>{let(t,i)=locate_graphic(d,id)?;let graphics=d.sequence.tracks[t].role==Role::Graphics;let item=&mut d.sequence.tracks[t].items[i];let fx=format!("graphic-matte:{id}");if item.locked||!graphics{return Err(err("Unlocked graphic required"))}item.effects.retain(|e|e!=&fx);d.effects.remove(&fx).ok_or("No graphic matte")?;}
            Edit::SetTemporalMask{id,source_sha256,source_start,track_id,association,evidence_sha256,mask}=>{
                let (t,i)=locate(d,id)?;if d.sequence.tracks[t].role!=Role::Video{return Err(err("Temporal mask requires video"))}let item=&mut d.sequence.tracks[t].items[i];
                if item.locked||!matches!(&item.source,Source::Media(sha) if sha==source_sha256)||item.source_range.start.ticks!=*source_start||*track_id==0||(association!="guided_roto"&&douno_linear_render::tracking_adaptive_masks::association_profile(association).is_none())||evidence_sha256.len()!=64||!evidence_sha256.bytes().all(|v|v.is_ascii_hexdigit())||!mask.valid()||mask.frames.len() as i64!=item.timeline.end_exclusive.ticks-item.timeline.start.ticks{return Err(err("Invalid temporal mask, source range or evidence"))}
                let fx=format!("roto:{id}");if item.effects.iter().any(|x|x!=&fx&&x!=&format!("motion:{id}")&&x!=&format!("color:{id}")){return Err(err("Unsupported existing effects"))}let parameters=serde_json::to_value(op)?;let digest=key(&parameters)?;d.effects.insert(fx.clone(),migration::Effect{owner:id.clone(),domain:"temporal_mask_v1".into(),digest,parameters});if !item.effects.contains(&fx){item.effects.push(fx);}
            }
            Edit::SetCameraGroup{group}=>super::timeline_color::set_camera(d,group)?,
            Edit::RemoveCameraGroup{id}=>super::timeline_color::remove_camera(d,id)?,
            Edit::SetFilmFinish{finish}=>super::timeline_color::set_film(d,finish)?,
            Edit::SetSceneProgram{program}=>super::timeline_color::set_scene(d,program.as_ref())?,
            Edit::SetNodalColor{grafo}=>super::timeline_color::set_nodal(d,grafo.as_ref())?,
            Edit::SetColorPipeline{pipeline}=>super::timeline_color::set_pipeline(d,pipeline.as_ref())?,
            Edit::SetMix{mezcla}=>{
                let mix=match mezcla{Some(v)=>Some(serde_json::from_value::<super::sequence_audio::Mix>(v.clone())?),None=>None};
                super::mezcla_cues::escribir_mezcla(d,mix.as_ref())?;
            }
            Edit::SetSubtitleCues{cues}=>{
                let cues=match cues{Some(v)=>Some(serde_json::from_value::<super::mezcla_cues::Cues>(v.clone())?),None=>None};
                super::mezcla_cues::escribir_cues(d,cues.as_ref())?;
            }
            Edit::SetParam{domain,target,name,value}=>{
                let v=super::params_ecap::valor_desde_json(value.as_ref())?;
                super::params_ecap::escribir(d,domain,target,name,v.as_ref())?;
            }
            Edit::SetCandidatosMontaje{candidatos}=>set_candidatos_montaje(d,candidatos)?,
            Edit::EventoRamaMontaje{evento}=>aplicar_evento_rama(d,evento)?,
            Edit::SetTimelineColor{adjustment}=>super::timeline_color::set(d,adjustment)?,
            Edit::RemoveTimelineColor{id}=>super::timeline_color::remove(d,id)?,
            Edit::MoveTimelineColor{id,position}=>super::timeline_color::reorder(d,id,*position)?,
            Edit::DuplicateTimelineColor{id,new_id}=>super::timeline_color::duplicate(d,id,new_id)?,
            Edit::SaveColorVersion{id,name}=>super::timeline_color::guardar_version(d,id,name)?,
            Edit::ActivateColorVersion{id}=>super::timeline_color::activar_version(d,id)?,
            Edit::RemoveColorVersion{id}=>super::timeline_color::borrar_version(d,id)?,
            Edit::SetPrimitive{registro}=>super::primitivas::set(d,registro)?,
            Edit::ApplyPrimitivePlan{registro}=>super::primitivas::aplicar_plan(d,registro)?,
            Edit::RemovePrimitive{id}=>super::primitivas::remove(d,id)?,
            Edit::MovePrimitive{id,position}=>super::primitivas::reorder(d,id,*position)?,
            Edit::DuplicatePrimitive{id,new_id}=>super::primitivas::duplicate(d,id,new_id)?,
            Edit::SetPrimitiveEnabled{id,enabled}=>super::primitivas::set_enabled(d,id,*enabled)?,
            Edit::SetColorProgram{id,source_sha256,program}=>{
                let(t,i)=locate(d,id)?;if d.sequence.tracks[t].role!=Role::Video{return Err(err("Grade requires video"))}
                let item=&mut d.sequence.tracks[t].items[i];
                if item.locked||!matches!(&item.source,Source::Media(sha) if sha==source_sha256){return Err(err("Locked item or grade source mismatch"))}
                let compiled=program.compile((item.timeline.end_exclusive.ticks-item.timeline.start.ticks).try_into()?)?;
                if !compiled.valid(){return Err(err("Invalid compiled grade"))}
                let fx=format!("color:{id}");if item.effects.iter().any(|x|x!=&fx&&x!=&format!("roto:{id}")&&x!=&format!("motion:{id}")){return Err(err("Unsupported existing effects"))}
                let parameters=serde_json::to_value(op)?;let digest=key(&parameters)?;d.effects.insert(fx.clone(),migration::Effect{owner:id.clone(),domain:"color_program_v1".into(),digest,parameters});if !item.effects.contains(&fx){item.effects.push(fx);}
            }
            Edit::SetMotion{id,source_sha256,motion}=>{
                let (t,i)=locate(d,id)?;if d.sequence.tracks[t].role!=Role::Video{return Err(err("Motion requires video track"))}let item=&mut d.sequence.tracks[t].items[i];
                if item.locked||!matches!(&item.source,Source::Media(sha) if sha==source_sha256){return Err(err("Locked item or source identity mismatch"))}
                if motion.stabilization.as_ref().is_some_and(|s|s.start_sample as i64!=item.source_range.start.ticks){return Err(err("Stale stabilization"))}
                motion.validate((item.timeline.end_exclusive.ticks-item.timeline.start.ticks).try_into()?)?;
                let fx=format!("motion:{id}");if item.effects.iter().any(|x|x!=&fx&&x!=&format!("roto:{id}")&&x!=&format!("color:{id}")){return Err(err("Unsupported existing effects"))}
                let parameters=serde_json::to_value(op)?;let digest=key(&parameters)?;d.effects.insert(fx.clone(),migration::Effect{owner:id.clone(),domain:"motion_color_v1".into(),digest,parameters});if !item.effects.contains(&fx){item.effects.push(fx);}
            }
            Edit::SetContourMask{id,source_sha256,loops_ppm}=>{
                let (t,i)=locate(d,id)?;let item=&mut d.sequence.tracks[t].items[i];
                if item.locked||!matches!(&item.source,Source::Media(sha) if sha==source_sha256){return Err(err("Locked item or source identity mismatch"))}
                let mask=douno_linear_render::raster_mask::ContourMask{loops_ppm:loops_ppm.clone()};
                if mask.prepare().is_none(){return Err(err("Invalid contour topology"))}
                let fx=format!("roto:{id}");if item.effects.iter().any(|x|x!=&fx&&x!=&format!("motion:{id}")&&x!=&format!("color:{id}")){return Err(err("Other effects require explicit composition adapter"))}
                let parameters=serde_json::to_value(op)?;let digest=key(&parameters)?;
                d.effects.insert(fx.clone(),migration::Effect{owner:id.clone(),domain:"contour_static_v1".into(),digest,parameters});
                if !item.effects.contains(&fx){item.effects.push(fx);}
            }
            Edit::SetRasterMask{id,source_sha256,width,height,runs_hex}=>{
                let (t,i)=locate(d,id)?;let item=&mut d.sequence.tracks[t].items[i];
                if item.locked||!matches!(&item.source,Source::Media(sha) if sha==source_sha256){return Err(err("Locked item or source identity mismatch"))}
                let mask=douno_linear_render::raster_mask::RasterMask{width:*width,height:*height,runs_hex:runs_hex.clone()};
                if !mask.valid(){return Err(err("Invalid or oversized raster mask"))}
                let fx=format!("roto:{id}");if item.effects.iter().any(|x|x!=&fx&&x!=&format!("motion:{id}")&&x!=&format!("color:{id}")){return Err(err("Other effects require explicit composition adapter"))}
                let parameters=serde_json::to_value(op)?;let digest=key(&parameters)?;
                d.effects.insert(fx.clone(),migration::Effect{owner:id.clone(),domain:"raster_static_v1".into(),digest,parameters});
                if !item.effects.contains(&fx){item.effects.push(fx);}
            }
            Edit::SetRotoMask{id,source_sha256,points_ppm,feather_ppm}=>{
                let (t,i)=locate(d,id)?;let item=&mut d.sequence.tracks[t].items[i];
                if item.locked||!matches!(&item.source,Source::Media(sha) if sha==source_sha256){return Err(err("Locked item or source identity mismatch"))}
                mask_roto(points_ppm,*feather_ppm)?;
                let fx=format!("roto:{id}");if item.effects.iter().any(|x|x!=&fx&&x!=&format!("motion:{id}")&&x!=&format!("color:{id}")){return Err(err("Other effects require explicit composition adapter"))}
                let parameters=serde_json::to_value(op)?;let digest=key(&parameters)?;
                d.effects.insert(fx.clone(),migration::Effect{owner:id.clone(),domain:"roto_static_v1".into(),digest,parameters});
                if !item.effects.contains(&fx){item.effects.push(fx);}
            }
            Edit::AddDialogueTrack { id } => {
                if !valid_id(id)||d.sequence.tracks.len()>=64||d.sequence.tracks.iter().any(|t|t.id==*id){return Err(err("Invalid or duplicate audio track"))}
                d.sequence.tracks.push(Track{id:id.clone(),name:None,role:Role::Dialogue,items:vec![]});
            }
            Edit::ReorderVideoTrack { id, position } => {
                let slots:Vec<usize>=d.sequence.tracks.iter().enumerate().filter_map(|(i,t)|(t.role==Role::Video).then_some(i)).collect();
                let old=slots.iter().position(|&i|d.sequence.tracks[i].id==*id).ok_or("Unknown video track")?;
                if *position>=slots.len(){return Err(err("Video track position outside range"))}
                if old!=*position {
                    let mut ordered:Vec<Track>=slots.iter().map(|&i|d.sequence.tracks[i].clone()).collect();
                    let track=ordered.remove(old);ordered.insert(*position,track);
                    // Projective placements bind track IDs; final validation rechecks their binding.
                    for (slot,t) in slots.into_iter().zip(ordered){d.sequence.tracks[slot]=t;}
                }
            }
            Edit::MoveDialogueTrack { video_id, track } => {
                let (v,i)=locate(d,video_id)?;
                let link=d.sequence.tracks[v].items[i].linked_group.clone().ok_or("No linked dialogue")?;
                let to=d.sequence.tracks.iter().position(|t|t.role==Role::Dialogue&&t.id==*track).ok_or("Unknown dialogue track")?;
                let (from,j)=d.sequence.tracks.iter().enumerate().filter(|(_,t)|t.role==Role::Dialogue).find_map(|(k,t)|t.items.iter().position(|x|x.linked_group.as_deref()==Some(link.as_str())).map(|j|(k,j))).ok_or("Missing dialogue link")?;
                if d.sequence.tracks[from].items[j].locked{return Err(err("Linked audio locked"))}
                if from!=to{let item=d.sequence.tracks[from].items.remove(j);d.sequence.tracks[to].items.push(item);}
            }
            Edit::InsertMedia { id,asset,video_track,dialogue_track,start_frame,frames,source_start } => {
                advanced_rate(d)?;
                if !valid_id(id)||id.len()>100||*frames<=0||*start_frame<0||*source_start<0{return Err(err("Invalid media insertion"))}
                if super::media_ingestion::is_audio(d,asset)?{return Err(err("Audio-only asset requires InsertAudio"))}
                let a=d.sequence.assets.get(asset).ok_or("Asset not in verified library")?;
                let end=start_frame.checked_add(*frames).ok_or("Timeline overflow")?;
                let clock=super::timebase::Clock::new(d.sequence.profile.fps)?;let duration:i64=clock.span((*start_frame).try_into()?,end.try_into()?)?.try_into()?;
                let source_end=source_start.checked_add(duration).ok_or("Source span overflow")?;
                if end as u64>clock.max_frames()||a.available_samples.is_none_or(|n|source_end>n){return Err(err("Media insertion outside verified bounds"))}
                let v=d.sequence.tracks.iter().position(|t|t.role==Role::Video&&t.id==*video_track).ok_or("Unknown video track")?;
                let audio=if let Some(track)=dialogue_track{if !a.audio{return Err(err("Asset has no audio"))}Some(d.sequence.tracks.iter().position(|t|t.role==Role::Dialogue&&t.id==*track).ok_or("Unknown dialogue track")?)}else{None};
                let mut used=d.sequence.tracks.iter().flat_map(|t|&t.items);
                if used.any(|x|x.id==*id||x.id==format!("a:{id}")||x.linked_group.as_deref()==Some(format!("insert:{id}").as_str())){return Err(err("Duplicate item identity"))}
                let range=|a:i64,b:i64,rate:douno_core::time::Rate|->Result<douno_core::time::TimeRange>{Ok(douno_core::time::TimeRange::new_timeline(douno_core::time::RationalTime::new(a,rate)?,douno_core::time::RationalTime::new(b,rate)?)?)};
                let item=douno_core::project_v2::Item{id:id.clone(),source:Source::Media(asset.clone()),timeline:range(*start_frame,end,d.sequence.profile.fps)?,source_range:range(*source_start,source_end,douno_core::time::Rate::AUDIO_48K)?,linked_group:audio.map(|_|format!("insert:{id}")),locked:false,effects:vec![]};
                if end>d.sequence.frames{
                    let old=d.sequence.frames;let samples=d.sequence.profile.checked_samples_at(end.try_into()?)?;
                    for track in &mut d.sequence.tracks{if track.role==Role::Music{for music in &mut track.items{
                        if music.locked||music.timeline.start.ticks!=0||music.timeline.end_exclusive.ticks!=old||!matches!(&music.source,Source::Loop(_)){return Err(err("Extending sequence requires an unlocked full-span music loop"))}
                        music.timeline.end_exclusive.ticks=end;music.source_range.end_exclusive.ticks=samples;
                    }}}
                    d.sequence.frames=end;d.sequence.samples=samples;
                }
                d.sequence.tracks[v].items.push(item.clone());
                if let Some(t)=audio{let mut a=item;a.id=format!("a:{id}");d.sequence.tracks[t].items.push(a);}
            }
            Edit::RemoveMedia { id } => {
                let ids=related(d,id)?;
                let mut comps=Vec::new();let mut effects=Vec::new();
                for t in &d.sequence.tracks{for i in &t.items{if ids.contains(&i.id){
                    if i.locked{return Err(err("Cannot remove locked group"))}
                    if let Source::Composition(c)=&i.source{comps.push(c.clone())}
                    effects.extend(i.effects.iter().cloned());
                }}}
                for t in &mut d.sequence.tracks{t.items.retain(|i|!ids.contains(&i.id));}
                for c in comps{d.sequence.compositions.remove(&c);}
                for e in effects{d.effects.remove(&e);}
            }
            Edit::AddVideoTrack { id } => {
                if !valid_id(id) || d.sequence.tracks.len() >= 64 || d.sequence.tracks.iter().any(|t| &t.id == id) { return Err(err("Invalid or duplicate track, or track budget exceeded")); }
                // Append above existing video tracks (other roles retain their relative order).
                let at = d.sequence.tracks.iter().rposition(|t| t.role == Role::Video).map_or(0, |i| i+1);
                d.sequence.tracks.insert(at, Track { id: id.clone(), name: None, role: Role::Video, items: vec![] });
            }
            Edit::SetLocked { id, locked } => {
                let ids = related(d,id)?;
                for t in &mut d.sequence.tracks { for item in &mut t.items { if ids.contains(&item.id) { item.locked = *locked; } }}
            }
            Edit::TrimVideo { id, start_frame, end_frame } => {
                let (t,i) = locate(d,id)?;
                let ids = related(d,id)?;
                let original = &d.sequence.tracks[t].items[i];
                super::editorial::static_steps(d,original,id)?;
                if *start_frame < 0 || *end_frame <= *start_frame || (!d.native_start() && *end_frame > d.sequence.frames) {
                    return Err(err("Invalid trim interval"));
                }
                let sample = |f:i64| -> Result<i64> { Ok(d.sequence.profile.checked_samples_at(f.try_into()?)?) };
                let a=sample(*start_frame)?; let b=sample(*end_frame)?;
                let old=sample(original.timeline.start.ticks)?;
                let src=original.source_range.start.ticks.checked_add(a.checked_sub(old).ok_or("Trim overflow")?).ok_or("Trim overflow")?;
                let end=src.checked_add(b.checked_sub(a).ok_or("Trim overflow")?).ok_or("Trim overflow")?;
                for t in &mut d.sequence.tracks { for item in &mut t.items {
                    if ids.contains(&item.id) {
                        if item.locked { return Err(err("Locked video, dialogue or title")); }
                        if matches!(&item.source, Source::Composition(_)) {
                            if item.timeline.start.ticks < *start_frame || item.timeline.end_exclusive.ticks > *end_frame {
                                return Err(err("Trim would remove an owned title; edit title separately first"));
                            }
                        } else {
                            item.timeline.start.ticks=*start_frame;
                            item.timeline.end_exclusive.ticks=*end_frame;
                            item.source_range.start.ticks=src;
                            item.source_range.end_exclusive.ticks=end;
                        }
                    }
                }}
            }
            Edit::MoveVideo { id, track, start_frame } => {
                let (from, idx) = locate(d,id)?;
                let ids = related(d,id)?;
                let to = d.sequence.tracks.iter().position(|t| t.id == *track && t.role == Role::Video).ok_or("Destination must be a video track")?;
                let delta = start_frame.checked_sub(d.sequence.tracks[from].items[idx].timeline.start.ticks).ok_or("Move overflow")?;
                for t in &mut d.sequence.tracks { for item in &mut t.items {
                    if ids.contains(&item.id) {
                        if item.locked { return Err(err("Locked video, dialogue or title; unlock separately")); }
                        item.timeline.start.ticks = item.timeline.start.ticks.checked_add(delta).ok_or("Move overflow")?;
                        item.timeline.end_exclusive.ticks = item.timeline.end_exclusive.ticks.checked_add(delta).ok_or("Move overflow")?;
                    }
                }}
                if from != to { let item = d.sequence.tracks[from].items.remove(idx); d.sequence.tracks[to].items.push(item); }
            }

            Edit::SplitVideo { id, at_frame, new_id } => {
                advanced_rate(d)?;
                let (t,i)=locate(d,id)?;
                let old=d.sequence.tracks[t].items[i].clone();
                if !valid_id(new_id)||new_id.len()>110||d.sequence.tracks.iter().flat_map(|t|&t.items).any(|i|i.id==*new_id||i.id==format!("a:{new_id}")) {
                    return Err(err("Split requires a fresh stable ID"));
                }
                if *at_frame<=old.timeline.start.ticks||*at_frame>=old.timeline.end_exclusive.ticks{return Err(err("Split must be inside clip"))}
                let ids=related(d,id)?;
                let group=format!("split:{new_id}");
                if d.sequence.tracks.iter().flat_map(|t|&t.items).any(|i|i.linked_group.as_deref()==Some(group.as_str())){return Err(err("Split group already exists"))}
                let clock=super::timebase::Clock::new(d.sequence.profile.fps)?;let length:i64=clock.span(old.timeline.start.ticks.try_into()?,(*at_frame).try_into()?)?.try_into()?;let cut=old.source_range.start.ticks.checked_add(length).ok_or("Split overflow")?;
                let steps=super::editorial::static_steps(d,&old,new_id)?;
                let mut reown=Vec::new();
                for t in &mut d.sequence.tracks {
                    let mut added=Vec::new();
                    for item in &mut t.items {
                        if !ids.contains(&item.id){continue}
                        // Titulo propio con solo title-style viaja con el
                        // split (se queda o se re-posee); matte/otros
                        // efectos vinculados siguen rechazando.
                        let titulo_simple=matches!(&item.source,Source::Composition(_))
                            &&item.effects.iter().all(|e|d.effects.get(e).is_some_and(|x|x.domain=="title_style_v1"));
                        if item.locked||(item.id!=*id&&!item.effects.is_empty()&&!titulo_simple){return Err(err("Grupo bloqueado o con efectos vinculados incompatibles"))}
                        if let Source::Composition(c)=&item.source {
                            if item.timeline.start.ticks<*at_frame && item.timeline.end_exclusive.ticks>*at_frame{return Err(err("Split would cut an owned graphic"))}
                            if item.timeline.start.ticks>=*at_frame{reown.push(c.clone());}
                            continue
                        }
                        let mut right=item.clone();
                        right.effects.clear();
                        right.id=if t.role==Role::Video{new_id.clone()}else{format!("a:{new_id}")};
                        right.timeline.start.ticks=*at_frame;right.source_range.start.ticks=cut;
                        if right.linked_group.is_some(){right.linked_group=Some(group.clone());}
                        item.timeline.end_exclusive.ticks=*at_frame;item.source_range.end_exclusive.ticks=cut;
                        added.push(right);
                    }
                    t.items.extend(added);
                }
                for c in reown {d.sequence.compositions.get_mut(&c).ok_or("Missing composition")?.owner=new_id.clone();}
                for step in steps {mutate(d,&step)?;}
            }
            Edit::SlipVideo { id, delta_frames } => {
                advanced_rate(d)?;
                let shift=douno_core::time::RationalTime::new(*delta_frames,d.sequence.profile.fps)?.convert(douno_core::time::Rate::AUDIO_48K,douno_core::time::Rounding::Nearest)?.ticks;
                let ids=related(d,id)?;
                for t in &mut d.sequence.tracks {for item in &mut t.items {
                    if !ids.contains(&item.id){continue}
                    if item.locked||!item.effects.is_empty(){return Err(err("Slip of locked or effect-bearing group is unsupported"))}
                    if matches!(&item.source,Source::Media(_)){
                        item.source_range.start.ticks=item.source_range.start.ticks.checked_add(shift).ok_or("Slip overflow")?;
                        item.source_range.end_exclusive.ticks=item.source_range.end_exclusive.ticks.checked_add(shift).ok_or("Slip overflow")?;
                    }
                }}
            }
            Edit::RollVideo { left, right, delta_frames } => {
                advanced_rate(d)?;
                let (lt,li)=locate(d,left)?;let (rt,ri)=locate(d,right)?;
                let l=d.sequence.tracks[lt].items[li].clone();let r=d.sequence.tracks[rt].items[ri].clone();
                if lt!=rt||left==right||l.timeline.end_exclusive.ticks!=r.timeline.start.ticks{return Err(err("Roll requires adjacent clips on the same track"))}
                let cut=r.timeline.start.ticks.checked_add(*delta_frames).ok_or("Roll overflow")?;
                mutate(d,&Edit::TrimVideo{id:left.clone(),start_frame:l.timeline.start.ticks,end_frame:cut})?;
                mutate(d,&Edit::TrimVideo{id:right.clone(),start_frame:cut,end_frame:r.timeline.end_exclusive.ticks})?;
            }
            Edit::SlideVideo { id, delta_frames } => {
                advanced_rate(d)?;
                let (t,i)=locate(d,id)?;
                let track=&d.sequence.tracks[t];
                let mut ordered=track.items.iter().collect::<Vec<_>>();ordered.sort_by_key(|c|c.timeline.start.ticks);
                let pos=ordered.iter().position(|c|c.id==*id).ok_or("Unknown slide clip")?;
                let l=pos.checked_sub(1).map(|p|(*ordered[p]).clone());let m=track.items[i].clone();let r=ordered.get(pos+1).map(|x|(**x).clone());let track_id=track.id.clone();
                if !m.effects.is_empty(){return Err(err("Slide of effect-bearing group is unsupported"))}
                let start=m.timeline.start.ticks.checked_add(*delta_frames).ok_or("Slide overflow")?;
                let end=m.timeline.end_exclusive.ticks.checked_add(*delta_frames).ok_or("Slide overflow")?;
                if start<0||end>d.sequence.frames{return Err(err("Slide outside sequence"))}
                if let Some(l)=l{if l.timeline.end_exclusive.ticks==m.timeline.start.ticks{
                    if start<=l.timeline.start.ticks{return Err(err("Slide would consume left neighbor"))}
                    mutate(d,&Edit::TrimVideo{id:l.id,start_frame:l.timeline.start.ticks,end_frame:start})?;
                }else if start<l.timeline.end_exclusive.ticks{return Err(err("Slide exceeds left gap"))}}
                if let Some(r)=r{if r.timeline.start.ticks==m.timeline.end_exclusive.ticks{
                    if end>=r.timeline.end_exclusive.ticks{return Err(err("Slide would consume right neighbor"))}
                    mutate(d,&Edit::TrimVideo{id:r.id,start_frame:end,end_frame:r.timeline.end_exclusive.ticks})?;
                }else if end>r.timeline.start.ticks{return Err(err("Slide exceeds right gap"))}}
                mutate(d,&Edit::MoveVideo{id:id.clone(),track:track_id,start_frame:start})?;
            }
            Edit::ReplaceVideo { id,asset,source_start } => {
                let(t,i)=locate(d,id)?;let old=d.sequence.tracks[t].items[i].clone();let ids=related(d,id)?;
                if *source_start<0||super::media_ingestion::is_audio(d,asset)?{return Err(err("Replace requiere una fuente de imagen válida"))}
                let a=d.sequence.assets.get(asset).ok_or("Fuente no registrada")?;
                let duration=old.source_range.end_exclusive.ticks-old.source_range.start.ticks;
                let end=source_start.checked_add(duration).ok_or("Replace overflow")?;
                if a.available_samples.is_none_or(|n|end>n)||old.linked_group.is_some()&&!a.audio{return Err(err("La nueva fuente no cubre el intervalo o no tiene audio vinculado"))}
                // Explicitly reject unqualified effect rebinding; never silently discard.
                for item in d.sequence.tracks.iter().flat_map(|t|&t.items).filter(|i|ids.contains(&i.id)){
                    if item.locked||!item.effects.is_empty(){return Err(err("Replace de grupo bloqueado o con efectos requiere revisión explícita"))}
                }
                for item in d.sequence.tracks.iter_mut().flat_map(|t|&mut t.items).filter(|i|ids.contains(&i.id)){
                    if matches!(&item.source,Source::Media(_)){item.source=Source::Media(asset.clone());item.source_range.start.ticks=*source_start;item.source_range.end_exclusive.ticks=end;}
                }
            }
            Edit::RippleStartVideo { id, delta_frames } => {
                let(t,i)=locate(d,id)?;let old=d.sequence.tracks[t].items[i].clone();let ids=related(d,id)?;
                if d.sequence.tracks.iter().flat_map(|t|&t.items).filter(|i|ids.contains(&i.id)).any(|i|i.locked||!i.effects.is_empty()||matches!(&i.source,Source::Composition(_))){return Err(err("Ripple inicio requiere grupo sin títulos/efectos y desbloqueado"))}
                // Use existing global ripple geometry; preserve the original source out.
                let delta=delta_frames.checked_neg().ok_or("Ripple start overflow")?;
                mutate(d,&Edit::RippleVideo{id:id.clone(),delta_frames:delta})?;
                let(t,i)=locate(d,id)?;let next=&d.sequence.tracks[t].items[i];
                let duration=next.source_range.end_exclusive.ticks-next.source_range.start.ticks;
                let end=old.source_range.end_exclusive.ticks;let start=end.checked_sub(duration).ok_or("Ripple source overflow")?;
                for item in d.sequence.tracks.iter_mut().flat_map(|t|&mut t.items).filter(|i|ids.contains(&i.id)){item.source_range.start.ticks=start;item.source_range.end_exclusive.ticks=end;}
            }
            Edit::RippleVideo { id, delta_frames } => {
                advanced_rate(d)?;
                let (t,i)=locate(d,id)?;
                let old=d.sequence.tracks[t].items[i].clone();
                let ids=related(d,id)?;
                let boundary=old.timeline.end_exclusive.ticks;
                let end=boundary.checked_add(*delta_frames).ok_or("Ripple overflow")?;
                let frames=d.sequence.frames.checked_add(*delta_frames).ok_or("Ripple overflow")?;
                if frames<=0||frames as u64>super::timebase::Clock::new(d.sequence.profile.fps)?.max_frames()||end<=old.timeline.start.ticks||end>frames{return Err(err("Ripple duration outside limits"))}
                let old_frames=d.sequence.frames;let samples=d.sequence.profile.checked_samples_at(frames.try_into()?)?;
                // Global ripple: all subsequent items follow, except the full-span music bed.
                for track in &mut d.sequence.tracks {for item in &mut track.items {
                    if ids.contains(&item.id){continue}
                    if track.role==Role::Music{
                        if item.locked||item.timeline.start.ticks!=0||item.timeline.end_exclusive.ticks!=old_frames||!matches!(&item.source,Source::Loop(_)){return Err(err("Ripple requires an unlocked full-span music bed"))}
                        item.timeline.end_exclusive.ticks=frames;item.source_range.end_exclusive.ticks=samples;continue
                    }
                    if item.timeline.start.ticks<boundary&&item.timeline.end_exclusive.ticks>boundary{return Err(err("Ripple boundary crosses another item"))}
                    if item.timeline.start.ticks>=boundary{
                        if item.locked||!item.effects.is_empty(){return Err(err("Ripple would move locked or effect-bearing item"))}
                        item.timeline.start.ticks=item.timeline.start.ticks.checked_add(*delta_frames).ok_or("Ripple overflow")?;
                        item.timeline.end_exclusive.ticks=item.timeline.end_exclusive.ticks.checked_add(*delta_frames).ok_or("Ripple overflow")?;
                    }
                }}
                // Permit extension at the old sequence end; shrink only after trimming.
                d.sequence.frames=old_frames.max(frames);
                mutate(d,&Edit::TrimVideo{id:id.clone(),start_frame:old.timeline.start.ticks,end_frame:end})?;
                d.sequence.frames=frames;d.sequence.samples=samples;
            }
    }
    Ok(())
}
fn affected(a: &migration::Document, b: &migration::Document) -> Vec<String> {
    use std::collections::BTreeMap;
    fn index(d: &migration::Document) -> BTreeMap<&str, (&str, &douno_core::project_v2::Item)> {
        d.sequence.tracks.iter().flat_map(|t| t.items.iter().map(move |i| (i.id.as_str(),(t.id.as_str(),i)))).collect()
    }
    let old = index(a); let new = index(b);
    let color_changed=super::timeline_color::changed(a,b);
    let primitivas_changed=super::primitivas::changed(a,b);
    let video_order=|d:&migration::Document|d.sequence.tracks.iter().filter(|t|t.role==Role::Video).map(|t|t.id.clone()).collect::<Vec<_>>();
    let old_order=video_order(a);let new_order=video_order(b);
    let stack_changed=old_order.len()==new_order.len()&&old_order!=new_order&&old_order.iter().all(|id|new_order.contains(id));
    let ids: std::collections::BTreeSet<_> = old.keys().chain(new.keys()).copied().collect();
    ids.into_iter().filter(|id| {
        if old.get(id)!=new.get(id){return true}
        if color_changed&&new.get(id).is_some_and(|(track,_)|b.sequence.tracks.iter().any(|t|t.role==Role::Video&&t.id==*track)){return true}
        if primitivas_changed.iter().any(|x|x==id){return true}
        if stack_changed&&new.get(id).is_some_and(|(track,_)|b.sequence.tracks.iter().any(|t|t.role==Role::Video&&t.id==*track)){return true}
        // Ownership changes matter for an intact graphic moved by Split, even when its interval is unchanged.
        if let Some((_,item))=new.get(id){if item.effects.iter().any(|fx|a.effects.get(fx)!=b.effects.get(fx)){return true}if let Source::Composition(c)=&item.source{return a.sequence.compositions.get(c)!=b.sequence.compositions.get(c)}}
        false
    }).map(str::to_string).chain(
        // Mezcla/cues journalados: el recibo los nombra aunque no
        // toquen ningún item de la secuencia.
        (a.settings.get(super::mezcla_cues::MEZCLA_KEY)!=b.settings.get(super::mezcla_cues::MEZCLA_KEY)).then(||"mezcla".to_string())
        .into_iter().chain((a.settings.get(super::mezcla_cues::CUES_KEY)!=b.settings.get(super::mezcla_cues::CUES_KEY)).then(||"subtitulos".to_string()))
        // Params ECAP: el recibo nombra cada clave tocada.
        .chain(super::params_ecap::claves_cambiadas(a,b))
    ).collect()
}
struct WriterLock(PathBuf);
impl WriterLock {
    fn acquire(dir: &Path) -> Result<Self> {
        let path = dir.join(".edit.lock");
        match Self::create(&path) {
            Ok(lock) => Ok(lock),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                // Recuperación: un lock cuyo proceso ya no existe es
                // huérfano (cierre abrupto) y se retira atómicamente
                // por renombrado; un lock vivo nunca se toca.
                if !Self::stale(&path) {
                    return Err(err(
                        "Journal locked; verify writer is stopped before manual recovery",
                    ));
                }
                let aside = dir.join(format!(
                    ".edit.lock.stale-{}-{}",
                    std::process::id(),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_nanos()
                ));
                fs::rename(&path, &aside).map_err(|_| {
                    err("Journal locked; verify writer is stopped before manual recovery")
                })?;
                let lock = Self::create(&path).map_err(|_| {
                    err("Journal locked; verify writer is stopped before manual recovery")
                })?;
                let _ = fs::remove_file(&aside);
                Ok(lock)
            }
            Err(e) => Err(e.into()),
        }
    }
    fn create(path: &Path) -> std::io::Result<Self> {
        let mut f = fs::OpenOptions::new().write(true).create_new(true).open(path)?;
        let lock = Self(path.to_path_buf());
        writeln!(f, "{}", std::process::id())?;
        f.sync_all()?;
        Ok(lock)
    }
    fn stale(path: &Path) -> bool {
        #[cfg(unix)]
        {
            let pid = fs::read_to_string(path)
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok());
            match pid {
                Some(pid) => {
                    pid != std::process::id()
                        && !Path::new(&format!("/proc/{pid}")).exists()
                }
                // Sin pid legible puede ser un escritor entre crear
                // y escribir: solo es huérfano si es viejo.
                None => fs::metadata(path)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .is_some_and(|age| age > std::time::Duration::from_secs(120)),
            }
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            false
        }
    }
}
impl Drop for WriterLock { fn drop(&mut self) { let _ = fs::remove_file(&self.0); } }
struct Entry { doc: migration::Document, bytes: usize }
impl Entry {
    fn new(doc: migration::Document) -> Result<Self> {
        let bytes = serde_json::to_vec(&doc)?.len();
        Self::con_bytes(doc, bytes)
    }
    fn con_bytes(doc: migration::Document, bytes: usize) -> Result<Self> {
        if bytes as u64 > MAX_DOCUMENT { return Err(err("Document exceeds 2 MiB editing budget")); }
        Ok(Self { doc, bytes })
    }
}
struct State { baseline: migration::Document, undo: Vec<Entry>, redo: Vec<Entry>, events: Vec<Event>, previous: String, current: Entry, base_revision: u64, archived: Vec<Archived> }
impl State {
    fn revision(&self) -> u64 {
        self.base_revision + self.events.len() as u64
    }
    fn step(&mut self, request: &Request) -> Result<Receipt> {
        let revision = self.revision();
        if request.expected_revision != revision { return Err(err(format!("Stale revision: expected {}, current {revision}",request.expected_revision))); }
        if !valid_id(&request.request_id) { return Err(err("Invalid request ID")); }
        if serde_json::to_vec(request)?.len() as u64 > MAX_REQUEST { return Err(err("Request exceeds budget")); }
        let old_hash = key(&self.current.doc)?;
        let (next, clear_redo) = match &request.change {
            Action::Edit { ops } => (Entry::new(apply(&self.current.doc, ops)?)?, true),
            Action::Undo => (self.undo.pop().ok_or("Nothing to undo")?, false),
            Action::Redo => (self.redo.pop().ok_or("Nothing to redo")?, false),
        };
        let changes = affected(&self.current.doc, &next.doc);
        let next_hash = key(&next.doc)?;
        if old_hash == next_hash { return Err(err("No change")); }
        let old = std::mem::replace(&mut self.current, next);
        match &request.change {
            Action::Undo => self.redo.push(old),
            _ => self.undo.push(old),
        }
        if clear_redo { self.redo.clear(); }
        // Memoria acotada sin congelar la edición: si el historial
        // supera el presupuesto se retira lo más antiguo de las
        // pilas (la profundidad resultante es la que declara
        // status), nunca se rechaza la edición por historial lleno.
        let mut budget = self.undo.iter().chain(&self.redo).chain(std::iter::once(&self.current)).try_fold(0usize, |sum,e| sum.checked_add(e.bytes).ok_or("History overflow"))?;
        while self.undo.len() > 512 {
            budget -= self.undo.remove(0).bytes;
        }
        while budget > MAX_HISTORY && self.undo.len() > 1 {
            budget -= self.undo.remove(0).bytes;
        }
        while budget > MAX_HISTORY && self.redo.len() > 1 {
            budget -= self.redo.remove(0).bytes;
        }
        Ok(Receipt { revision: revision+1, request_id: request.request_id.clone(), previous_sha256: self.previous.clone(), document_sha256: next_hash, affected_items: changes })
    }
    fn status(&self) -> Result<Status> { Ok(Status { revision:self.revision(), document_sha256:key(&self.current.doc)?, undo_depth:self.undo.len(), redo_depth:self.redo.len(), compatible_projection:!self.baseline.native_start() && self.current.doc==self.baseline }) }
}
fn replay(dir: &Path) -> Result<State> {
    let b: Baseline = read_limited(&dir.join("baseline.json"), MAX_DOCUMENT * 2)?;
    if b.document.schema != 2 || key(&b.document)? != b.sha256 { return Err(err("Baseline integrity failure")); }
    if b.document.native_start() { migration::journal_origin(&b.document, parent(dir))?; }
    b.document.check_edit()?;
    let mut s = State { baseline:b.document.clone(), undo:vec![], redo:vec![], events:vec![], previous:b.sha256, current:Entry::new(b.document)?, base_revision:0, archived:vec![] };
    // Checkpoint verificado: estado completo hasta su revisión.
    // Los eventos ≤ revisión que aún queden en disco (cierre entre
    // publicar el checkpoint y retirarlos) se ignoran, no se
    // reaplican.
    let checkpoint_path = dir.join("checkpoint.json");
    if checkpoint_path.exists() {
        let c: Checkpoint = read_limited(&checkpoint_path, MAX_CHECKPOINT)?;
        if c.digest()? != c.sha256 { return Err(err("Checkpoint integrity failure")); }
        if c.archived.len() > MAX_ARCHIVED { return Err(err("Checkpoint archive exceeds budget")); }
        if let Some(last) = c.archived.last() {
            if last.receipt.revision != c.revision
                || last.receipt.document_sha256 != key(&c.current)?
            {
                return Err(err("Checkpoint chain mismatch"));
            }
        } else if c.revision != 0 {
            return Err(err("Checkpoint chain mismatch"));
        }
        c.current.check_edit()?;
        if c.undo.len() != c.undo_bytes.len() || c.redo.len() != c.redo_bytes.len() {
            return Err(err("Checkpoint integrity failure"));
        }
        s.undo = c
            .undo
            .into_iter()
            .zip(c.undo_bytes)
            .map(|(doc, bytes)| Entry::con_bytes(doc, bytes))
            .collect::<Result<Vec<_>>>()?;
        s.redo = c
            .redo
            .into_iter()
            .zip(c.redo_bytes)
            .map(|(doc, bytes)| Entry::con_bytes(doc, bytes))
            .collect::<Result<Vec<_>>>()?;
        s.current = Entry::con_bytes(c.current, c.current_bytes)?;
        s.previous = c.previous_sha256;
        s.base_revision = c.revision;
        s.archived = c.archived;
    }
    let mut paths = vec![];
    for ent in fs::read_dir(dir)? {
        let p = ent?.path();
        if let Some(name) = p.file_name().and_then(|v| v.to_str()) {
            if name.starts_with("checkpoint.tmp-") {
                // Temporal de un checkpoint interrumpido: nunca se
                // publicó; se retira bajo el lock del escritor.
                let _ = fs::remove_file(&p);
            } else if name.starts_with("event-") {
                paths.push(p);
            }
        }
    }
    paths.sort();
    let mut segment = 0usize;
    for p in paths {
        let name = p.file_name().and_then(|v| v.to_str()).unwrap_or_default();
        let number: u64 = name
            .strip_prefix("event-")
            .and_then(|n| n.strip_suffix(".json"))
            .and_then(|n| n.parse().ok())
            .ok_or("Journal sequence gap")?;
        if number <= s.base_revision {
            continue;
        }
        segment += 1;
        if segment > MAX_EVENTS { return Err(err("Journal event limit")); }
        if name != format!("event-{:06}.json", s.revision() + 1) {
            return Err(err("Journal sequence gap"));
        }
        let e: Event = read_limited(&p, MAX_RECORD)?;
        if s.events.iter().any(|x| x.request.request_id == e.request.request_id)
            || s.archived.iter().any(|x| x.receipt.request_id == e.request.request_id)
        {
            return Err(err("Duplicate request in journal"));
        }
        let receipt = s.step(&e.request)?;
        if receipt != e.receipt || key(&(&e.request, &e.receipt))? != e.event_sha256 {
            return Err(err("Journal chain mismatch"));
        }
        s.previous = e.event_sha256.clone();
        s.events.push(e);
    }
    Ok(s)
}

/// Publica el checkpoint del estado actual y retira los eventos del
/// segmento. Orden seguro ante cierre abrupto: temporal sincronizado
/// → renombrado atómico → retirada de eventos; cualquier corte deja
/// un journal legible (replay ignora eventos ya archivados).
fn checkpoint(dir: &Path, s: &State) -> Result<()> {
    let mut archived = s.archived.clone();
    for e in &s.events {
        archived.push(Archived {
            request_sha256: key(&e.request)?,
            receipt: e.receipt.clone(),
        });
    }
    if archived.len() > MAX_ARCHIVED {
        archived.drain(..archived.len() - MAX_ARCHIVED);
    }
    let mut c = Checkpoint {
        revision: s.revision(),
        previous_sha256: s.previous.clone(),
        current: s.current.doc.clone(),
        undo: s.undo.iter().map(|e| e.doc.clone()).collect(),
        redo: s.redo.iter().map(|e| e.doc.clone()).collect(),
        current_bytes: s.current.bytes,
        undo_bytes: s.undo.iter().map(|e| e.bytes).collect(),
        redo_bytes: s.redo.iter().map(|e| e.bytes).collect(),
        archived,
        sha256: String::new(),
    };
    c.sha256 = c.digest()?;
    let bytes = serde_json::to_vec_pretty(&c)?;
    if bytes.len() as u64 > MAX_CHECKPOINT {
        return Err(err("Checkpoint exceeds journal budget"));
    }
    let tmp = dir.join(format!("checkpoint.tmp-{}", std::process::id()));
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, dir.join("checkpoint.json"))?;
    #[cfg(unix)]
    fs::File::open(dir)?.sync_all()?;
    for ent in fs::read_dir(dir)? {
        let p = ent?.path();
        if let Some(name) = p.file_name().and_then(|v| v.to_str()) {
            let number = name
                .strip_prefix("event-")
                .and_then(|n| n.strip_suffix(".json"))
                .and_then(|n| n.parse::<u64>().ok());
            if number.is_some_and(|n| n <= c.revision) {
                let _ = fs::remove_file(&p);
            }
        }
    }
    #[cfg(unix)]
    fs::File::open(dir)?.sync_all()?;
    Ok(())
}
/// Create a new journal adjacent to the migrated V2 JSON. Never overwrite anything.
pub fn init(input:&Path, dir:&Path) -> Result<Status> {
    let input=fs::canonicalize(input)?;
    let base=fs::canonicalize(parent(&input))?;
    if fs::canonicalize(parent(dir))? != base { return Err(err("Journal must be a sibling of its migrated project")); }
    let raw = String::from_utf8(bytes_limited(&input, MAX_DOCUMENT)?)?;
    let (document,_) = migration::verified(&raw,&base)?;
    init_document(document,dir)
}
/// Create a native project without a V1 file, placeholder footage or sample media.
pub fn create(dir: &Path, profile: &str) -> Result<Status> {
    let (document,_) = migration::new_sequence(profile)?;
    init_document(document,dir)
}

fn init_document(document: migration::Document, dir: &Path) -> Result<Status> {
    let b = Baseline { sha256:key(&document)?, document };
    fs::create_dir(dir)?;
    if let Err(e)=bounded_write(&dir.join("baseline.json"),&b,MAX_DOCUMENT*2) { let _=fs::remove_dir(dir); return Err(e); }
    replay(dir)?.status()
}
pub fn status(dir:&Path)->Result<Status>{ let _lock=WriterLock::acquire(dir)?; replay(dir)?.status() }
/// Atomic append: publish an immutable event file only after validation. A repeated ID
/// with identical request returns its original receipt, even if the head advanced.
fn propose(s: &mut State, request: &Request) -> Result<(Receipt, bool)> {
    if let Some(e)=s.events.iter().find(|e|e.request.request_id==request.request_id) {
        if &e.request==request { return Ok((e.receipt.clone(),false)); }
        return Err(err("Idempotency key already used for a different request"));
    }
    if let Some(a)=s.archived.iter().find(|a|a.receipt.request_id==request.request_id) {
        if a.request_sha256==key(request)? { return Ok((a.receipt.clone(),false)); }
        return Err(err("Idempotency key already used for a different request"));
    }
    let receipt=s.step(request)?;
    let event=Event { event_sha256:key(&(request,&receipt))?, request:request.clone(), receipt:receipt.clone() };
    if serde_json::to_vec_pretty(&event)?.len() as u64 > MAX_RECORD { return Err(err("Event exceeds journal budget")); }
    Ok((receipt,true))
}
/// Preflight executes the same validation as commit without publishing an event.
pub fn preview(dir:&Path, request:&Request)->Result<Receipt>{
    let _lock=WriterLock::acquire(dir)?;
    let mut s=replay(dir)?;let (receipt,fresh)=propose(&mut s,request)?;if fresh{verify_typography(dir,&s,request)?;}Ok(receipt)
}
/// Exact timeline impact from the same native proposal used by commit.
#[derive(Clone,Debug,Serialize)]
pub struct Geometry { pub id:String,pub track:String,pub role:Role,pub start:i64,pub end:i64,pub source_start:i64,pub locked:bool }
#[derive(Clone,Debug,Serialize)]
pub struct Impact { pub receipt:Receipt,pub before_frames:i64,pub after_frames:i64,pub before:Vec<Geometry>,pub after:Vec<Geometry> }
pub fn preview_impact(dir:&Path,request:&Request)->Result<Impact>{
    let _lock=WriterLock::acquire(dir)?;
    let mut s=replay(dir)?;
    // An idempotent historical receipt is not a preview of the current state.
    if request.expected_revision!=s.revision()||s.events.iter().any(|e|e.request.request_id==request.request_id)||s.archived.iter().any(|a|a.receipt.request_id==request.request_id){return Err(err("Impact requires a fresh request at the current revision"))}
    let geometry=|d:&migration::Document|->Vec<Geometry>{d.sequence.tracks.iter().flat_map(|t|t.items.iter().map(move|i|Geometry{id:i.id.clone(),track:t.id.clone(),role:t.role.clone(),start:i.timeline.start.ticks,end:i.timeline.end_exclusive.ticks,source_start:i.source_range.start.ticks,locked:i.locked})).collect()};
    let before_frames=s.current.doc.sequence.frames;
    let mut before=geometry(&s.current.doc);
    let (receipt,fresh)=propose(&mut s,request)?;
    if !fresh{return Err(err("Impact requires a fresh proposal"))}
    let after_frames=s.current.doc.sequence.frames;
    let mut after=geometry(&s.current.doc);
    before.retain(|i|receipt.affected_items.contains(&i.id));
    after.retain(|i|receipt.affected_items.contains(&i.id));
    Ok(Impact{receipt,before_frames,after_frames,before,after})
}
pub fn commit(dir:&Path, request:Request)->Result<Receipt>{
    let _lock=WriterLock::acquire(dir)?;
    let mut s=replay(dir)?;
    // Segmento lleno: checkpoint antes de publicar, para que el
    // journal nunca rechace una edición por historial acumulado.
    let known = s.events.iter().any(|e|e.request.request_id==request.request_id)
        || s.archived.iter().any(|a|a.receipt.request_id==request.request_id);
    if !known && s.events.len() >= CHECKPOINT_AT {
        checkpoint(dir, &s)?;
        s = replay(dir)?;
    }
    let before=s.current.doc.clone();
    let (receipt,fresh)=propose(&mut s,&request)?;
    if fresh {
        // Structural replay is pure; newly published asset references must be verified against actual files.
        super::media_ingestion::verify_new(&before,&s.current.doc)?;
        verify_typography(dir,&s,&request)?;
        let event=Event { event_sha256:key(&(&request,&receipt))?, request, receipt:receipt.clone() };
        bounded_write(&dir.join(format!("event-{:06}.json",receipt.revision)),&event,MAX_RECORD)?;
    }
    Ok(receipt)
}
pub fn snapshot(dir:&Path,out:&Path)->Result<Status>{
    let dir=fs::canonicalize(dir)?;
    let base=fs::canonicalize(parent(&dir))?;
    if fs::canonicalize(parent(out))? != base { return Err(err("Snapshot must be a sibling of the journal (relative media paths)")); }
    let _lock=WriterLock::acquire(&dir)?;
    let s=replay(&dir)?;
    // Recheck original dependencies before exporting an authored snapshot.
    migration::journal_origin(&s.baseline, &base)?;
    super::media_ingestion::verify_all(&s.current.doc)?;
    save_new(out,&s.current.doc)?;
    s.status()
}

/// Read a verified immutable authored revision. Never project edited V2 back to V1.
// The paired monitor may prepare audio and video concurrently. Serialize only
// snapshot readers in this process; keep the cross-process writer lock intact.
static RENDER_SNAPSHOT_GATE:std::sync::Mutex<()> = std::sync::Mutex::new(());
pub(crate) fn render_snapshot(dir: &Path) -> Result<(migration::Document, super::Project, Status)> {
    let _gate=RENDER_SNAPSHOT_GATE.lock().map_err(|_|err("Render snapshot gate poisoned"))?;
    let dir = fs::canonicalize(dir)?;
    let _lock = WriterLock::acquire(&dir)?;
    let state = replay(&dir)?;
    let mut original = migration::journal_origin(&state.baseline, parent(&dir))?;
    // verified() independently reconstructs baseline and fingerprints all original dependencies.
    if state.baseline.dependencies_sha256!=state.current.doc.dependencies_sha256{return Err(err("Edited journal dependency identity differs from verified baseline"))}
    let status = state.status()?;
    let mut doc=state.current.doc;
    // Render-only projection: immutable journal hash remains status.document_sha256.
    // Include newly imported source identities in the same existing fingerprint contract.
    if super::media_ingestion::extend_project(&doc,&mut original)?{doc.dependencies_sha256=super::fingerprint(&original)?;}
    Ok((doc, original, status))
}

/// Read-only projection of the hash-verified journal. Media is verified separately by render preparation.
#[derive(Clone, Debug)]
pub struct View { pub document: migration::Document, pub status: Status }
pub fn view(dir:&Path)->Result<View>{let _lock=WriterLock::acquire(dir)?;let s=replay(dir)?;let status=s.status()?;Ok(View{document:s.current.doc,status})}

/// Historial de ejecución del journal (ECAP `exec.log` nativo):
/// eventos desde `since` (seq = revisión) con request y ops.
/// Tras un checkpoint los eventos archivados solo conservan recibo:
/// se declara `gap` si `since` cae antes del segmento retenido,
/// igual que el puente declara el truncado de su registro.
pub fn historial(dir:&Path, since:u64)->Result<serde_json::Value>{
    let _lock=WriterLock::acquire(dir)?;
    let s=replay(dir)?;
    let rev=s.revision();
    let log:Vec<_>=s.events.iter()
        .filter(|e|e.receipt.revision>since)
        .take(64)
        .map(|e|{
            let ops:Vec<String>=match &e.request.change{
                Action::Edit{ops}=>ops.iter().map(|op|{
                    serde_json::to_value(op).ok()
                        .and_then(|v|v["op"].as_str().map(str::to_string))
                        .unwrap_or_else(||"edit".into())
                }).collect(),
                Action::Undo=>vec!["undo".into()],
                Action::Redo=>vec!["redo".into()],
            };
            serde_json::json!({"seq":e.receipt.revision,"r":e.receipt.revision,
                "request_id":e.request.request_id,"ops":ops,
                "used":{"pm":e.receipt.affected_items.iter().filter(|i|i.contains('|')).collect::<Vec<_>>()}})
        }).collect();
    let total=s.events.iter().filter(|e|e.receipt.revision>since).count();
    Ok(serde_json::json!({"r":rev,"seq":rev,"from":since,"log":log,
        "total":total,"has_more":total>64,
        "gap":if since<s.base_revision{1}else{0},
        "nota":"eventos del journal v2; gap=1 si since cae antes del checkpoint (archivados solo con recibo); journal=verdad del proyecto"}))
}

pub(crate) fn graphic_matte_binding(d:&migration::Document,op:&Edit)->Result<()>{
 let Edit::SetGraphicMatte{id,reference_id,source_sha256,source_start,first,evidence_sha256,mask,..}=op else{return Err(err("Expected graphic matte"))};
 let(t,i)=locate_graphic(d,id)?;let(rt,ri)=locate(d,reference_id)?;let title=&d.sequence.tracks[t].items[i];let reference=&d.sequence.tracks[rt].items[ri];let Source::Composition(comp)=&title.source else{return Err(err("Expected vector title"))};
 if d.sequence.tracks[t].role!=Role::Graphics||d.sequence.tracks[rt].role!=Role::Video||d.sequence.compositions.get(comp).is_none_or(|c|c.owner!=*reference_id)||!matches!(&reference.source,Source::Media(s) if s==source_sha256)||reference.source_range.start.ticks!=*source_start||title.timeline.start.ticks<reference.timeline.start.ticks||title.timeline.end_exclusive.ticks>reference.timeline.end_exclusive.ticks||!mask.valid()||first.checked_add(mask.frames.len()as u64).is_none_or(|end|end> (reference.timeline.end_exclusive.ticks-reference.timeline.start.ticks)as u64)||reference.timeline.start.ticks+(*first as i64)>=title.timeline.end_exclusive.ticks||reference.timeline.start.ticks+(*first as i64)+mask.frames.len()as i64<=title.timeline.start.ticks||evidence_sha256.len()!=64||!evidence_sha256.bytes().all(|b|b.is_ascii_hexdigit())||reference.effects.iter().any(|e|e!=&format!("color:{reference_id}"))||title.effects.iter().any(|e|e!=&format!("graphic-matte:{id}")&&e!=&format!("title-style:{id}")){return Err(err("Title matte requires its untransformed owner, matching source and full verified range; remove other geometry/masks first"))}
 Ok(())
}

fn title_style_binding(d:&migration::Document,id:&str,style:&super::typography::kinetic::Style)->Result<()>{
 let(t,i)=locate_graphic(d,id)?;let item=&d.sequence.tracks[t].items[i];if d.sequence.tracks[t].role!=Role::Graphics||!matches!(&item.source,Source::Composition(_))||!style.valid()||item.effects.iter().any(|e|e!=&format!("title-style:{id}")&&e!=&format!("graphic-matte:{id}")){return Err(err("Invalid title style binding"))}Ok(())
}
fn verify_typography(dir:&Path,s:&State,q:&Request)->Result<()>{
 let Action::Edit{ops}=&q.change else{return Ok(())};if !ops.iter().any(|op|matches!(op,Edit::SetTitleStyle{..}|Edit::SetTitleText{..}|Edit::RemoveTitleStyle{..}|Edit::CreateTitle{..}|Edit::MoveTitle{..}|Edit::DeleteTitle{..})){return Ok(())}
 let mut p=migration::journal_origin(&s.baseline,parent(dir))?;let d=&s.current.doc;super::media_ingestion::extend_project(d,&mut p)?;let mut scene=douno_motion_graphics::Scene::default();
 for track in d.sequence.tracks.iter().filter(|t|t.role==Role::Graphics){for item in &track.items{let Source::Composition(id)=&item.source else{return Err(err("Expected title"))};let comp=&d.sequence.compositions[id];let mut shot=p.shots.first().ok_or("Missing source project")?.clone();shot.id=item.id.clone();shot.title=comp.text.clone();shot.template=comp.template.clone();shot.frames=(item.timeline.end_exclusive.ticks-item.timeline.start.ticks).try_into()?;let style=title_style(d,&item.id)?;super::typography::append_styled(&p,&shot,d.sequence.profile.width,d.sequence.profile.height,&mut scene,style.as_ref())?;}}
 Ok(())
}
pub(crate) fn title_style(d:&migration::Document,id:&str)->Result<Option<super::typography::kinetic::Style>>{
 let Some(fx)=d.effects.get(&format!("title-style:{id}"))else{return Ok(None)};if fx.owner!=id||fx.domain!="title_style_v1"||fx.digest!=key(&fx.parameters)?{return Err(err("Invalid title style identity"))}
 let Edit::SetTitleStyle{id:owner,style}=serde_json::from_value(fx.parameters.clone())? else{return Err(err("Invalid title style payload"))};if owner!=id{return Err(err("Title style owner mismatch"))}title_style_binding(d,id,&style)?;Ok(Some(style))
}

fn title_range(d:&migration::Document,start:i64,frames:i64)->Result<(douno_core::time::TimeRange,douno_core::time::TimeRange)>{
 let fps=d.sequence.profile.fps;if !(3..=600).contains(&frames)||start<0{return Err(err("Title duration 3–600 frames"))}let end=start.checked_add(frames).ok_or("Title range overflow")?;let range=|a,b|->Result<_>{Ok(douno_core::time::TimeRange::new_timeline(douno_core::time::RationalTime::new(a,fps)?,douno_core::time::RationalTime::new(b,fps)?)?)};Ok((range(start,end)?,range(0,frames)?))
}
fn create_title(d:&mut migration::Document,id:&str,owner:&str,text:&str,start:i64,frames:i64,font_sha:&str)->Result<()>{
 if id.is_empty()||id.len()>64||!id.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b':'|b'_'|b'-'))||text.trim().is_empty()||text.chars().count()>80||text.chars().any(char::is_control)||font_sha.len()!=64||!font_sha.bytes().all(|b|b.is_ascii_hexdigit())||d.sequence.tracks.iter().flat_map(|t|&t.items).any(|i|i.id==id)||d.sequence.tracks.iter().filter(|t|t.role==Role::Graphics).count()>=32{return Err(err("Invalid title creation budget"))}
 let(t,i)=locate(d,owner)?;let v=&d.sequence.tracks[t].items[i];let(timeline,source_range)=title_range(d,start,frames)?;if v.locked||start<v.timeline.start.ticks||timeline.end_exclusive.ticks>v.timeline.end_exclusive.ticks{return Err(err("Title must be inside unlocked owner clip"))}
 let comp=format!("title:{id}");let track=format!("graphic-track:{id}");if d.sequence.compositions.contains_key(&comp)||d.sequence.tracks.iter().any(|t|t.id==track){return Err(err("Duplicate title identity"))}
 let mut style=super::typography::kinetic::Style::default();style.font_sha256=Some(font_sha.to_ascii_lowercase());let op=Edit::SetTitleStyle{id:id.into(),style};let parameters=serde_json::to_value(&op)?;let digest=key(&parameters)?;let effect=format!("title-style:{id}");d.effects.insert(effect.clone(),migration::Effect{owner:id.into(),domain:"title_style_v1".into(),digest,parameters});
 d.sequence.compositions.insert(comp.clone(),douno_core::project_v2::Composition{text:text.into(),template:"center".into(),owner:owner.into()});
 d.sequence.tracks.push(Track{id:track,name:None,role:Role::Graphics,items:vec![douno_core::project_v2::Item{id:id.into(),source:Source::Composition(comp),timeline,source_range,linked_group:None,locked:false,effects:vec![effect]}]});Ok(())
}
fn move_title(d:&mut migration::Document,id:&str,start:i64,frames:i64)->Result<()>{
 let(t,i)=locate_graphic(d,id)?;let item=&d.sequence.tracks[t].items[i];let Source::Composition(comp)=&item.source else{return Err(err("Expected title"))};let owner=&d.sequence.compositions[comp].owner;let(rt,ri)=locate(d,owner)?;let v=&d.sequence.tracks[rt].items[ri];let(timeline,source_range)=title_range(d,start,frames)?;
 if item.locked||start<v.timeline.start.ticks||timeline.end_exclusive.ticks>v.timeline.end_exclusive.ticks||title_style(d,id)?.is_none(){return Err(err("Styled title must remain inside its unlocked owner"))}let item=&mut d.sequence.tracks[t].items[i];item.timeline=timeline;item.source_range=source_range;Ok(())
}

/// Metadata witness for the already verified read-only interactive lease.
/// A changed file set or timestamp invalidates it; commit/export still replay and hash.
#[derive(Clone,Debug,PartialEq,Eq)]pub(crate) struct JournalWitness(Vec<(String,u64,std::time::SystemTime)>);
pub(crate) fn journal_witness(dir:&Path)->Result<JournalWitness>{
 let _lock=WriterLock::acquire(dir)?;let mut paths=vec![];
 for entry in fs::read_dir(dir)?{let entry=entry?;let name=entry.file_name();let name=name.to_str().ok_or("Non UTF-8 journal entry")?;if name=="baseline.json"||name=="checkpoint.json"||name.starts_with("event-"){let m=entry.metadata()?;if !m.is_file(){return Err(err("Invalid journal witness entry"))}paths.push((name.to_owned(),m.len(),m.modified()?));}}
 paths.sort_by(|a,b|a.0.cmp(&b.0));if paths.len()>MAX_EVENTS+2||paths.first().is_none_or(|p|p.0!="baseline.json"){return Err(err("Invalid journal witness file set"))}Ok(JournalWitness(paths))
}

#[cfg(test)]
mod checkpoint_tests {
    use super::*;

    fn temp_journal() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "edit-journal-checkpoint-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let journal = dir.join("proyecto.journal");
        create(&journal, "test").unwrap();
        journal
    }

    fn marker(revision: u64, id: &str, text: &str) -> Request {
        Request {
            expected_revision: revision,
            request_id: id.into(),
            change: Action::Edit {
                ops: vec![Edit::IndexMarker {
                    frame: 0,
                    text: Some(text.into()),
                }],
            },
        }
    }

    #[test]
    fn journal_no_se_congela_tras_256_ediciones_y_deshace_cruzando_checkpoint() {
        let journal = temp_journal();
        let mut first_event = Vec::new();
        for revision in 0..300u64 {
            let text = if revision % 2 == 0 { "a" } else { "b" };
            let receipt =
                commit(&journal, marker(revision, &format!("req-{revision}"), text))
                    .unwrap();
            assert_eq!(receipt.revision, revision + 1);
            if revision == 0 {
                first_event = fs::read(journal.join("event-000001.json")).unwrap();
            }
        }
        // Denominador: 300 ediciones > 256 del límite anterior.
        assert!(journal.join("checkpoint.json").exists());
        let events = fs::read_dir(&journal)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with("event-")
            })
            .count();
        assert!(events <= CHECKPOINT_AT, "eventos en disco {events}");
        let head = view(&journal).unwrap();
        assert_eq!(head.status.revision, 300);
        assert!(head.status.undo_depth >= 300);
        // Cierre abrupto simulado: un evento ya archivado reaparece;
        // replay lo ignora en vez de reaplicarlo o fallar.
        fs::write(journal.join("event-000001.json"), &first_event).unwrap();
        assert_eq!(view(&journal).unwrap().status.revision, 300);
        fs::remove_file(journal.join("event-000001.json")).unwrap();
        // Idempotencia archivada: repetir la petición 10 devuelve su
        // recibo original sin publicar nada.
        let repeated = commit(&journal, marker(9, "req-9", "b")).unwrap();
        assert_eq!(repeated.revision, 10);
        assert_eq!(view(&journal).unwrap().status.revision, 300);
        // Deshacer/rehacer cruzan el checkpoint con digest exacto.
        for revision in 300..305u64 {
            commit(
                &journal,
                Request {
                    expected_revision: revision,
                    request_id: format!("undo-{revision}"),
                    change: Action::Undo,
                },
            )
            .unwrap();
        }
        assert_ne!(
            view(&journal).unwrap().status.document_sha256,
            head.status.document_sha256
        );
        for revision in 305..310u64 {
            commit(
                &journal,
                Request {
                    expected_revision: revision,
                    request_id: format!("redo-{revision}"),
                    change: Action::Redo,
                },
            )
            .unwrap();
        }
        assert_eq!(
            view(&journal).unwrap().status.document_sha256,
            head.status.document_sha256
        );
        let _ = fs::remove_dir_all(journal.parent().unwrap());
    }

    #[test]
    fn lock_huerfano_se_recupera_y_lock_vivo_se_respeta() {
        let journal = temp_journal();
        // Lock vivo (este proceso): se respeta.
        fs::write(journal.join(".edit.lock"), format!("{}\n", std::process::id()))
            .unwrap();
        assert!(status(&journal).is_err());
        fs::remove_file(journal.join(".edit.lock")).unwrap();
        // Lock huérfano (proceso terminado): se recupera solo.
        #[cfg(unix)]
        {
            let mut child = std::process::Command::new("true").spawn().unwrap();
            let pid = child.id();
            child.wait().unwrap();
            fs::write(journal.join(".edit.lock"), format!("{pid}\n")).unwrap();
            assert!(status(&journal).is_ok());
            assert!(!journal.join(".edit.lock").exists());
        }
        let _ = fs::remove_dir_all(journal.parent().unwrap());
    }
}

#[cfg(test)]
mod nodal_color_tests {
    use super::*;
    #[test]
    fn grafo_nodal_entra_por_journal_con_undo_redo_y_digest() {
        let dir = std::env::temp_dir().join(format!(
            "edit-nodal-color-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let journal = dir.join("proyecto.journal");
        create(&journal, "test").unwrap();
        let grafo = serde_json::json!({"entrada":{"bits":10,"matriz":"bt709","rango":"limitado","transferencia":"bt709"},
            "nodos":[{"nodo":"capa","base":[],"capa":[{"nodo":"paralelo","ramas":[{"nodos":[{"nodo":"aces","exposicion_ev":1.0}],"peso":1.0},{"nodos":[],"peso":1.0}]}],"modo":"normal","opacidad":0.75}],
            "salida":{"bits":10,"matriz":"bt709","rango":"limitado","transferencia":"pq"}});
        let req = |revision: u64, id: &str, change: Action| Request {
            expected_revision: revision,
            request_id: id.into(),
            change,
        };
        commit(
            &journal,
            req(0, "nodal-1", Action::Edit { ops: vec![Edit::SetNodalColor { grafo: Some(grafo) }] }),
        )
        .unwrap();
        let con_grafo = view(&journal).unwrap();
        let huella = crate::timeline_color::nodal_huella(&con_grafo.document)
            .unwrap()
            .expect("grafo nodal presente");
        assert_ne!(huella, 0);
        // Ejecución desde la superficie del editor (FP16 medido).
        let mut px = vec![douno_linear_render::compositor::Pixel::from_straight([0.2, 0.4, 0.6], 1.0)];
        let (mut w, mut h) = (1, 1);
        let error = crate::timeline_color::aplicar_nodal(
            &con_grafo.document, &mut px, &mut w, &mut h,
            douno_performance::planificador::Precision::Fp16,
        )
        .unwrap();
        assert!(error <= 0.002 && px[0].rgb.iter().all(|v| v.is_finite()));
        // Undo retira el grafo; redo lo devuelve con digest exacto.
        commit(&journal, req(1, "nodal-undo", Action::Undo)).unwrap();
        let sin = view(&journal).unwrap();
        assert!(crate::timeline_color::nodal_huella(&sin.document).unwrap().is_none());
        commit(&journal, req(2, "nodal-redo", Action::Redo)).unwrap();
        let vuelta = view(&journal).unwrap();
        assert_eq!(vuelta.status.document_sha256, con_grafo.status.document_sha256);
        assert_eq!(crate::timeline_color::nodal_huella(&vuelta.document).unwrap(), Some(huella));
        // Grafo inválido (escalar en rama) se abstiene al entrar.
        let malo = serde_json::json!({"entrada":{"bits":10,"matriz":"bt709","rango":"limitado","transferencia":"bt709"},
            "nodos":[{"nodo":"paralelo","ramas":[{"nodos":[{"nodo":"escalar","ancho":2,"alto":2}],"peso":1.0},{"nodos":[],"peso":1.0}]}],
            "salida":{"bits":10,"matriz":"bt709","rango":"limitado","transferencia":"pq"}});
        assert!(commit(
            &journal,
            req(3, "nodal-malo", Action::Edit { ops: vec![Edit::SetNodalColor { grafo: Some(malo) }] }),
        )
        .is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod pipeline_ramas_tests{
 use super::*;
 fn journal_temporal(nombre:&str)->(PathBuf,PathBuf){
  let dir=std::env::temp_dir().join(format!("edit-{nombre}-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
  fs::create_dir_all(&dir).unwrap();let journal=dir.join("proyecto.journal");create(&journal,"test").unwrap();(dir,journal)
 }
 fn req(revision:u64,id:&str,change:Action)->Request{Request{expected_revision:revision,request_id:id.into(),change}}
 #[test]
 fn pipeline_color_y_ramas_por_journal_con_undo_redo_exacto(){
  let (dir,journal)=journal_temporal("pipeline-ramas");
  let ocio="ocio_profile_version: 2.1\nname: prueba\nroles:\n  scene_linear: ACEScg\ncolorspaces:\n  - !<ColorSpace>\n    name: ACEScg\n    to_reference: !<MatrixTransform> {matrix: [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]}\n  - !<ColorSpace>\n    name: Grade CDL\n    from_reference: !<CDLTransform>\n      slope: [1.1, 1, 0.9]\n      offset: [0.01, 0, -0.01]\n      power: [1, 1, 1]\n      saturation: 0.5\n";
  let pipeline=serde_json::json!({
   "trim":{"blanco_sdr_nits":100.0,"rodilla_nits":80.0,"pico_contenido_nits":1000.0},
   "reduccion":{"fuerza_temporal":0.5,"umbral_movimiento":0.06,"radio_espacial":1,"sigma_espacial":1.0,"sigma_rango":0.03},
   "ocio":{"config_yaml":ocio,"src":"ACEScg","dst":"Grade CDL"},
   "precision":"fp16","presupuesto_delta_e":1.0});
  commit(&journal,req(0,"pipe-1",Action::Edit{ops:vec![Edit::SetColorPipeline{pipeline:Some(pipeline)}]})).unwrap();
  let candidatos=serde_json::json!([
   {"id":1,"pista":0,"fuente":{"inicio":[0,1],"fin":[10,1]},"etiquetas":["fiesta"],"energia_milli":900,"movimiento_milli":500,"nitidez_milli":800,"ritmo_milli":900},
   {"id":2,"pista":0,"fuente":{"inicio":[0,1],"fin":[10,1]},"etiquetas":["baile"],"energia_milli":950,"movimiento_milli":500,"nitidez_milli":800,"ritmo_milli":900}]);
  commit(&journal,req(1,"cand-1",Action::Edit{ops:vec![Edit::SetCandidatosMontaje{candidatos}]})).unwrap();
  let rama=serde_json::json!({"evento":"agregar_rama","rama":{"id":10,"nombre":"energia",
   "intencion":{"tipo":"energia-alta","etiquetas_deseadas":["fiesta"],"duracion_objetivo":[15,1]},
   "clips":[{"candidato":2,"pista":0,"timeline":{"inicio":[0,1],"fin":[10,1]}},
            {"candidato":1,"pista":0,"timeline":{"inicio":[10,1],"fin":[15,1]}}]}});
  commit(&journal,req(2,"rama-1",Action::Edit{ops:vec![Edit::EventoRamaMontaje{evento:rama}]})).unwrap();
  commit(&journal,req(3,"rama-2",Action::Edit{ops:vec![Edit::EventoRamaMontaje{evento:serde_json::json!({"evento":"seleccionar_rama","id":10})}]})).unwrap();
  let con_todo=view(&journal).unwrap();
  let historial=historial_ramas(&con_todo.document).unwrap();
  assert_eq!(historial.estado().seleccionada,Some(10));
  assert_eq!(historial.estado().ramas[&10].clips.len(),2);
  let hash_ramas=historial.estado().hash();
  // Inspector sobre cuadro HDR 2020 en nits: trim + reducción +
  // scopes + ACES/OCIO ΔE2000, salida SDR lineal en [0,1].
  let mut estado=douno_color::reduccion_ruido::EstadoTemporal::new();
  let cuadro:Vec<[f64;3]>=(0..64).map(|i|{let v=if i%8<4{800.0}else{50.0};[v,v*0.9,v*0.8]}).collect();
  let (salida,informe)=crate::timeline_color::aplicar_pipeline(&con_todo.document,&cuadro,8,&mut estado).unwrap();
  assert_eq!(salida.len(),64);
  assert!(salida.iter().flatten().all(|v|v.is_finite()&&(0.0..=1.0).contains(v)));
  assert!(!informe.hdr_preservado&&informe.precision=="fp16");
  let trim=informe.trim.expect("informe de trim");
  assert!(trim.max_cll_nits>700.0&&trim.fuera_gamut_despues==0.0);
  assert_eq!(informe.scopes.estadisticas.pixeles,64);
  assert!(informe.aces_ocio.con_ocio&&informe.aces_ocio.total_rss<=2.0);
  assert!(informe.equivalencia_preview_export.delta_e_max<=1.0);
  assert!(informe.error_cuantizacion_max>0.0,"FP16 real medido");
  // Segundo cuadro: continuidad temporal de la reducción.
  let (salida2,_)=crate::timeline_color::aplicar_pipeline(&con_todo.document,&cuadro,8,&mut estado).unwrap();
  assert!(salida2.iter().flatten().all(|v|v.is_finite()));
  // Undo retira la selección; redo restaura documento exacto.
  commit(&journal,req(4,"undo-1",Action::Undo)).unwrap();
  let sin_seleccion=view(&journal).unwrap();
  assert_eq!(historial_ramas(&sin_seleccion.document).unwrap().estado().seleccionada,None);
  commit(&journal,req(5,"redo-1",Action::Redo)).unwrap();
  let vuelta=view(&journal).unwrap();
  assert_eq!(vuelta.status.document_sha256,con_todo.status.document_sha256);
  assert_eq!(historial_ramas(&vuelta.document).unwrap().estado().hash(),hash_ramas);
  // Rama con candidato inexistente o pista inexistente: abstención.
  let mala=serde_json::json!({"evento":"agregar_rama","rama":{"id":11,"nombre":"mala",
   "intencion":{"tipo":"calma","etiquetas_deseadas":[],"duracion_objetivo":[5,1]},
   "clips":[{"candidato":99,"pista":0,"timeline":{"inicio":[0,1],"fin":[5,1]}}]}});
  assert!(commit(&journal,req(6,"rama-mala",Action::Edit{ops:vec![Edit::EventoRamaMontaje{evento:mala}]})).is_err());
  let mala_pista=serde_json::json!([{"id":3,"pista":99,"fuente":{"inicio":[0,1],"fin":[10,1]},"etiquetas":[],"energia_milli":500,"movimiento_milli":500,"nitidez_milli":500,"ritmo_milli":500}]);
  assert!(commit(&journal,req(6,"cand-malo",Action::Edit{ops:vec![Edit::SetCandidatosMontaje{candidatos:mala_pista}]})).is_err());
  // Sin pipeline: el inspector se abstiene nombrando.
  commit(&journal,req(6,"pipe-off",Action::Edit{ops:vec![Edit::SetColorPipeline{pipeline:None}]})).unwrap();
  let sin_pipeline=view(&journal).unwrap();
  assert!(crate::timeline_color::aplicar_pipeline(&sin_pipeline.document,&cuadro,8,&mut estado).is_err());
  let _=fs::remove_dir_all(&dir);
 }
}

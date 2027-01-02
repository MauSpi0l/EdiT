//! Matriz canónica de paridad agente = humano (apartados 11–13 de
//! la especificación del arquitecto principal: Agent Capability
//! Parity, ECAP/AV Signature y presupuesto de tokens MCP).
//!
//! La verdad no es esta tabla: son cuatro superficies reales que
//! esta tabla contrasta y cuyos tests fallan si divergen sin
//! declarar:
//!
//! 1. Humano nativo: enum `commands::Edit` (journal v2) que pintan
//!    egui (`desktop_sequence`, `panel`, `superficie_*`), el
//!    catálogo «Todo lo que puedes hacer» (`panel::catalogo` +
//!    `catalogo_aplicar`) y la CLI.
//! 2. MCP nativo: `local_agent` (tools + schema de ops de
//!    `project_preview`/`project_commit`, `project_ecap`,
//!    `project_perception`, `project_catalog`).
//! 3. Puente Rust de la shell HTML (journal sesión v1, códigos
//!    `ed.*`/`co.*`/… + familias ECAP), atado al contrato por un
//!    test en su propio crate (`puente-rust`).
//! 4. ESL/contrato único: `douno_core::mcp_contract::OPS`, que
//!    ambas superficies MCP sirven con el mismo digest.
//!
//! Reglas que los tests de este módulo imponen:
//! - Toda variante nueva de `Edit` rompe la compilación de
//!   [`nombre_op`] (match exhaustivo sin comodín) hasta clasificarla
//!   aquí con su equivalente MCP o su abstención nombrada.
//! - El schema MCP declara exactamente las ops `Edit` ejecutables
//!   menos las de operador (`register_media`,
//!   `replace_with_derivative`: línea roja de Mau, solo él registra
//!   media en el nativo; publicar/borrar originales no existe en
//!   ninguna superficie).
//! - Todo código ESL declara superficie ejecutable real o frontera
//!   nombrada; todo token `nativo` del contrato existe en el schema
//!   o es una tool servida; todo código del puente está en el
//!   contrato.
//! - Toda clase del catálogo humano tiene vía MCP
//!   (`set_primitive` con `clase` abierta, sin whitelist: voz y
//!   gen-audio incluidos) o abstención nombrada del propio
//!   catálogo.
//!
//! MCP abierto (orden de Mau): ningún tipo de voz ni clase de
//! primitiva se rechaza por lista; el motor valida cada clase y
//! abstiene nombrando el insumo que falta. La única línea roja es
//! borrar originales/publicar/irreversible sin Mau.

use crate::commands::Edit;

/// Una fila de la matriz: capacidad humana y su equivalente agente
/// con params/unidades, permiso, precondiciones, consumidor real,
/// resultado verificable, reversibilidad y prueba de aceptación.
#[derive(Clone, Copy, Debug)]
pub struct Fila {
    pub capacidad_humana: &'static str,
    pub control_ui: &'static str,
    pub operacion_rust: &'static str,
    pub codigo_esl: &'static str,
    pub contrato_mcp: &'static str,
    pub params_unidades: &'static str,
    pub permiso: &'static str,
    pub precondiciones: &'static str,
    pub consumidor_real: &'static str,
    pub resultado_verificable: &'static str,
    pub reversibilidad: &'static str,
    pub prueba_aceptacion: &'static str,
}

const PRE_JOURNAL: &str =
    "revision base actual (expected_revision); clip/track bloqueado o variable protegida abstiene nombrado";
const RES_JOURNAL: &str =
    "recibo {revision, document_sha256, affected_items}; estado releido por project_status";
const REV_JOURNAL: &str = "undo/redo exacto del journal v2 (action undo/redo en solitario)";
const PRUEBA_JOURNAL: &str =
    "paridad::matriz_cubre_edit_y_schema + suite commands (apply/undo por op)";
const MCP_JOURNAL: &str = "project_preview -> project_commit (operador habilita ediciones)";

/// Fila journal v2 estándar: escribe con undo exacto.
const fn j(
    capacidad_humana: &'static str,
    control_ui: &'static str,
    operacion_rust: &'static str,
    codigo_esl: &'static str,
    params_unidades: &'static str,
    consumidor_real: &'static str,
) -> Fila {
    Fila {
        capacidad_humana,
        control_ui,
        operacion_rust,
        codigo_esl,
        contrato_mcp: MCP_JOURNAL,
        params_unidades,
        permiso: "escribe",
        precondiciones: PRE_JOURNAL,
        consumidor_real,
        resultado_verificable: RES_JOURNAL,
        reversibilidad: REV_JOURNAL,
        prueba_aceptacion: PRUEBA_JOURNAL,
    }
}

/// Fila solo-operador: declarada, nunca concedida por RPC.
const fn operador(
    capacidad_humana: &'static str,
    control_ui: &'static str,
    operacion_rust: &'static str,
    params_unidades: &'static str,
    consumidor_real: &'static str,
) -> Fila {
    Fila {
        capacidad_humana,
        control_ui,
        operacion_rust,
        codigo_esl: "ed.media",
        contrato_mcp: "abstencion nombrada: fuera del schema MCP (check_edit la rechaza)",
        params_unidades,
        permiso: "operador",
        precondiciones: "operador local al arrancar/ingerir; ningun argumento RPC la concede",
        consumidor_real,
        resultado_verificable: "asset registrado con source_sha256 visible en project_status",
        reversibilidad: REV_JOURNAL,
        prueba_aceptacion: "local_agent::media_de_operador_rechazada_en_rpc",
    }
}

/// Nombre wire (snake_case) de cada op `Edit`. Match exhaustivo a
/// propósito: una variante nueva no compila hasta entrar en la
/// matriz con equivalente MCP o abstención declarada.
pub fn nombre_op(edit: &Edit) -> &'static str {
    match edit {
        Edit::SetTransition { .. } => "set_transition",
        Edit::IndexMarker { .. } => "index_marker",
        Edit::DefineRole { .. } => "define_role",
        Edit::AssignRole { .. } => "assign_role",
        Edit::Assembly { .. } => "assembly",
        Edit::Splice { .. } => "splice",
        Edit::SpliceBatch { .. } => "splice_batch",
        Edit::SetSequenceRate { .. } => "set_sequence_rate",
        Edit::RegisterMedia { .. } => "register_media",
        Edit::ReplaceWithDerivative { .. } => "replace_with_derivative",
        Edit::InsertAudio { .. } => "insert_audio",
        Edit::RemoveAudio { .. } => "remove_audio",
        Edit::AddVideoTrack { .. } => "add_video_track",
        Edit::AddDialogueTrack { .. } => "add_dialogue_track",
        Edit::ReorderVideoTrack { .. } => "reorder_video_track",
        Edit::MoveDialogueTrack { .. } => "move_dialogue_track",
        Edit::InsertMedia { .. } => "insert_media",
        Edit::RemoveMedia { .. } => "remove_media",
        Edit::SetProjectivePlacement { .. } => "set_projective_placement",
        Edit::CreateTitle { .. } => "create_title",
        Edit::MoveTitle { .. } => "move_title",
        Edit::DeleteTitle { .. } => "delete_title",
        Edit::SetTitleStyle { .. } => "set_title_style",
        Edit::RemoveTitleStyle { .. } => "remove_title_style",
        Edit::SetTitleText { .. } => "set_title_text",
        Edit::SetGraphicMatte { .. } => "set_graphic_matte",
        Edit::RemoveGraphicMatte { .. } => "remove_graphic_matte",
        Edit::SetTemporalMask { .. } => "set_temporal_mask",
        Edit::SetCameraGroup { .. } => "set_camera_group",
        Edit::RemoveCameraGroup { .. } => "remove_camera_group",
        Edit::SetFilmFinish { .. } => "set_film_finish",
        Edit::SetSceneProgram { .. } => "set_scene_program",
        Edit::SetNodalColor { .. } => "set_nodal_color",
        Edit::SetColorPipeline { .. } => "set_color_pipeline",
        Edit::SetMix { .. } => "set_mix",
        Edit::SetSubtitleCues { .. } => "set_subtitle_cues",
        Edit::SetParam { .. } => "set_param",
        Edit::SetCandidatosMontaje { .. } => "set_candidatos_montaje",
        Edit::EventoRamaMontaje { .. } => "evento_rama_montaje",
        Edit::SetTimelineColor { .. } => "set_timeline_color",
        Edit::RemoveTimelineColor { .. } => "remove_timeline_color",
        Edit::MoveTimelineColor { .. } => "move_timeline_color",
        Edit::DuplicateTimelineColor { .. } => "duplicate_timeline_color",
        Edit::SetPrimitive { .. } => "set_primitive",
        Edit::ApplyPrimitivePlan { .. } => "apply_primitive_plan",
        Edit::RemovePrimitive { .. } => "remove_primitive",
        Edit::MovePrimitive { .. } => "move_primitive",
        Edit::DuplicatePrimitive { .. } => "duplicate_primitive",
        Edit::SetPrimitiveEnabled { .. } => "set_primitive_enabled",
        Edit::SetColorProgram { .. } => "set_color_program",
        Edit::SetMotion { .. } => "set_motion",
        Edit::SetContourMask { .. } => "set_contour_mask",
        Edit::SetRasterMask { .. } => "set_raster_mask",
        Edit::SetRotoMask { .. } => "set_roto_mask",
        Edit::MoveVideo { .. } => "move_video",
        Edit::SetLocked { .. } => "set_locked",
        Edit::TrimVideo { .. } => "trim_video",
        Edit::SplitVideo { .. } => "split_video",
        Edit::SlipVideo { .. } => "slip_video",
        Edit::RollVideo { .. } => "roll_video",
        Edit::SlideVideo { .. } => "slide_video",
        Edit::RippleVideo { .. } => "ripple_video",
        Edit::RippleStartVideo { .. } => "ripple_start_video",
        Edit::ReplaceVideo { .. } => "replace_video",
        Edit::SetTrackLocked { .. } => "set_track_locked",
        Edit::RippleRange { .. } => "ripple_range",
        Edit::CompactTrack { .. } => "compact_track",
        Edit::CreateSubclip { .. } => "create_subclip",
        Edit::RemoveSubclip { .. } => "remove_subclip",
        Edit::DuplicateSequence { .. } => "duplicate_sequence",
        Edit::ActivateSequence { .. } => "activate_sequence",
        Edit::PermuteVideo { .. } => "permute_video",
        Edit::StackVideo { .. } => "stack_video",
        Edit::CameraCuts { .. } => "camera_cuts",
        Edit::ChangeCamera { .. } => "change_camera",
        Edit::SetPrimaryStoryline { .. } => "set_primary_storyline",
        Edit::PositionVideo { .. } => "position_video",
        Edit::SetConnection { .. } => "set_connection",
        Edit::MoveVideoPolicy { .. } => "move_video_policy",
        Edit::LiftRange { .. } => "lift_range",
        Edit::DuplicateVideo { .. } => "duplicate_video",
        Edit::RemoveTrack { .. } => "remove_track",
        Edit::RenameTrack { .. } => "rename_track",
        Edit::SetSelection { .. } => "set_selection",
        Edit::SaveColorVersion { .. } => "save_color_version",
        Edit::ActivateColorVersion { .. } => "activate_color_version",
        Edit::RemoveColorVersion { .. } => "remove_color_version",
    }
}

/// Ops `Edit` solo-operador: fuera del schema MCP por línea roja.
pub const OPS_OPERADOR: &[&str] = &["register_media", "replace_with_derivative"];

/// Matriz del journal v2: una fila por op `Edit`.
pub const MATRIZ_EDIT: &[Fila] = &[
    j("Transicion entre clips (dissolve/morph)", "timeline egui / superficie profesional", "set_transition", "ed.trans", "a,b:id; spec tipada|null; morph tipado opcional", "render de transicion en preview/export"),
    j("Marcador de indice", "timeline egui (marcas)", "index_marker", "ed.mark", "frame:0..432000; text<=4096|null", "indice del documento, navegable"),
    j("Definir rol/etiqueta", "organizacion (roles)", "define_role", "ed.role", "id; label{name,color[3] 0..255,parent,enabled}", "roles del documento"),
    j("Asignar rol a clip", "desktop_sequence / organizacion", "assign_role", "ed.role", "id,role:id", "roles del documento"),
    j("Montaje por cortes (assembly)", "desktop_sequence / analisis de edicion", "assembly", "ed.assembly", "prefix; cuts:[frame]; remove:[[ini,fin]]", "secuencia reescrita en 1 transaccion"),
    j("Splice ripple/overwrite", "herramientas editoriales / OTIO", "splice", "ed.assembly", "plan{id,asset:sha256,track,dialogue,at,frames,source_start,sync} frames", "secuencia + dialogo sincronizados"),
    j("Splice multiple atomico", "director de ritmo", "splice_batch", "ed.assembly", "plans[1..64], at creciente", "secuencia en 1 transaccion"),
    j("Ritmo de secuencia (fps racional)", "desktop_sequence / CLI", "set_sequence_rate", "ed.rate", "num/den:1..100000; floor_boundaries:bool", "reloj racional de la secuencia"),
    operador("Registrar media nueva", "ingesta local del operador", "register_media", "media:Record con probe+sha256", "assets del documento; source_sha256 para el agente"),
    operador("Reemplazar por derivado (proxy/retime)", "retime local del operador", "replace_with_derivative", "id; media:Record", "asset derivado del documento"),
    j("Insertar audio", "desktop_sequence / cut room", "insert_audio", "ed.ins", "id,asset:sha256,track,start_frame,frames,source_start (frames)", "pista de dialogo/audio en mezcla y export"),
    j("Quitar audio", "desktop_sequence", "remove_audio", "ed.rm", "id", "secuencia sin el item; original intacto"),
    j("Anadir pista de video", "desktop_sequence", "add_video_track", "ed.trk+", "id", "pistas de la secuencia"),
    j("Anadir pista de dialogo", "desktop_sequence", "add_dialogue_track", "ed.trk+", "id", "pistas de la secuencia"),
    j("Reordenar pista de video", "desktop_sequence", "reorder_video_track", "ed.org", "id,position:0..4096", "orden de composicion"),
    j("Mover pista de dialogo", "desktop_sequence", "move_dialogue_track", "ed.org", "video_id,track:id", "asociacion video-dialogo"),
    j("Insertar clip", "timeline egui / herramientas", "insert_media", "ed.ins", "id,asset:sha256,video_track,dialogue_track|null,start_frame,frames,source_start", "secuencia; preview/export"),
    j("Quitar clip", "timeline egui", "remove_media", "ed.rm", "id (confirm en puente; preview+commit en nativo)", "secuencia sin el item; original intacto"),
    j("Colocacion proyectiva con evidencia", "tracking de timeline", "set_projective_placement", "vx.adj", "id,source_sha256,reference+sha,evidence_sha256,quad tipado", "composicion proyectiva en render"),
    j("Crear titulo", "desktop_sequence / motion", "create_title", "mo.layer", "id,owner,text<=4096,start_frame,frames,font_sha256", "capa de titulo en preview/export"),
    j("Mover titulo", "desktop_sequence", "move_title", "mo.title", "id,start_frame,frames", "capa de titulo"),
    j("Borrar titulo", "desktop_sequence", "delete_title", "mo.title", "id", "secuencia sin el titulo"),
    j("Estilo de titulo (tipografia cinetica)", "desktop_sequence / panel", "set_title_style", "mo.title", "id,style tipado", "render del titulo"),
    j("Quitar estilo de titulo", "desktop_sequence", "remove_title_style", "mo.title", "id", "render del titulo"),
    j("Texto/plantilla de titulo", "desktop_sequence", "set_title_text", "mo.layer", "id,text<=4096,template:id", "render del titulo"),
    j("Matte grafico con evidencia", "roto / composicion", "set_graphic_matte", "vx.matte", "id,reference,source_sha256,evidence_sha256,mask tipada,inside:bool", "matte en composicion"),
    j("Quitar matte grafico", "desktop_sequence", "remove_graphic_matte", "vx.matte", "id", "composicion sin matte"),
    j("Mascara temporal con evidencia", "tracking / roto", "set_temporal_mask", "vx.adj", "id,source_sha256,evidence_sha256,mask tipada,association", "mascara en composicion"),
    j("Grupo de camara (color)", "color de timeline", "set_camera_group", "co.film", "group tipado", "grade por grupo en render"),
    j("Quitar grupo de camara", "color de timeline", "remove_camera_group", "co.film", "id", "grade por grupo"),
    j("Guardar version de grade", "color de timeline (versiones)", "save_color_version", "co.version", "id; name", "foto de la pila de capas en el documento"),
    j("Activar version de grade", "color de timeline (versiones)", "activate_color_version", "co.version", "id", "sustituye la pila en la misma transaccion, undo exacto"),
    j("Borrar version de grade", "color de timeline (versiones)", "remove_color_version", "co.version", "id", "versiones del documento"),
    j("Film finish", "color de timeline / catalogo film_finish", "set_film_finish", "co.film", "finish tipado", "acabado filmico en render"),
    j("Programa de escena 3D", "panel3d / superficie motion-vfx-3d", "set_scene_program", "d3.scene", "program tipado|null (objetos/camara/luz)", "escena 3D en preview/export"),
    j("Grafo nodal de color", "sin control pintado: JSON de secuencia (desktop_nodal es superficie v1)", "set_nodal_color", "co.nodal", "grafo tipado|null (serial/paralelo/capa)", "color nodal en render"),
    j("Pipeline de color ACES/OCIO/HDR", "estudios de color", "set_color_pipeline", "co.pipeline", "pipeline tipado|null", "pipeline en render/export"),
    j("Mezcla canonica (buses/strips/layout)", "mezclador egui (mezcla_cues)", "set_mix", "au.mix", "mezcla tipada|null: gains dB, buses dialogue/music/effects/master, stereo|5.1", "mezcla en preview/export; loudness medido"),
    j("Cues de subtitulos", "desktop_sequence / subtitulos", "set_subtitle_cues", "sub.cue", "cues{version:1,shift,cues[{start,end,text}]}|null frames", "pista mov_text en MP4 + cues del documento"),
    j("Param ECAP del proyecto", "ventana IA / ECAP (no control de edicion)", "set_param", "rev.delta", "domain,target,name,value num|str|bool|[nums]|null; rangos PARAM_SPECS", "params del documento; protegida abstiene"),
    j("Candidatos de montaje semantico", "sin control pintado: analisis interno", "set_candidatos_montaje", "ed.candidatos", "candidatos JSON medidos", "candidatos declarados en el documento"),
    j("Evento de rama de montaje", "sin control pintado: historial interno", "evento_rama_montaje", "ed.candidatos", "evento JSON RamaMontaje", "historial de ramas del documento"),
    j("Capa de color de secuencia", "pila de color egui", "set_timeline_color", "co.timeline", "adjustment tipado", "pila de color en render"),
    j("Quitar capa de color", "pila de color egui", "remove_timeline_color", "co.timeline", "id", "pila de color"),
    j("Mover capa de color", "pila de color egui", "move_timeline_color", "co.timeline", "id,position", "orden de la pila"),
    j("Duplicar capa de color", "pila de color egui", "duplicate_timeline_color", "co.timeline", "id,new_id", "pila de color"),
    j("Primitiva/clase del catalogo (incl. voz y gen-audio)", "catalogo Usar + paneles (clase abierta)", "set_primitive", "fx.prim", "registro{id,clase,item,source_sha256,payload,motivos,digest}; clase sin whitelist", "consumidor de cada clase en preview/export o abstencion nombrada"),
    j("Aplicar plan aprobado estilo/corrientes", "primitivas (plan aprobado)", "apply_primitive_plan", "fx.prim", "registro tipado", "cortes+LUT+mezcla atomicos o abstencion sin parcial"),
    j("Quitar primitiva", "pila de efectos egui", "remove_primitive", "fx.prim", "id", "pila del documento"),
    j("Mover primitiva", "superficie motion-vfx-3d", "move_primitive", "fx.prim", "id,position", "orden de la pila"),
    j("Duplicar primitiva", "superficie motion-vfx-3d", "duplicate_primitive", "fx.prim", "id,new_id", "pila del documento"),
    j("Activar/bypass primitiva", "superficie motion-vfx-3d", "set_primitive_enabled", "fx.byp", "id,enabled:bool", "pila en render"),
    j("Programa de color por clip sdr|hdr|hdr_advanced", "panel de color egui", "set_color_program", "co.program", "id,source_sha256,program tipado (rangos COLOR_PROGRAMS)", "grade en preview/export; project_color_preview mide antes/despues"),
    j("Motion por clip (keyframes/canales/stack fx)", "desktop_sequence / motion", "set_motion", "mo.motion", "id,source_sha256,motion tipado ppm/mdeg", "transform/efectos en render"),
    j("Mascara de contorno", "mascaras (secuencia)", "set_contour_mask", "vx.adj", "id,source_sha256,loops_ppm 0..1000000", "mascara en composicion"),
    j("Mascara raster", "mascaras (secuencia)", "set_raster_mask", "vx.adj", "id,source_sha256,width,height,runs_hex", "mascara en composicion"),
    j("Mascara roto", "mascaras (secuencia)", "set_roto_mask", "vx.adj", "id,source_sha256,points_ppm[3..64],feather_ppm<=250000", "mascara en composicion"),
    j("Mover clip", "timeline egui", "move_video", "ed.mv", "id,track,start_frame", "secuencia"),
    j("Bloquear clip", "timeline egui", "set_locked", "ed.lock", "id,locked:bool (transaccion propia)", "lock rechaza mutaciones"),
    j("Recortar clip", "timeline egui", "trim_video", "ed.trim", "id,start_frame,end_frame", "secuencia"),
    j("Cortar clip", "timeline egui", "split_video", "ed.split", "id,at_frame,new_id", "secuencia"),
    j("Slip", "timeline egui", "slip_video", "ed.slip", "id,delta_frames", "fuente del clip"),
    j("Roll", "timeline egui", "roll_video", "ed.roll", "left,right,delta_frames", "corte entre vecinos"),
    j("Slide", "timeline egui", "slide_video", "ed.slide", "id,delta_frames", "clip entre vecinos"),
    j("Ripple trim", "timeline egui", "ripple_video", "ed.ripple", "id,delta_frames", "duracion + siguientes"),
    j("Ripple de inicio", "timeline egui / superficie profesional", "ripple_start_video", "ed.ripple", "id,delta_frames", "inicio + siguientes"),
    j("Reemplazar fuente del clip", "herramientas editoriales", "replace_video", "ed.replace", "id,asset:sha256 registrado,source_start", "clip con nueva fuente"),
    j("Bloquear pista", "timeline egui", "set_track_locked", "ed.lock", "track,locked:bool (transaccion propia)", "lock de pista"),
    j("Extract de rango multipista (cierra hueco)", "superficie profesional / organizacion", "ripple_range", "ed.extract", "prefix,start,end,tracks[] frames; confirm=preview+commit", "rango quitado y siguientes desplazados solo en pistas nombradas; duracion global y musica intactas"),
    j("Compactar pista", "herramientas de timeline", "compact_track", "ed.org", "track", "huecos cerrados"),
    j("Crear subclip", "organizacion", "create_subclip", "ed.subclip", "id,asset:sha256,name,source_in,source_out frames", "subclips del documento"),
    j("Quitar subclip", "organizacion", "remove_subclip", "ed.subclip", "id", "subclips del documento"),
    j("Duplicar secuencia", "organizacion", "duplicate_sequence", "ed.seq", "id", "secuencias del documento"),
    j("Activar secuencia", "organizacion", "activate_sequence", "ed.seq", "id", "secuencia activa"),
    j("Permutar clips de pista", "organizacion", "permute_video", "ed.org", "track,ids[],order[]", "orden de la pista"),
    j("Apilar clip en pista nueva", "organizacion", "stack_video", "ed.org", "id,new_track", "pistas de la secuencia"),
    j("Cortes multicamara", "organizacion / multicamara", "camera_cuts", "ed.multicam", "prefix,start,end,angles[],cuts[{frame,angle}]", "secuencia multicamara"),
    j("Cambiar angulo de camara", "organizacion / multicamara", "change_camera", "ed.multicam", "id,angle", "angulo del clip"),
    j("Storyline principal", "organizacion", "set_primary_storyline", "ed.org", "track:id|null", "storyline del documento"),
    j("Posicionar clip (prefijo)", "desktop_sequence", "position_video", "ed.org", "id,track,start_frame,prefix", "secuencia"),
    j("Conexion clip-padre (offset)", "organizacion", "set_connection", "ed.org", "child,parent:id|null,offset:frames", "clips conectados se mueven juntos"),
    j("Mover con politica insert/overwrite/reject", "herramientas de timeline", "move_video_policy", "ed.org", "id,track,start_frame,policy,sync[],prefix", "secuencia segun politica"),
    j("Lift de rango multipista (deja hueco)", "timeline egui / superficie profesional", "lift_range", "ed.lift", "prefix,start,end,tracks[] frames; confirm=preview+commit; transaccion propia", "hueco en pistas nombradas; dialogo enlazado y titulos siguen al clip; posteriores no se mueven"),
    j("Duplicar clip en destino libre", "timeline egui", "duplicate_video", "ed.dup", "id,new_id,track,start_frame; transaccion propia", "copia con dialogo a:{new_id}, titulos y efectos color/motion/roto re-ligados; matte/projective abstienen nombrados"),
    j("Quitar pista con sus clips", "timeline egui", "remove_track", "ed.trk-", "track; confirm=preview+commit; transaccion propia", "pista fuera; companero enlazado superviviente desenlazado declarado; bloqueados/storyline/conexiones abstienen"),
    j("Renombrar pista", "timeline egui (cabecera de pista)", "rename_track", "ed.rename", "track,name:str<=128|null", "Track.name en documento; status/percepcion/OTIO pintan el nombre, id estable"),
    j("Seleccion y playhead compartidos", "timeline egui (seleccion/playhead)", "set_selection", "ed.sel", "selection:id|null+clear_selection,playhead:0..frames", "params proyecto|selection/playhead journalados; project_status/percepcion los leen"),
];

/// Codigos que solo ejecuta el puente (journal v1) o que el humano
/// hace en la shell HTML: su equivalente nativo o abstencion.
pub const MATRIZ_PUENTE: &[Fila] = &[
    Fila { capacidad_humana: "Velocidad/retime con reversa", control_ui: "shell HTML inspector", operacion_rust: "SetParam timeline|clip|speed", codigo_esl: "ed.speed", contrato_mcp: "edit_apply (puente); nativo: abstencion nombrada (sin retime tipado)", params_unidades: "c,v!=0, |v| en (0,16] x", permiso: "escribe", precondiciones: "clip existe", consumidor_real: "consumidor de params en preview/render del puente", resultado_verificable: "recibo de entrega con params aplicados/abstenidos", reversibilidad: "undo journal v1", prueba_aceptacion: "suite puente-rust params" },
    Fila { capacidad_humana: "Importar material con probe real", control_ui: "shell HTML importar", operacion_rust: "Command::AddAsset (probe+sha256)", codigo_esl: "ed.import", contrato_mcp: "edit_apply (puente local del operador); nativo: operador (ed.media)", params_unidades: "path:str,id?:str", permiso: "escribe", precondiciones: "archivo legible; corrupto rechaza nombrado; id libre", consumidor_real: "asset journalado con geometria/fps/codec medidos; visor/export", resultado_verificable: "asset con sha256 en estado", reversibilidad: "undo journal v1; original intacto", prueba_aceptacion: "suite puente-rust ed.import" },
    Fila { capacidad_humana: "Snapshot del journal", control_ui: "shell HTML journal", operacion_rust: "snapshot sesion v1", codigo_esl: "jr.snap", contrato_mcp: "edit_apply (puente); nativo checkpoint automatico sin op RPC", params_unidades: "-", permiso: "escribe", precondiciones: "va solo en el plan", consumidor_real: "journal v1 materializado", resultado_verificable: "rev+1 verificable", reversibilidad: "no reversible (checkpoint)", prueba_aceptacion: "suite puente-rust" },
    Fila { capacidad_humana: "Precomposicion Motion y curvas Bezier", control_ui: "shell HTML Motion (capas/curvas)", operacion_rust: "SetParam motion|proyecto|precomp:<id> + layer:<id>:precomp/kf", codigo_esl: "mo.layer", contrato_mcp: "edit_apply mo.adj/mo.layer (puente); nativo: params set_param journalados, consumidor comun", params_unidades: "precomp:<id>=Scene JSON; desplazamiento_tiempo:frames, escala_tiempo:[-16,16] distinta de 0; kf:<prop>@<frame>=[v,x1,y1,x2,y2] x en [0,1]", permiso: "escribe", precondiciones: "precomp definida y valida; referencia inexistente abstiene y la contenedora no pinta", consumidor_real: "consumidor de params: Scene::prepare recursivo en preview RGB8 y export", resultado_verificable: "recibo aplicados/abstenidos + pixel preview/export", reversibilidad: "undo journal", prueba_aceptacion: "consumidor_params motion_precomp_y_curva_bezier" },
    Fila { capacidad_humana: "Grafo VFX nodal tipado", control_ui: "shell HTML VFX (nodos)", operacion_rust: "SetParam vfx|proyecto|grafo JSON", codigo_esl: "vx.node", contrato_mcp: "edit_apply vx.adj n=grafo (puente); nativo: params set_param, consumidor comun", params_unidades: "{nodos:[{id,operacion:{op,..},entradas}],salida} 1..256 nodos, salida imagen", permiso: "escribe", precondiciones: "grafo aciclico tipado valido; entradas imagen + normal_derivada/profundidad_derivada (luma, aproximadas declaradas); otra entrada abstiene nombrada", consumidor_real: "GrafoVfx por canal RGB lineal en preview RGB8 y export (tras fx_clip)", resultado_verificable: "recibo nodos/salida + informe nodos_vfx + pixel", reversibilidad: "undo journal", prueba_aceptacion: "consumidor_params vfx_grafo_journalado + nucleos grafo_json" },
    Fila { capacidad_humana: "Seleccion, bisel y modificadores 3D; export glTF", control_ui: "shell HTML 3D / panel3d egui / CLI panel3d-gltf", operacion_rust: "SetParam 3d obj seleccion/modificadores; panel3d::exportar_pieza_gltf", codigo_esl: "d3.obj", contrato_mcp: "edit_apply d3.obj (puente); nativo: params set_param + CLI glTF del operador", params_unidades: "seleccion {vertices,caras}; modificadores [{tipo:subdividir|extruir_cara|proporcional|bisel|espejo,..}] <=32; glTF PIEZA_JSON NEW_GLTF [FPS]", permiso: "escribe", precondiciones: "seleccion en rango sin duplicados; bisel fraccion (0,0.5); glTF sin sobrescribir", consumidor_real: "pila no destructiva -> Geometria::Malla en preview/export; glTF 2.0 con inventario firmado", resultado_verificable: "recibo seleccion/modificadores/triangulos; archivo glTF + inventario transforma/abstiene", reversibilidad: "undo journal; glTF archivo nuevo", prueba_aceptacion: "consumidor_params objeto3d_seleccion_bisel + panel3d exportar_gltf" },

    Fila { capacidad_humana: "Versiones de grade / pila de color de secuencia (puente)", control_ui: "shell HTML Color (versiones)", operacion_rust: "SetParam color|proyecto|version:<id> + color|proyecto|*", codigo_esl: "co.version;co.timeline", contrato_mcp: "edit_apply co.version/co.timeline (puente, fase5; contrato pendiente integracion) y save/activate_color_version nativo", params_unidades: "accion guardar|activar|borrar,id; vars{n:v} color de secuencia", permiso: "escribe", precondiciones: "version guardada para activar/borrar; foto = color de secuencia actual", consumidor_real: "consumidor de color global en preview/export; activar restaura la foto en 1 lote", resultado_verificable: "params color restaurados + recibo aplicados/abstenidos", reversibilidad: "undo journal", prueba_aceptacion: "puente fase5_ops_tipadas_puente_journal_undo" },
    Fila { capacidad_humana: "Mezcla completa / motion de clip / titulo / primitiva / matte / escena 3D (puente tipado)", control_ui: "shell HTML Audio/Motion/VFX/3D", operacion_rust: "SetParam mezcla|bus:* audio|track:* motion|clip:* motion|layer:* vfx|fx:* vfx|node:* 3d|obj:*", codigo_esl: "au.mix;mo.motion;mo.title;fx.prim;vx.matte;d3.scene", contrato_mcp: "edit_apply (puente, fase5; contrato pendiente integracion); nativo set_mix/set_motion/titulo/set_primitive/matte/set_scene_program", params_unidades: "buses/pistas gain_db/pan/mute/solo; vars motion; titulo texto+campos; clase abierta; matte campos; objetos[{id,k}]", permiso: "escribe", precondiciones: "clip/pista/asset existen; clase sin whitelist, consumidor valida", consumidor_real: "consumidor_params mezcla/motion/capas/efectos/escenas3d en preview/export con recibo", resultado_verificable: "recibo aplicados/abstenidos por clave + pixel/mezcla", reversibilidad: "undo journal", prueba_aceptacion: "puente fase5_ops_tipadas_puente_journal_undo" },
    Fila { capacidad_humana: "Reemplazar fuente y subclip de organizacion (puente)", control_ui: "shell HTML Edicion/Organizacion", operacion_rust: "Remove+Insert atomico mismo id; SetParam meta|subclip:<id>|*", codigo_esl: "ed.replace;ed.subclip", contrato_mcp: "edit_apply (puente, fase5; contrato pendiente integracion); nativo replace_video/create_subclip tipados", params_unidades: "t,c,as,ss?; id,as,nombre,s,f frames de fuente", permiso: "escribe", precondiciones: "clip no bloqueado; asset existe; f>s", consumidor_real: "secuencia con fuente nueva en el mismo sitio; org.query lista subclips en ambas superficies", resultado_verificable: "clip reemplazado + subclips[] en org.query", reversibilidad: "undo journal exacto", prueba_aceptacion: "puente fase5_ops_tipadas_puente_journal_undo" },
    Fila { capacidad_humana: "Ledger integral de tokens y usage declarado (nativo)", control_ui: "ventana IA / shell IA", operacion_rust: "token_ledger::TokenLedger persistido token-ledger.json junto al journal", codigo_esl: "budget.get;budget.usage", contrato_mcp: "project_ecap (nativo, fase5; contrato pendiente integracion) y edit_ecap (puente)", params_unidades: "input_tk?,output_tk?,razonamiento_tk?,fuente; fases ecap/percepcion/reporte", permiso: "escribe/lee", precondiciones: "usage declarado por el agente, nunca inventado", consumidor_real: "budget.get por fases con formulas, total parcial sin reporte, sobrevive a la sesion", resultado_verificable: "compacto + fases[] + usage reportado/sin_reportar", reversibilidad: "registro de sesion/proyecto, no journal de edicion", prueba_aceptacion: "local_agent fase5_certificacion_mcp_journal_preview_export" },
];

/// Herramientas MCP sin control humano equivalente (lectura/medicion
/// del agente) y familias ECAP: declaradas, no huecos.
pub const MATRIZ_AGENTE: &[Fila] = &[
    Fila { capacidad_humana: "IR creativa unificada: grafos cooperativos + canal paralelo", control_ui: "sin panel IR propio aun (brecha); grafos por dominio en Conexiones/Motion/VFX/3D existentes + MCP", operacion_rust: "SetParam ir|proyecto|sistema JSON SistemaCreativo (douno-nucleos::ir_creativa, DiarioCreativo reversible)", codigo_esl: "ir.sistema", contrato_mcp: "edit_apply ir.sistema (puente); nativo: params set_param journalados, consumidor comun", params_unidades: "sistema {grafos:[{id,dominio,nodos,conexiones,salida}],enlaces,canal} <=16 grafos/512 nodos/28672B carga; puertos tipados unidad+rango; canal peso_lineal[0,1] etapas<=8/ruta", permiso: "escribe", precondiciones: "sistema tipado aciclico global valido; cargas VFX/senales validadas por su motor, Motion/web/imagen/3D al consumir con abstencion nombrada por nodo", consumidor_real: "consumidor de params: capas Motion/web/imagen-codigo, grafo VFX, escenas 3D, series de senales horneadas en opacidad y canal paralelo lineal/no lineal en luz lineal, en preview RGB8 y export; digest en RenderPlan", resultado_verificable: "recibo por nodo/enlace + ir_digest/canal en recibo de entrega + pixel preview/export", reversibilidad: "undo journal + DiarioCreativo con inversas exactas", prueba_aceptacion: "nucleos ir_creativa + export consumidor_ir_e2e" },
    Fila { capacidad_humana: "Percepcion selectiva lv0..6 (frames/audio reales)", control_ui: "visor/scopes egui (humano ve; agente recibe content blocks)", operacion_rust: "mcp_percepcion / puente perception", codigo_esl: "perception.get", contrato_mcp: "project_perception + project_ecap perception.get; puente edit_ecap", params_unidades: "lv0..6,tgt,at:frame,media,media_bytes<=1048576,frag_s1..8", permiso: "lee", precondiciones: "insumo real medido o abstencion nombrada en abs[]", consumidor_real: "proof compuesto + mezcla renderizada (pixeles/WAV reales) + cache de evidencias entre sesiones por huella de entrada verificada sha256 (hit sin re-medir, corrupta nombrada y re-medida)", resultado_verificable: "manifiesto media{bytes,tokens_est,sha256} + cache:hit|miss|corrupta + abstenciones", reversibilidad: "lectura (cache en disco junto a sesion/journal, declarada)", prueba_aceptacion: "suite mcp_percepcion cache + puente percepcion cache/media" },
    Fila { capacidad_humana: "Catalogo unico + digest + rangos", control_ui: "catalogo egui/shell (humano)", operacion_rust: "mcp_contract::OPS/PARAM_SPECS", codigo_esl: "project.catalog", contrato_mcp: "project_catalog; puente edit_catalog", params_unidades: "{}", permiso: "lee", precondiciones: "-", consumidor_real: "contrato servido identico en ambas superficies", resultado_verificable: "digest del contrato", reversibilidad: "lectura", prueba_aceptacion: "paridad::contrato_tokens_existentes + puente catalogo" },
    Fila { capacidad_humana: "Estado del proyecto (rev/pistas/source_sha256)", control_ui: "timeline egui/shell", operacion_rust: "commands::view / estado puente", codigo_esl: "project.status", contrato_mcp: "project_status; puente edit_state", params_unidades: "{} / since=rev (delta puente)", permiso: "lee", precondiciones: "journal vinculado por el operador", consumidor_real: "documento/journal reales", resultado_verificable: "revision + filas compactas", reversibilidad: "lectura", prueba_aceptacion: "suite local_agent" },
    Fila { capacidad_humana: "Medir color antes/despues + scopes", control_ui: "scopes egui", operacion_rust: "sequence::color_preview", codigo_esl: "co.preview", contrato_mcp: "project_color_preview; puente sin decodificador (abstencion)", params_unidades: "request,frame:0..432000", permiso: "lee", precondiciones: "journal vinculado", consumidor_real: "frames reales compuestos + scopes", resultado_verificable: "metricas antes/despues", reversibilidad: "lectura", prueba_aceptacion: "suite sequence color_preview" },
    Fila { capacidad_humana: "ECAP: intencion/memoria/plan/evaluacion/presupuesto", control_ui: "ventana IA egui + shell IA", operacion_rust: "douno_core::ecap sobre params journalados", codigo_esl: "intent.set;mem.set;plan.set;eval.q;budget.set", contrato_mcp: "project_ecap; puente edit_ecap (misma semantica)", params_unidades: "{c,a,base_rev?,dry_run?} o plan {ops,base_rev}; tk_max tokens", permiso: "escribe/lee segun familia", precondiciones: "base_rev actual en mutaciones; protegidas abstienen", consumidor_real: "params del proyecto (memoria del proyecto, no de la sesion)", resultado_verificable: "rev + delta; budget.get libro de tokens por fase", reversibilidad: "undo exacto en mutaciones", prueba_aceptacion: "local_agent paridad puente/nativo mismo plan misma rev" },
    Fila { capacidad_humana: "AV Signature de referencia (medida, sin copiar)", control_ui: "shell IA / estilo por referencia egui", operacion_rust: "ref.profile medido desde asset registrado (puente v1 y nativo v2 ecap_nativo) + ref.set/get rico", codigo_esl: "ref.profile;ref.set;ref.get", contrato_mcp: "edit_ecap (puente) y project_ecap (nativo): misma firma troceada/memoria audiovisual", params_unidades: "asset,nombre?,decision adaptar|descartar|observar por rasgo", permiso: "escribe/lee", precondiciones: "asset registrado con material real", consumidor_real: "firma medida ritmo/cortes/paleta/loudness journalada + memoria audiovisual", resultado_verificable: "firma compacta con evidencias/confianza", reversibilidad: "undo journal", prueba_aceptacion: "suite puente ref.profile + local_agent ref_nativo" },
    Fila { capacidad_humana: "Investigacion/semantica suministrada con procedencia", control_ui: "ventana IA", operacion_rust: "douno_core::ecap research/sem", codigo_esl: "research.note;research.query;research.get;sem.set;sem.get", contrato_mcp: "project_ecap + edit_ecap; research/sem estructurados y research.get/sem.get ricos en ambas (douno_core::ecap)", params_unidades: "titulo/texto/fuente/conf/decision; persona/evento/relacion con evidencia temporal", permiso: "escribe/lee", precondiciones: "procedencia declarada; nunca inventado ni proc=medido", consumidor_real: "params + memoria operativa/audiovisual del proyecto", resultado_verificable: "registros compactos consultables", reversibilidad: "undo journal", prueba_aceptacion: "suite ecap puente/nativo" },
    Fila { capacidad_humana: "Organizacion: rating/tags/colecciones inteligentes/duplicados", control_ui: "biblioteca/organizacion shell y egui", operacion_rust: "organizacion::Regla sobre params meta (puente v1 y nativo v2 ecap_nativo)", codigo_esl: "org.tag;org.save;org.query", contrato_mcp: "edit_apply/edit_ecap (puente) y project_ecap (nativo): asset=sha256 registrado", params_unidades: "as:sha256,rating0..5|null,tag,on; nombre,regla{audio,usado,min_s,max_s,rating_min,tag,texto,duplicados}|null; coleccion|filtro,lim1..256", permiso: "escribe/lee", precondiciones: "asset registrado; regla reevaluada al consultar, nunca lista congelada", consumidor_real: "params meta|asset/coleccion journalados; query sobre assets/usos reales del documento", resultado_verificable: "filas {id,path,audio,dur_s,rating,tags,usos,duplicado} + total/duplicados/colecciones", reversibilidad: "undo journal en tag/save; query lectura", prueba_aceptacion: "organizacion::tests + local_agent org_nativo" },
    Fila { capacidad_humana: "Entrega/exportacion con recibo QC", control_ui: "shell HTML exportacion / entrega egui", operacion_rust: "ex.out puente (params) / ex.out nativo ecap_nativo (entrega_propia por preset o render_program MP4 completo)", codigo_esl: "ex.out", contrato_mcp: "edit_apply ex.out (puente); project_ecap ex.out (nativo, operador habilita ediciones, base_rev actual)", params_unidades: "out:nombre base en entregas/,preset?,draft? | cola:[{out,preset?,draft?}]|true journalada | n,v params export (canales 2|5.1, surround/centro/lfe por fuente/bus, vfr PTS racionales exactos)", permiso: "confirma", precondiciones: "sin sobrescribir salida ni recibo; va solo; draft abstiene nombrado en nativo; 5.1 master/png/mp4_pcm (mezcla de buses con colocacion, upmix sin ella) y vfr distribucion mp4/mov/mkv o master con sidecar racional, resto abstiene nombrado", consumidor_real: "render real local + <out>.recibo.json con revision/sha256/QC + QC senal re-decodificado (distribucion/webm) + ColaEntrega con manifiesto recuperable, progreso en cuadros y cancelacion intra-trabajo (puente /api/export/cola + shell), o abstencion nombrada sin archivo", resultado_verificable: "archivo(s) + recibo verificables (canales_audio, niveles_canales_db, mezcla51, pts_vfr/racional, senal_redecodificada; cola hechos/recuperados/cancelada); nunca publica", reversibilidad: "archivo nuevo; params n/v con undo journal", prueba_aceptacion: "suite puente ex.out/cola + local_agent ex_out_nativo + consumidor_params entrega_51/vfr/cola" },
    Fila { capacidad_humana: "Fase4: imagen/web/graficos/3D/Motion/VFX/ramas/motor/macros + compilador IR", control_ui: "shell HTML LUMA/DOUNO (catalogo IA) + egui catalogo; mismo journal", operacion_rust: "douno_core::esl_fase4 -> SetParam; performance::compilador sobre GrafoUnificado", codigo_esl: "img.trace;img.parts;img.pieza;comp.escena;comp.direccion;comp.rama;web.compile;web.export;web.sync;gx.link;gx.swap;gx.group;d3.depth;d3.extrude;d3.material;mo.bind;vx.relight;vx.occlude;cr.branch;cr.compare;cr.merge;engine.select;macro.define;macro.run;macro.list", contrato_mcp: "edit_ecap/edit_apply (puente) y project_ecap (nativo): misma semantica, contrato v5", params_unidades: "ver catalogo ecap[] del puente / project_catalog; macro ops<=32 expansion<=64 cmds", permiso: "escribe/lee segun familia", precondiciones: "base_rev actual; web.export/sync exigen web.compile; gx.swap exige posiciones journaladas; cr.merge exige rama abierta", consumidor_real: "consumidor params preview/export: capas motion (img/web/grupo/bind), grafo VFX con derivadas, objetos 3D profundidad/extrude/material, motor en identidad RenderPlan, ramas/macros en params; compilador lazy+CSE+fusion+teselas/SIMD+Roofline+memo contenido en render_plan::compilar_entrega", resultado_verificable: "recibo consumo aplicados/abstenidos + pixel preview; informe compilacion hash/kernels/motores", reversibilidad: "undo exacto journal v1/v2", prueba_aceptacion: "esl_fase4 tests + consumidor_params fase4 + compilador tests + puente paridad contrato" },
    Fila { capacidad_humana: "Calculos compactos de lectura (color/ritmo/geometria)", control_ui: "-", operacion_rust: "agent_contract::executable + local_agent::compact", codigo_esl: "cap.require", contrato_mcp: "discover_compact/negotiate_compact/execute_compact/editorial_batch", params_unidades: "ids/digest; calls<=32 con $ref/$arg", permiso: "lee", precondiciones: "digest vigente; sin escrituras", consumidor_real: "kernels puros existentes", resultado_verificable: "resultados + metricas de bytes/tokens ahorrados", reversibilidad: "lectura", prueba_aceptacion: "suite local_agent compact" },
];

/// Via MCP de cada clase del catalogo humano, generada del
/// catalogo vivo: clase aplicable -> `set_primitive` con la clase
/// abierta; clase que el formulario no basta -> abstencion nombrada
/// del propio catalogo (mismo insumo falta al agente).
pub fn filas_catalogo() -> Vec<(String, &'static str, String)> {
    let catalogo = crate::panel::catalogo();
    let mut filas = Vec::new();
    if let Some(entradas) = catalogo["operaciones"].as_array() {
        for e in entradas {
            let clase = e["clase"].as_str().unwrap_or_default().to_string();
            let via = match crate::catalogo_aplicar::via_de(&clase) {
                Some(crate::catalogo_aplicar::ViaCatalogo::AplicaJournal) => {
                    "set_primitive registro.clase (sin whitelist)"
                }
                Some(crate::catalogo_aplicar::ViaCatalogo::AplicaConArchivo) => {
                    "set_primitive con archivo del operador o abstencion nombrada"
                }
                Some(crate::catalogo_aplicar::ViaCatalogo::AbstieneNombrada) => {
                    "abstencion nombrada del catalogo (insumo/evidencia)"
                }
                None => "SIN CLASIFICAR",
            };
            filas.push((
                clase,
                via,
                e["abstencion"].as_str().unwrap_or_default().to_string(),
            ));
        }
    }
    filas
}

#[cfg(test)]
mod tests {
    use super::*;
    use douno_core::mcp_contract as mc;
    use std::collections::BTreeSet;

    fn set<'a>(xs: impl IntoIterator<Item = &'a str>) -> BTreeSet<&'a str> {
        xs.into_iter().collect()
    }

    #[test]
    fn matriz_cubre_edit_y_schema() {
        let matriz: Vec<&str> = MATRIZ_EDIT.iter().map(|f| f.operacion_rust).collect();
        assert_eq!(matriz.len(), set(matriz.iter().copied()).len(), "filas duplicadas");
        // Schema MCP = matriz menos operador, ni una mas ni una menos.
        let schema = crate::local_agent::ops_schema_nombres();
        let esperado: BTreeSet<&str> = set(matriz.iter().copied())
            .difference(&set(OPS_OPERADOR.iter().copied()))
            .copied()
            .collect();
        assert_eq!(
            set(schema.iter().map(|s| s.as_str())),
            esperado,
            "schema MCP y matriz Edit divergen sin declarar"
        );
        // Toda fila declara las 12 columnas y codigo ESL existente.
        for f in MATRIZ_EDIT.iter().chain(MATRIZ_PUENTE).chain(MATRIZ_AGENTE) {
            for campo in [
                f.capacidad_humana, f.control_ui, f.operacion_rust, f.contrato_mcp,
                f.params_unidades, f.permiso, f.precondiciones, f.consumidor_real,
                f.resultado_verificable, f.reversibilidad, f.prueba_aceptacion,
            ] {
                assert!(!campo.is_empty(), "columna vacia en {}", f.operacion_rust);
            }
            for codigo in f.codigo_esl.split(';') {
                assert!(
                    mc::op_spec(codigo).is_some(),
                    "codigo ESL {} de {} no existe en el contrato",
                    codigo,
                    f.operacion_rust
                );
            }
        }
        // Operador: declarado en matriz y fuera del schema.
        for op in OPS_OPERADOR {
            assert!(matriz.contains(op));
            assert!(!schema.iter().any(|s| s == op));
        }
        assert_eq!(mc::op_spec("ed.media").unwrap().perm, mc::Perm::Operator);
    }

    #[test]
    fn contrato_tokens_existentes() {
        let schema: BTreeSet<String> =
            crate::local_agent::ops_schema_nombres().into_iter().collect();
        let tools: BTreeSet<String> =
            crate::local_agent::herramientas_nombres().into_iter().collect();
        // La superficie egui declara exactamente las tools servidas.
        assert_eq!(
            set(crate::superficie_mcp::HERRAMIENTAS.iter().map(|h| h.nombre)),
            set(tools.iter().map(|s| s.as_str())),
            "superficie_mcp y local_agent divergen"
        );
        for o in mc::OPS {
            assert!(
                ["aplica", "lee", "-"].contains(&o.puente),
                "{} puente={} no es aplica|lee|-",
                o.code,
                o.puente
            );
            if o.nativo == "-" {
                assert!(!o.why.is_empty(), "{} sin nativo y sin frontera nombrada", o.code);
                continue;
            }
            for token in o.nativo.split('|') {
                assert!(
                    schema.contains(token)
                        || tools.contains(token)
                        || OPS_OPERADOR.contains(&token)
                        || ["action:undo", "action:redo"].contains(&token),
                    "{} declara nativo {token} que no existe en schema/tools",
                    o.code
                );
            }
            if o.puente == "-" {
                assert!(!o.why.is_empty(), "{} sin puente y sin frontera nombrada", o.code);
            }
        }
    }

    #[test]
    fn tokens_borrar_titulo_y_quitar_matte_en_su_codigo() {
        // delete_title vive en mo.title y remove_graphic_matte en
        // vx.matte: matriz y tokens nativos del contrato coinciden,
        // para que el agente descubra ambas ops por su código.
        for (operacion, codigo) in [
            ("delete_title", "mo.title"),
            ("remove_graphic_matte", "vx.matte"),
        ] {
            let fila = MATRIZ_EDIT
                .iter()
                .find(|f| f.operacion_rust == operacion)
                .unwrap_or_else(|| panic!("{operacion} sin fila en la matriz"));
            assert_eq!(fila.codigo_esl, codigo, "{operacion}");
            let spec = mc::op_spec(codigo).unwrap();
            assert!(
                spec.nativo.split('|').any(|t| t == operacion),
                "{codigo} no declara el token {operacion}: {}",
                spec.nativo
            );
        }
    }

    #[test]
    fn catalogo_humano_con_via_mcp_o_abstencion() {
        let filas = filas_catalogo();
        assert!(filas.len() >= 40, "catalogo humano sospechosamente corto: {}", filas.len());
        for (clase, via, abstencion) in &filas {
            assert_ne!(*via, "SIN CLASIFICAR", "clase {clase} sin via MCP ni abstencion");
            if via.starts_with("abstencion") {
                assert!(!abstencion.is_empty(), "clase {clase} abstiene sin motivo");
            }
        }
        // Voz y gen-audio: clase abierta, sin whitelist en el schema.
        for clase in ["gen_audio", "edit_voice"] {
            let fila = filas.iter().find(|(c, _, _)| c == clase);
            assert!(fila.is_some(), "clase {clase} fuera del catalogo");
        }
    }

    #[test]
    fn aceptacion_op_nueva_declarada_aplica_y_deshace() {
        // define_role no estaba en el schema MCP: ahora se declara,
        // el journal la aplica de verdad y undo restaura exacto.
        assert!(crate::local_agent::ops_schema_nombres()
            .iter()
            .any(|s| s == "define_role"));
        let dir = std::env::temp_dir().join(format!(
            "paridad-aceptacion-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let journal = dir.join("nativo");
        let inicial = crate::commands::create(&journal, "test").unwrap();
        let req: crate::commands::Request = serde_json::from_value(serde_json::json!({
            "expected_revision": 0, "request_id": "paridad-1",
            "change": {"action": "edit", "ops": [
                {"op": "define_role", "id": "principal",
                 "label": {"name": "Principal", "color": [200, 40, 40],
                           "parent": null, "enabled": true}}
            ]}
        }))
        .unwrap();
        let recibo = crate::commands::preview(&journal, &req).unwrap();
        assert_eq!(recibo.revision, 1);
        let aplicado = crate::commands::commit(&journal, req).unwrap();
        assert_ne!(aplicado.document_sha256, inicial.document_sha256);
        let undo: crate::commands::Request = serde_json::from_value(serde_json::json!({
            "expected_revision": 1, "request_id": "paridad-2",
            "change": {"action": "undo"}
        }))
        .unwrap();
        let deshecho = crate::commands::commit(&journal, undo).unwrap();
        assert_eq!(deshecho.document_sha256, inicial.document_sha256);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

//! Mezcla (`Mix`) y cues de subtítulos del escritorio dentro del
//! journal transaccional.
//!
//! Antes vivían fuera: la mezcla en memoria + archivos de versión
//! (`mix-<digest>/NNNN.json`, perfil `.mezcla.edit`) y los cues del
//! panel en memoria (historial efímero por digest), así que deshacer
//! no los revertía y el MP4 de escritorio no llevaba subtítulos.
//! Ahora son estado del documento, en `settings` bajo claves
//! versionadas como el resto de registros (`_edit_primitivas_v1`,
//! `_edit_subtitulos_v1`): entran por `Edit::SetMix` /
//! `Edit::SetSubtitleCues`, se validan en cada transacción y replay,
//! y undo/redo restaura el documento exacto (hash incluido).
//!
//! Forma canónica: mezcla por defecto o cues vacíos = sin clave (los
//! proyectos previos cargan igual). Los pines de revisión/digest y el
//! stem son selectores de exportación, no mezcla: se retiran al
//! journalar. La validación del journal es estructural (rangos,
//! orden, presupuestos); las referencias a pistas/clips las sigue
//! gateando `sequence_audio::check_mix` al renderizar, para que
//! borrar un clip no quede bloqueado por un envelope viejo: el
//! escritorio poda y re-journala antes de exportar/escuchar, y una
//! ruta CLI con referencias muertas se abstiene con motivo.
use super::*;

/// Mezcla de escritorio journalada (`sequence_audio::Mix` canónico).
pub const MEZCLA_KEY: &str = "_edit_mezcla_escritorio_v1";
/// Cues del panel de subtítulos journalados (cuadros + desfase).
pub const CUES_KEY: &str = "_edit_cues_escritorio_v1";

const MAX_CUES: usize = 4096;
const MAX_TEXTO_CHARS: usize = 4096;
const MAX_TEXTO_TOTAL: usize = 262_144;
const MAX_CUES_BYTES: usize = 768 * 1024;
const MAX_SHIFT: i64 = 1_000_000;

/// Un cue del panel: cuadros de secuencia (sin desfase) y texto plano.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Cue {
    pub start: i64,
    pub end: i64,
    pub text: String,
}

/// Cues del escritorio tal como viven en el documento. El desfase
/// (`shift`, cuadros) se aplica al muxear/crear títulos, igual que
/// en el panel; los tiempos guardados son los del panel.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Cues {
    pub version: u32,
    #[serde(default, skip_serializing_if = "es_cero")]
    pub shift: i64,
    pub cues: Vec<Cue>,
}

fn es_cero(v: &i64) -> bool {
    *v == 0
}

impl Cues {
    pub fn nuevos(shift: i64, cues: Vec<Cue>) -> Self {
        Self { version: 1, shift, cues }
    }
    /// Desde los cues del panel (`studio_tools::Cue`).
    pub fn desde_panel(shift: i64, cues: &[studio_tools::Cue]) -> Self {
        Self::nuevos(
            shift,
            cues.iter()
                .map(|c| Cue { start: c.start, end: c.end, text: c.text.clone() })
                .collect(),
        )
    }
    pub fn a_panel(&self) -> Vec<studio_tools::Cue> {
        self.cues
            .iter()
            .map(|c| studio_tools::Cue { start: c.start, end: c.end, text: c.text.clone() })
            .collect()
    }
}

/// Validación estructural de los cues: ordenados sin solapar (como
/// los deja el importador SRT y dividir/unir), tiempos representables
/// tras el desfase y presupuestos del journal. Que un cue caiga
/// fuera de la secuencia actual no invalida el documento (recortar
/// el montaje sigue siendo posible): al muxear se declara cuántos
/// quedaron fuera/recortados, nunca se pierden en silencio.
pub fn validar_cues(c: &Cues) -> Result<()> {
    if c.version != 1 {
        return Err(err(format!("Versión de cues de escritorio no soportada: {}", c.version)));
    }
    if c.cues.is_empty() || c.cues.len() > MAX_CUES {
        return Err(err("Cues de escritorio: 1..=4096 (sin cues, no hay registro)"));
    }
    if !(-MAX_SHIFT..=MAX_SHIFT).contains(&c.shift) {
        return Err(err("Desfase de subtítulos fuera de cota"));
    }
    if serde_json::to_vec(c)?.len() > MAX_CUES_BYTES {
        return Err(err("Cues de escritorio fuera del presupuesto del journal"));
    }
    // Techo representable: 2 h a 240 fps, el máximo de secuencia.
    const MAX_CUADRO: i64 = 7200 * 240;
    let mut anterior_fin: Option<i64> = None;
    let mut caracteres = 0usize;
    for (i, cue) in c.cues.iter().enumerate() {
        let inicio = cue.start.checked_add(c.shift).ok_or("Cue fuera de rango")?;
        let fin = cue.end.checked_add(c.shift).ok_or("Cue fuera de rango")?;
        if inicio < 0 || fin <= inicio || fin > MAX_CUADRO {
            return Err(err(format!(
                "Cue {i} con tiempos inválidos tras el desfase [{inicio}, {fin})"
            )));
        }
        if anterior_fin.is_some_and(|prev| inicio < prev) {
            return Err(err(format!(
                "Cue {i} solapa o desordena los subtítulos: ajusta tiempos antes de guardarlos en el montaje"
            )));
        }
        anterior_fin = Some(fin);
        if cue.text.trim().is_empty()
            || cue.text.chars().count() > MAX_TEXTO_CHARS
            || cue.text.chars().any(|ch| ch.is_control() && ch != '\n' && ch != '\t')
            || cue.text.contains("-->")
        {
            return Err(err(format!("Cue {i} con texto inválido para el journal")));
        }
        caracteres += cue.text.chars().count();
    }
    if caracteres > MAX_TEXTO_TOTAL {
        return Err(err("Cues de escritorio fuera del presupuesto de texto"));
    }
    Ok(())
}

/// Mezcla canónica para el journal: sin pines de revisión/digest ni
/// stem (selectores de exportación). El solo sí es estado del
/// mezclador y se conserva; la entrega lo retira como hasta ahora.
pub fn mezcla_canonica(mix: &sequence_audio::Mix) -> sequence_audio::Mix {
    let mut m = mix.clone();
    m.expected_revision = None;
    m.expected_document_sha256 = None;
    m.stem_role = None;
    m
}

/// ¿La mezcla es la de defecto (sin registro en el documento)?
pub fn mezcla_es_defecto(mix: &sequence_audio::Mix) -> Result<bool> {
    Ok(serde_json::to_value(mezcla_canonica(mix))? == serde_json::to_value(sequence_audio::Mix::default())?)
}

/// Lee la mezcla journalada. `None` en proyectos previos sin ella.
pub fn mezcla(d: &migration::Document) -> Result<Option<sequence_audio::Mix>> {
    let Some(v) = d.settings.get(MEZCLA_KEY) else { return Ok(None) };
    let mix: sequence_audio::Mix = serde_json::from_value(v.clone())?;
    sequence_audio::validar_estructura(&mix)?;
    if mix.expected_revision.is_some() || mix.expected_document_sha256.is_some() || mix.stem_role.is_some() {
        return Err(err("Mezcla journalada con pines/stem de exportación: no es forma canónica"));
    }
    Ok(Some(mix))
}

/// Escribe (o retira, con `None`/defecto) la mezcla en el documento.
pub fn escribir_mezcla(d: &mut migration::Document, mix: Option<&sequence_audio::Mix>) -> Result<()> {
    let settings = d.settings.as_object_mut().ok_or("Invalid document settings")?;
    match mix {
        Some(m) if !mezcla_es_defecto(m)? => {
            let canonica = mezcla_canonica(m);
            sequence_audio::validar_estructura(&canonica)?;
            settings.insert(MEZCLA_KEY.into(), serde_json::to_value(&canonica)?);
        }
        _ => {
            settings.remove(MEZCLA_KEY);
        }
    }
    Ok(())
}

/// Lee los cues journalados. `None` en proyectos previos sin ellos.
pub fn cues(d: &migration::Document) -> Result<Option<Cues>> {
    let Some(v) = d.settings.get(CUES_KEY) else { return Ok(None) };
    let c: Cues = serde_json::from_value(v.clone())?;
    validar_cues(&c)?;
    Ok(Some(c))
}

/// Escribe (o retira, con `None`/vacío) los cues en el documento.
pub fn escribir_cues(d: &mut migration::Document, c: Option<&Cues>) -> Result<()> {
    let settings = d.settings.as_object_mut().ok_or("Invalid document settings")?;
    match c {
        Some(c) if !c.cues.is_empty() => {
            validar_cues(c)?;
            settings.insert(CUES_KEY.into(), serde_json::to_value(c)?);
        }
        _ => {
            settings.remove(CUES_KEY);
        }
    }
    Ok(())
}

/// Validación en cada transacción/replay (desde `commands::apply`):
/// un registro alterado a mano rechaza en vez de renderizar otra cosa.
pub fn validar_documento(d: &migration::Document) -> Result<()> {
    mezcla(d)?;
    cues(d)?;
    Ok(())
}

/// Operaciones para llevar mezcla/cues actuales al documento, solo
/// las que difieren de lo journalado (vacío = ya journalado).
pub fn ops_para(
    d: &migration::Document,
    mix: &sequence_audio::Mix,
    cues_actuales: Option<&Cues>,
) -> Result<Vec<commands::Edit>> {
    let mut ops = Vec::new();
    let mezcla_actual = if mezcla_es_defecto(mix)? {
        None
    } else {
        Some(serde_json::to_value(mezcla_canonica(mix))?)
    };
    if d.settings.get(MEZCLA_KEY).cloned() != mezcla_actual {
        ops.push(commands::Edit::SetMix { mezcla: mezcla_actual });
    }
    let cues_valor = match cues_actuales {
        Some(c) if !c.cues.is_empty() => Some(serde_json::to_value(c)?),
        _ => None,
    };
    if d.settings.get(CUES_KEY).cloned() != cues_valor {
        ops.push(commands::Edit::SetSubtitleCues { cues: cues_valor });
    }
    Ok(ops)
}

/// Journala mezcla/cues actuales en UNA transacción si difieren de
/// lo guardado (exportar/escuchar del escritorio pasan por aquí:
/// preview y export usan la mezcla journalada, y deshacer revierte
/// también ese guardado). Devuelve el estado resultante.
pub fn journalar(
    journal: &Path,
    mix: &sequence_audio::Mix,
    cues_actuales: Option<&Cues>,
) -> Result<commands::Status> {
    let view = commands::view(journal)?;
    let ops = ops_para(&view.document, mix, cues_actuales)?;
    if ops.is_empty() {
        return Ok(view.status);
    }
    let receipt = commands::commit(
        journal,
        commands::Request {
            expected_revision: view.status.revision,
            request_id: format!("mezcla-cues-{}", super::nonce()),
            change: commands::Action::Edit { ops },
        },
    )?;
    Ok(commands::Status {
        revision: receipt.revision,
        document_sha256: receipt.document_sha256,
        undo_depth: view.status.undo_depth + 1,
        redo_depth: 0,
        compatible_projection: false,
    })
}

/// ¿Cambiaron mezcla o cues entre dos documentos? Para el recibo.
pub fn changed(a: &migration::Document, b: &migration::Document) -> bool {
    a.settings.get(MEZCLA_KEY) != b.settings.get(MEZCLA_KEY)
        || a.settings.get(CUES_KEY) != b.settings.get(CUES_KEY)
}

/// SRT para muxear los cues del escritorio como pista `mov_text` en
/// el MP4. Tiempos de cuadro exactos convertidos a milisegundos (la
/// precisión del contenedor) con el error máximo declarado en
/// muestras a 48 kHz. Cues fuera de la secuencia: excluidos o
/// recortados al fin, contados en el informe, nunca en silencio.
/// Devuelve (texto SRT, cues muxados, excluidos, recortados, error).
pub fn srt_de_cues(
    c: &Cues,
    fps: douno_core::Rational,
    frames: i64,
) -> Result<(String, usize, usize, usize, u64)> {
    validar_cues(c)?;
    if fps.num == 0 || fps.den == 0 || frames <= 0 {
        return Err(err("Secuencia sin cuadros: nada que muxear"));
    }
    let ms = |frame: i64| -> u64 {
        // Redondeo al milisegundo más cercano, exacto en i128.
        let num = i128::from(frame) * 1000 * i128::from(fps.den);
        let den = i128::from(fps.num);
        ((num + den / 2) / den).max(0) as u64
    };
    let muestras = |frame: i64| -> u64 {
        let num = i128::from(frame) * 48000 * i128::from(fps.den);
        let den = i128::from(fps.num);
        ((num + den / 2) / den).max(0) as u64
    };
    let mut texto = String::new();
    let (mut muxados, mut excluidos, mut recortados) = (0usize, 0usize, 0usize);
    let mut error_max: u64 = 0;
    for cue in &c.cues {
        let inicio = cue.start + c.shift;
        let mut fin = cue.end + c.shift;
        if inicio >= frames {
            excluidos += 1;
            continue;
        }
        if fin > frames {
            fin = frames;
            recortados += 1;
        }
        let (inicio_ms, mut fin_ms) = (ms(inicio), ms(fin));
        if fin_ms <= inicio_ms {
            fin_ms = inicio_ms + 1;
        }
        error_max = error_max
            .max((inicio_ms * 48).abs_diff(muestras(inicio)))
            .max((fin_ms * 48).abs_diff(muestras(fin)));
        muxados += 1;
        texto.push_str(&format!(
            "{muxados}\n{} --> {}\n{}\n\n",
            marca_srt(inicio_ms),
            marca_srt(fin_ms),
            cue.text.trim()
        ));
    }
    Ok((texto, muxados, excluidos, recortados, error_max))
}

fn marca_srt(ms: u64) -> String {
    format!(
        "{:02}:{:02}:{:02},{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1_000 % 60,
        ms % 1_000
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(start: i64, end: i64, text: &str) -> Cue {
        Cue { start, end, text: text.into() }
    }

    #[test]
    fn cues_validacion_y_srt_con_desfase_y_fuera_de_secuencia() {
        let c = Cues::nuevos(15, vec![cue(0, 30, "Hola"), cue(30, 60, "mundo"), cue(300, 330, "tarde")]);
        validar_cues(&c).unwrap();
        let fps = douno_core::Rational { num: 30, den: 1 };
        let (srt, muxados, excluidos, recortados, error) = srt_de_cues(&c, fps, 90).unwrap();
        assert_eq!((muxados, excluidos, recortados), (2, 1, 0));
        assert!(srt.contains("00:00:00,500 --> 00:00:01,500\nHola"), "{srt}");
        assert!(error <= 24, "error de contenedor ≤ media ms: {error}");
        // Solape y texto inválido rechazan.
        assert!(validar_cues(&Cues::nuevos(0, vec![cue(0, 30, "a"), cue(15, 40, "b")])).is_err());
        assert!(validar_cues(&Cues::nuevos(-10, vec![cue(0, 30, "a")])).is_err());
        assert!(validar_cues(&Cues::nuevos(0, vec![cue(0, 30, "  ")])).is_err());
        assert!(validar_cues(&Cues::nuevos(0, vec![])).is_err());
    }
}

//! Transition identity follows the pair of clips. Re-plan on every journal mutation.
use super::{
    migration::Document,
    organization::{put, read},
    timebase::Clock,
    Result,
};
use douno_core::project_v2::{Item, Role, Source};
use douno_linear_render::dissolve::{Bridge, Kind, Spec};
use douno_linear_render::morphing::Morph;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
pub(crate) const KEY: &str = "_edit_bridges_v1";

/// Corte aprobado: clip entrante, transición y, si es morphing,
/// su malla completa. Los journals previos guardaban la tupla
/// `[b, spec]`; se sigue leyendo igual y se escribe el objeto.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Corte {
    pub b: String,
    pub spec: Spec,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub morph: Option<Box<Morph>>,
}
impl<'de> Deserialize<'de> for Corte {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Forma {
            Tupla(String, Spec),
            Objeto {
                b: String,
                spec: Spec,
                #[serde(default)]
                morph: Option<Box<Morph>>,
            },
        }
        Ok(match Forma::deserialize(deserializer)? {
            Forma::Tupla(b, spec) => Corte { b, spec, morph: None },
            Forma::Objeto { b, spec, morph } => Corte { b, spec, morph },
        })
    }
}
pub type Cuts = BTreeMap<String, Corte>;
pub fn cuts(d: &Document) -> Result<Cuts> {
    read(d, KEY)
}
pub(crate) fn set(d: &mut Document, a: &str, b: &str, spec: Option<Spec>) -> Result<()> {
    set_morph(d, a, b, spec, None)
}
pub(crate) fn set_morph(
    d: &mut Document,
    a: &str,
    b: &str,
    spec: Option<Spec>,
    morph: Option<Box<Morph>>,
) -> Result<()> {
    // Morphing sin malla o malla sin morphing: abstención al
    // aprobar, nunca una disolución encubierta.
    match (&spec, &morph) {
        (Some(s), Some(m)) if s.kind == Kind::Morphing => m.validar()?,
        (Some(s), None) if s.kind == Kind::Morphing => {
            return Err(
                "Morphing sin malla aprobada: coloca la correspondencia de puntos o elige otra transición"
                    .into(),
            );
        }
        (Some(_), Some(_)) => {
            return Err("La malla de morphing solo entra con la transición Morphing".into());
        }
        _ => {}
    }
    let mut m = cuts(d)?;
    let t = d
        .sequence
        .tracks
        .iter()
        .find(|t| {
            t.role == Role::Video
                && t.items
                    .windows(2)
                    .any(|p| p[0].id == a && p[1].id == b && !p[0].locked && !p[1].locked)
        })
        .ok_or("Selecciona dos clips de video contiguos sin bloqueo")?;
    if super::editorial_tools::track_locked(d, &t.id) {
        return Err("Pista bloqueada".into());
    }
    if let Some(s) = spec {
        m.insert(
            a.to_string(),
            Corte {
                b: b.to_string(),
                spec: s,
                morph,
            },
        );
    } else {
        m.remove(a);
    }
    put(d, KEY, &m)
}
#[derive(Default, Clone, Copy)]
pub(crate) struct Fades {
    pub pre: u64,
    pub post: u64,
    pub incoming: Option<(u64, bool)>,
    pub outgoing: Option<(u64, bool)>,
}
#[derive(Default)]
pub(crate) struct Plan {
    pub bridges: Vec<Bridge>,
    pub audio: BTreeMap<String, Fades>,
    pub reserve: BTreeMap<String, (i64, i64)>,
}
fn check(d: &Document, item: &Item, pre: i64, post: i64) -> Result<()> {
    let Source::Media(k) = &item.source else {
        return Err("Se necesita una fuente real".into());
    };
    let max = d
        .sequence
        .assets
        .get(k)
        .and_then(|a| a.available_samples)
        .ok_or("Duración sin verificar")?;
    if item.source_range.start.ticks < pre || max - item.source_range.end_exclusive.ticks < post {
        return Err(format!(
            "Material insuficiente en {}. Reduce la duración o cambia la alineación.",
            item.id
        )
        .into());
    }
    Ok(())
}
pub(crate) fn plan(d: &Document) -> Result<Plan> {
    let mut p = Plan::default();
    let mut m = cuts(d)?;
    if m.is_empty() {
        return Ok(p);
    }
    if m.len() > 256 {
        return Err("Máximo 256 transiciones".into());
    }
    let c = Clock::new(d.sequence.profile.fps)?;
    let mut index = 1u64;
    for t in d.sequence.tracks.iter().filter(|t| t.role == Role::Video) {
        let mut last = 0;
        for pair in t.items.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            let aid = index;
            index += 1;
            let Some(corte) = m.remove(&a.id) else {
                continue;
            };
            let (id, s, morph) = (corte.b, corte.spec, corte.morph);
            if s.kind == Kind::Morphing {
                match &morph {
                    Some(m) => m.validar()?,
                    None => {
                        return Err(
                            "Morphing sin malla aprobada en el montaje; reaprueba el corte con su correspondencia"
                                .into(),
                        );
                    }
                }
            }
            if b.id != id
                || a.timeline.end_exclusive.ticks != b.timeline.start.ticks
                || !s.valid()
                || !exportable(s)
            {
                return Err(
                    "Corte modificado o parámetros inválidos. Retira la transición primero.".into(),
                );
            }
            let cut = b.timeline.start.ticks as u64;
            let (tail, head) = s.handles();
            let start = cut
                .checked_sub(head)
                .ok_or("Insufficient incoming handle")?;
            let end = cut + tail;
            if start < last
                || start < a.timeline.start.ticks as u64
                || end > b.timeline.end_exclusive.ticks as u64
            {
                return Err("La transición se solapa con otro corte".into());
            }
            last = end;
            let pre = c.span(start, cut)?;
            let post = c.span(cut, end)?;
            check(d, a, 0, post as i64)?;
            check(d, b, pre as i64, 0)?;
            p.reserve.entry(a.id.clone()).or_default().1 = post as i64;
            p.reserve.entry(b.id.clone()).or_default().0 = pre as i64;
            p.bridges.push(Bridge {
                a: aid,
                b: aid + 1,
                start,
                spec: s,
                morph,
            });
            for (item, entering) in [(a, false), (b, true)] {
                let Some(group) = &item.linked_group else {
                    continue;
                };
                for audio in d
                    .sequence
                    .tracks
                    .iter()
                    .filter(|t| t.role == Role::Dialogue)
                    .flat_map(|t| &t.items)
                    .filter(|i| i.linked_group.as_ref() == Some(group))
                {
                    if item.timeline != audio.timeline {
                        return Err("Audio enlazado fuera del corte".into());
                    }
                    let f = p.audio.entry(audio.id.clone()).or_default();
                    if entering {
                        check(d, audio, pre as i64, 0)?;
                        f.pre = pre;
                        f.incoming = Some((pre + post, s.correlated));
                    } else {
                        check(d, audio, 0, post as i64)?;
                        f.post = post;
                        f.outgoing = Some((pre + post, s.correlated));
                    }
                }
            }
        }
        index += u64::from(!t.items.is_empty());
    }
    if !m.is_empty() {
        return Err(
            "Falta un clip de transición. Retira la transición antes de cambiar su estructura."
                .into(),
        );
    }
    Ok(p)
}
pub fn exportable(s: Spec) -> bool {
    s.valid()
}
impl Fades {
    pub fn gain(self, i: u64, n: u64) -> f32 {
        let edge = |t: u64, span: Option<(u64, bool)>| {
            let Some((len, correlated)) = span else {
                return 1.;
            };
            if t >= len.saturating_sub(1) {
                return 1.;
            }
            let x = t as f32 / (len - 1) as f32;
            if correlated {
                x
            } else {
                (x * std::f32::consts::FRAC_PI_2).sin()
            }
        };
        edge(i, self.incoming) * edge(n - 1 - i, self.outgoing)
    }
}
#[test]
fn complement() {
    for correlated in [false, true] {
        let a = Fades {
            outgoing: Some((8000, correlated)),
            ..Default::default()
        };
        let b = Fades {
            incoming: Some((8000, correlated)),
            ..Default::default()
        };
        for i in 0..8000 {
            let x = a.gain(i, 8000);
            let y = b.gain(i, 8000);
            let total = if correlated { x + y } else { x * x + y * y };
            assert!((total - 1.).abs() < 1e-6);
        }
    }
}

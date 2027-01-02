//! DAG único: especificación tipada de cada nodo (`NodeSpec`).
//!
//! El grafo nodal es el compositor; esta capa lo describe con un
//! contrato único para preview y export: operación, entradas,
//! dominio de señal de entrada/salida (gamut, unidades, alfa,
//! precisión), clase de ROI (cómo se propaga una región sucia),
//! coste declarado y precisión de cálculo. Los front-ends
//! (editor, export, residencia) emiten/consultan `NodeSpec`; no
//! hay una segunda verdad de composición: `Graph::plan` valida
//! los specs del orden activo en cada planificación, y la
//! invalidación selectiva + ROI se deriva de ellos, no de
//! conocimiento repartido por llamador.
//!
//! Frontera declarada: la precisión real hoy es FP32 (FP16 es
//! cuantización simulada en otra ruta, no se declara aquí como
//! si existiera); el coste es clase relativa declarada por
//! operación, no nanosegundos medidos; `Mesh3d` se declara
//! `Global` conservador aunque su raster acepta región.
#![forbid(unsafe_code)]
use super::incremental::Rect;
use super::*;
use std::collections::BTreeMap;

/// Precisión de cálculo declarada del nodo. Solo existe la que
/// el motor ejecuta de verdad.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Precision {
    Fp32,
}

/// Unidades de la señal que viaja por el puerto. Impide mezclar
/// luz lineal de escena con cobertura de máscara sin nodo que
/// lo declare (Alpha/Invert/ApplyMask son esa conversión).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Units {
    /// RGB lineal de escena (sin cota 0..1, HDR firmado).
    SceneLinear,
    /// Cobertura 0..=1 de un solo canal.
    MaskCoverage,
}

/// Convención de alfa del puerto.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Alpha {
    Premultiplied,
    None,
}

/// Dominio de señal completo de un puerto: gamut, unidades,
/// alfa y precisión en el tipo, no en comentarios.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DomainSpec {
    pub gamut: Domain,
    pub units: Units,
    pub alpha: Alpha,
    pub precision: Precision,
}

impl DomainSpec {
    pub fn image(gamut: Domain) -> Self {
        Self {
            gamut,
            units: Units::SceneLinear,
            alpha: Alpha::Premultiplied,
            precision: Precision::Fp32,
        }
    }
    pub fn mask(gamut: Domain) -> Self {
        Self {
            gamut,
            units: Units::MaskCoverage,
            alpha: Alpha::None,
            precision: Precision::Fp32,
        }
    }
}

/// Cómo se propaga una región de interés a través del nodo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RoiKind {
    /// La salida en un píxel solo depende de las entradas en ese
    /// píxel: la región sucia ni crece ni se desplaza.
    Pointwise,
    /// La salida depende de una vecindad de `px` píxeles: la
    /// región requerida/sucia se expande `px` por lado.
    Halo { px: u32 },
    /// La salida puede depender de todo el cuadro (raster 3D):
    /// cualquier suciedad invalida el cuadro entero.
    Global,
    /// La selección de entrada depende del índice de cuadro
    /// (rama temporal); espacialmente no expande.
    Temporal { frames: u64 },
}

/// Coste declarado del nodo: bytes por píxel de su salida y
/// clase relativa de operaciones por píxel. Es la entrada del
/// planificador, no una medición.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cost {
    pub bytes_per_pixel: u64,
    pub relative_ops_per_pixel: u32,
}

/// Operación del nodo, sin parámetros: la identidad tipada que
/// comparten preview y export.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpKind {
    Source,
    Solid,
    Grade,
    Shape,
    Alpha,
    Invert,
    ApplyMask,
    Merge,
    Mix,
    Translate,
    FrameSwitch,
    Mesh3d,
    RotoMask,
    TrackedMask,
    PlanarWarp,
}

impl OpKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Source => "source",
            Self::Solid => "solid",
            Self::Grade => "grade",
            Self::Shape => "shape",
            Self::Alpha => "alpha",
            Self::Invert => "invert",
            Self::ApplyMask => "apply_mask",
            Self::Merge => "merge",
            Self::Mix => "mix",
            Self::Translate => "translate",
            Self::FrameSwitch => "frame_switch",
            Self::Mesh3d => "mesh3d",
            Self::RotoMask => "roto_mask",
            Self::TrackedMask => "tracked_mask",
            Self::PlanarWarp => "planar_warp",
        }
    }
}

/// Especificación tipada de un nodo del DAG único.
/// `domain_in[i]` es el dominio exigido a `inputs[i]`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeSpec {
    pub id: String,
    pub op: OpKind,
    pub inputs: Vec<String>,
    pub domain_in: Vec<DomainSpec>,
    pub domain_out: DomainSpec,
    pub roi: RoiKind,
    pub cost: Cost,
    pub precision: Precision,
}

fn spec_of(g: &Graph, node: &Node, frame: u64) -> NodeSpec {
    let gamut = g.domain;
    let image = DomainSpec::image(gamut);
    let mask_domain = DomainSpec::mask(gamut);
    let (op, domain_in, domain_out, roi, ops): (OpKind, Vec<DomainSpec>, DomainSpec, RoiKind, u32) =
        match &node.op {
            Op::Source { .. } => (OpKind::Source, vec![], image, RoiKind::Pointwise, 1),
            Op::Solid { .. } => (OpKind::Solid, vec![], image, RoiKind::Pointwise, 1),
            // El programa de escena nodal es puntual por contrato
            // (validate rechaza detalle espacial/fuentes).
            Op::Grade { .. } => (OpKind::Grade, vec![image], image, RoiKind::Pointwise, 16),
            Op::Shape { .. } => (OpKind::Shape, vec![], mask_domain, RoiKind::Pointwise, 4),
            Op::Alpha { .. } => (OpKind::Alpha, vec![image], mask_domain, RoiKind::Pointwise, 1),
            Op::Invert { .. } => (OpKind::Invert, vec![mask_domain], mask_domain, RoiKind::Pointwise, 1),
            Op::ApplyMask { .. } => (
                OpKind::ApplyMask,
                vec![image, mask_domain],
                image,
                RoiKind::Pointwise,
                2,
            ),
            Op::Merge { mask: m, .. } => (
                OpKind::Merge,
                if m.is_some() {
                    vec![image, image, mask_domain]
                } else {
                    vec![image, image]
                },
                image,
                RoiKind::Pointwise,
                4,
            ),
            Op::Mix { mask: m, .. } => (
                OpKind::Mix,
                if m.is_some() {
                    vec![image, image, mask_domain]
                } else {
                    vec![image, image]
                },
                image,
                RoiKind::Pointwise,
                3,
            ),
            Op::Translate {
                offset,
                x_keys,
                y_keys,
                ..
            } => {
                // Muestreo bilineal desplazado: la región de
                // entrada requerida es la de salida desplazada;
                // como halo conservador, el desplazamiento en
                // píxeles del cuadro actual más el borde bilineal.
                let dx = animated(x_keys, frame, offset[0]).abs() * g.width as f32;
                let dy = animated(y_keys, frame, offset[1]).abs() * g.height as f32;
                let px = (dx.max(dy).ceil() as u32).saturating_add(1);
                (
                    OpKind::Translate,
                    vec![image],
                    image,
                    RoiKind::Halo { px },
                    8,
                )
            }
            Op::FrameSwitch { .. } => (
                OpKind::FrameSwitch,
                vec![image],
                image,
                RoiKind::Temporal { frames: 0 },
                1,
            ),
            Op::Mesh3d { .. } => (OpKind::Mesh3d, vec![], image, RoiKind::Global, 64),
            // Feather en px: la región sucia crece el ancho de
            // transición más el borde antialias de 1 px.
            Op::RotoMask { mask } => (
                OpKind::RotoMask,
                vec![],
                mask_domain,
                RoiKind::Halo {
                    px: (mask.feather_milli_px / 1000).saturating_add(1),
                },
                24,
            ),
            Op::TrackedMask { mask } => (
                OpKind::TrackedMask,
                vec![],
                mask_domain,
                RoiKind::Halo {
                    px: (mask.feather_milli_px / 1000).saturating_add(1),
                },
                24,
            ),
            // Una homografía puede traer cualquier píxel de origen:
            // Global conservador, como Mesh3d.
            Op::PlanarWarp { .. } => (OpKind::PlanarWarp, vec![image], image, RoiKind::Global, 12),
        };
    let inputs: Vec<String> = node
        .op
        .active(frame)
        .into_iter()
        .map(|(id, _)| id.to_owned())
        .collect();
    debug_assert_eq!(inputs.len(), domain_in.len());
    NodeSpec {
        id: node.id.clone(),
        op,
        inputs,
        domain_in,
        domain_out,
        roi,
        cost: Cost {
            bytes_per_pixel: if domain_out.units == Units::SceneLinear {
                16
            } else {
                4
            },
            relative_ops_per_pixel: ops,
        },
        precision: Precision::Fp32,
    }
}

impl Graph {
    /// Specs tipados del orden activo en `frame` (solo nodos que
    /// alcanzan la salida, en orden topológico). Es la única
    /// descripción del DAG que consumen preview y export.
    pub fn node_specs(&self, frame: u64) -> Result<Vec<NodeSpec>> {
        let mut order = Vec::new();
        visit_active(
            &self.output,
            &self.nodes(),
            &mut BTreeSet::new(),
            &mut order,
            frame,
        )?;
        let nodes = self.nodes();
        let specs: Vec<NodeSpec> = order
            .iter()
            .map(|id| spec_of(self, nodes[id.as_str()], frame))
            .collect();
        validate_specs(&specs, &self.output)?;
        Ok(specs)
    }
}

/// Valida el contrato del DAG: ids únicos, entradas definidas
/// antes que su consumidor (orden topológico, sin ciclos),
/// dominio de cada puerto idéntico al que produce su entrada, y
/// salida de imagen. Cambiar de dominio sin nodo que lo declare
/// es imposible: ningún spec lo produce.
pub fn validate_specs(specs: &[NodeSpec], output: &str) -> Result<()> {
    let mut produced: BTreeMap<&str, DomainSpec> = BTreeMap::new();
    for spec in specs {
        if spec.inputs.len() != spec.domain_in.len() {
            return Err(format!("node {} port/domain arity mismatch", spec.id).into());
        }
        if produced.contains_key(spec.id.as_str()) {
            return Err(format!("duplicate node spec {}", spec.id).into());
        }
        for (input, domain) in spec.inputs.iter().zip(&spec.domain_in) {
            match produced.get(input.as_str()) {
                None => {
                    return Err(
                        format!("node {} input {input} not defined before use", spec.id).into(),
                    );
                }
                Some(actual) if actual != domain => {
                    return Err(format!(
                        "node {} port {input} domain mismatch: needs {domain:?}, producer emits {actual:?}",
                        spec.id
                    )
                    .into());
                }
                _ => {}
            }
        }
        if spec.precision != spec.domain_out.precision {
            return Err(format!("node {} precision/domain mismatch", spec.id).into());
        }
        produced.insert(&spec.id, spec.domain_out);
    }
    match produced.get(output) {
        Some(d) if d.units == Units::SceneLinear => Ok(()),
        _ => Err("dag output must be an image node".into()),
    }
}

fn expand(r: Rect, px: usize, width: usize, height: usize) -> Rect {
    let x = r.x.saturating_sub(px);
    let y = r.y.saturating_sub(px);
    let right = (r.x + r.w + px).min(width);
    let bottom = (r.y + r.h + px).min(height);
    Rect {
        x,
        y,
        w: right - x,
        h: bottom - y,
    }
}

fn union(a: Rect, b: Rect) -> Rect {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    Rect {
        x,
        y,
        w: (a.x + a.w).max(b.x + b.w) - x,
        h: (a.y + a.h).max(b.y + b.h) - y,
    }
}

fn propagate(roi: RoiKind, r: Rect, width: usize, height: usize) -> Rect {
    match roi {
        RoiKind::Pointwise | RoiKind::Temporal { .. } => r,
        RoiKind::Halo { px } => expand(r, px as usize, width, height),
        RoiKind::Global => Rect {
            x: 0,
            y: 0,
            w: width,
            h: height,
        },
    }
}

/// Regiones de entrada requeridas para producir `output_roi`:
/// propagación hacia atrás según la clase ROI de cada nodo.
/// Preview pide una región; export pide el cuadro entero; el
/// cálculo por nodo es el mismo.
pub fn required_regions(
    specs: &[NodeSpec],
    output: &str,
    output_roi: Rect,
    width: usize,
    height: usize,
) -> BTreeMap<String, Rect> {
    let mut needed: BTreeMap<String, Rect> = BTreeMap::new();
    needed.insert(output.to_owned(), output_roi);
    for spec in specs.iter().rev() {
        let Some(&r) = needed.get(&spec.id) else {
            continue;
        };
        let input_roi = propagate(spec.roi, r, width, height);
        for input in &spec.inputs {
            needed
                .entry(input.clone())
                .and_modify(|e| *e = union(*e, input_roi))
                .or_insert(input_roi);
        }
    }
    needed
}

/// Resultado de una invalidación selectiva: qué nodos quedan
/// sucios y en qué región de su salida. Los nodos no listados
/// conservan su intermedio bit a bit.
#[derive(Clone, Debug, PartialEq)]
pub struct Invalidation {
    pub dirty: Vec<String>,
    pub regions: BTreeMap<String, Rect>,
}

/// Invalidación selectiva + ROI: `changed` declara los nodos
/// cuya salida cambió en `roi`; la suciedad fluye solo a sus
/// dependientes transitivos, expandiendo la región según la
/// clase ROI de cada consumidor. Una rama independiente no se
/// toca, y un cambio puntual no invalida el cuadro entero salvo
/// que un nodo `Global` lo exija.
pub fn invalidate(
    specs: &[NodeSpec],
    changed: &[&str],
    roi: Rect,
    width: usize,
    height: usize,
) -> Result<Invalidation> {
    let ids: BTreeSet<&str> = specs.iter().map(|s| s.id.as_str()).collect();
    let mut regions: BTreeMap<String, Rect> = BTreeMap::new();
    for id in changed {
        if !ids.contains(id) {
            return Err(format!("invalidate unknown node {id}").into());
        }
        regions
            .entry((*id).to_owned())
            .and_modify(|e| *e = union(*e, roi))
            .or_insert(roi);
    }
    // Specs en orden topológico: una pasada hacia adelante basta.
    for spec in specs {
        if changed.contains(&spec.id.as_str()) {
            continue;
        }
        let mut acc: Option<Rect> = None;
        for input in &spec.inputs {
            if let Some(&r) = regions.get(input) {
                let grown = propagate(spec.roi, r, width, height);
                acc = Some(acc.map_or(grown, |a| union(a, grown)));
            }
        }
        if let Some(r) = acc {
            regions.insert(spec.id.clone(), r);
        }
    }
    let dirty: Vec<String> = specs
        .iter()
        .filter(|s| regions.contains_key(&s.id))
        .map(|s| s.id.clone())
        .collect();
    Ok(Invalidation { dirty, regions })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph() -> Graph {
        serde_json::from_value(serde_json::json!({
            "schema":1,"width":95,"height":67,"domain":"linear2020","output":"out",
            "nodes":[
                {"id":"src","op":"source","source":"a"},
                {"id":"bg","op":"solid","rgb":[0.1,0.2,0.3],"alpha":1.0},
                {"id":"shift","op":"translate","input":"src","offset":[0.1,0.0]},
                {"id":"shape","op":"shape","mask":{"shape":"ellipse","center":[0.5,0.5],"size":[0.8,0.6],"feather":0.2}},
                {"id":"out","op":"merge","background":"bg","foreground":"shift","mask":"shape","opacity":0.6},
                {"id":"dead","op":"solid","rgb":[0.0,1.0,0.0],"alpha":1.0}
            ]
        }))
        .unwrap()
    }

    #[test]
    fn specs_typed_domains_roi_cost() {
        let g = graph();
        let specs = g.node_specs(0).unwrap();
        // El nodo muerto no entra: solo el orden activo.
        assert_eq!(specs.len(), 5);
        let by_id: BTreeMap<_, _> = specs.iter().map(|s| (s.id.as_str(), s)).collect();
        assert_eq!(by_id["shape"].domain_out.units, Units::MaskCoverage);
        assert_eq!(by_id["shape"].cost.bytes_per_pixel, 4);
        assert_eq!(by_id["out"].domain_in.len(), 3);
        assert_eq!(by_id["out"].domain_in[2].units, Units::MaskCoverage);
        assert_eq!(by_id["out"].domain_out.alpha, Alpha::Premultiplied);
        // Translate 0.1 * 95 = 9.5 -> halo 11 px.
        assert_eq!(by_id["shift"].roi, RoiKind::Halo { px: 11 });
        assert!(specs.iter().all(|s| s.precision == Precision::Fp32));
        // Serde ida y vuelta sin pérdida.
        let json = serde_json::to_string(&specs).unwrap();
        let back: Vec<NodeSpec> = serde_json::from_str(&json).unwrap();
        assert_eq!(specs, back);
    }

    #[test]
    fn validate_rejects_domain_mismatch_and_unordered() {
        let g = graph();
        let mut specs = g.node_specs(0).unwrap();
        // Máscara donde va imagen: el dominio lo impide.
        let out = specs.iter_mut().find(|s| s.id == "out").unwrap();
        out.domain_in[0] = DomainSpec::mask(Domain::Linear2020);
        assert!(validate_specs(&specs, "out").is_err());
        // Consumidor antes que productor.
        let mut specs = g.node_specs(0).unwrap();
        specs.swap(0, 4);
        assert!(validate_specs(&specs, "out").is_err());
        // Salida de máscara rechazada.
        let specs = g.node_specs(0).unwrap();
        assert!(validate_specs(&specs, "shape").is_err());
    }

    #[test]
    fn invalidation_selective_with_roi_expansion() {
        let g = graph();
        let specs = g.node_specs(0).unwrap();
        let roi = Rect {
            x: 40,
            y: 30,
            w: 10,
            h: 10,
        };
        // Cambia la fuente: ensucia shift (halo +11) y out; bg y
        // shape conservan su intermedio.
        let inv = invalidate(&specs, &["src"], roi, g.width, g.height).unwrap();
        assert_eq!(inv.dirty, vec!["src", "shift", "out"]);
        assert_eq!(
            inv.regions["shift"],
            Rect {
                x: 29,
                y: 19,
                w: 32,
                h: 32
            }
        );
        assert_eq!(inv.regions["out"], inv.regions["shift"]);
        // Cambia solo la máscara: out sucio en la misma región,
        // la rama de imagen intacta.
        let inv = invalidate(&specs, &["shape"], roi, g.width, g.height).unwrap();
        assert_eq!(inv.dirty, vec!["shape", "out"]);
        assert_eq!(inv.regions["out"], roi);
        // Nodo desconocido: abstención, no silencio.
        assert!(invalidate(&specs, &["nope"], roi, g.width, g.height).is_err());
    }

    #[test]
    fn required_regions_backward_propagation() {
        let g = graph();
        let specs = g.node_specs(0).unwrap();
        let roi = Rect {
            x: 40,
            y: 30,
            w: 10,
            h: 10,
        };
        let needed = required_regions(&specs, "out", roi, g.width, g.height);
        assert_eq!(needed["bg"], roi);
        assert_eq!(needed["shape"], roi);
        assert_eq!(
            needed["src"],
            Rect {
                x: 29,
                y: 19,
                w: 32,
                h: 32
            }
        );
        // Export (cuadro entero) requiere todo entero.
        let full = Rect {
            x: 0,
            y: 0,
            w: g.width,
            h: g.height,
        };
        let needed = required_regions(&specs, "out", full, g.width, g.height);
        assert!(needed.values().all(|&r| r == full));
    }
}

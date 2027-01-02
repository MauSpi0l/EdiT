//! `RenderPlan`: identidad única de una entrega.
//!
//! Preview y export dejan de ser dos semánticas: ambos se
//! describen con el mismo plan — revisión del journal,
//! documento, **mezcla** (la mezcla entra en la identidad, no
//! vive fuera de la transacción), preset y calidad — y el hash
//! del plan es lo que se compara. `ParityReceipt` mide la
//! paridad real: el mismo grafo nodal renderizado por la ruta
//! de preview (sesión incremental por tiles/ROI, la del editor)
//! y por la ruta de export (cuadro entero) debe producir
//! píxeles bit a bit idénticos a igual calidad; el recibo
//! guarda ambos digest para que la afirmación sea comprobable,
//! no declarada.
//!
//! Fronteras declaradas: la identidad del documento excluye
//! rutas locales (relink no cambia la identidad; los hashes de
//! contenido de assets/música sí entran); la identidad de la
//! mezcla cubre música, clips de audio, retimes, limpieza y
//! objetivo loudness efectivo — no el PCM ya mezclado, que es
//! salida, no entrada; la paridad medida aquí es sobre el DAG
//! nodal (composición/color), no sobre el mux/encoder del
//! preset, cuyo QC ya reparsea el archivo producido.

use crate::entrega_preset::{BitrateFijo, PresetNativo};
use crate::native::OpcionesNativas;
use douno_core::{OutputProfile, Project, Result, TrackKind};
use douno_linear_render::compositor::Pixel;
use douno_linear_render::nodal::incremental::{Options as IncrementalOptions, Rect, Session};
use douno_linear_render::nodal::{self, Graph};
use douno_linear_render::tiles::Provider;
use douno_performance::ir_unificado::{GrafoUnificado, NodoUnificado, OpCanonica};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn hash_partes(partes: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    for p in partes {
        h.update((p.len() as u64).to_le_bytes());
        h.update(p);
    }
    h.finalize().into()
}

fn hex(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Identidad del documento: hash canónico del proyecto sin
/// rutas locales (el contenido entra por los hashes de asset y
/// de mapa de música que el documento ya lleva).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct IdentidadDocumento {
    pub sha256: [u8; 32],
}

impl IdentidadDocumento {
    pub fn desde_proyecto(p: &Project) -> Result<Self> {
        let mut canonico = p.clone();
        canonico.music = PathBuf::new();
        for asset in &mut canonico.assets {
            asset.path = PathBuf::new();
        }
        let bytes = serde_json::to_vec(&canonico)?;
        Ok(Self {
            sha256: hash_partes(&[b"edit-documento-v1", &bytes]),
        })
    }
}

/// Identidad de la mezcla: todo lo que determina el audio final
/// antes de mezclar. Si cambia la música, un clip de voz, un
/// retime, la limpieza o el objetivo loudness, cambia el plan —
/// la mezcla ya no puede divergir en silencio entre preview y
/// export.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct IdentidadMezcla {
    pub sha256: [u8; 32],
}

impl IdentidadMezcla {
    pub fn desde(p: &Project, opciones: &OpcionesNativas) -> Self {
        let mut partes: Vec<Vec<u8>> = vec![
            b"edit-mezcla-v1".to_vec(),
            p.music_map.hash.clone().into_bytes(),
            p.music_map.duration.to_le_bytes().to_vec(),
        ];
        for track in p.tracks.iter().filter(|t| t.kind == TrackKind::Audio) {
            for clip in &track.clips {
                partes.push(
                    format!(
                        "{}:{}:{}:{}:{}",
                        clip.id, clip.asset_id, clip.start_frame, clip.frames, clip.source_start
                    )
                    .into_bytes(),
                );
            }
        }
        // Retime/limpieza/mezcla (gain/pan/mute/solo, buses
        // genéricos y rutas): representación Debug determinista
        // de los parámetros journalados (misma versión, mismo
        // texto). Sin la mezcla, cambiar un bus no cambiaría el
        // plan y preview/export podrían divergir en silencio.
        partes.push(format!("{:?}", opciones.retimes).into_bytes());
        partes.push(format!("{:?}", opciones.limpieza).into_bytes());
        partes.push(format!("{:?}", opciones.mezcla).into_bytes());
        match &opciones.loudness {
            Some(o) => partes.push(
                [
                    o.objetivo_lufs.to_bits().to_le_bytes(),
                    o.techo_dbtp.to_bits().to_le_bytes(),
                    o.deficit_maximo_lu.to_bits().to_le_bytes(),
                ]
                .concat(),
            ),
            None => partes.push(b"sin-loudness".to_vec()),
        }
        let refs: Vec<&[u8]> = partes.iter().map(Vec::as_slice).collect();
        Self {
            sha256: hash_partes(&refs),
        }
    }
}


fn huella_texto(texto: &str) -> u64 {
    // FNV-1a: huella de identidad de una etapa opaca cuyos
    // parámetros entran por su representación Debug determinista.
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in texto.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Grafo unificado de la entrega desde las opciones reales del
/// journal: fuente → color (grade/LUT horneados a cubo, balances
/// como ganancia diagonal, capas y grafos de color como etapas
/// opacas con huella de parámetros) → composición (fundido/
/// transiciones como mezcla, VFX/motion/3D/títulos opacos) →
/// salida. Es la identidad tipada que comparten preview y
/// export: cambiar el color o un efecto cambia el grafo y por
/// tanto el hash del plan (antes solo entraban documento,
/// mezcla, preset y calidad). Las etapas opacas no fingen
/// semántica puntual: su huella ata los parámetros exactos y
/// CSE solo funde etapas con parámetros idénticos.
pub fn grafo_desde_opciones(p: &Project, opciones: &OpcionesNativas) -> Result<GrafoUnificado> {
    let documento = IdentidadDocumento::desde_proyecto(p)?;
    let huella_fuente = u64::from_le_bytes(documento.sha256[..8].try_into().unwrap());
    let mut nodos = vec![NodoUnificado::nuevo(
        "fuente",
        OpCanonica::Fuente {
            huella: huella_fuente,
        },
        vec![],
    )];
    let mut actual = 0usize;
    fn empujar(nodos: &mut Vec<NodoUnificado>, nodo: NodoUnificado) -> usize {
        let indice = nodos.len();
        nodos.push(nodo);
        indice
    }
    if let Some(grade) = &opciones.grade {
        actual = empujar(
            &mut nodos,
            NodoUnificado::nuevo(
                "grade_lut33",
                OpCanonica::Lut {
                    tamano: 33,
                    huella: huella_texto(&format!("{grade:?}")),
                },
                vec![actual],
            ),
        );
    }
    if let Some(lut) = &opciones.lut_cube {
        actual = empujar(
            &mut nodos,
            NodoUnificado::nuevo(
                "lut_creativa",
                OpCanonica::Lut {
                    tamano: 33,
                    huella: huella_texto(&lut.display().to_string()),
                },
                vec![actual],
            ),
        );
    }
    for (i, tramo) in opciones.balances_tramo.iter().enumerate() {
        actual = empujar(
            &mut nodos,
            NodoUnificado::nuevo(
                format!("balance_tramo_{i}"),
                OpCanonica::Ganancia(tramo.ganancias),
                vec![actual],
            ),
        );
    }
    // Etapa opaca: el nombre declara la etapa (color/VFX/motion)
    // y la huella ata sus parámetros; el dominio tipado es el de
    // la op (la validación del IR no admite dominio inventado).
    let opaca = |nombre: String, huella: u64, entrada: usize| {
        NodoUnificado::nuevo(
            nombre,
            OpCanonica::Lut { tamano: 2, huella },
            vec![entrada],
        )
    };
    for (i, capa) in opciones.capas_color.iter().enumerate() {
        let nodo = opaca(
            format!("capa_color_{i}"),
            huella_texto(&format!("{capa:?}")),
            actual,
        );
        actual = empujar(&mut nodos, nodo);
    }
    for (i, grafo) in opciones.grafos_color.iter().enumerate() {
        let nodo = opaca(
            format!("grafo_color_{i}"),
            huella_texto(&format!("{grafo:?}")),
            actual,
        );
        actual = empujar(&mut nodos, nodo);
    }
    if opciones.fundido_cruzado_cuadros > 0 || !opciones.transiciones.is_empty() {
        actual = empujar(
            &mut nodos,
            NodoUnificado::nuevo(
                "transicion_mezcla",
                OpCanonica::Mezcla { peso: 0.5 },
                vec![actual, 0],
            ),
        );
    }
    for (i, efecto) in opciones.efectos.iter().enumerate() {
        let nodo = opaca(
            format!("efecto_vfx_{i}"),
            huella_texto(&format!("{efecto:?}")),
            actual,
        );
        actual = empujar(&mut nodos, nodo);
    }
    if !opciones.capas_motion.is_empty() {
        let nodo = opaca(
            "motion".into(),
            huella_texto(&format!("{:?}", opciones.capas_motion)),
            actual,
        );
        actual = empujar(&mut nodos, nodo);
    }
    if !opciones.escenas3d.is_empty() {
        let nodo = opaca(
            "escenas3d".into(),
            huella_texto(&format!("{:?}", opciones.escenas3d)),
            actual,
        );
        actual = empujar(&mut nodos, nodo);
    }
    if opciones.pipeline_color.is_some()
        || !opciones.plugins_wasm.is_empty()
        || !opciones.capas_splats.is_empty()
        || !opciones.composiciones.is_empty()
    {
        let nodo = opaca(
            "etapas_finales".into(),
            huella_texto(&format!(
                "{:?}:{:?}:{:?}:{:?}",
                opciones.pipeline_color, opciones.plugins_wasm, opciones.capas_splats, opciones.composiciones
            )),
            actual,
        );
        actual = empujar(&mut nodos, nodo);
    }
    if !opciones.titulos.is_empty() || opciones.subtitulos_quemados {
        let nodo = opaca(
            "titulos".into(),
            huella_texto(&format!(
                "{:?}:{}",
                opciones.titulos, opciones.subtitulos_quemados
            )),
            actual,
        );
        actual = empujar(&mut nodos, nodo);
    }
    if let Some(motor) = &opciones.motor_solicitado {
        // engine.select entra en la identidad: cambiar de motor es
        // otra entrega, nunca sustitución silenciosa.
        let nodo = opaca(
            format!("motor_{motor}"),
            huella_texto(motor),
            actual,
        );
        actual = empujar(&mut nodos, nodo);
    }
    if let Some(digest) = &opciones.ir_digest {
        // Sistema IR creativo consumido: su digest entra en la
        // identidad (cambiar un enlace/puerto es otra entrega).
        let nodo = opaca("ir_creativa".into(), huella_texto(digest), actual);
        actual = empujar(&mut nodos, nodo);
    }
    if let Some(canal) = &opciones.canal_paralelo {
        // Canal paralelo como estructura, no como etapa opaca: dos
        // ramas desde el mismo nodo (lineal y no lineal) mezcladas
        // con el peso complementario declarado.
        let rama_lineal = empujar(
            &mut nodos,
            opaca(
                "canal_lineal".into(),
                huella_texto(&format!("{:?}", canal.lineal)),
                actual,
            ),
        );
        let rama_no_lineal = empujar(
            &mut nodos,
            opaca(
                "canal_no_lineal".into(),
                huella_texto(&format!("{:?}", canal.no_lineal)),
                actual,
            ),
        );
        actual = empujar(
            &mut nodos,
            NodoUnificado::nuevo(
                format!("canal_paralelo_{:?}", canal.punto),
                OpCanonica::Mezcla { peso: canal.peso_lineal },
                vec![rama_lineal, rama_no_lineal],
            ),
        );
    }
    actual = empujar(
        &mut nodos,
        NodoUnificado::nuevo("salida", OpCanonica::Salida, vec![actual]),
    );
    let grafo = GrafoUnificado {
        salidas: vec![actual],
        nodos,
    };
    grafo
        .validar()
        .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> {
            format!("abstención de motor: grafo de entrega inválido: {e}").into()
        })?;
    Ok(grafo)
}

/// Calidad de render del plan: dimensiones efectivas (borrador
/// = preview, misma regla de reducción que aplica la entrega),
/// y bitrate fijo si el preset lo lleva.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Calidad {
    pub ancho: u32,
    pub alto: u32,
    pub borrador: bool,
    pub bitrate_kbps: Option<(u32, u32)>,
}

impl Calidad {
    /// Única regla borrador→dimensiones; la entrega nativa la
    /// consume desde aquí para que preview y export no diverjan.
    pub fn desde_perfil(perfil: &OutputProfile, borrador: bool) -> Self {
        let (mut w, mut h) = (perfil.width, perfil.height);
        if borrador {
            while w.max(h) > 640 {
                w = (w / 2).max(2) & !1;
                h = (h / 2).max(2) & !1;
            }
        }
        Self {
            ancho: w,
            alto: h,
            borrador,
            bitrate_kbps: None,
        }
    }
}

/// Plan de render único: revisión + documento + mezcla +
/// preset + calidad. Dos entregas con el mismo hash son la
/// misma entrega; cualquier divergencia (incluida la mezcla)
/// cambia el hash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RenderPlan {
    pub revision: u64,
    pub documento: IdentidadDocumento,
    pub mezcla: IdentidadMezcla,
    #[serde(serialize_with = "serializar_preset")]
    pub preset: PresetNativo,
    pub calidad: Calidad,
    /// Hash semántico del `GrafoUnificado` de la entrega
    /// (color/VFX/motion/títulos): preview y export con el
    /// mismo grafo comparten identidad; cambiar un efecto la
    /// cambia aunque documento y mezcla no se muevan.
    pub grafo_hash: u64,
}

fn serializar_preset<S: serde::Serializer>(
    preset: &PresetNativo,
    s: S,
) -> std::result::Result<S::Ok, S::Error> {
    s.serialize_str(preset.nombre())
}

impl RenderPlan {
    pub fn nuevo(
        revision: u64,
        p: &Project,
        opciones: &OpcionesNativas,
        preset: PresetNativo,
        borrador: bool,
        bitrate: Option<BitrateFijo>,
    ) -> Result<Self> {
        let mut calidad = Calidad::desde_perfil(&p.profile, borrador);
        calidad.bitrate_kbps = bitrate.map(|b| (b.video_kbps, b.audio_kbps));
        Ok(Self {
            revision,
            documento: IdentidadDocumento::desde_proyecto(p)?,
            mezcla: IdentidadMezcla::desde(p, opciones),
            preset,
            calidad,
            grafo_hash: grafo_desde_opciones(p, opciones)?.hash_semantico(),
        })
    }

    /// Hash de identidad del plan, con la mezcla dentro.
    pub fn hash(&self) -> [u8; 32] {
        let calidad = format!(
            "{}x{}:borrador={}:bitrate={:?}",
            self.calidad.ancho, self.calidad.alto, self.calidad.borrador, self.calidad.bitrate_kbps
        );
        hash_partes(&[
            b"edit-renderplan-v1",
            &self.revision.to_le_bytes(),
            &self.documento.sha256,
            &self.mezcla.sha256,
            self.preset.nombre().as_bytes(),
            calidad.as_bytes(),
            &self.grafo_hash.to_le_bytes(),
        ])
    }

    pub fn hash_hex(&self) -> String {
        hex(&self.hash())
    }
}

/// Recibo de paridad preview vs export: digest de píxeles de
/// ambas rutas sobre el mismo plan y el mismo grafo. `identico`
/// es bit a bit, no parecido.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ParityReceipt {
    pub plan_hash: String,
    pub cuadros: u64,
    pub ancho: usize,
    pub alto: usize,
    pub nodos: usize,
    pub preview_sha256: String,
    pub export_sha256: String,
    pub identico: bool,
}

fn digest_pixeles(h: &mut Sha256, pixeles: &[Pixel]) {
    for p in pixeles {
        for v in p.rgb.into_iter().chain(std::iter::once(p.a)) {
            h.update(v.to_bits().to_le_bytes());
        }
    }
}

/// Mide la paridad del plan sobre un grafo nodal: preview =
/// sesión incremental por tiles (ruta del editor, con caché e
/// invalidación selectiva), export = render de cuadro entero.
/// Abstención si el grafo no casa con la calidad del plan: la
/// paridad a otra resolución no es paridad.
pub fn recibo_paridad(
    plan: &RenderPlan,
    graph: &Graph,
    cuadros: &[u64],
    sources: &BTreeMap<String, Vec<Pixel>>,
) -> Result<ParityReceipt> {
    if graph.width != plan.calidad.ancho as usize || graph.height != plan.calidad.alto as usize {
        return Err(format!(
            "abstención de paridad: grafo {}x{} no casa con la calidad del plan {}x{}",
            graph.width, graph.height, plan.calidad.ancho, plan.calidad.alto
        )
        .into());
    }
    if cuadros.is_empty() {
        return Err("abstención de paridad: sin cuadros que medir".into());
    }
    let nodos = graph.node_specs(cuadros[0])?.len();
    let mut session = Session::new(IncrementalOptions {
        tile: 32,
        workers: 2,
        cache_bytes: 16 * 1024 * 1024,
        pixel_budget_bytes: 256 * 1024 * 1024,
        provider: Provider::Cpu,
    })?;
    let full = Rect {
        x: 0,
        y: 0,
        w: graph.width,
        h: graph.height,
    };
    let mut h_preview = Sha256::new();
    let mut h_export = Sha256::new();
    for &frame in cuadros {
        let (preview, _) = session.render(graph, frame, full, sources, &|| false)?;
        let (export, _) = nodal::render(graph, frame, sources, 256 * 1024 * 1024, &|| false)?;
        digest_pixeles(&mut h_preview, &preview);
        digest_pixeles(&mut h_export, &export);
    }
    let preview_sha256 = hex(&h_preview.finalize().into());
    let export_sha256 = hex(&h_export.finalize().into());
    Ok(ParityReceipt {
        plan_hash: plan.hash_hex(),
        cuadros: cuadros.len() as u64,
        ancho: graph.width,
        alto: graph.height,
        nodos,
        identico: preview_sha256 == export_sha256,
        preview_sha256,
        export_sha256,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use douno_core::{MusicMap, Rational, Track};

    fn proyecto() -> Project {
        Project {
            schema: 1,
            seed: 7,
            tone: "neutro".into(),
            profile: OutputProfile {
                width: 96,
                height: 64,
                fps: Rational { num: 30, den: 1 },
            },
            music: PathBuf::from("/local/musica.wav"),
            music_map: MusicMap {
                schema: 1,
                hash: "hash-musica".into(),
                analyzer: "propio".into(),
                sample_rate: 48_000,
                duration: 48_000,
                bpm: Some(120.0),
                confidence: 0.9,
                meter_candidate: Some(4),
                beats: vec![],
                energy: vec![],
                sections: vec![],
            },
            assets: vec![],
            tracks: vec![Track {
                id: 1,
                kind: TrackKind::Audio,
                clips: vec![],
            }],
            commands: vec![],
            notes: vec![],
        params: Default::default(),
    }
    }

    fn plan(p: &Project, opciones: &OpcionesNativas) -> RenderPlan {
        RenderPlan::nuevo(3, p, opciones, PresetNativo::MasterY4mWav, false, None).unwrap()
    }

    #[test]
    fn hash_incluye_mezcla_revision_preset_y_calidad() {
        let p = proyecto();
        let base = plan(&p, &OpcionesNativas::default());
        // Misma entrada, mismo hash (determinista).
        assert_eq!(base.hash(), plan(&p, &OpcionesNativas::default()).hash());
        // La mezcla manda: loudness distinto, hash distinto.
        let mut con_loudness = OpcionesNativas::default();
        con_loudness.loudness = Some(PresetNativo::MasterY4mWav.loudness());
        assert_ne!(base.hash(), plan(&p, &con_loudness).hash());
        assert_ne!(base.mezcla, plan(&p, &con_loudness).mezcla);
        // Música distinta: mezcla y documento cambian.
        let mut otra = p.clone();
        otra.music_map.hash = "otra-musica".into();
        assert_ne!(base.hash(), plan(&otra, &OpcionesNativas::default()).hash());
        // Revisión y preset entran en la identidad.
        let rev = RenderPlan::nuevo(
            4,
            &p,
            &OpcionesNativas::default(),
            PresetNativo::MasterY4mWav,
            false,
            None,
        )
        .unwrap();
        assert_ne!(base.hash(), rev.hash());
        let preset = RenderPlan::nuevo(
            3,
            &p,
            &OpcionesNativas::default(),
            PresetNativo::Mp4Pcm,
            false,
            None,
        )
        .unwrap();
        assert_ne!(base.hash(), preset.hash());
        // Borrador (preview) es otra calidad: otro hash, mismas
        // dimensiones aquí porque el perfil ya es pequeño.
        let borrador = RenderPlan::nuevo(
            3,
            &p,
            &OpcionesNativas::default(),
            PresetNativo::MasterY4mWav,
            true,
            None,
        )
        .unwrap();
        assert_ne!(base.hash(), borrador.hash());
        // Relink: cambiar solo la ruta local no cambia identidad.
        let mut relink = p.clone();
        relink.music = PathBuf::from("/otro/sitio/musica.wav");
        assert_eq!(
            base.hash(),
            plan(&relink, &OpcionesNativas::default()).hash()
        );
    }

    #[test]
    fn calidad_borrador_misma_regla_que_entrega() {
        let perfil = OutputProfile {
            width: 1920,
            height: 1080,
            fps: Rational { num: 30, den: 1 },
        };
        let c = Calidad::desde_perfil(&perfil, true);
        assert_eq!((c.ancho, c.alto), (480, 270));
        let c = Calidad::desde_perfil(&perfil, false);
        assert_eq!((c.ancho, c.alto), (1920, 1080));
    }

    fn grafo_sintetico() -> (Graph, BTreeMap<String, Vec<Pixel>>) {
        let g: Graph = serde_json::from_value(serde_json::json!({
            "schema":1,"width":96,"height":64,"domain":"linear709","output":"out",
            "nodes":[
                {"id":"src","op":"source","source":"a"},
                {"id":"bg","op":"solid","rgb":[0.1,0.2,0.3],"alpha":1.0},
                {"id":"shift","op":"translate","input":"src","offset":[0.037,-0.081]},
                {"id":"shape","op":"shape","mask":{"shape":"ellipse","center":[0.5,0.5],"size":[0.8,0.6],"feather":0.2}},
                {"id":"mix","op":"mix","a":"shift","b":"bg","weight":0.25},
                {"id":"out","op":"merge","background":"bg","foreground":"mix","mask":"shape","opacity":0.6}
            ]
        }))
        .unwrap();
        let sources = BTreeMap::from([(
            "a".to_string(),
            (0..96 * 64)
                .map(|i| {
                    Pixel::from_straight([i as f32 / 1000.0, (i % 97) as f32 / 97.0, 0.3], 0.7)
                })
                .collect(),
        )]);
        (g, sources)
    }

    #[test]
    fn paridad_preview_export_bit_identica_corpus_sintetico() {
        let p = proyecto();
        let plan = plan(&p, &OpcionesNativas::default());
        let (g, sources) = grafo_sintetico();
        let recibo = recibo_paridad(&plan, &g, &[0, 1, 30], &sources).unwrap();
        assert!(recibo.identico, "{recibo:?}");
        assert_eq!(recibo.preview_sha256, recibo.export_sha256);
        assert_eq!(recibo.plan_hash, plan.hash_hex());
        assert_eq!(recibo.nodos, 6);
        // Calidad que no casa con el grafo: abstención nombrada.
        let mut otro = plan.clone();
        otro.calidad.ancho = 48;
        assert!(recibo_paridad(&otro, &g, &[0], &sources).is_err());
        assert!(recibo_paridad(&plan, &g, &[], &sources).is_err());
    }
}

/// Compila el grafo de la entrega con el compilador audiovisual
/// fase 4 (lazy+CSE+fusión+teselas/SIMD+Roofline/selección de
/// motor): el informe viaja en el recibo de entrega/preview y es
/// la misma identidad que `grafo_hash` (hash semántico coincide).
pub fn compilar_entrega(
    p: &Project,
    opciones: &OpcionesNativas,
    gpu_disponible: bool,
) -> Result<douno_performance::compilador::InformeCompilacion> {
    let grafo = grafo_desde_opciones(p, opciones)?;
    let mut entrada = douno_performance::compilador::EntradaCompilador::produccion(
        p.profile.width,
        p.profile.height,
    );
    entrada.gpu_disponible = gpu_disponible
        || opciones.motor_solicitado.as_deref() == Some("gpu");
    let compilado = douno_performance::compilador::compilar(
        &grafo,
        &[],
        &entrada,
        &douno_performance::planificador::Costos::default(),
    )
    .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> {
        format!("abstención de motor: compilador de entrega: {e}").into()
    })?;
    Ok(compilado.informe)
}

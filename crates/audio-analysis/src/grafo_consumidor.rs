//! Consumidor real del grafo de buses realtime: configuración
//! serializable (inserts, sends y automatización por muestra) que el
//! render de reproducción/exportación existente (`audio_graph` en
//! studio-runtime) compila con [`BusGraphBuilder`] y ejecuta por
//! bloques. Sin este puente los nodos solo vivían en tests.
//!
//! Contrato:
//! - Todo insert declara su bus por nombre; un bus desconocido o un
//!   ciclo de sends se rechaza nombrando (el builder compara canales:
//!   nunca se truncan canales en silencio). Restauración, reverb y
//!   limitador true-peak se enlazan al layout del bus (estéreo o 5.1,
//!   con el LFE tratado según cada nodo) y un insert sobre `"master"`
//!   —si ningún bus declarado se llama así— va en el máster interno,
//!   tras la suma de buses y antes de su fader: es el sitio del
//!   limitador true-peak de entrega.
//! - La automatización es por muestra absoluta (faders de bus/máster
//!   y cantidad de restauración), no cuantizada a bloque.
//! - La latencia declarada del grafo (limitador true-peak con
//!   lookahead, PDC de sends) la compensa el consumidor desplazando
//!   la salida; la cola (reverb) se declara en el informe.
//! - Límites duros de configuración: un manifiesto hostil no puede
//!   pedir memoria sin cota.
#![forbid(unsafe_code)]
use crate::cleanup::{Deesser, Dehum};
use crate::loudness::ChannelLayout;
use crate::realtime::{
    AutomationCurve, AutomationPoint, BusGraph, BusGraphBuilder, BusId, CompressorNode,
    CurveShape, EqNode, GainNode, GateNode, SendTap,
};
use crate::restauracion::RestauracionNode;
use crate::reverb::{ReverbNode, ReverbParams};
use crate::true_peak::{TruePeakLimiterNode, TruePeakLimiterParams};
use douno_core::Result;
use serde::{Deserialize, Serialize};

fn err(m: impl Into<String>) -> Box<dyn std::error::Error + Send + Sync> {
    m.into().into()
}

pub const MAX_INSERTS: usize = 64;
pub const MAX_SENDS: usize = 64;
pub const MAX_PUNTOS_AUTOMATIZACION: usize = 4096;

fn es_vacio<T>(v: &[T]) -> bool {
    v.is_empty()
}

/// Punto de automatización serializable; la forma es la del segmento
/// hasta el siguiente punto (`hold`/`linear`/`smooth`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PuntoAutomatizacion {
    pub muestra: u64,
    pub valor: f64,
    #[serde(default = "forma_lineal")]
    pub forma: FormaCurva,
}
fn forma_lineal() -> FormaCurva {
    FormaCurva::Linear
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FormaCurva {
    Hold,
    Linear,
    Smooth,
}

impl PuntoAutomatizacion {
    pub fn curva(puntos: &[PuntoAutomatizacion]) -> Result<AutomationCurve> {
        if puntos.is_empty() || puntos.len() > MAX_PUNTOS_AUTOMATIZACION {
            return Err(err(format!(
                "automatización: {} puntos fuera de 1..={MAX_PUNTOS_AUTOMATIZACION}",
                puntos.len()
            )));
        }
        AutomationCurve::new(
            puntos
                .iter()
                .map(|p| AutomationPoint {
                    sample: p.muestra,
                    value: p.valor,
                    shape: match p.forma {
                        FormaCurva::Hold => CurveShape::Hold,
                        FormaCurva::Linear => CurveShape::Linear,
                        FormaCurva::Smooth => CurveShape::Smooth,
                    },
                })
                .collect(),
        )
    }
}

/// Insert serializable sobre un bus nombrado. Los parámetros de cada
/// nodo los valida su constructor existente; aquí no se recorta nada.
/// Banda peaking del insert EQ (Hz, Q, dB).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BandaEq { pub hz: f64, pub q: f64, pub db: f64 }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case", deny_unknown_fields)]
pub enum InsertConfig {
    /// De-hum + de-esser existentes con cantidad automatizada 0..=1
    /// por muestra. Sin puntos, cantidad constante 1.
    Restauracion {
        bus: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dehum: Option<Dehum>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        deesser: Option<Deesser>,
        #[serde(default, skip_serializing_if = "es_vacio")]
        cantidad: Vec<PuntoAutomatizacion>,
    },
    /// Reverb algorítmica estéreo (RT60 declarado, cola = RT60).
    Reverb {
        bus: String,
        #[serde(default = "rt60_defecto")]
        rt60_s: f64,
        #[serde(default = "damping_defecto")]
        damping: f64,
        #[serde(default = "predelay_defecto")]
        pre_delay_ms: f64,
        #[serde(default = "uno")]
        dry: f64,
        #[serde(default = "wet_defecto")]
        wet: f64,
        #[serde(default = "uno")]
        width: f64,
    },
    /// Limitador true-peak con lookahead (latencia declarada, PDC).
    TruePeak {
        bus: String,
        #[serde(default = "techo_defecto")]
        ceiling_dbtp: f64,
        #[serde(default = "lookahead_defecto")]
        lookahead_samples: usize,
        #[serde(default = "release_defecto")]
        release_ms: f64,
    },
    /// Ganancia automatizada por muestra (cualquier layout: se enlaza
    /// a los canales del bus, incluido 5.1).
    Ganancia {
        bus: String,
        puntos: Vec<PuntoAutomatizacion>,
    },
    /// EQ paramétrico de bus (1..=8 bandas peaking RBJ).
    Eq { bus: String, bandas: Vec<BandaEq> },
    /// Compresor de bus con detector enlazado y rodilla suave.
    Compresor {
        bus: String,
        #[serde(default = "umbral_defecto")] umbral_db: f64,
        #[serde(default = "ratio_defecto")] ratio: f64,
        #[serde(default = "rodilla_defecto")] rodilla_db: f64,
        #[serde(default = "ataque_defecto")] ataque_ms: f64,
        #[serde(default = "liberacion_defecto")] liberacion_ms: f64,
        #[serde(default)] makeup_db: f64,
    },
    /// Puerta de ruido de bus con histéresis, hold y rango.
    Puerta {
        bus: String,
        #[serde(default = "puerta_umbral_defecto")] umbral_db: f64,
        #[serde(default = "histeresis_defecto")] histeresis_db: f64,
        #[serde(default = "ataque_defecto")] ataque_ms: f64,
        #[serde(default = "hold_defecto")] hold_ms: f64,
        #[serde(default = "liberacion_defecto")] liberacion_ms: f64,
        #[serde(default = "rango_defecto")] rango_db: f64,
    },
}
fn umbral_defecto() -> f64 { -18.0 }
fn ratio_defecto() -> f64 { 3.0 }
fn rodilla_defecto() -> f64 { 6.0 }
fn ataque_defecto() -> f64 { 5.0 }
fn liberacion_defecto() -> f64 { 120.0 }
fn puerta_umbral_defecto() -> f64 { -45.0 }
fn histeresis_defecto() -> f64 { 3.0 }
fn hold_defecto() -> f64 { 50.0 }
fn rango_defecto() -> f64 { -60.0 }
fn rt60_defecto() -> f64 {
    1.8
}
fn damping_defecto() -> f64 {
    0.35
}
fn predelay_defecto() -> f64 {
    12.0
}
fn wet_defecto() -> f64 {
    0.25
}
fn uno() -> f64 {
    1.0
}
fn techo_defecto() -> f64 {
    -1.0
}
fn lookahead_defecto() -> usize {
    192
}
fn release_defecto() -> f64 {
    100.0
}

impl InsertConfig {
    pub fn bus(&self) -> &str {
        match self {
            InsertConfig::Restauracion { bus, .. }
            | InsertConfig::Reverb { bus, .. }
            | InsertConfig::TruePeak { bus, .. }
            | InsertConfig::Ganancia { bus, .. }
            | InsertConfig::Eq { bus, .. }
            | InsertConfig::Compresor { bus, .. }
            | InsertConfig::Puerta { bus, .. } => bus,
        }
    }
    pub fn nombre(&self) -> &'static str {
        match self {
            InsertConfig::Restauracion { .. } => "restauracion",
            InsertConfig::Reverb { .. } => "reverb",
            InsertConfig::TruePeak { .. } => "true_peak",
            InsertConfig::Ganancia { .. } => "ganancia",
            InsertConfig::Eq { .. } => "eq",
            InsertConfig::Compresor { .. } => "compresor",
            InsertConfig::Puerta { .. } => "puerta",
        }
    }
}

/// Send serializable entre buses nombrados (auxiliar en paralelo; el
/// camino principal bus→máster lo añade el consumidor).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SendConfig {
    pub desde: String,
    pub hacia: String,
    #[serde(default = "uno")]
    pub ganancia: f64,
    #[serde(default = "tap_post_fader")]
    pub tap: TapConfig,
}
fn tap_post_fader() -> TapConfig {
    TapConfig::PostFader
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TapConfig {
    PreInsert,
    PostInsert,
    PostFader,
}

/// Automatización de fader de un bus nombrado (sustituye su ganancia
/// constante declarada en el manifiesto).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaderConfig {
    pub bus: String,
    pub puntos: Vec<PuntoAutomatizacion>,
}

/// Configuración completa del grafo consumidor. Vacía = sin grafo:
/// el render existente conserva su camino bit a bit.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GrafoConfig {
    #[serde(skip_serializing_if = "es_vacio")]
    pub inserts: Vec<InsertConfig>,
    #[serde(skip_serializing_if = "es_vacio")]
    pub sends: Vec<SendConfig>,
    #[serde(skip_serializing_if = "es_vacio")]
    pub faders: Vec<FaderConfig>,
    /// Automatización del fader máster; vacía = ganancia constante.
    #[serde(skip_serializing_if = "es_vacio")]
    pub master: Vec<PuntoAutomatizacion>,
}

impl GrafoConfig {
    pub fn activo(&self) -> bool {
        !self.inserts.is_empty()
            || !self.sends.is_empty()
            || !self.faders.is_empty()
            || !self.master.is_empty()
    }
    pub fn validar(&self) -> Result<()> {
        if self.inserts.len() > MAX_INSERTS
            || self.sends.len() > MAX_SENDS
            || self.faders.len() > MAX_SENDS
        {
            return Err(err("grafo: inserts/sends/faders sobre el límite declarado"));
        }
        for s in &self.sends {
            if !s.ganancia.is_finite() || !(0.0..=4.0).contains(&s.ganancia) {
                return Err(err(format!(
                    "grafo: ganancia de send {}→{} fuera de 0..=4",
                    s.desde, s.hacia
                )));
            }
        }
        // Las curvas se validan construyéndolas (puntos crecientes,
        // valores finitos, presupuesto de puntos).
        for f in &self.faders {
            let curva = PuntoAutomatizacion::curva(&f.puntos)?;
            for muestra in [0u64, 48_000, 48_000 * 3600] {
                let v = curva.value_at(muestra);
                if !(0.0..=4.0).contains(&v) {
                    return Err(err(format!(
                        "grafo: fader de {} vale {v} fuera de 0..=4",
                        f.bus
                    )));
                }
            }
        }
        if !self.master.is_empty() {
            PuntoAutomatizacion::curva(&self.master)?;
        }
        for insert in &self.inserts {
            if let InsertConfig::Ganancia { puntos, .. } = insert {
                PuntoAutomatizacion::curva(puntos)?;
            }
            if let InsertConfig::Restauracion { cantidad, .. } = insert {
                if !cantidad.is_empty() {
                    PuntoAutomatizacion::curva(cantidad)?;
                }
            }
        }
        Ok(())
    }
}

/// Bus declarado por el consumidor: nombre, layout y ganancia
/// constante (el fader automatizado, si existe, la sustituye).
pub struct BusDeclarado<'a> {
    pub nombre: &'a str,
    pub layout: ChannelLayout,
    pub ganancia: f64,
}

/// Grafo compilado listo para el render por bloques, con los ids de
/// bus en el orden declarado y el máster al final.
pub struct GrafoConsumidor {
    pub grafo: BusGraph,
    pub buses: Vec<BusId>,
    pub master: BusId,
    pub inserts_aplicados: Vec<String>,
}

/// Compila el grafo: buses declarados + máster interno, sends
/// principales bus→máster (post-fader, ganancia 1; el layout debe
/// coincidir con el máster o se rechaza nombrando: sin downmix
/// silencioso), sends auxiliares e inserts en orden declarado.
fn canales_bus(nombre: &str, buses: &[BusDeclarado<'_>], master_layout: ChannelLayout) -> usize {
    buses.iter().find(|b| b.nombre == nombre)
        .map_or(master_layout.channels(), |b| b.layout.channels())
}

pub fn construir(
    sample_rate: u32,
    max_block: usize,
    buses: &[BusDeclarado<'_>],
    master_layout: ChannelLayout,
    master_ganancia: f64,
    config: &GrafoConfig,
) -> Result<GrafoConsumidor> {
    config.validar()?;
    if buses.is_empty() || buses.len() > 16 {
        return Err(err("grafo: se requieren 1..=16 buses"));
    }
    let mut builder = BusGraphBuilder::new(sample_rate, max_block);
    let mut ids: Vec<BusId> = Vec::with_capacity(buses.len());
    for bus in buses {
        if bus.layout.channels() != master_layout.channels() {
            return Err(err(format!(
                "grafo: bus {} es {} y el máster {}; sin downmix silencioso",
                bus.nombre,
                bus.layout.name(),
                master_layout.name()
            )));
        }
        ids.push(builder.add_bus(bus.nombre, bus.layout)?);
    }
    // Nombre interno imposible de colisionar con un id de manifiesto
    // (los ids válidos son [A-Za-z0-9_-]).
    let master = builder.add_bus("\u{1}master", master_layout)?;
    let buscar = |nombre: &str| -> Result<BusId> {
        if let Some(i) = buses.iter().position(|b| b.nombre == nombre) {
            return Ok(ids[i]);
        }
        if nombre == "master" {
            return Ok(master);
        }
        Err(err(format!("grafo: bus desconocido «{nombre}»")))
    };
    for (i, bus) in buses.iter().enumerate() {
        let fader = config.faders.iter().find(|f| f.bus == bus.nombre);
        let curva = match fader {
            Some(f) => PuntoAutomatizacion::curva(&f.puntos)?,
            None => AutomationCurve::constant(bus.ganancia),
        };
        builder.set_fader(ids[i], curva)?;
        builder.add_send(ids[i], master, 1.0, SendTap::PostFader)?;
    }
    for f in &config.faders {
        if f.bus == "master" && !buses.iter().any(|b| b.nombre == "master") {
            return Err(err(
                "grafo: el fader de máster va en el campo master, no en faders",
            ));
        }
        buscar(&f.bus)?;
    }
    for send in &config.sends {
        if (send.desde == "master" || send.hacia == "master")
            && !buses.iter().any(|b| b.nombre == "master")
        {
            return Err(err(
                "grafo: sends desde/hacia master no cableados; el camino principal bus→máster ya existe",
            ));
        }
    }
    let curva_master = if config.master.is_empty() {
        AutomationCurve::constant(master_ganancia)
    } else {
        PuntoAutomatizacion::curva(&config.master)?
    };
    // La ganancia de máster va ANTES de los inserts de máster (como
    // GainNode automatizado por muestra, no como fader post-insert):
    // un limitador true-peak en el máster es el último eslabón y su
    // techo no puede quedar deshecho por el fader de entrega.
    builder.set_fader(master, AutomationCurve::constant(1.0))?;
    builder.add_insert(master, Box::new(GainNode::new(curva_master)))?;
    for send in &config.sends {
        let tap = match send.tap {
            TapConfig::PreInsert => SendTap::PreInsert,
            TapConfig::PostInsert => SendTap::PostInsert,
            TapConfig::PostFader => SendTap::PostFader,
        };
        builder.add_send(
            buscar(&send.desde)?,
            buscar(&send.hacia)?,
            send.ganancia,
            tap,
        )?;
    }
    let mut aplicados = Vec::with_capacity(config.inserts.len());
    for insert in &config.inserts {
        let bus = buscar(insert.bus())?;
        let nodo: Box<dyn crate::realtime::AudioNode> = match insert {
            InsertConfig::Restauracion {
                dehum,
                deesser,
                cantidad,
                ..
            } => {
                let curva = if cantidad.is_empty() {
                    AutomationCurve::constant(1.0)
                } else {
                    PuntoAutomatizacion::curva(cantidad)?
                };
                Box::new(RestauracionNode::new(
                    &dehum.unwrap_or_default(),
                    &deesser.unwrap_or_default(),
                    curva,
                    max_block,
                )?)
            }
            InsertConfig::Reverb {
                rt60_s,
                damping,
                pre_delay_ms,
                dry,
                wet,
                width,
                ..
            } => Box::new(
                ReverbNode::new(ReverbParams {
                    rt60_s: *rt60_s,
                    damping: *damping,
                    pre_delay_ms: *pre_delay_ms,
                    dry: *dry,
                    wet: *wet,
                    width: *width,
                })
                .map_err(err)?,
            ),
            InsertConfig::TruePeak {
                ceiling_dbtp,
                lookahead_samples,
                release_ms,
                ..
            } => Box::new(
                TruePeakLimiterNode::new(TruePeakLimiterParams {
                    ceiling_dbtp: *ceiling_dbtp,
                    lookahead_samples: *lookahead_samples,
                    release_ms: *release_ms,
                })
                .map_err(err)?,
            ),
            InsertConfig::Ganancia { puntos, .. } => {
                Box::new(GainNode::new(PuntoAutomatizacion::curva(puntos)?))
            }
            InsertConfig::Eq { bandas, .. } => Box::new(EqNode::new(
                &bandas.iter().map(|b| (b.hz, b.q, b.db)).collect::<Vec<_>>(),
                canales_bus(insert.bus(), buses, master_layout),
                sample_rate,
            )?),
            InsertConfig::Compresor { umbral_db, ratio, rodilla_db, ataque_ms, liberacion_ms, makeup_db, .. } =>
                Box::new(CompressorNode::new(*umbral_db, *ratio, *rodilla_db, *ataque_ms,
                    *liberacion_ms, *makeup_db,
                    canales_bus(insert.bus(), buses, master_layout), sample_rate)?),
            InsertConfig::Puerta { umbral_db, histeresis_db, ataque_ms, hold_ms, liberacion_ms, rango_db, .. } =>
                Box::new(GateNode::new(*umbral_db, *histeresis_db, *ataque_ms, *hold_ms,
                    *liberacion_ms, *rango_db,
                    canales_bus(insert.bus(), buses, master_layout), sample_rate)?),
        };
        builder.add_insert(bus, nodo)?;
        aplicados.push(format!("{}@{}", insert.nombre(), insert.bus()));
    }
    builder.set_master(master)?;
    Ok(GrafoConsumidor {
        grafo: builder.compile()?,
        buses: ids,
        master,
        inserts_aplicados: aplicados,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buses() -> Vec<BusDeclarado<'static>> {
        vec![
            BusDeclarado {
                nombre: "dialogue",
                layout: ChannelLayout::Stereo,
                ganancia: 1.0,
            },
            BusDeclarado {
                nombre: "music",
                layout: ChannelLayout::Stereo,
                ganancia: 0.5,
            },
        ]
    }

    #[test]
    fn config_serde_y_rechazos_nombrados() {
        let config: GrafoConfig = serde_json::from_str(
            r#"{"inserts":[{"tipo":"true_peak","bus":"dialogue","ceiling_dbtp":-2.0},
                          {"tipo":"reverb","bus":"music","wet":0.4},
                          {"tipo":"restauracion","bus":"dialogue","cantidad":[{"muestra":0,"valor":0.0},{"muestra":48000,"valor":1.0,"forma":"smooth"}]}],
                "sends":[{"desde":"dialogue","hacia":"music","ganancia":0.25,"tap":"pre_insert"}],
                "faders":[{"bus":"music","puntos":[{"muestra":0,"valor":0.5},{"muestra":96000,"valor":0.0}]}]}"#,
        )
        .unwrap();
        assert!(config.activo());
        let mut g = construir(48_000, 512, &buses(), ChannelLayout::Stereo, 1.0, &config).unwrap();
        // Latencia = limitador (192+24) en el camino más largo; PDC
        // alinea música contra diálogo.
        assert_eq!(g.grafo.latency_samples(), 216);
        assert_eq!(g.inserts_aplicados.len(), 3);
        g.grafo.begin_block(512).unwrap();
        g.grafo
            .write_input(g.buses[0], &vec![0.5f32; 1024])
            .unwrap();
        g.grafo
            .write_input(g.buses[1], &vec![0.25f32; 1024])
            .unwrap();
        g.grafo.process(512, 0).unwrap();
        assert_eq!(g.grafo.output().len(), 1024);
        // Bus desconocido, ciclo y campo desconocido: rechazo nombrado.
        let mala: GrafoConfig =
            serde_json::from_str(r#"{"inserts":[{"tipo":"reverb","bus":"nope"}]}"#).unwrap();
        assert!(construir(48_000, 512, &buses(), ChannelLayout::Stereo, 1.0, &mala).is_err());
        let ciclo: GrafoConfig = serde_json::from_str(
            r#"{"sends":[{"desde":"dialogue","hacia":"music"},{"desde":"music","hacia":"dialogue"}]}"#,
        )
        .unwrap();
        assert!(construir(48_000, 512, &buses(), ChannelLayout::Stereo, 1.0, &ciclo).is_err());
        assert!(serde_json::from_str::<GrafoConfig>(r#"{"inserts":[],"typo":1}"#).is_err());
        assert!(!GrafoConfig::default().activo());
    }

    #[test]
    fn layout_51_sin_truncar_canales() {
        let buses51 = vec![BusDeclarado {
            nombre: "surround",
            layout: ChannelLayout::Surround51,
            ganancia: 1.0,
        }];
        // Ganancia automatizada enlaza 5.1.
        let ok: GrafoConfig = serde_json::from_str(
            r#"{"inserts":[{"tipo":"ganancia","bus":"surround","puntos":[{"muestra":0,"valor":1.0},{"muestra":100,"valor":0.0}]}]}"#,
        )
        .unwrap();
        let mut g = construir(48_000, 256, &buses51, ChannelLayout::Surround51, 1.0, &ok).unwrap();
        g.grafo.begin_block(256).unwrap();
        g.grafo
            .write_input(g.buses[0], &vec![0.5f32; 256 * 6])
            .unwrap();
        g.grafo.process(256, 0).unwrap();
        assert_eq!(g.grafo.output().len(), 256 * 6);
        // Muestra 0: ganancia 1 en los 6 canales; al final, ~0.
        assert!(g.grafo.output()[..6].iter().all(|v| *v == 0.5));
        assert!(g.grafo.output()[255 * 6..].iter().all(|v| v.abs() < 0.01));
        // Restauración + reverb + true-peak enlazan 5.1 (ya no hay
        // rechazo por insert estéreo) y el limitador puede ir en el
        // máster interno: latencia declarada para PDC.
        let completa: GrafoConfig = serde_json::from_str(
            r#"{"inserts":[{"tipo":"restauracion","bus":"surround"},
                          {"tipo":"reverb","bus":"surround","wet":0.4},
                          {"tipo":"true_peak","bus":"master","ceiling_dbtp":-1.5}]}"#,
        )
        .unwrap();
        let mut g = construir(
            48_000,
            256,
            &buses51,
            ChannelLayout::Surround51,
            1.0,
            &completa,
        )
        .unwrap();
        assert_eq!(g.inserts_aplicados.len(), 3);
        assert_eq!(g.grafo.latency_samples(), 216);
        g.grafo.begin_block(256).unwrap();
        let mut entrada = vec![0.0f32; 256 * 6];
        for frame in entrada.chunks_exact_mut(6) {
            frame[2] = 0.5; // diálogo en C
            frame[3] = 0.25; // LFE
        }
        g.grafo.write_input(g.buses[0], &entrada).unwrap();
        g.grafo.process(256, 0).unwrap();
        assert_eq!(g.grafo.output().len(), 256 * 6);
        assert!(g.grafo.output().iter().all(|v| v.is_finite()));
        // Bus 5.1 hacia máster estéreo: sin downmix silencioso.
        assert!(
            construir(
                48_000,
                256,
                &buses51,
                ChannelLayout::Stereo,
                1.0,
                &GrafoConfig::default()
            )
            .is_err()
        );
    }

    #[test]
    fn inserts_eq_compresor_puerta_miden() {
        // Senoidal estéreo a 1 kHz, amplitud 0.5 (-6 dBFS), 0,5 s.
        let seno = |hz: f64, amp: f32, n: usize| -> Vec<f32> {
            (0..n).flat_map(|i| {
                let v = amp * (2.0 * std::f64::consts::PI * hz * i as f64 / 48_000.0).sin() as f32;
                [v, v]
            }).collect()
        };
        let rms = |x: &[f32]| (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>()
            / x.len() as f64).sqrt();
        let corre = |json: &str, entrada: &[f32]| -> Vec<f32> {
            let config: GrafoConfig = serde_json::from_str(json).unwrap();
            let mut g = construir(48_000, 512, &buses(), ChannelLayout::Stereo, 1.0, &config).unwrap();
            let mut salida = Vec::new();
            for (bloque, trozo) in entrada.chunks(1024).enumerate() {
                let frames = trozo.len() / 2;
                g.grafo.begin_block(frames).unwrap();
                g.grafo.write_input(g.buses[0], trozo).unwrap();
                g.grafo.write_input(g.buses[1], &vec![0.0; trozo.len()]).unwrap();
                g.grafo.process(frames, (bloque * 512) as u64).unwrap();
                salida.extend_from_slice(g.grafo.output());
            }
            salida
        };
        let entrada = seno(1000.0, 0.5, 24_000);
        let base = rms(&entrada[12_000..]);
        // EQ -12 dB en 1 kHz: la banda cae ~12 dB; a 100 Hz casi no.
        let eq = corre(r#"{"inserts":[{"tipo":"eq","bus":"dialogue",
            "bandas":[{"hz":1000.0,"q":1.0,"db":-12.0}]}]}"#, &entrada);
        let caida = 20.0 * (rms(&eq[12_000..]) / base).log10();
        assert!((-13.0..=-11.0).contains(&caida), "EQ 1kHz: {caida:.2} dB");
        let grave = seno(100.0, 0.5, 24_000);
        let eq_grave = corre(r#"{"inserts":[{"tipo":"eq","bus":"dialogue",
            "bandas":[{"hz":1000.0,"q":1.0,"db":-12.0}]}]}"#, &grave);
        let caida_grave = 20.0 * (rms(&eq_grave[12_000..]) / rms(&grave[12_000..])).log10();
        assert!(caida_grave > -1.0, "EQ fuera de banda: {caida_grave:.2} dB");
        // Compresor umbral -18, ratio 4: entrada -6 dBFS de pico ->
        // salida ~ -18 + 12/4 = -15 dBFS de pico (sin makeup).
        let comp = corre(r#"{"inserts":[{"tipo":"compresor","bus":"dialogue",
            "umbral_db":-18.0,"ratio":4.0,"rodilla_db":0.0,"ataque_ms":1.0,
            "liberacion_ms":50.0}]}"#, &entrada);
        let pico = comp[12_000..].iter().map(|v| v.abs()).fold(0.0f32, f32::max);
        let pico_db = 20.0 * (pico as f64).log10();
        assert!((-17.0..=-13.0).contains(&pico_db), "comp pico {pico_db:.2} dBFS");
        // Puerta umbral -20: señal a -6 pasa; señal a -40 se atenúa
        // al rango -60 dB.
        let puerta = r#"{"inserts":[{"tipo":"puerta","bus":"dialogue",
            "umbral_db":-20.0,"rango_db":-60.0,"ataque_ms":1.0,"hold_ms":10.0,
            "liberacion_ms":20.0}]}"#;
        let abierta = corre(puerta, &entrada);
        assert!(rms(&abierta[12_000..]) > 0.9 * base, "puerta abierta debe pasar");
        let floja = seno(1000.0, 0.01, 24_000);
        let cerrada = corre(puerta, &floja);
        assert!(rms(&cerrada[12_000..]) < 0.01 * rms(&floja[12_000..]),
            "puerta cerrada debe atenuar al rango");
        // Parámetros fuera de rango: rechazo nombrado al construir.
        let mala: GrafoConfig = serde_json::from_str(
            r#"{"inserts":[{"tipo":"compresor","bus":"dialogue","ratio":99.0}]}"#).unwrap();
        assert!(construir(48_000, 512, &buses(), ChannelLayout::Stereo, 1.0, &mala).is_err());
    }
}

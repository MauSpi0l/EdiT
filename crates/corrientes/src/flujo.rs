//! Flujo de un clic: referencia + material + destino → propuesta completa.
//!
//! Composición demostrada de todas las corrientes en cadena tipada:
//! Entrega fija objetivos → Respira deriva el ritmo → Geodésica elige el
//! camino de cortes → Tiempo Propio deforma τ hacia la duración de la
//! referencia → Iris transfiere la paleta → Sonido ajusta loudness →
//! Subtítulos temporiza. La persona decide la intención (referencia y
//! destino) y aprueba el lote: 1 decisión + excepciones ordenadas por
//! impacto. Todo reversible capa a capa sobre [`Estado`].

use douno_color::Grade;
use serde::{Deserialize, Serialize};

use crate::entrega::{self, Destino, InversaEntrega, PerfilDestino};
use crate::geodesica::{self, Candidato, InversaCortes, Pesos, PlanCortes};
use crate::iris::{self, GradePropuesto, InversaIris, Paleta};
use crate::respira::{self, InversaRitmo, ReferenciaRitmo, RitmoObjetivo};
use crate::sonido::{self, AjusteSonido, InversaSonido, MedicionAudio};
use crate::subtitulos::{self, CuePropuesto, Frase, InversaSubtitulos};
use crate::tiempo_propio::{self, InversaTau, LimitesVelocidad, MapaTau};
use crate::{Capa, CorrienteId, Dpm, ErrorComposicion, Excepcion, validar_composicion};

/// Referencia de estilo: estructura, nunca contenido.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Referencia {
    pub ritmo: ReferenciaRitmo,
    pub paleta: Paleta,
    /// Duración total de la referencia, muestras: objetivo de τ.
    pub duracion: u64,
}

/// Material propio analizado.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Material {
    pub candidatos: Vec<Candidato>,
    pub duracion: u64,
    pub paleta: Paleta,
    pub medicion: MedicionAudio,
    pub frases: Vec<Frase>,
}

/// Estado editorial sobre el que las capas aplican y deshacen. Aplicar la
/// propuesta y luego deshacerla devuelve este estado exacto (prueba de
/// reversibilidad del sistema completo).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Estado {
    pub destino: Option<Destino>,
    pub ritmo: Option<RitmoObjetivo>,
    pub cortes: Vec<u64>,
    pub mapa: Option<MapaTau>,
    pub grade: Grade,
    pub ganancia_db: f64,
    pub cues: usize,
}

impl Default for Estado {
    fn default() -> Self {
        Self {
            destino: None,
            ritmo: None,
            cortes: Vec::new(),
            mapa: None,
            grade: Grade::default(),
            ganancia_db: 0.0,
            cues: 0,
        }
    }
}

/// Propuesta completa de un clic: cada capa con explicación, métrica e
/// inversa, más excepciones ordenadas y DPM medido del flujo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PropuestaCompleta {
    pub entrega: Capa<PerfilDestino, InversaEntrega>,
    pub respira: Capa<RitmoObjetivo, InversaRitmo>,
    pub geodesica: Capa<PlanCortes, InversaCortes>,
    pub tiempo_propio: Capa<MapaTau, InversaTau>,
    pub iris: Capa<GradePropuesto, InversaIris>,
    pub sonido: Capa<AjusteSonido, InversaSonido>,
    pub subtitulos: Capa<Vec<CuePropuesto>, InversaSubtitulos>,
    /// Excepciones ordenadas por impacto descendente: revisar de arriba abajo.
    pub excepciones: Vec<Excepcion>,
    /// DPM si la persona aprueba el lote y corrige cada excepción una vez.
    pub dpm: Dpm,
    /// DPM del mismo trabajo hecho a mano, modelo declarado (no medido con
    /// personas): una decisión por corte, cue, ajuste de color y loudness.
    pub dpm_manual_modelo: Dpm,
}

#[derive(Debug)]
pub enum ErrorFlujo {
    Composicion(ErrorComposicion),
    SinRitmo,
    Geodesica(geodesica::ErrorGeodesica),
    Tau(tiempo_propio::ErrorTau),
}

impl std::fmt::Display for ErrorFlujo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Composicion(e) => write!(f, "{e}"),
            Self::SinRitmo => write!(f, "la referencia no tiene planos: sin ritmo que respirar"),
            Self::Geodesica(e) => write!(f, "{e}"),
            Self::Tau(e) => write!(f, "{e}"),
        }
    }
}
impl std::error::Error for ErrorFlujo {}

/// La cadena canónica que este flujo compone, verificada contra el registro.
pub const CADENA: &[CorrienteId] = &[
    CorrienteId::Respira,
    CorrienteId::Geodesica,
    CorrienteId::TiempoPropio,
    CorrienteId::Iris,
    CorrienteId::Sonido,
    CorrienteId::Subtitulos,
    CorrienteId::Entrega,
];

/// Un clic: propone montaje + τ + color + loudness + subtítulos + entrega
/// desde la referencia y el material, sobre el estado actual (para que las
/// inversas restauren exactamente ese estado).
pub fn proponer_todo(
    referencia: &Referencia,
    material: &Material,
    destino: Destino,
    pesos: &Pesos,
    estado: &Estado,
) -> Result<PropuestaCompleta, ErrorFlujo> {
    validar_composicion(CADENA).map_err(ErrorFlujo::Composicion)?;
    let mut excepciones = Vec::new();

    // Entrega primero en cálculo (fija objetivos), última en la cadena
    // declarada: su puerto PerfilDestino lo siembra la intención humana.
    let entrega = entrega::proponer(destino, estado.destino);
    let perfil = entrega.datos;

    let respira = respira::derivar(&referencia.ritmo, estado.ritmo).ok_or(ErrorFlujo::SinRitmo)?;
    let ritmo = respira.datos;

    let (geodesica, mut exc) = geodesica::planificar(
        &material.candidatos,
        0,
        material.duracion,
        &ritmo,
        pesos,
        estado.cortes.clone(),
    )
    .map_err(ErrorFlujo::Geodesica)?;
    excepciones.append(&mut exc);

    // Tiempo Propio: deformar la secuencia hacia la duración de la
    // referencia si la velocidad resultante respeta los límites; si no,
    // identidad declarada con excepción (nunca se fuerza el retime).
    let mapa = match MapaTau::rampa(
        0,
        referencia.duracion,
        0,
        material.duracion,
        LimitesVelocidad::default(),
    ) {
        Ok(m) => m,
        Err(_) => {
            excepciones.push(Excepcion {
                corriente: CorrienteId::TiempoPropio,
                impacto: 6.0,
                descripcion: format!(
                    "duración de referencia {:.1} s frente a material {:.1} s exige velocidad fuera de [0,25×, 4×]; τ identidad",
                    referencia.duracion as f64 / 48_000.0,
                    material.duracion as f64 / 48_000.0
                ),
            });
            MapaTau::identidad(0, material.duracion)
        }
    };
    let duracion_terminada = mapa.duracion_secuencia();
    let tiempo_propio = tiempo_propio::como_capa(mapa, estado.mapa.clone());

    let (iris, mut exc) = iris::proponer(&material.paleta, &referencia.paleta, estado.grade);
    excepciones.append(&mut exc);

    let (sonido, mut exc) = sonido::proponer(
        &material.medicion,
        perfil.objetivo_lufs,
        perfil.techo_dbfs,
        estado.ganancia_db,
    );
    excepciones.append(&mut exc);

    let (subtitulos, mut exc) =
        subtitulos::proponer(&material.frases, &perfil.reglas_cue, estado.cues);
    excepciones.append(&mut exc);

    excepciones.sort_by(|a, b| b.impacto.total_cmp(&a.impacto));
    // Decisiones humanas del flujo: aprobar el lote (1) + corregir excepciones.
    let dpm = Dpm::medir(1 + excepciones.len(), duracion_terminada);
    // Modelo manual declarado: corte a corte, cue a cue, color y loudness.
    let decisiones_manuales = geodesica.datos.cortes.len() + subtitulos.datos.len() + 2;
    let dpm_manual_modelo = Dpm::medir(decisiones_manuales, duracion_terminada);

    Ok(PropuestaCompleta {
        entrega,
        respira,
        geodesica,
        tiempo_propio,
        iris,
        sonido,
        subtitulos,
        excepciones,
        dpm,
        dpm_manual_modelo,
    })
}

impl PropuestaCompleta {
    /// Aplica todas las capas al estado (aprobar el lote).
    pub fn aplicar(&self, estado: &mut Estado) {
        estado.destino = Some(self.entrega.datos.destino);
        estado.ritmo = Some(self.respira.datos);
        estado.cortes = self
            .geodesica
            .datos
            .cortes
            .iter()
            .map(|c| c.muestra)
            .collect();
        estado.mapa = Some(self.tiempo_propio.datos.clone());
        estado.grade = self.iris.datos.grade;
        estado.ganancia_db = self.sonido.datos.ganancia_db;
        estado.cues = self.subtitulos.datos.len();
    }

    /// Deshace todas las capas con sus inversas: vuelve el estado exacto.
    pub fn deshacer(&self, estado: &mut Estado) {
        estado.destino = self.entrega.inversa.destino_previo;
        estado.ritmo = self.respira.inversa.ritmo_previo;
        estado.cortes = self.geodesica.inversa.cortes_previos.clone();
        estado.mapa = self.tiempo_propio.inversa.mapa_previo.clone();
        estado.grade = self.iris.inversa.grade_previo;
        estado.ganancia_db = self.sonido.inversa.ganancia_previa_db;
        estado.cues = self.subtitulos.inversa.cues_previos;
    }

    /// Resumen legible de la propuesta: una línea por corriente.
    pub fn resumen(&self) -> String {
        let mut s = String::new();
        for (nombre, explicacion) in [
            ("Respira", &self.respira.explicacion),
            ("Geodésica", &self.geodesica.explicacion),
            ("Tiempo Propio", &self.tiempo_propio.explicacion),
            ("Iris", &self.iris.explicacion),
            ("Sonido", &self.sonido.explicacion),
            ("Subtítulos", &self.subtitulos.explicacion),
            ("Entrega", &self.entrega.explicacion),
        ] {
            s += &format!("{nombre}: {explicacion}\n");
        }
        s += &format!(
            "DPM flujo {:.2} ({} decisiones / {:.2} min) frente a modelo manual {:.2}",
            self.dpm.dpm,
            self.dpm.decisiones,
            self.dpm.minutos_terminados,
            self.dpm_manual_modelo.dpm
        );
        s
    }
}

/// Material sintético determinista para demostrar y medir el flujo sin
/// medios reales: `escala` multiplica duración, candidatos y frases (la
/// prueba de escala 10× de la doctrina §4.4 en miniatura).
pub fn sintetico(escala: u64) -> (Referencia, Material) {
    let duracion = 48_000 * 60 * escala; // 1 min × escala
    let referencia = Referencia {
        ritmo: ReferenciaRitmo {
            duraciones_plano: (0..30 * escala)
                .map(|i| 72_000 + (i % 5) * 12_000)
                .collect(),
            pausas: vec![12_000, 18_000, 24_000],
            energia: (0..30 * escala)
                .map(|i| 0.3 + (i % 7) as f64 * 0.1)
                .collect(),
        },
        paleta: Paleta {
            mediana_lineal: [0.30, 0.22, 0.16],
        },
        duracion,
    };
    // Candidatos cada 0,25 s; beats cada 0,5 s; diálogo protegido en
    // ventanas periódicas; confianza baja en uno de cada 37 (excepciones).
    let candidatos = (1..duracion / 12_000)
        .map(|k| Candidato {
            muestra: k * 12_000,
            distancia_beat: if k % 2 == 0 { 0 } else { 6_000 },
            discontinuidad_audio: ((k * 7) % 10) as f64 / 20.0,
            salto_movimiento: ((k * 3) % 10) as f64 / 20.0,
            repeticion: if k % 11 == 0 { 0.8 } else { 0.0 },
            confianza: if k % 37 == 0 { 0.4 } else { 0.95 },
            dialogo_protegido: k % 16 >= 12,
        })
        .collect();
    let frases = (0..20 * escala)
        .map(|f| {
            let inicio = f * 144_000 + 12_000;
            Frase {
                palabras: "el montaje que respira protege cada frase"
                    .split_whitespace()
                    .enumerate()
                    .map(|(i, p)| subtitulos::Palabra {
                        texto: p.into(),
                        inicio: inicio + i as u64 * 9_600,
                        fin: inicio + (i as u64 + 1) * 9_600,
                    })
                    .collect(),
            }
        })
        .collect();
    let material = Material {
        candidatos,
        duracion,
        paleta: Paleta {
            mediana_lineal: [0.18, 0.20, 0.24],
        },
        medicion: MedicionAudio {
            integrado_lufs: Some(-21.0),
            pico_dbfs: -9.0,
            dc: [0.0008, -0.0006],
        },
        frases,
    };
    (referencia, material)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_clic_punta_a_punta_reversible() {
        let (referencia, material) = sintetico(1);
        let estado = Estado::default();
        let propuesta = proponer_todo(
            &referencia,
            &material,
            Destino::Vertical,
            &Pesos::default(),
            &estado,
        )
        .unwrap();
        // Todas las corrientes aportaron.
        assert!(!propuesta.geodesica.datos.cortes.is_empty());
        assert_eq!(
            propuesta.tiempo_propio.datos.tiempo_propio_total(),
            material.duracion
        );
        assert!(propuesta.iris.datos.distancia_despues < propuesta.iris.datos.distancia_antes);
        assert_eq!(propuesta.sonido.datos.lufs_resultante, Some(-14.0));
        assert!(!propuesta.subtitulos.datos.is_empty());
        assert_eq!(propuesta.entrega.datos.ancho, 1080);
        // Ningún corte sobre diálogo protegido.
        let protegidas: Vec<u64> = material
            .candidatos
            .iter()
            .filter(|c| c.dialogo_protegido)
            .map(|c| c.muestra)
            .collect();
        assert!(
            propuesta
                .geodesica
                .datos
                .cortes
                .iter()
                .all(|c| !protegidas.contains(&c.muestra))
        );
        // Excepciones ordenadas por impacto.
        assert!(
            propuesta
                .excepciones
                .windows(2)
                .all(|w| w[0].impacto >= w[1].impacto)
        );
        // Reversibilidad exacta del sistema completo.
        let mut e = estado.clone();
        propuesta.aplicar(&mut e);
        assert_ne!(e, estado);
        propuesta.deshacer(&mut e);
        assert_eq!(e, estado);
        // Determinismo: misma entrada, misma propuesta.
        let otra = proponer_todo(
            &referencia,
            &material,
            Destino::Vertical,
            &Pesos::default(),
            &estado,
        )
        .unwrap();
        assert_eq!(propuesta, otra);
    }

    #[test]
    fn dpm_y_escala_10x() {
        let medir = |escala: u64| {
            let (r, m) = sintetico(escala);
            proponer_todo(
                &r,
                &m,
                Destino::Horizontal,
                &Pesos::default(),
                &Estado::default(),
            )
            .unwrap()
        };
        let base = medir(1);
        let diez = medir(10);
        // El DPM asistido no crece con la escala (gate 1,5× de §4.4) y es
        // muy inferior al modelo manual en ambas escalas.
        assert!(
            diez.dpm.dpm <= base.dpm.dpm * 1.5,
            "{} vs {}",
            diez.dpm.dpm,
            base.dpm.dpm
        );
        assert!(base.dpm.dpm < base.dpm_manual_modelo.dpm / 2.0);
        assert!(diez.dpm.dpm < diez.dpm_manual_modelo.dpm / 2.0);
        // Transiciones DP ~lineales: 10× material, <15× transiciones.
        let ratio =
            diez.geodesica.datos.transiciones as f64 / base.geodesica.datos.transiciones as f64;
        assert!(ratio < 15.0, "ratio transiciones {ratio}");
    }
}

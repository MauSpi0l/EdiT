//! Controles nativos Luma/DOUNO sin JSON manual.
//!
//! EDL, generación de audio, relieve web y paleta ya tenían motor
//! y fila en el catálogo del panel, pero solo se alcanzaban por
//! CLI con JSON escrito a mano (`edl-request`, `gen-audio
//! PEDIDO_JSON`, `web-relieve HTML_PANEL_JSON`, `paleta`). Esto es
//! la capa de controles tipada que pinta la GUI nativa
//! (`desktop_sequence::controles` y la vista nodal):
//!
//! - Cada control es estado tipado con cotas nombradas y
//!   descriptores de campo (etiqueta, tipo, rango, ayuda) para
//!   pintar deslizadores/selectores sin que la persona vea JSON,
//!   clases ni backend.
//! - El menú de controles tiene ≤5 grupos en lenguaje de editor:
//!   Montaje · Sonido · Relieve y 3D · Efectos · Buscar. Luma y
//!   DOUNO comparten controles y motor; DOUNO revela además los
//!   campos expertos de cada control.
//! - Aplicar entra al journal como una edición deshacible
//!   (EDL, relieve, splats) o genera el archivo declarado (audio);
//!   la vista previa del EDL muestra el informe de fidelidad antes
//!   de tocar el montaje.
//! - Perspectiva plana (PlanarWarp nodal) y plugin WASM aislado
//!   viven aquí como controles: la homografía se construye desde
//!   deslizadores y el plugin se aplica con fuel acotado sobre los
//!   píxeles, determinista y sin acceso al host.

use super::*;
use douno_session::busqueda::{ContextoBusqueda, Espacio, Nivel};

/// Grupos del menú de controles (≤5, lenguaje de editor).
pub const GRUPOS_MENU: [&str; 5] = ["Montaje", "Sonido", "Relieve y 3D", "Efectos", "Buscar"];

/// Tipo de campo que pinta la GUI nativa.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TipoCampo {
    Texto,
    TextoLargo,
    Archivo,
    Interruptor,
    Deslizador { min: f64, max: f64 },
    Selector(&'static [&'static str]),
}

/// Descriptor de un campo del control, sin jerga de backend.
#[derive(Clone, Copy, Debug)]
pub struct CampoControl {
    pub id: &'static str,
    pub etiqueta: &'static str,
    pub tipo: TipoCampo,
    pub ayuda: &'static str,
    /// Solo DOUNO lo muestra; Luma usa el valor por defecto.
    pub experto: bool,
}

const fn campo(
    id: &'static str,
    etiqueta: &'static str,
    tipo: TipoCampo,
    ayuda: &'static str,
) -> CampoControl {
    CampoControl {
        id,
        etiqueta,
        tipo,
        ayuda,
        experto: false,
    }
}
const fn campo_experto(
    id: &'static str,
    etiqueta: &'static str,
    tipo: TipoCampo,
    ayuda: &'static str,
) -> CampoControl {
    CampoControl {
        experto: true,
        ..campo(id, etiqueta, tipo, ayuda)
    }
}

// ------------------------------------------------------------ EDL

/// Control «Importar montaje EDL»: archivo, punto de entrada y
/// tasa; el informe de fidelidad se ve antes de aplicar.
#[derive(Clone, Debug)]
pub struct ControlEdl {
    pub archivo: String,
    pub en_cuadro: i64,
    pub fps_num: u32,
    pub fps_den: u32,
    pub aceptar_perdidas: bool,
}

impl Default for ControlEdl {
    fn default() -> Self {
        Self {
            archivo: String::new(),
            en_cuadro: 0,
            fps_num: 30,
            fps_den: 1,
            aceptar_perdidas: false,
        }
    }
}

/// Vista previa del EDL lista para enseñar: qué entra, qué no y
/// el impacto; nada aplicado todavía.
#[derive(Clone, Debug, Serialize)]
pub struct VistaEdl {
    pub titulo: Option<String>,
    pub eventos: usize,
    pub operaciones: usize,
    pub sin_perdida: bool,
    pub informe: Vec<edl_import::NotaEdl>,
    pub impacto: commands::Impact,
    #[serde(skip)]
    pub solicitud: commands::Request,
}

impl ControlEdl {
    pub fn campos() -> &'static [CampoControl] {
        static CAMPOS: &[CampoControl] = &[
            campo(
                "archivo",
                "Archivo EDL",
                TipoCampo::Archivo,
                "Lista de decisiones CMX 3600 de otro editor",
            ),
            campo(
                "en_cuadro",
                "Entra en el cuadro",
                TipoCampo::Deslizador {
                    min: 0.0,
                    max: 54000.0,
                },
                "Punto del montaje donde se insertan los cortes",
            ),
            campo_experto(
                "fps",
                "Cuadros por segundo",
                TipoCampo::Selector(&["24", "25", "30", "50", "60", "24000/1001", "30000/1001"]),
                "Tasa a la que se leyó el EDL; debe casar con la secuencia",
            ),
            campo(
                "aceptar_perdidas",
                "Acepto lo que no entra",
                TipoCampo::Interruptor,
                "Solo tras ver el informe: wipe, key y efectos quedan como corte nombrado",
            ),
        ];
        CAMPOS
    }

    pub fn validar(&self) -> Result<()> {
        if self.archivo.trim().is_empty() {
            return Err(err("elige primero el archivo EDL"));
        }
        if self.en_cuadro < 0 || self.fps_num == 0 || self.fps_den == 0 {
            return Err(err("EDL: punto de entrada o tasa fuera de cotas"));
        }
        Ok(())
    }

    /// Prepara la importación contra el journal real y devuelve el
    /// informe; no aplica nada.
    pub fn preparar(&self, journal: &Path) -> Result<VistaEdl> {
        self.validar()?;
        let vista = commands::view(journal)?;
        let fps = douno_core::Rational {
            num: self.fps_num,
            den: self.fps_den,
        };
        let imp = edl_import::leer(
            &vista,
            Path::new(&self.archivo),
            fps,
            self.en_cuadro,
            self.aceptar_perdidas,
        )?;
        let solicitud = commands::Request {
            expected_revision: vista.status.revision,
            request_id: format!("edl:{}", key(&(vista.status.revision, &imp.accion))?),
            change: imp.accion.clone(),
        };
        let impacto = commands::preview_impact(journal, &solicitud)?;
        let sin_perdida = imp.es_sin_perdida();
        Ok(VistaEdl {
            titulo: imp.titulo,
            eventos: imp.eventos,
            operaciones: imp.operaciones,
            sin_perdida,
            informe: imp.informe,
            impacto,
            solicitud,
        })
    }

    /// Aplica la vista aprobada: una sola edición deshacible.
    pub fn aplicar(journal: &Path, vista: VistaEdl) -> Result<commands::Receipt> {
        commands::preview(journal, &vista.solicitud)?;
        commands::commit(journal, vista.solicitud)
    }
}

// ------------------------------------------------------------ gen-audio

/// Dominio del control de sonido generado.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DominioSonido {
    BandaSonora,
    Voz,
    Foley,
}

/// Control «Sonido generado»: banda sonora por escenas, voz en
/// español o Foley, con semilla fija (mismo control, mismo audio).
#[derive(Clone, Debug)]
pub struct ControlGenAudio {
    pub dominio: DominioSonido,
    // Banda sonora: una fila por escena (duración s, intensidad 0..1).
    pub escenas: Vec<(f32, f32)>,
    pub tempo_bpm: f32,
    pub modo: String,
    pub semilla: u64,
    // Voz (catálogo abierto: cualquier id, sin rechazar tipos).
    pub texto: String,
    /// Voz del catálogo mexicano (57) o id libre: no se rechaza.
    pub voz_id: String,
    pub emocion: String,
    pub velocidad: f32,
    pub semitonos: f32,
    /// Peso de R/rr mexicana pesada (defecto 2 = rɾ).
    pub peso_rr: f64,
    /// Modismos mexas con prosodia propia (defecto sí).
    pub modismos_mex: bool,
    // Foley.
    pub efecto: String,
    pub superficie: String,
    pub cantidad: usize,
    pub duracion_s: f32,
    pub intensidad: f32,
}

impl Default for ControlGenAudio {
    fn default() -> Self {
        Self {
            dominio: DominioSonido::BandaSonora,
            escenas: vec![(8.0, 0.4), (8.0, 0.8)],
            tempo_bpm: 96.0,
            modo: "menor".into(),
            semilla: 1,
            texto: String::new(),
            voz_id: "luma-citlali".into(),
            emocion: "neutra".into(),
            velocidad: 1.0,
            semitonos: 0.0,
            peso_rr: 2.0,
            modismos_mex: true,
            efecto: "pasos".into(),
            superficie: "grava".into(),
            cantidad: 8,
            duracion_s: 10.0,
            intensidad: 0.6,
        }
    }
}

impl ControlGenAudio {
    pub fn campos() -> &'static [CampoControl] {
        static CAMPOS: &[CampoControl] = &[
            campo(
                "dominio",
                "Qué generar",
                TipoCampo::Selector(&["Banda sonora", "Voz en español", "Foley"]),
                "Banda sonora que sigue tus escenas, narración o sonidos de ambiente",
            ),
            campo(
                "escenas",
                "Escenas (duración e intensidad)",
                TipoCampo::Texto,
                "Una fila por escena; si cambia una duración, los compases se reorganizan",
            ),
            campo(
                "tempo",
                "Tempo",
                TipoCampo::Deslizador {
                    min: 40.0,
                    max: 200.0,
                },
                "Pulsos por minuto de la banda sonora",
            ),
            campo_experto(
                "modo",
                "Modo musical",
                TipoCampo::Selector(&["menor", "mayor", "dorico", "mixolidio"]),
                "Color armónico de la composición",
            ),
            campo(
                "texto",
                "Texto de la narración",
                TipoCampo::TextoLargo,
                "Lo que dice EdiT Voice, en español mexicano",
            ),
            campo(
                "voz_id",
                "Voz (catálogo mexicano)",
                TipoCampo::Texto,
                "57 voces: luma-citlali, luma-xochitl, douno-rodrigo, douno-cuauhtemoc, luma-clara… o cualquier id libre, sin rechazos",
            ),
            campo(
                "emocion",
                "Emoción de la voz (centrada)",
                TipoCampo::Selector(&[
                    "neutra",
                    "alegria",
                    "tristeza",
                    "confianza",
                    "congruencia",
                    "dramatica",
                    "epica",
                    "suspenso",
                    "ternura",
                    "intima",
                    "energia",
                    "enojo",
                    "miedo",
                    "asombro",
                    "calma",
                    "solemne",
                ]),
                "Modo centrado: la identidad de la voz manda, no depende de una voz general",
            ),
            campo_experto(
                "peso_rr",
                "Peso de la R/rr mexicana",
                TipoCampo::Deslizador { min: 0.0, max: 4.0 },
                "2 = rɾ pesada y poderosa (perro/corre se siente); 0 simple, 1 r, 3 muy pesada",
            ),
            campo(
                "modismos_mex",
                "Modismos mexas",
                TipoCampo::Interruptor,
                "Qué onda, órale, ándale, ahorita, tantito… con prosodia fresca propia",
            ),
            campo_experto(
                "velocidad",
                "Velocidad de la voz",
                TipoCampo::Deslizador { min: 0.5, max: 2.0 },
                "1 es natural",
            ),
            campo_experto(
                "semitonos",
                "Semitonos de la voz",
                TipoCampo::Deslizador {
                    min: -12.0,
                    max: 12.0,
                },
                "0 es el tono propio de la voz elegida",
            ),
            campo(
                "efecto",
                "Efecto Foley",
                TipoCampo::Selector(&["pasos", "impacto", "viento", "lluvia"]),
                "Sonido procedural con semilla fija",
            ),
            campo(
                "superficie",
                "Superficie de los pasos",
                TipoCampo::Selector(&["madera", "concreto", "grava", "tierra"]),
                "Dónde pisa",
            ),
            campo_experto(
                "semilla",
                "Semilla",
                TipoCampo::Deslizador {
                    min: 0.0,
                    max: 9999.0,
                },
                "Misma semilla, mismo audio bit a bit",
            ),
        ];
        CAMPOS
    }

    /// Pedido tipado del motor desde el estado del control.
    pub fn pedido(&self) -> Result<superficie_gen_audio::PedidoGenAudio> {
        use superficie_gen_audio::{EfectoFoley, PedidoGenAudio, SuperficieFoley};
        Ok(match self.dominio {
            DominioSonido::BandaSonora => {
                if self.escenas.is_empty() || self.escenas.len() > 512 {
                    return Err(err("banda sonora: hacen falta 1–512 escenas"));
                }
                if !self.tempo_bpm.is_finite() || !(40.0..=200.0).contains(&self.tempo_bpm) {
                    return Err(err("banda sonora: tempo fuera de 40–200 BPM"));
                }
                PedidoGenAudio::BandaSonora {
                    escenas: self
                        .escenas
                        .iter()
                        .map(
                            |&(duracion_s, intensidad)| douno_gen_audio::musical::Escena {
                                duracion_s,
                                intensidad,
                            },
                        )
                        .collect(),
                    parametros: douno_gen_audio::musical::ParametrosMusica {
                        semilla: self.semilla,
                        bpm: self.tempo_bpm,
                        modo: superficie_gen_audio::modo_por_nombre(&self.modo)?,
                        ..Default::default()
                    },
                }
            }
            DominioSonido::Voz => {
                let mut controles = superficie_gen_audio::controles_por_emocion(&self.emocion)?;
                if !self.velocidad.is_finite() || !(0.5..=2.0).contains(&self.velocidad) {
                    return Err(err("EdiT Voice: velocidad fuera de 0,5–2"));
                }
                if !self.semitonos.is_finite() || !(-12.0..=12.0).contains(&self.semitonos) {
                    return Err(err("EdiT Voice: semitonos fuera de -12–12"));
                }
                controles.velocidad = self.velocidad;
                if !self.peso_rr.is_finite() || !(0.0..=8.0).contains(&self.peso_rr) {
                    return Err(err("EdiT Voice: peso_rr fuera de 0–8"));
                }
                PedidoGenAudio::Voz {
                    texto: self.texto.clone(),
                    controles,
                    semilla: self.semilla,
                    neuronal: true,
                    // La emoción del control viaja libre en el
                    // perfil abierto (sin rechazar tipos de voz).
                    perfil: Some(serde_json::json!({
                        "catalogo_id": if self.voz_id.trim().is_empty() {
                            "luma-citlali"
                        } else {
                            self.voz_id.trim()
                        },
                        "velocidad": self.velocidad,
                        "semitonos": self.semitonos,
                        "emocion": self.emocion,
                        "peso_rr": self.peso_rr,
                        "modismos_mex": self.modismos_mex,
                    })),
                }
            }
            DominioSonido::Foley => {
                let efecto = match self.efecto.as_str() {
                    "pasos" => EfectoFoley::Pasos {
                        superficie: match self.superficie.as_str() {
                            "madera" => SuperficieFoley::Madera,
                            "concreto" => SuperficieFoley::Concreto,
                            "grava" => SuperficieFoley::Grava,
                            "tierra" => SuperficieFoley::Tierra,
                            otro => return Err(err(format!("superficie desconocida: {otro}"))),
                        },
                        cantidad: self.cantidad,
                        pasos_por_minuto: 100.0,
                    },
                    "impacto" => EfectoFoley::Impacto {
                        masa: self.intensidad,
                    },
                    "viento" => EfectoFoley::Viento {
                        duracion_s: self.duracion_s,
                        fuerza: self.intensidad,
                    },
                    "lluvia" => EfectoFoley::Lluvia {
                        duracion_s: self.duracion_s,
                        intensidad: self.intensidad,
                    },
                    otro => return Err(err(format!("efecto Foley desconocido: {otro}"))),
                };
                PedidoGenAudio::Foley {
                    efecto,
                    semilla: self.semilla,
                }
            }
        })
    }

    /// Genera el WAV nuevo (nunca sobrescribe) y devuelve el recibo.
    pub fn generar(&self, destino: &Path) -> Result<superficie_gen_audio::ReciboGenAudio> {
        superficie_gen_audio::generar(&self.pedido()?, destino)
    }
}

// ------------------------------------------------------------ relieve web

/// Plantilla inicial del relieve: la persona edita texto y
/// colores, no escribe la estructura.
pub const PLANTILLA_RELIEVE: &str = r##"<div data-composition-id="relieve" data-width="640" data-height="640" data-fps="30" data-duration="2"><div style="position:absolute;left:120px;top:200px;width:400px;height:240px;background:#cc3311;"></div><div style="position:absolute;left:220px;top:120px;width:200px;height:200px;background:#ffcc33;"></div></div>"##;

/// Control «Relieve desde composición web»: captura un cuadro de
/// la composición declarativa y lo convierte en relieve 3D
/// editable que entra al montaje deshacible.
#[derive(Clone, Debug)]
pub struct ControlRelieveWeb {
    pub html: String,
    pub ancho: u32,
    pub alto: u32,
    pub fps: u32,
    pub duracion_s: f64,
    pub cuadro: u64,
    pub inicio: u64,
    pub duracion_cuadros: u64,
}

impl Default for ControlRelieveWeb {
    fn default() -> Self {
        Self {
            html: PLANTILLA_RELIEVE.into(),
            ancho: 640,
            alto: 640,
            fps: 30,
            duracion_s: 2.0,
            cuadro: 0,
            inicio: 0,
            duracion_cuadros: 60,
        }
    }
}

impl ControlRelieveWeb {
    pub fn campos() -> &'static [CampoControl] {
        static CAMPOS: &[CampoControl] = &[
            campo(
                "html",
                "Composición",
                TipoCampo::TextoLargo,
                "Elementos declarativos con inicio y duración; sin scripts ni recursos externos",
            ),
            campo(
                "cuadro",
                "Cuadro capturado",
                TipoCampo::Deslizador {
                    min: 0.0,
                    max: 3600.0,
                },
                "El instante que se convierte en relieve",
            ),
            campo(
                "inicio",
                "Entra en el cuadro",
                TipoCampo::Deslizador {
                    min: 0.0,
                    max: 54000.0,
                },
                "Dónde se coloca el relieve en el montaje",
            ),
            campo(
                "duracion",
                "Duración en cuadros",
                TipoCampo::Deslizador {
                    min: 1.0,
                    max: 3600.0,
                },
                "Cuánto dura la pieza de relieve",
            ),
            campo_experto(
                "tamano",
                "Tamaño de la composición",
                TipoCampo::Texto,
                "Ancho, alto y cuadros por segundo de la página declarativa",
            ),
        ];
        CAMPOS
    }

    pub fn composicion(&self) -> panel::ComposicionHtmlPanel {
        panel::ComposicionHtmlPanel {
            start: self.inicio,
            html: self.html.clone(),
            ancho: self.ancho,
            alto: self.alto,
            fps: self.fps,
            duracion_s: self.duracion_s,
        }
    }

    /// Operación del journal (escena 3D de relieve), deshacible.
    pub fn operacion(&self, id: &str) -> Result<commands::Edit> {
        let pieza =
            web_relieve::desde_html(&self.composicion(), self.cuadro, self.duracion_cuadros)?;
        panel3d::op_escena3d(id, &pieza)
    }
}

// ------------------------------------------------------------ splats

/// Control «Gaussian Splatting desde foto»: foto reducida,
/// detalle de la rejilla y órbita de cámara.
#[derive(Clone, Debug)]
pub struct ControlSplats {
    pub pieza: superficie_splats::PiezaSplats,
}

impl ControlSplats {
    pub fn campos() -> &'static [CampoControl] {
        static CAMPOS: &[CampoControl] = &[
            campo(
                "foto",
                "Foto",
                TipoCampo::Archivo,
                "La silueta y la profundidad se estiman sin IA; el dorso no se inventa",
            ),
            campo(
                "paso",
                "Detalle",
                TipoCampo::Deslizador {
                    min: 1.0,
                    max: 16.0,
                },
                "Paso de la rejilla de splats: menor, más splats",
            ),
            campo(
                "orbita",
                "Órbita",
                TipoCampo::Deslizador {
                    min: -60.0,
                    max: 60.0,
                },
                "Giro horizontal de la cámara en grados",
            ),
            campo(
                "inclinacion",
                "Inclinación",
                TipoCampo::Deslizador {
                    min: -45.0,
                    max: 45.0,
                },
                "Giro vertical de la cámara en grados",
            ),
            campo_experto(
                "distancia",
                "Distancia de cámara",
                TipoCampo::Deslizador {
                    min: 1200.0,
                    max: 4000.0,
                },
                "Milésimas de escena",
            ),
            campo(
                "orbita_final",
                "Órbita final",
                TipoCampo::Deslizador {
                    min: -60.0,
                    max: 60.0,
                },
                "La cámara interpola del encuadre inicial al final durante la pieza",
            ),
            campo(
                "inclinacion_final",
                "Inclinación final",
                TipoCampo::Deslizador {
                    min: -45.0,
                    max: 45.0,
                },
                "Giro vertical final de la cámara en grados",
            ),
            campo(
                "opacidad",
                "Opacidad",
                TipoCampo::Deslizador {
                    min: 0.0,
                    max: 1000.0,
                },
                "Milésimas",
            ),
        ];
        CAMPOS
    }

    pub fn operacion(&self, id: &str) -> Result<commands::Edit> {
        superficie_splats::op_splats(id, &self.pieza)
    }
}

// ------------------------------------------------------------ paleta

/// A qué control lleva elegir un resultado de la paleta.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DestinoControl {
    Edl,
    GenAudio,
    Voz,
    RelieveWeb,
    Splats,
    PerspectivaPlana,
    PluginWasm,
    /// Panel experto existente (clase del catálogo).
    Panel(String),
    /// Operación de sesión (deshacer, etc.).
    Sesion(String),
}

/// Control «Buscar»: paleta universal accionable de Luma/DOUNO.
#[derive(Clone, Debug)]
pub struct ControlPaleta {
    pub consulta: String,
    pub espacio: Espacio,
    pub nivel_maximo: Nivel,
}

impl Default for ControlPaleta {
    fn default() -> Self {
        Self {
            consulta: String::new(),
            espacio: Espacio::Luma,
            nivel_maximo: Nivel::Profesional,
        }
    }
}

impl ControlPaleta {
    pub fn campos() -> &'static [CampoControl] {
        static CAMPOS: &[CampoControl] = &[
            campo(
                "consulta",
                "Buscar una operación",
                TipoCampo::Texto,
                "Por nombre o sinónimo de editor: voz, música, edl, splats…",
            ),
            campo(
                "espacio",
                "Espacio",
                TipoCampo::Selector(&["Luma", "DOUNO"]),
                "Luma sugiere lo esencial; DOUNO revela lo experto. Buscar revela todo, nombrado",
            ),
        ];
        CAMPOS
    }

    pub fn buscar(
        &self,
        journal: Option<&Path>,
        limite: usize,
    ) -> Result<Vec<paleta::ResultadoPaleta>> {
        let contexto = match journal {
            Some(j) => {
                let vista = commands::view(j)?;
                paleta::contexto_desde_vista(&vista, self.espacio, self.nivel_maximo, false)
            }
            None => ContextoBusqueda {
                espacio: self.espacio,
                nivel_maximo_visible: self.nivel_maximo,
                hay_seleccion: false,
                deshacer: 0,
                rehacer: 0,
            },
        };
        paleta::buscar_paleta(&self.consulta, &contexto, limite)
    }

    /// Destino del control al elegir un resultado: los controles
    /// nativos de este paquete se abren aquí; el resto va a su
    /// panel o a la sesión, nunca a un JSON.
    pub fn destino(id: &str) -> DestinoControl {
        match id {
            "importar_edl" | "panel_intercambio_timeline" => DestinoControl::Edl,
            "panel_gen_audio" => DestinoControl::GenAudio,
            "panel_edit_voice" => DestinoControl::Voz,
            "panel_web_relieve" => DestinoControl::RelieveWeb,
            "panel_splats" => DestinoControl::Splats,
            "panel_planar_warp" => DestinoControl::PerspectivaPlana,
            "panel_plugin_wasm" => DestinoControl::PluginWasm,
            otro => match otro.strip_prefix("panel_") {
                Some(clase) => DestinoControl::Panel(clase.into()),
                None => DestinoControl::Sesion(otro.into()),
            },
        }
    }
}

// ------------------------------------------------------------ perspectiva plana

/// Control «Perspectiva plana» del nodo PlanarWarp: deslizadores
/// de inclinación, escala y giro construyen la homografía
/// destino→origen que consume el grafo nodal. También recibe los
/// enlaces del grafo creativo (`PerspectivaPlanaX/Y`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlPerspectivaPlana {
    /// Inclinación horizontal -1..=1 (perspectiva en X).
    pub inclinacion_x: f64,
    /// Inclinación vertical -1..=1 (perspectiva en Y).
    pub inclinacion_y: f64,
    /// Escala 0,25..=4.
    pub escala: f64,
    /// Giro en grados -180..=180.
    pub giro_grados: f64,
}

impl Default for ControlPerspectivaPlana {
    fn default() -> Self {
        Self {
            inclinacion_x: 0.0,
            inclinacion_y: 0.0,
            escala: 1.0,
            giro_grados: 0.0,
        }
    }
}

impl ControlPerspectivaPlana {
    pub fn campos() -> &'static [CampoControl] {
        static CAMPOS: &[CampoControl] = &[
            campo(
                "inclinacion_x",
                "Inclinación horizontal",
                TipoCampo::Deslizador {
                    min: -1.0,
                    max: 1.0,
                },
                "Perspectiva como si el plano girara sobre su eje vertical",
            ),
            campo(
                "inclinacion_y",
                "Inclinación vertical",
                TipoCampo::Deslizador {
                    min: -1.0,
                    max: 1.0,
                },
                "Perspectiva como si el plano girara sobre su eje horizontal",
            ),
            campo(
                "escala",
                "Escala",
                TipoCampo::Deslizador {
                    min: 0.25,
                    max: 4.0,
                },
                "Tamaño del plano",
            ),
            campo_experto(
                "giro",
                "Giro",
                TipoCampo::Deslizador {
                    min: -180.0,
                    max: 180.0,
                },
                "Rotación en grados",
            ),
        ];
        CAMPOS
    }

    pub fn validar(&self) -> Result<()> {
        let ok = self.inclinacion_x.is_finite()
            && (-1.0..=1.0).contains(&self.inclinacion_x)
            && self.inclinacion_y.is_finite()
            && (-1.0..=1.0).contains(&self.inclinacion_y)
            && self.escala.is_finite()
            && (0.25..=4.0).contains(&self.escala)
            && self.giro_grados.is_finite()
            && (-180.0..=180.0).contains(&self.giro_grados);
        if ok {
            Ok(())
        } else {
            Err(err(
                "perspectiva plana: inclinación, escala o giro fuera de cotas",
            ))
        }
    }

    /// Homografía destino→origen en coordenadas normalizadas
    /// (centro 0,5): inversa de escala·giro con término de
    /// perspectiva; identidad cuando el control está neutro.
    pub fn homografia(&self) -> Result<[[f64; 3]; 3]> {
        self.validar()?;
        let (sen, cos) = self.giro_grados.to_radians().sin_cos();
        let s = 1.0 / self.escala;
        // Inversa de R·escala alrededor del centro, con perspectiva
        // lineal en el denominador: w = 1 + px·(x-0,5) + py·(y-0,5).
        let px = self.inclinacion_x * 0.9;
        let py = self.inclinacion_y * 0.9;
        let a = s * cos;
        let b = s * sen;
        let c = -s * sen;
        let d = s * cos;
        Ok([
            [a, b, 0.5 - 0.5 * (a + b)],
            [c, d, 0.5 - 0.5 * (c + d)],
            [px, py, 1.0 - 0.5 * (px + py)],
        ])
    }

    /// Desde los parámetros enlazados del grafo creativo: el nodo
    /// que dirige la perspectiva mueve este control, tipado -1..1.
    pub fn desde_parametros(p: &grafo_web3d::ParametrosReales) -> Self {
        Self {
            inclinacion_x: p.perspectiva_plana_x.unwrap_or(0.0).clamp(-1.0, 1.0),
            inclinacion_y: p.perspectiva_plana_y.unwrap_or(0.0).clamp(-1.0, 1.0),
            ..Default::default()
        }
    }
}

// ------------------------------------------------------------ plugin WASM

/// Fuel por byte del plugin: presupuesto determinista acotado.
pub const FUEL_POR_BYTE: u64 = 64;
/// Techo absoluto de fuel por aplicación.
pub const FUEL_MAXIMO: u64 = 64_000_000;

/// Control «Efecto plugin aislado»: módulo WASM sin imports
/// (sin acceso al host), memoria acotada y fuel por instrucción.
/// Consumidor de producción: la vista nodal aplica el plugin
/// sobre los píxeles del cuadro y `operacion` lo journala en su
/// tramo para revisión y entrega; si hay trap, el cuadro queda
/// intacto y el motivo se nombra.
#[derive(Clone, Debug)]
pub struct ControlPluginWasm {
    pub archivo: String,
    pub activo: bool,
    /// Tramo del montaje donde el efecto entra al journal.
    pub inicio: u64,
    pub fin: u64,
}

impl Default for ControlPluginWasm {
    fn default() -> Self {
        Self {
            archivo: String::new(),
            activo: false,
            inicio: 0,
            fin: 60,
        }
    }
}

impl ControlPluginWasm {
    pub fn campos() -> &'static [CampoControl] {
        static CAMPOS: &[CampoControl] = &[
            campo(
                "archivo",
                "Archivo del efecto",
                TipoCampo::Archivo,
                "Módulo aislado: sin acceso a tus archivos ni a la red",
            ),
            campo(
                "inicio",
                "Cuadro inicial",
                TipoCampo::Deslizador {
                    min: 0.0,
                    max: 3600.0,
                },
                "Primer cuadro del montaje con el efecto",
            ),
            campo(
                "fin",
                "Cuadro final",
                TipoCampo::Deslizador {
                    min: 1.0,
                    max: 3600.0,
                },
                "Cuadro donde el efecto termina (excluido)",
            ),
            campo(
                "activo",
                "Aplicar a la vista",
                TipoCampo::Interruptor,
                "Se aplica sobre el cuadro; si el efecto falla, el cuadro queda intacto",
            ),
        ];
        CAMPOS
    }

    /// Carga y valida el módulo del control (o el ejemplo inversor
    /// si no se eligió archivo, declarado como tal).
    pub fn cargar(&self) -> Result<(douno_estabilidad::wasm_plugin::PluginWasm, String)> {
        let (bytes, nombre) = if self.archivo.trim().is_empty() {
            (
                douno_estabilidad::wasm_plugin::modulo_inversor_ejemplo(),
                "ejemplo inversor incluido".to_string(),
            )
        } else {
            let bytes = fs::read(&self.archivo)
                .map_err(|e| err(format!("plugin: no se lee {}: {e}", self.archivo)))?;
            (bytes, self.archivo.clone())
        };
        let plugin = douno_estabilidad::wasm_plugin::PluginWasm::cargar(&bytes)
            .map_err(|e| err(e.to_string()))?;
        Ok((plugin, nombre))
    }

    /// Pieza journalable del control: el módulo elegido (o el
    /// ejemplo inversor declarado) en su tramo del montaje.
    pub fn pieza(&self) -> Result<crate::plugin_wasm_journal::PiezaPluginWasm> {
        let (bytes, nombre) = if self.archivo.trim().is_empty() {
            (
                douno_estabilidad::wasm_plugin::modulo_inversor_ejemplo(),
                "ejemplo inversor incluido".to_string(),
            )
        } else {
            let bytes = fs::read(&self.archivo)
                .map_err(|e| err(format!("plugin: no se lee {}: {e}", self.archivo)))?;
            let nombre = std::path::Path::new(&self.archivo)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| self.archivo.clone());
            (bytes, nombre)
        };
        let pieza = crate::plugin_wasm_journal::PiezaPluginWasm::desde_bytes(
            &nombre,
            self.inicio,
            self.fin,
            &bytes,
        );
        crate::plugin_wasm_journal::validar_pieza(&pieza)?;
        Ok(pieza)
    }

    /// Operación del journal (clase plugin_wasm), deshacible.
    pub fn operacion(&self, id: &str) -> Result<commands::Edit> {
        crate::plugin_wasm_journal::op_plugin_wasm(id, &self.pieza()?)
    }
}

/// Aplica el plugin a píxeles RGB/RGBA empaquetados con fuel
/// acotado y determinista. En trap o fuel agotado devuelve el
/// error nombrado y `pixeles` queda intacto.
pub fn aplicar_plugin_a_pixeles(
    plugin: &douno_estabilidad::wasm_plugin::PluginWasm,
    pixeles: &mut [u8],
) -> Result<douno_estabilidad::wasm_plugin::InformeWasm> {
    if pixeles.is_empty() {
        return Err(err("plugin: sin píxeles que procesar"));
    }
    let fuel = (pixeles.len() as u64)
        .saturating_mul(FUEL_POR_BYTE)
        .min(FUEL_MAXIMO);
    plugin
        .procesar(pixeles, fuel)
        .map_err(|e| err(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_cinco_grupos_y_campos_sin_json_ni_backend() {
        assert_eq!(GRUPOS_MENU.len(), 5);
        let todos: Vec<&[CampoControl]> = vec![
            ControlEdl::campos(),
            ControlGenAudio::campos(),
            ControlRelieveWeb::campos(),
            ControlSplats::campos(),
            ControlPaleta::campos(),
            ControlPerspectivaPlana::campos(),
            ControlPluginWasm::campos(),
        ];
        for campos in todos {
            assert!(!campos.is_empty());
            for c in campos {
                let texto = format!("{} {}", c.etiqueta, c.ayuda).to_lowercase();
                for jerga in ["json", "backend", "journal", "sha256", "payload"] {
                    assert!(!texto.contains(jerga), "jerga {jerga} en {}", c.id);
                }
            }
        }
    }

    #[test]
    fn gen_audio_desde_control_es_determinista() {
        let control = ControlGenAudio::default();
        let pedido = control.pedido().unwrap();
        let (a, dominio, _) = superficie_gen_audio::renderizar(&pedido).unwrap();
        let (b, _, _) = superficie_gen_audio::renderizar(&control.pedido().unwrap()).unwrap();
        assert_eq!(a, b);
        assert_eq!(dominio, "banda_sonora");
        let voz = ControlGenAudio {
            dominio: DominioSonido::Voz,
            texto: "Qué onda, Rosa corre tras el perro".into(),
            ..Default::default()
        };
        // Superficie Audio mexicana por defecto: voz fresca
        // Citlali, R/rr pesada peso_rr=2 y modismos mexas.
        assert_eq!(voz.voz_id, "luma-citlali");
        assert_eq!(voz.peso_rr, 2.0);
        assert!(voz.modismos_mex);
        match voz.pedido().unwrap() {
            superficie_gen_audio::PedidoGenAudio::Voz { perfil, .. } => {
                let perfil = perfil.expect("perfil abierto");
                assert_eq!(perfil["catalogo_id"], serde_json::json!("luma-citlali"));
                assert_eq!(perfil["peso_rr"], serde_json::json!(2.0));
                assert_eq!(perfil["modismos_mex"], serde_json::json!(true));
            }
            otro => panic!("pedido de voz: {otro:?}"),
        }
        // Campos de voz en el control, sin jerga de backend.
        let ids: Vec<&str> = ControlGenAudio::campos().iter().map(|c| c.id).collect();
        for id in ["voz_id", "emocion", "peso_rr", "modismos_mex"] {
            assert!(ids.contains(&id), "campo {id} fuera del control");
        }
        let foley = ControlGenAudio {
            dominio: DominioSonido::Foley,
            ..Default::default()
        };
        assert!(superficie_gen_audio::renderizar(&foley.pedido().unwrap()).is_ok());
    }

    #[test]
    fn relieve_desde_control_entra_como_escena() {
        let control = ControlRelieveWeb::default();
        let op = control.operacion("relieve:1").unwrap();
        let commands::Edit::SetPrimitive { registro } = op else {
            panic!("op de relieve")
        };
        assert_eq!(registro.clase, "scene3d");
    }

    #[test]
    fn paleta_lleva_a_controles_nativos() {
        assert_eq!(ControlPaleta::destino("importar_edl"), DestinoControl::Edl);
        assert_eq!(
            ControlPaleta::destino("panel_gen_audio"),
            DestinoControl::GenAudio
        );
        assert_eq!(
            ControlPaleta::destino("panel_splats"),
            DestinoControl::Splats
        );
        assert_eq!(
            ControlPaleta::destino("panel_planar_warp"),
            DestinoControl::PerspectivaPlana
        );
        assert_eq!(
            ControlPaleta::destino("panel_plugin_wasm"),
            DestinoControl::PluginWasm
        );
        let control = ControlPaleta {
            consulta: "splats".into(),
            ..Default::default()
        };
        let r = control.buscar(None, 10).unwrap();
        assert!(
            r.iter().any(|x| x.resultado.operacion.id == "panel_splats"),
            "{:?}",
            r.iter()
                .map(|x| &x.resultado.operacion.id)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn perspectiva_identidad_e_inclinacion() {
        let neutro = ControlPerspectivaPlana::default().homografia().unwrap();
        assert_eq!(neutro, [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
        let inclinado = ControlPerspectivaPlana {
            inclinacion_x: 0.5,
            ..Default::default()
        }
        .homografia()
        .unwrap();
        assert!(inclinado[2][0] > 0.4);
        // El centro queda fijo bajo cualquier control.
        let c = ControlPerspectivaPlana {
            inclinacion_x: -0.8,
            inclinacion_y: 0.6,
            escala: 2.0,
            giro_grados: 30.0,
        }
        .homografia()
        .unwrap();
        let w = c[2][0] * 0.5 + c[2][1] * 0.5 + c[2][2];
        let x = (c[0][0] * 0.5 + c[0][1] * 0.5 + c[0][2]) / w;
        let y = (c[1][0] * 0.5 + c[1][1] * 0.5 + c[1][2]) / w;
        assert!((x - 0.5).abs() < 1e-12 && (y - 0.5).abs() < 1e-12);
        assert!(
            ControlPerspectivaPlana {
                inclinacion_x: 2.0,
                ..Default::default()
            }
            .homografia()
            .is_err()
        );
    }

    #[test]
    fn grafo_creativo_dirige_la_perspectiva_plana() {
        use douno_nucleos::grafo_creativo::{
            ClaveSenal, InterpolacionSenal, PistaSenal, grafo_canonico,
        };
        let pista = |nodo: &str, claves: Vec<(i64, f64)>| PistaSenal {
            nodo: nodo.into(),
            tasa_num: 30,
            tasa_den: 1,
            interpolacion: InterpolacionSenal::Lineal,
            claves: claves
                .into_iter()
                .map(|(ticks, valor)| ClaveSenal { ticks, valor })
                .collect(),
        };
        let pieza = grafo_web3d::PiezaGrafo {
            inicio: 0,
            fin: 60,
            tasa_num: 30,
            tasa_den: 1,
            grafo: grafo_canonico().persistir(),
            pistas: vec![
                pista("tracking_x", vec![(0, -0.8), (59, 0.8)]),
                pista("tracking_confianza", vec![(0, 1.0), (59, 1.0)]),
            ],
            enlaces: vec![grafo_web3d::EnlaceReal {
                nodo: "mascara_x".into(),
                destino: grafo_web3d::DestinoReal::PerspectivaPlanaX,
            }],
            capa: None,
        };
        grafo_web3d::validar_pieza(&pieza).unwrap();
        let inicio =
            ControlPerspectivaPlana::desde_parametros(&pieza.parametros_en_frame(0).unwrap());
        let fin =
            ControlPerspectivaPlana::desde_parametros(&pieza.parametros_en_frame(59).unwrap());
        assert!(inicio.inclinacion_x < -0.5, "{inicio:?}");
        assert!(fin.inclinacion_x > 0.5, "{fin:?}");
        assert_ne!(inicio.homografia().unwrap(), fin.homografia().unwrap());
    }

    #[test]
    fn plugin_wasm_aislado_determinista_y_con_trap_intacto() {
        let control = ControlPluginWasm::default();
        let (plugin, nombre) = control.cargar().unwrap();
        assert!(nombre.contains("ejemplo"));
        let mut pixeles = vec![10u8, 200, 30, 255];
        let informe = aplicar_plugin_a_pixeles(&plugin, &mut pixeles).unwrap();
        assert_eq!(pixeles, vec![245, 55, 225, 0], "inversor del ejemplo");
        assert!(informe.instrucciones > 0);
        // Determinista: repetir sobre la misma entrada da lo mismo.
        let mut otra = vec![10u8, 200, 30, 255];
        aplicar_plugin_a_pixeles(&plugin, &mut otra).unwrap();
        assert_eq!(pixeles, otra);
    }
}

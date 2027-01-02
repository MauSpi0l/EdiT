//! Quinto dominio creativo en la superficie: generación de audio.
//!
//! Los motores ya existían en `douno-gen-audio` (musical, síntesis,
//! EdiT Voice, Foley) pero ninguna superficie los alcanzaba: no se
//! podían pedir desde Luma/DOUNO ni entraban al montaje. Esto los
//! cablea sin duplicar mezcla, buses ni exportación (eso ya vive en
//! la ingeniería sonora existente):
//!
//! - Un pedido tipado por dominio, con semilla y parámetros
//!   versionados: mismo pedido ⇒ mismo audio, bit a bit.
//! - La salida es un WAV nuevo (nunca sobrescribe) listo para la
//!   vía existente de registro de material (`media-ingest`) y de
//!   ahí al journal como pista independiente y deshacible; el
//!   recibo dice el siguiente paso en lenguaje llano y declara qué
//!   es procedural y qué se abstiene.
//! - EdiT Voice (`edit_voice`/`au.voice`): backend Kokoro abierto
//!   (catálogo de 57 perfiles mexicanos —frescas Citlali/Xóchitl/
//!   Rodrigo/Cuauhtémoc incluidas— o cualquier id/mezcla/emoción/
//!   acento/extra, sin rechazar tipos de voz; R/rr pesada
//!   `peso_rr=2` por defecto, modismos mexas y emociones
//!   centradas). Con el modelo
//!   Apache-2.0 instalado suena Kokoro; sin modelo, fallback por
//!   formantes declarado en el recibo, nunca otra voz en silencio.
//! - Presupuesto acotado: duración y texto con límites nombrados;
//!   fuera de cotas se abstiene, no recorta en silencio.

use super::*;
use douno_gen_audio::foley::{self, Superficie};
use douno_gen_audio::musical::{self, Escena, Modo, ParametrosMusica};
use douno_gen_audio::sintesis::Instrumento;
use douno_gen_audio::kokoro::{self, ReciboVoz};
use douno_gen_audio::voz::{ControlesVoz, Emocion};
use douno_gen_audio::{ESQUEMA_GENERACION, SR, normalizar_pico, rms};

/// Duración máxima de una generación (el mismo techo de 30 min que
/// la ingesta de audio del journal).
pub const MAX_SEGUNDOS: f32 = 1800.0;
/// Texto máximo para EdiT Voice en un pedido.
pub const MAX_TEXTO_CARACTERES: usize = 4000;

/// Pedido de generación tal como lo hace la superficie (Luma pide
/// banda sonora, ambiente y narración; DOUNO además síntesis y
/// Foley detallado: el espacio se declara en la paleta, el motor es
/// el mismo).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "dominio", rename_all = "snake_case", deny_unknown_fields)]
pub enum PedidoGenAudio {
    /// Banda sonora adaptada a las escenas del montaje: cambiar la
    /// duración de una escena reorganiza compases conservando
    /// tonalidad, tempo y motivo.
    BandaSonora {
        escenas: Vec<Escena>,
        #[serde(default)]
        parametros: ParametrosMusica,
    },
    /// Narración EdiT Voice / Kokoro abierto. `perfil` es el
    /// perfil de `au.voice` tal cual (catalogo_id de las 57
    /// voces o libre, mezcla, velocidad, semitonos, emoción
    /// centrada/intensidad, peso_rr, modismos_mex, pausas,
    /// acento, campos extra): ningún tipo de voz se rechaza.
    /// Sin `perfil`, los controles clásicos arman el perfil.
    /// `neuronal` se conserva por compatibilidad: hoy siempre
    /// va al backend Kokoro con fallback declarado sin modelo.
    Voz {
        texto: String,
        #[serde(default)]
        controles: ControlesVoz,
        #[serde(default)]
        semilla: u64,
        #[serde(default)]
        neuronal: bool,
        #[serde(default)]
        perfil: Option<serde_json::Value>,
    },
    /// Foley procedural: pasos, impacto, viento o lluvia.
    Foley {
        efecto: EfectoFoley,
        #[serde(default)]
        semilla: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "efecto", rename_all = "snake_case", deny_unknown_fields)]
pub enum EfectoFoley {
    Pasos {
        superficie: SuperficieFoley,
        cantidad: usize,
        pasos_por_minuto: f32,
    },
    Impacto {
        masa: f32,
    },
    Viento {
        duracion_s: f32,
        fuerza: f32,
    },
    Lluvia {
        duracion_s: f32,
        intensidad: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuperficieFoley {
    Madera,
    Concreto,
    Grava,
    Tierra,
}

impl From<SuperficieFoley> for Superficie {
    fn from(s: SuperficieFoley) -> Self {
        match s {
            SuperficieFoley::Madera => Superficie::Madera,
            SuperficieFoley::Concreto => Superficie::Concreto,
            SuperficieFoley::Grava => Superficie::Grava,
            SuperficieFoley::Tierra => Superficie::Tierra,
        }
    }
}

/// Recibo de la generación: qué se produjo, con qué semilla y
/// parámetros, y el siguiente paso para que entre al montaje.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ReciboGenAudio {
    pub dominio: &'static str,
    pub esquema: u32,
    pub archivo: String,
    pub muestras: u64,
    pub duracion_s: f64,
    pub rms: f32,
    pub pico: f32,
    /// Qué es exactamente lo generado y qué no promete.
    pub declaracion: String,
    pub siguiente_paso: String,
    /// Recibo de voz (backend Kokoro o fallback declarado);
    /// solo en pedidos `edit_voice`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voz: Option<ReciboVoz>,
}

fn validar_duracion(segundos: f32, que: &str) -> Result<()> {
    if !segundos.is_finite() || !(0.1..=MAX_SEGUNDOS).contains(&segundos) {
        return Err(err(format!(
            "{que}: duración {segundos} s fuera de cotas (0,1–{MAX_SEGUNDOS} s)"
        )));
    }
    Ok(())
}

/// Renderiza el pedido a muestras mono 48 kHz. Determinista.
pub fn renderizar(pedido: &PedidoGenAudio) -> Result<(Vec<f32>, &'static str, String)> {
    match pedido {
        PedidoGenAudio::BandaSonora {
            escenas,
            parametros,
        } => {
            if escenas.is_empty() || escenas.len() > 512 {
                return Err(err("banda sonora: hacen falta 1–512 escenas"));
            }
            let total_s: f32 = escenas.iter().map(|e| e.duracion_s).sum();
            validar_duracion(total_s, "banda sonora")?;
            if escenas
                .iter()
                .any(|e| !e.intensidad.is_finite() || !(0.0..=1.0).contains(&e.intensidad))
            {
                return Err(err("banda sonora: intensidad de escena fuera de 0–1"));
            }
            let comp = musical::componer(escenas, parametros);
            let total = comp.duracion_muestras as usize;
            if total == 0 || total > (MAX_SEGUNDOS * SR as f32) as usize {
                return Err(err("banda sonora: la composición queda fuera de cotas"));
            }
            // Instrumento por pista editable, en el orden de la
            // composición (armonía, bajo, melodía, pulso).
            let instrumentos = [
                Instrumento::Aditiva {
                    armonicos: 6,
                    caida: 0.55,
                },
                Instrumento::Cuerda {
                    amortiguacion: 0.996,
                },
                Instrumento::Fm {
                    indice: 2.4,
                    relacion: 1.0,
                },
                Instrumento::Sustractiva {
                    corte_hz: 2_400.0,
                    resonancia: 0.3,
                },
            ];
            let mut mezcla = vec![0.0f32; total];
            for (i, pista) in comp.pistas.iter().enumerate() {
                let instrumento = instrumentos[i % instrumentos.len()];
                let render = instrumento.render_pista(pista, parametros.semilla, total);
                for (m, v) in mezcla.iter_mut().zip(render) {
                    *m += v;
                }
            }
            normalizar_pico(&mut mezcla, 0.89);
            Ok((
                mezcla,
                "banda_sonora",
                format!(
                    "banda sonora procedural adaptada a {} escenas ({} compases), \
                     semilla {}; las pistas quedan editables en la composición",
                    escenas.len(),
                    comp.secciones.iter().map(|s| s.compases).sum::<u32>(),
                    parametros.semilla
                ),
            ))
        }
        PedidoGenAudio::Voz {
            texto,
            controles,
            semilla,
            neuronal: _,
            perfil,
        } => {
            if texto.trim().is_empty() || texto.chars().count() > MAX_TEXTO_CARACTERES {
                return Err(err(format!(
                    "EdiT Voice: texto de 1–{MAX_TEXTO_CARACTERES} caracteres"
                )));
            }
            let perfil = perfil_voz(texto, controles, perfil.as_ref());
            let (muestras, recibo) = kokoro::sintetizar(&perfil, texto, *semilla);
            validar_duracion(muestras.len() as f32 / SR as f32, "EdiT Voice")?;
            Ok((muestras, "edit_voice", recibo.declaracion))
        }
        PedidoGenAudio::Foley { efecto, semilla } => {
            let (muestras, que) = match efecto {
                EfectoFoley::Pasos {
                    superficie,
                    cantidad,
                    pasos_por_minuto,
                } => {
                    if *cantidad == 0 || *cantidad > 10_000 {
                        return Err(err("Foley: 1–10000 pasos"));
                    }
                    if !pasos_por_minuto.is_finite() || !(20.0..=240.0).contains(pasos_por_minuto) {
                        return Err(err("Foley: cadencia de 20–240 pasos por minuto"));
                    }
                    (
                        foley::pasos((*superficie).into(), *cantidad, *pasos_por_minuto, *semilla),
                        "pasos",
                    )
                }
                EfectoFoley::Impacto { masa } => {
                    if !masa.is_finite() || !(0.0..=1.0).contains(masa) {
                        return Err(err("Foley: masa del impacto fuera de 0–1"));
                    }
                    (foley::impacto(*masa, *semilla), "impacto")
                }
                EfectoFoley::Viento { duracion_s, fuerza } => {
                    validar_duracion(*duracion_s, "Foley viento")?;
                    if !fuerza.is_finite() || !(0.0..=1.0).contains(fuerza) {
                        return Err(err("Foley: fuerza del viento fuera de 0–1"));
                    }
                    (foley::viento(*duracion_s, *fuerza, *semilla), "viento")
                }
                EfectoFoley::Lluvia {
                    duracion_s,
                    intensidad,
                } => {
                    validar_duracion(*duracion_s, "Foley lluvia")?;
                    if !intensidad.is_finite() || !(0.0..=1.0).contains(intensidad) {
                        return Err(err("Foley: intensidad de lluvia fuera de 0–1"));
                    }
                    (foley::lluvia(*duracion_s, *intensidad, *semilla), "lluvia")
                }
            };
            validar_duracion(muestras.len() as f32 / SR as f32, "Foley")?;
            Ok((
                muestras,
                "foley",
                format!("Foley procedural ({que}), semilla {semilla}, sin conexión"),
            ))
        }
    }
}

/// Perfil abierto de un pedido de voz: el `perfil` tal cual si
/// viene (con el texto del pedido), o armado desde los controles
/// clásicos (velocidad/emoción/F0) sobre el catálogo por defecto.
pub fn perfil_voz(
    texto: &str,
    controles: &ControlesVoz,
    perfil: Option<&serde_json::Value>,
) -> douno_core::voz_catalogo::PerfilVozAbierto {
    if let Some(perfil) = perfil {
        let mut args = perfil.clone();
        if let Some(o) = args.as_object_mut() {
            o.entry("texto".to_string())
                .or_insert_with(|| serde_json::json!(texto));
        }
        return douno_core::voz_catalogo::PerfilVozAbierto::desde_json(&args);
    }
    let emocion = match controles.emocion {
        Emocion::Neutra => "neutra",
        Emocion::Cinematografica => "cinematográfica",
        Emocion::Publicitaria => "publicitaria enérgica",
        Emocion::Intima => "íntima",
        Emocion::Energica => "enérgica",
    };
    douno_core::voz_catalogo::PerfilVozAbierto::desde_json(&serde_json::json!({
        "catalogo_id": "luma-clara",
        "velocidad": controles.velocidad,
        "emocion": emocion,
        "texto": texto,
    }))
}

/// Genera el WAV en `destino` (nuevo, sin sobrescribir) y devuelve
/// el recibo. El archivo entra al montaje por la vía existente de
/// registro de material; nada se aplica al journal sin ese gesto.
pub fn generar(pedido: &PedidoGenAudio, destino: &Path) -> Result<ReciboGenAudio> {
    if destino.extension().is_none_or(|e| e != "wav") {
        return Err(err("la generación de audio se entrega como .wav"));
    }
    // Voz: el backend escribe su WAV y su recibo (Kokoro o
    // fallback declarado) sin pasar por el render genérico.
    if let PedidoGenAudio::Voz {
        texto,
        controles,
        semilla,
        perfil,
        ..
    } = pedido
    {
        if texto.trim().is_empty() || texto.chars().count() > MAX_TEXTO_CARACTERES {
            return Err(err(format!(
                "EdiT Voice: texto de 1–{MAX_TEXTO_CARACTERES} caracteres"
            )));
        }
        let perfil = perfil_voz(texto, controles, perfil.as_ref());
        let recibo_voz = kokoro::sintetizar_a_wav(&perfil, texto, *semilla, destino)
            .map_err(err)?;
        return Ok(ReciboGenAudio {
            dominio: "edit_voice",
            esquema: ESQUEMA_GENERACION,
            archivo: destino.display().to_string(),
            muestras: recibo_voz.muestras,
            duracion_s: recibo_voz.duracion_s,
            rms: recibo_voz.rms,
            pico: recibo_voz.pico,
            declaracion: recibo_voz.declaracion.clone(),
            siguiente_paso: "regístralo como material de audio y colócalo en su pista; \
                             entra al montaje deshacible como cualquier clip"
                .into(),
            voz: Some(recibo_voz),
        });
    }
    let (muestras, dominio, declaracion) = renderizar(pedido)?;
    if muestras.is_empty() || muestras.iter().any(|v| !v.is_finite()) {
        return Err(err("la generación produjo audio vacío o no finito"));
    }
    let pico = muestras.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    // Estéreo con el mismo contenido en ambos canales: es el
    // contrato de la ingesta de audio del journal.
    let mut datos = Vec::with_capacity(muestras.len() * 2);
    for v in &muestras {
        let s = (v.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        datos.push(s);
        datos.push(s);
    }
    let pcm = douno_media_io::native::Pcm {
        channels: 2,
        data: datos,
    };
    let mut bytes = std::io::Cursor::new(Vec::new());
    douno_media_io::native::write_wav(&mut bytes, &pcm, muestras.len())
        .map_err(|e| err(e.to_string()))?;
    // Publicación sin sobrescribir, como el resto de la superficie.
    let temporal = Temp::new(parent(destino))?;
    let etapa = temporal.0.join("generado.wav");
    fs::write(&etapa, bytes.into_inner())?;
    fs::hard_link(&etapa, destino)
        .map_err(|e| err(format!("no se crea {}: {e}", destino.display())))?;
    Ok(ReciboGenAudio {
        dominio,
        esquema: ESQUEMA_GENERACION,
        archivo: destino.display().to_string(),
        muestras: muestras.len() as u64,
        duracion_s: muestras.len() as f64 / SR as f64,
        rms: rms(&muestras),
        pico,
        declaracion,
        siguiente_paso: "regístralo como material de audio y colócalo en su pista; \
                         entra al montaje deshacible como cualquier clip"
            .into(),
        voz: None,
    })
}

/// Controles de voz por emoción nombrada, para la superficie.
pub fn controles_por_emocion(emocion: &str) -> Result<ControlesVoz> {
    // Emoción libre: se mapea por palabras clave y la desconocida
    // suena neutra; ningún tipo de emoción se rechaza.
    let (mult_vel, _st, _ganancia, emocion) = kokoro::ajuste_emocion(emocion);
    Ok(ControlesVoz {
        velocidad: mult_vel as f32,
        emocion,
        ..Default::default()
    })
}

/// Modo musical por nombre, para la superficie.
pub fn modo_por_nombre(nombre: &str) -> Result<Modo> {
    match nombre {
        "mayor" => Ok(Modo::Mayor),
        "menor" => Ok(Modo::MenorNatural),
        "dorico" => Ok(Modo::Dorico),
        "mixolidio" => Ok(Modo::Mixolidio),
        otro => Err(err(format!("modo musical desconocido: {otro}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn destino(nombre: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "edit-gen-audio-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(nombre)
    }

    #[test]
    fn banda_sonora_determinista_y_wav_sin_sobrescribir() {
        let pedido = PedidoGenAudio::BandaSonora {
            escenas: vec![
                Escena {
                    duracion_s: 4.0,
                    intensidad: 0.3,
                },
                Escena {
                    duracion_s: 4.0,
                    intensidad: 0.9,
                },
            ],
            parametros: ParametrosMusica::default(),
        };
        let (a, dominio, _) = renderizar(&pedido).unwrap();
        let (b, _, _) = renderizar(&pedido).unwrap();
        assert_eq!(a, b, "misma semilla, mismo audio");
        assert_eq!(dominio, "banda_sonora");
        assert!(rms(&a) > 0.01);
        let ruta = destino("banda.wav");
        let recibo = generar(&pedido, &ruta).unwrap();
        assert_eq!(recibo.muestras as usize, a.len());
        let bytes = std::fs::read(&ruta).unwrap();
        assert_eq!(&bytes[..4], b"RIFF");
        // Segundo intento sobre el mismo destino: abstención.
        assert!(generar(&pedido, &ruta).is_err());
        let _ = std::fs::remove_dir_all(ruta.parent().unwrap());
    }

    #[test]
    fn voz_backend_declara_kokoro_o_fallback_sin_rechazar() {
        let pedido = PedidoGenAudio::Voz {
            texto: "La fiesta comienza ahora".into(),
            controles: ControlesVoz::default(),
            semilla: 7,
            neuronal: false,
            perfil: None,
        };
        let (muestras, dominio, declaracion) = renderizar(&pedido).unwrap();
        assert_eq!(dominio, "edit_voice");
        assert!(rms(&muestras) > 0.001);
        assert!(
            declaracion.contains("Kokoro") || declaracion.contains("formantes"),
            "{declaracion}"
        );
        // Voz inventada con mezcla libre: se genera con recibo
        // que declara backend, nunca se rechaza por tipo de voz.
        let abierta = PedidoGenAudio::Voz {
            texto: "Hola, soy una voz nueva".into(),
            controles: ControlesVoz::default(),
            semilla: 7,
            neuronal: true,
            perfil: Some(serde_json::json!({
                "catalogo_id": "mi-voz-2099",
                "mezcla": {"inventada": 1, "ef_dora": 1},
                "emocion": "melancolía cósmica",
                "semitonos": 2,
                "extra_raro": true
            })),
        };
        let ruta = destino("voz-abierta.wav");
        let recibo = generar(&abierta, &ruta).unwrap();
        let voz = recibo.voz.expect("recibo de voz");
        assert!(matches!(voz.backend, "kokoro" | "fallback_formantes"));
        if voz.backend == "fallback_formantes" {
            assert!(voz.motivo_fallback.is_some());
        }
        assert_eq!(voz.perfil["catalogo_id"], serde_json::json!("mi-voz-2099"));
        let _ = std::fs::remove_dir_all(ruta.parent().unwrap());
    }

    #[test]
    fn foley_y_cotas_nombradas() {
        let pedido = PedidoGenAudio::Foley {
            efecto: EfectoFoley::Pasos {
                superficie: SuperficieFoley::Grava,
                cantidad: 8,
                pasos_por_minuto: 100.0,
            },
            semilla: 3,
        };
        let (muestras, dominio, _) = renderizar(&pedido).unwrap();
        assert_eq!(dominio, "foley");
        assert!(rms(&muestras) > 0.001);
        let fuera = PedidoGenAudio::Foley {
            efecto: EfectoFoley::Viento {
                duracion_s: 9999.0,
                fuerza: 0.5,
            },
            semilla: 3,
        };
        assert!(renderizar(&fuera).is_err());
    }
}

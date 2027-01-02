//! Entrega desde la ventana del editor (paquete C): presets,
//! «Entregar todo», subtítulos, elección estéreo/5.1 y resumen de
//! control de calidad en lenguaje llano, componiendo las rutas
//! reales que ya existen — ninguna entrega nueva inventada aquí.
//!
//! Dos rutas declaradas, sin sustitución en silencio:
//!
//! - **Preset / Entregar todo** (`entrega_propia::entregar`): motor
//!   propio de principio a fin, preset journalado en
//!   `entrega_nativa` (con subtítulos quemados si se eligen) y QC
//!   sobre el archivo producido. Su sonido es estéreo: si la persona
//!   eligió 5.1, esta ruta se abstiene nombrándolo y la entrega 5.1
//!   va por la ruta del montaje completo.
//! - **Montaje completo** (la de siempre, `sequence::render_program`
//!   con la mezcla): compone todo el montaje y honra
//!   `mix.master_layout` — ahí vive la elección 5.1 real
//!   (diálogo al centro, música/efectos a laterales, verificado
//!   5.1(side) en el archivo). No quema subtítulos: si se pidieron
//!   quemados, la ventana lo dice antes de exportar.
//!
//! El resumen QC llano traduce el informe real de la entrega
//! (cuadros, duración, volumen, picos, archivos, formatos) a frases
//! de edición; lo no medido se dice, no se aprueba a ciegas.

use super::*;
use std::path::{Path, PathBuf};

/// Cómo viajan los subtítulos en la entrega elegida.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SubtitulosEntrega {
    /// Sin subtítulos en esta entrega (la pista queda en el proyecto).
    #[default]
    Sin,
    /// Quemados en pantalla en su momento (preset/entrega propia).
    Quemados,
    /// Dentro del archivo o como archivos junto a la entrega
    /// (MKV/HEVC llevan pista; Entregar todo produce SRT/VTT/TTML).
    EnPista,
}

/// Elección de entrega de la ventana: preset, subtítulos y sonido.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EleccionEntrega {
    /// Id del preset nativo o `entregar_todo`.
    pub preset: String,
    pub subtitulos: SubtitulosEntrega,
    /// `true` = mezcla 5.1; `false` = estéreo.
    pub sonido_51: bool,
    /// Fundido cruzado entre planos en la entrega propia (cuadros).
    pub fundido_cuadros: u64,
}

impl Default for EleccionEntrega {
    fn default() -> Self {
        Self {
            preset: "mp4_distribucion".into(),
            subtitulos: SubtitulosEntrega::Sin,
            sonido_51: false,
            fundido_cuadros: 0,
        }
    }
}

impl EleccionEntrega {
    pub fn es_todo(&self) -> bool {
        self.preset == "entregar_todo"
    }

    /// Operación del journal que deja la elección aprobada en el
    /// proyecto (preset + subtítulos quemados + fundido), la misma
    /// que lee `entrega_propia` cuando no se le pasa preset.
    pub fn op_journal(&self) -> Result<commands::Edit> {
        primitivas::op_entrega_nativa(&primitivas::EntregaNativa {
            fundido_cruzado_cuadros: self.fundido_cuadros,
            titulos: vec![],
            loudness: None,
            subtitulos_quemados: self.subtitulos == SubtitulosEntrega::Quemados,
            preset: if self.es_todo() {
                None
            } else {
                // Valida el id contra el catálogo real: un preset
                // inventado se abstiene aquí, no en la entrega.
                douno_export::PresetNativo::desde_nombre(&self.preset)
                    .map_err(|e| err(e.to_string()))?;
                Some(self.preset.clone())
            },
            entrega_unificada: self.es_todo(),
        })
    }

    /// Abstención previa de la ruta preset/todo, si la hay: 5.1 no
    /// se baja a estéreo en silencio.
    pub fn abstencion_ruta_propia(&self) -> Option<String> {
        if self.sonido_51 {
            return Some(
                "elegiste sonido 5.1 y la entrega por preset es estéreo: no se baja a estéreo en silencio; entrega el MP4 del montaje completo (lleva tu mezcla 5.1) o cambia el sonido a estéreo"
                    .into(),
            );
        }
        // EnPista no se abstiene por preset: MP4/MOV/MKV/HEVC llevan
        // la pista dentro (tx3g/mov_text propio o pista MKV) y el
        // resto produce SRT/VTT/TTML junto a la entrega; los cues
        // del escritorio journalados viajan por opciones_nativas.
        None
    }

    /// Destino derivado del destino de vídeo de la ventana: misma
    /// carpeta y nombre, extensión/carpeta del preset elegido.
    /// Nunca sobrescribe: si existe, la entrega se abstiene.
    pub fn salida_para(&self, destino_video: &Path) -> PathBuf {
        let stem = destino_video
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "entrega".into());
        let carpeta = destino_video.parent().unwrap_or_else(|| Path::new("."));
        if self.es_todo() {
            return carpeta.join(format!("{stem}-entrega-completa"));
        }
        match self.preset.as_str() {
            "master_y4m_wav" => carpeta.join(format!("{stem}.y4m")),
            "png_wav" => carpeta.join(format!("{stem}-imagenes")),
            "mov_distribucion" => carpeta.join(format!("{stem}.mov")),
            "mkv_distribucion" => carpeta.join(format!("{stem}.mkv")),
            "webm_distribucion" => carpeta.join(format!("{stem}.webm")),
            "gif_animado" => carpeta.join(format!("{stem}.gif")),
            _ => carpeta.join(format!("{stem}.mp4")),
        }
    }
}

/// Nombre de producto de un preset (o «Entregar todo»).
pub fn nombre_preset(id: &str) -> String {
    if id == "entregar_todo" {
        return "Entregar todo".into();
    }
    douno_export::PresetNativo::desde_nombre(id)
        .map(|p| p.nombre_producto().to_string())
        .unwrap_or_else(|_| id.to_string())
}

/// Presets que la ventana ofrece, en orden de uso: id + nombre
/// llano + descripción, derivados del catálogo real.
pub fn presets_ventana() -> Vec<(&'static str, &'static str, &'static str)> {
    let mut filas: Vec<_> = douno_export::PresetNativo::TODOS
        .iter()
        .map(|p| (p.nombre(), p.nombre_producto(), p.descripcion()))
        .collect();
    filas.push((
        "entregar_todo",
        "Entregar todo",
        "todos los formatos del perfil en una carpeta nueva, cada uno verificado; lo que no aplica se declara antes de crear archivos",
    ));
    filas
}

/// Resumen de la entrega en lenguaje llano para la ventana.
#[derive(Clone, Debug, PartialEq)]
pub struct ResumenEntregaGui {
    pub publicado: bool,
    pub titular: String,
    pub lineas: Vec<String>,
    pub salida: Option<PathBuf>,
}

fn duracion_llana(segundos: f64) -> String {
    let total = segundos.round().max(0.0) as u64;
    if total < 60 {
        format!("{total} s")
    } else {
        format!("{} min {:02} s", total / 60, total % 60)
    }
}

/// Traduce el informe real de `entrega_propia::entregar` (publicado
/// o abstención) a frases llanas. Sin jerga de backend en lo que se
/// lee primero; los números viajan como detalle de la misma línea.
pub fn resumen_llano(informe: &Value) -> ResumenEntregaGui {
    let salida = informe["salida"].as_str().map(PathBuf::from);
    if informe["publicado"].as_bool() != Some(true) {
        let motivos: Vec<String> = informe["motivos_abstencion"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|m| m.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        return ResumenEntregaGui {
            publicado: false,
            titular: "No se entregó nada: esto es lo que falta o no casa.".into(),
            lineas: if motivos.is_empty() {
                vec!["La entrega se abstuvo sin motivo declarado.".into()]
            } else {
                motivos
            },
            salida,
        };
    }
    let nombre = informe["nombre"].as_str().unwrap_or("Entrega");
    let mut lineas = Vec::new();
    if let Some(formatos) = informe["formatos"].as_array() {
        // Entregar todo: una línea por formato verificado.
        for f in formatos {
            let archivos = f["archivos"].as_array().map_or(0, |a| a.len());
            lineas.push(format!(
                "{}: {} cuadro(s), {} archivo(s) verificado(s).",
                f["nombre"].as_str().unwrap_or("formato"),
                f["cuadros"].as_u64().unwrap_or(0),
                archivos
            ));
        }
        lineas.push(
            "Cada formato se verificó sobre lo producido y la carpeta trae su recibo de entrega."
                .into(),
        );
    } else {
        if let Some(cuadros) = informe["cuadros"].as_u64() {
            let duracion = informe["duracion_s"].as_f64().unwrap_or(0.0);
            lineas.push(format!(
                "Dura {} con sus {} cuadros completos.",
                duracion_llana(duracion),
                cuadros
            ));
        }
        match informe["lufs_integrado"].as_f64() {
            Some(lufs) => lineas.push(format!(
                "El volumen quedó medido en el archivo producido ({lufs:.1} LUFS)."
            )),
            None => lineas.push(
                "El volumen no se pudo medir en este archivo: revísalo antes de compartir.".into(),
            ),
        }
        match informe["true_peak_dbtp"].as_f64() {
            Some(pico) if pico <= -1.0 => {
                lineas.push("Ningún pico satura: el sonido no distorsiona.".into())
            }
            Some(pico) => lineas.push(format!(
                "Hay picos altos ({pico:.1} dBTP): pueden saturar al compartir."
            )),
            None => lineas.push("Todavía no revisamos los picos de sonido de este archivo.".into()),
        }
        if let Some(titulos) = informe["titulos_quemados"].as_u64() {
            if titulos > 0 {
                lineas.push(format!("{titulos} título(s) quemado(s) en pantalla."));
            }
        }
        let archivos = informe["archivos"].as_array().map_or(0, |a| a.len());
        if archivos > 0 {
            lineas.push(format!(
                "Volvimos a abrir lo producido y se lee completo ({archivos} archivo(s) con huella verificada)."
            ));
        }
    }
    match informe["subtitulos_cues"].as_u64() {
        Some(n) if n > 0 => lineas.push(format!(
            "Subtítulos: {n} frase(s) viajaron con la entrega (pista dentro del archivo o archivos SRT/VTT/TTML junto a él, según el formato)."
        )),
        Some(_) => lineas.push(
            "Sin subtítulos en el montaje: no viajó ninguna pista.".into(),
        ),
        None => {}
    }
    ResumenEntregaGui {
        publicado: true,
        titular: format!("Listo para compartir: {nombre}."),
        lineas,
        salida,
    }
}

/// Entrega por la ruta preset/todo componiendo lo real: deja la
/// elección en el journal (preview + commit, deshacible) y entrega
/// con `entrega_propia` leyendo esa elección. La abstención previa
/// (5.1, subtítulos pedidos sin cues en el montaje) no toca el
/// journal ni crea archivos.
pub fn entregar_desde_ventana(
    journal: &Path,
    eleccion: &EleccionEntrega,
    destino_video: &Path,
) -> Result<ResumenEntregaGui> {
    if let Some(motivo) = eleccion.abstencion_ruta_propia() {
        return Ok(ResumenEntregaGui {
            publicado: false,
            titular: "No se entregó nada: esto es lo que falta o no casa.".into(),
            lineas: vec![motivo],
            salida: None,
        });
    }
    let salida = eleccion.salida_para(destino_video);
    if salida.exists() {
        return Ok(ResumenEntregaGui {
            publicado: false,
            titular: "No se entregó nada: esto es lo que falta o no casa.".into(),
            lineas: vec![format!(
                "el destino ya existe y no se sobrescribe: {} — elige otro nombre",
                salida.display()
            )],
            salida: Some(salida),
        });
    }
    let vista = commands::view(journal)?;
    // Subtítulos pedidos sin cues ni pista en el montaje: abstención
    // nombrada antes de tocar el journal, no una entrega sin pista
    // en silencio (ni un error al quemar una pista vacía).
    if eleccion.subtitulos != SubtitulosEntrega::Sin
        && crate::mezcla_cues::cues(&vista.document)?.is_none()
        && primitivas::pista_subtitulos(&vista.document)?.is_none()
    {
        return Ok(ResumenEntregaGui {
            publicado: false,
            titular: "No se entregó nada: esto es lo que falta o no casa.".into(),
            lineas: vec![
                "pediste subtítulos pero el montaje no tiene cues ni pista de subtítulos guardados: guárdalos en el montaje o elige «Sin subtítulos»"
                    .into(),
            ],
            salida: None,
        });
    }
    // La elección queda aprobada en el journal antes de entregar:
    // lo que se entrega es lo que el proyecto declara.
    let solicitud = commands::Request {
        expected_revision: vista.status.revision,
        request_id: format!("entrega-gui:{}:{}", eleccion.preset, vista.status.revision),
        change: commands::Action::Edit {
            ops: vec![eleccion.op_journal()?],
        },
    };
    commands::preview(journal, &solicitud)?;
    commands::commit(journal, solicitud)?;
    let informe = entrega_propia::entregar(journal, None, &salida)?;
    Ok(resumen_llano(&informe))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_ventana_cubre_catalogo_y_todo() {
        let filas = presets_ventana();
        assert_eq!(filas.len(), douno_export::PresetNativo::TODOS.len() + 1);
        assert_eq!(filas.last().unwrap().0, "entregar_todo");
        for (id, nombre, descripcion) in &filas {
            assert!(!nombre.is_empty() && !descripcion.is_empty(), "{id}");
            assert_eq!(nombre_preset(id), *nombre);
        }
        assert_eq!(nombre_preset("inventado"), "inventado");
    }

    #[test]
    fn salida_derivada_por_preset_sin_sobrescribir() {
        let destino = Path::new("/tmp/montaje/secuencia.mp4");
        let mut e = EleccionEntrega::default();
        assert_eq!(
            e.salida_para(destino),
            Path::new("/tmp/montaje/secuencia.mp4")
        );
        e.preset = "mkv_distribucion".into();
        assert_eq!(
            e.salida_para(destino),
            Path::new("/tmp/montaje/secuencia.mkv")
        );
        e.preset = "master_y4m_wav".into();
        assert_eq!(
            e.salida_para(destino),
            Path::new("/tmp/montaje/secuencia.y4m")
        );
        e.preset = "png_wav".into();
        assert_eq!(
            e.salida_para(destino),
            Path::new("/tmp/montaje/secuencia-imagenes")
        );
        e.preset = "entregar_todo".into();
        assert_eq!(
            e.salida_para(destino),
            Path::new("/tmp/montaje/secuencia-entrega-completa")
        );
    }

    #[test]
    fn abstenciones_previas_nombradas() {
        let mut e = EleccionEntrega {
            sonido_51: true,
            ..Default::default()
        };
        let motivo = e.abstencion_ruta_propia().unwrap();
        assert!(
            motivo.contains("5.1") && motivo.contains("montaje completo"),
            "{motivo}"
        );
        e.sonido_51 = false;
        // En pista en el preset por defecto: el MP4 lleva tx3g
        // propio y los cues journalados viajan; no se abstiene.
        e.subtitulos = SubtitulosEntrega::EnPista;
        assert!(e.abstencion_ruta_propia().is_none());
        e.preset = "mkv_distribucion".into();
        assert!(e.abstencion_ruta_propia().is_none());
        e.preset = "entregar_todo".into();
        assert!(e.abstencion_ruta_propia().is_none());
        e.subtitulos = SubtitulosEntrega::Quemados;
        e.preset = "mp4_distribucion".into();
        assert!(e.abstencion_ruta_propia().is_none());
    }

    #[test]
    fn op_journal_lleva_preset_subtitulos_y_todo() {
        let e = EleccionEntrega {
            preset: "mkv_distribucion".into(),
            subtitulos: SubtitulosEntrega::Quemados,
            fundido_cuadros: 12,
            ..Default::default()
        };
        let commands::Edit::SetPrimitive { registro } = e.op_journal().unwrap() else {
            panic!("registro entrega_nativa");
        };
        assert_eq!(registro.clase, "entrega_nativa");
        assert_eq!(registro.payload["preset"], "mkv_distribucion");
        assert_eq!(registro.payload["subtitulos_quemados"], true);
        assert_eq!(registro.payload["fundido_cruzado_cuadros"], 12);
        let todo = EleccionEntrega {
            preset: "entregar_todo".into(),
            ..Default::default()
        };
        let commands::Edit::SetPrimitive { registro } = todo.op_journal().unwrap() else {
            panic!("registro entrega_nativa");
        };
        assert_eq!(registro.payload["entrega_unificada"], true);
        assert!(registro.payload["preset"].is_null());
        // Preset inventado: abstención al construir, no en entrega.
        let mala = EleccionEntrega {
            preset: "inventado".into(),
            ..Default::default()
        };
        assert!(mala.op_journal().is_err());
    }

    #[test]
    fn resumen_llano_publicado_abstencion_y_todo() {
        let publicado = resumen_llano(&json!({
            "estado": "publicado", "publicado": true,
            "nombre": "MP4 de distribución (comprimido)",
            "salida": "/tmp/x.mp4", "cuadros": 1800, "duracion_s": 60.0,
            "lufs_integrado": -14.1, "true_peak_dbtp": -1.4,
            "titulos_quemados": 1,
            "archivos": [{"ruta": "/tmp/x.mp4", "bytes": 10, "sha256": "abc"}],
        }));
        assert!(publicado.publicado);
        assert!(publicado.titular.contains("Listo para compartir"));
        assert!(publicado.lineas[0].contains("1 min 00 s"));
        assert!(
            publicado
                .lineas
                .iter()
                .any(|l| l.contains("Ningún pico satura"))
        );
        for linea in &publicado.lineas {
            for jerga in ["digest", "JSON", "mux", "staging"] {
                assert!(!linea.contains(jerga), "{linea}");
            }
        }
        let abstencion = resumen_llano(&json!({
            "estado": "abstencion", "publicado": false,
            "motivos_abstencion": ["hueco en la pista de vídeo"],
        }));
        assert!(!abstencion.publicado);
        assert_eq!(abstencion.lineas, vec!["hueco en la pista de vídeo"]);
        let todo = resumen_llano(&json!({
            "estado": "publicado", "publicado": true, "nombre": "Entregar todo",
            "salida": "/tmp/entrega",
            "formatos": [
                {"nombre": "Máster", "cuadros": 90, "archivos": [{}, {}]},
                {"nombre": "Subtítulos SRT", "cuadros": 90, "archivos": [{}]},
            ],
        }));
        assert!(todo.publicado);
        assert_eq!(todo.lineas.len(), 3);
        assert!(todo.lineas[0].contains("Máster"));
        // Sin medir no aprueba a ciegas.
        let sin_medir = resumen_llano(&json!({
            "publicado": true, "nombre": "MP4", "cuadros": 30, "duracion_s": 1.0,
            "lufs_integrado": null, "true_peak_dbtp": null, "archivos": [],
        }));
        assert!(
            sin_medir
                .lineas
                .iter()
                .any(|l| l.contains("no se pudo medir"))
        );
        assert!(
            sin_medir
                .lineas
                .iter()
                .any(|l| l.contains("Todavía no revisamos"))
        );
    }
}

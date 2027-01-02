//! Integridad y recuperación de la sesión (journal transaccional).
//!
//! Existía: cadena de hashes SHA-256 por revisión verificada al
//! abrir, publicación atómica con `.pending` y snapshots cuyo estado
//! debe coincidir con reaplicar los eventos.
//!
//! Brecha que cierra este módulo: abrir era todo-o-nada y además
//! exigía el lock de escritura, así que una sola revisión dañada
//! (corte de luz, disco, copia parcial) dejaba el proyecto
//! inaccesible sin decir dónde estaba el daño ni permitir rescatar
//! el prefijo válido. Ahora:
//!
//! - [`verificar`] inspecciona sin lock y sin escribir nada: cuenta
//!   revisiones válidas, localiza el primer fallo con su tipo
//!   nombrado (hueco, corrupción, formato no soportado, cadena rota,
//!   acción inválida…) y resume el estado recuperable.
//! - [`recuperar`] copia byte a byte solo el prefijo válido a un
//!   directorio nuevo (nunca toca el origen ni sobrescribe un
//!   destino existente), reverifica la copia entera y se abstiene
//!   con motivo nombrado si ni la base es válida. La sesión
//!   recuperada abre con el journal/undo exactos de ese prefijo.
//!
//! Sin IA y sin pánicos: toda entrada de disco se valida en cotas
//! (tamaño por revisión) antes de deserializar.

use super::{Action, FORMAT, MAX_EVENT, Record, State, digest, name};
use douno_core::Result;
use serde::Serialize;
use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

/// Tipo nombrado del primer fallo de integridad. La superficie lo
/// traduce a lenguaje de editor; nunca se sustituye por un genérico.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TipoFallo {
    /// Falta una revisión de la secuencia (o no hay ninguna).
    Hueco,
    /// La revisión existe pero no se puede leer.
    Ilegible,
    /// Supera el tope de 64 MiB por revisión.
    DemasiadoGrande,
    /// No es JSON válido del formato de revisión.
    Corrupta,
    /// `format` distinto del soportado: versionado explícito, no
    /// se intenta interpretar a ciegas.
    FormatoNoSoportado,
    /// `seq` o `parent` no encajan con la cadena de hashes.
    CadenaRota,
    /// La revisión encaja en la cadena pero su acción no se puede
    /// aplicar (p. ej. snapshot que no coincide con reaplicar).
    AccionInvalida,
    /// La primera revisión no es la base del proyecto.
    SinBase,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FalloIntegridad {
    /// Revisión donde se detiene el prefijo válido.
    pub seq: u64,
    pub tipo: TipoFallo,
    /// Solo para `FormatoNoSoportado`: versión encontrada.
    pub formato_encontrado: Option<u32>,
    pub mensaje: String,
}

/// Estado del journal al final del prefijo válido.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ResumenEstado {
    pub revision: u64,
    pub cursor: usize,
    pub deshacer: usize,
    pub rehacer: usize,
    pub snapshots: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InformeIntegridad {
    pub integro: bool,
    pub revisiones_validas: u64,
    pub revisiones_en_disco: u64,
    /// Hash de la última revisión válida; `None` si ni la base vale.
    pub head_valido: Option<String>,
    pub estado: Option<ResumenEstado>,
    pub primer_fallo: Option<FalloIntegridad>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InformeRecuperacion {
    pub revisiones_copiadas: u64,
    /// Archivos de revisión presentes que no entraron en la copia
    /// (el fallo y todo lo posterior: jamás se copia a ciegas).
    pub revisiones_descartadas: u64,
    pub head: String,
    pub estado: ResumenEstado,
    /// Fallo que motivó la recuperación; `None` si el origen ya
    /// estaba íntegro (la copia es entonces un duplicado verificado).
    pub primer_fallo: Option<FalloIntegridad>,
}

/// Resultado interno del escaneo: prefijo válido ya reaplicado.
pub(crate) struct Escaneo {
    pub validas: u64,
    pub en_disco: u64,
    pub head: String,
    pub digests: Vec<String>,
    pub state: Option<State>,
    pub snapshots: usize,
    pub fallo: Option<FalloIntegridad>,
}

impl Escaneo {
    pub(crate) fn resumen(&self) -> Option<ResumenEstado> {
        let state = self.state.as_ref()?;
        Some(ResumenEstado {
            revision: self.validas.saturating_sub(1),
            cursor: state.cursor,
            deshacer: state.cursor,
            rehacer: state.batches.len() - state.cursor,
            snapshots: self.snapshots,
        })
    }
}

fn fallo(seq: u64, tipo: TipoFallo, mensaje: String) -> FalloIntegridad {
    FalloIntegridad {
        seq,
        tipo,
        formato_encontrado: None,
        mensaje,
    }
}

/// Escanea el directorio sin lock y sin escribir. Se detiene en el
/// primer fallo: todo lo posterior se considera no fiable aunque
/// parezca legible, porque la cadena ya no lo respalda.
pub(crate) fn escanear(root: &Path) -> Result<Escaneo> {
    let mut presentes = BTreeSet::new();
    let entradas = fs::read_dir(root)
        .map_err(|e| format!("session directory unreadable ({}): {e}", root.display()))?;
    for item in entradas {
        let item = item?;
        let n = item.file_name();
        let n = n.to_string_lossy();
        if n.len() == 25
            && n.ends_with(".json")
            && n.as_bytes()[..20].iter().all(|b| b.is_ascii_digit())
            && let Ok(seq) = n[..20].parse::<u64>()
        {
            presentes.insert(seq);
        }
    }
    let en_disco = presentes.len() as u64;
    let mut escaneo = Escaneo {
        validas: 0,
        en_disco,
        head: String::new(),
        digests: Vec::new(),
        state: None,
        snapshots: 0,
        fallo: None,
    };
    if presentes.is_empty() {
        escaneo.fallo = Some(fallo(
            0,
            TipoFallo::Hueco,
            "empty session: no revisions on disk".into(),
        ));
        return Ok(escaneo);
    }
    let mut seq = 0u64;
    loop {
        if !presentes.contains(&seq) {
            // Hueco solo si queda algo posterior; si no, fin limpio.
            if presentes.iter().any(|&s| s > seq) {
                escaneo.fallo = Some(fallo(
                    seq,
                    TipoFallo::Hueco,
                    format!("missing revision {seq} in session"),
                ));
            }
            break;
        }
        let path = root.join(name(seq));
        let bytes = match fs::metadata(&path) {
            Ok(m) if m.len() > MAX_EVENT => {
                escaneo.fallo = Some(fallo(
                    seq,
                    TipoFallo::DemasiadoGrande,
                    format!("oversized revision {seq} ({} bytes)", m.len()),
                ));
                break;
            }
            Ok(_) => match fs::read(&path) {
                Ok(b) => b,
                Err(e) => {
                    escaneo.fallo = Some(fallo(
                        seq,
                        TipoFallo::Ilegible,
                        format!("revision {seq} unreadable: {e}"),
                    ));
                    break;
                }
            },
            Err(e) => {
                escaneo.fallo = Some(fallo(
                    seq,
                    TipoFallo::Ilegible,
                    format!("revision {seq} unreadable: {e}"),
                ));
                break;
            }
        };
        let record: Record = match serde_json::from_slice(&bytes) {
            Ok(r) => r,
            Err(e) => {
                escaneo.fallo = Some(fallo(
                    seq,
                    TipoFallo::Corrupta,
                    format!("revision {seq} corrupt: {e}"),
                ));
                break;
            }
        };
        if record.format != FORMAT {
            escaneo.fallo = Some(FalloIntegridad {
                seq,
                tipo: TipoFallo::FormatoNoSoportado,
                formato_encontrado: Some(record.format),
                mensaje: format!(
                    "revision {seq} uses session format {} and this EdiT supports {FORMAT}; not interpreted blindly",
                    record.format
                ),
            });
            break;
        }
        if record.seq != seq || record.parent != escaneo.head {
            escaneo.fallo = Some(fallo(
                seq,
                TipoFallo::CadenaRota,
                format!("revision chain mismatch at {seq}"),
            ));
            break;
        }
        let es_snapshot = matches!(record.action, Action::Snapshot { .. });
        let aplicada = match escaneo.state.as_mut() {
            Some(state) => state.apply(record.action),
            None => match record.action {
                Action::Base { project } => match State::new(project) {
                    Ok(state) => {
                        escaneo.state = Some(state);
                        Ok(())
                    }
                    Err(e) => Err(e),
                },
                _ => {
                    escaneo.fallo = Some(fallo(
                        seq,
                        TipoFallo::SinBase,
                        "missing base revision".into(),
                    ));
                    break;
                }
            },
        };
        if let Err(e) = aplicada {
            escaneo.fallo = Some(fallo(
                seq,
                TipoFallo::AccionInvalida,
                format!("revision {seq} cannot be applied: {e}"),
            ));
            break;
        }
        if es_snapshot {
            escaneo.snapshots += 1;
        }
        escaneo.head = digest(&bytes);
        escaneo.digests.push(escaneo.head.clone());
        escaneo.validas += 1;
        seq += 1;
    }
    Ok(escaneo)
}

/// Verifica la integridad sin tomar el lock de escritura y sin
/// escribir nada: seguro con la sesión abierta en otro proceso y
/// para diagnosticar antes de decidir una recuperación.
pub fn verificar(root: &Path) -> Result<InformeIntegridad> {
    let escaneo = escanear(root)?;
    Ok(InformeIntegridad {
        integro: escaneo.fallo.is_none() && escaneo.validas > 0,
        revisiones_validas: escaneo.validas,
        revisiones_en_disco: escaneo.en_disco,
        head_valido: (escaneo.validas > 0).then(|| escaneo.head.clone()),
        estado: escaneo.resumen(),
        primer_fallo: escaneo.fallo,
    })
}

/// Recupera el prefijo válido en `destino` (debe no existir). El
/// origen queda intacto byte a byte; la copia se reverifica entera
/// antes de darla por buena y, si algo falla a mitad, el destino
/// parcial se retira. Sin base válida se abstiene sin crear nada.
pub fn recuperar(origen: &Path, destino: &Path) -> Result<InformeRecuperacion> {
    if destino.exists() {
        return Err(format!(
            "recovery destination already exists ({}); refusing to overwrite",
            destino.display()
        )
        .into());
    }
    // El destino no puede vivir dentro del origen: copiar dentro
    // mezclaría revisiones y rompería ambas cadenas.
    if let (Ok(origen_real), Some(padre), Some(nombre)) = (
        fs::canonicalize(origen),
        destino.parent(),
        destino.file_name(),
    ) && let Ok(padre_real) = fs::canonicalize(padre)
        && padre_real.join(nombre).starts_with(&origen_real)
    {
        return Err("recovery destination must not be inside the source session".into());
    }
    let escaneo = escanear(origen)?;
    if escaneo.validas == 0 {
        let motivo = escaneo
            .fallo
            .as_ref()
            .map(|f| f.mensaje.as_str())
            .unwrap_or("no valid revisions");
        return Err(
            format!("nothing recoverable: not even the base revision is valid ({motivo})").into(),
        );
    }
    let estado = escaneo
        .resumen()
        .ok_or("nothing recoverable: valid prefix has no state")?;
    fs::create_dir(destino)?;
    let copia = (|| -> Result<()> {
        for seq in 0..escaneo.validas {
            let bytes = fs::read(origen.join(name(seq)))?;
            if digest(&bytes) != escaneo.digests[seq as usize] {
                return Err(
                    format!("source revision {seq} changed during recovery; aborted").into(),
                );
            }
            let mut f = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(destino.join(name(seq)))?;
            f.write_all(&bytes)?;
            f.sync_all()?;
        }
        // Reverify the copy end to end before calling it recovered.
        let copia_escaneo = escanear(destino)?;
        if copia_escaneo.fallo.is_some()
            || copia_escaneo.validas != escaneo.validas
            || copia_escaneo.head != escaneo.head
        {
            return Err("recovered copy failed re-verification; discarded".into());
        }
        Ok(())
    })();
    if let Err(e) = copia {
        let _ = fs::remove_dir_all(destino);
        return Err(e);
    }
    Ok(InformeRecuperacion {
        revisiones_copiadas: escaneo.validas,
        revisiones_descartadas: escaneo.en_disco - escaneo.validas,
        head: escaneo.head,
        estado,
        primer_fallo: escaneo.fallo,
    })
}

#[cfg(test)]
mod tests {
    use super::super::Session;
    use super::*;
    use douno_core::*;
    use std::path::PathBuf;

    fn dir_tmp(tag: &str) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        std::env::temp_dir().join(format!(
            "session-integridad-{tag}-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ))
    }
    fn base() -> Project {
        Project {
            schema: SCHEMA,
            seed: 7,
            tone: "test".into(),
            profile: OutputProfile {
                width: 320,
                height: 180,
                fps: Rational { num: 30, den: 1 },
            },
            music: "music.wav".into(),
            music_map: MusicMap {
                schema: SCHEMA,
                hash: "m".into(),
                analyzer: "test".into(),
                sample_rate: SR,
                duration: SR,
                bpm: None,
                confidence: 0.,
                meter_candidate: None,
                beats: vec![],
                energy: vec![],
                sections: vec![],
            },
            assets: vec![],
            tracks: vec![],
            commands: vec![],
            notes: vec![],
            params: Default::default(),
        }
    }
    fn add(id: u64) -> Command {
        Command::AddTrack {
            id,
            kind: TrackKind::Video,
        }
    }
    /// Sesión cerrada con base + 3 ediciones (revisiones 0..=3).
    fn sesion(tag: &str) -> PathBuf {
        let root = dir_tmp(tag);
        let mut s = Session::create(&root, base()).unwrap();
        s.edit(vec![add(1)]).unwrap();
        s.edit(vec![add(2)]).unwrap();
        s.edit(vec![add(3)]).unwrap();
        drop(s);
        root
    }
    fn bytes_de(root: &Path) -> Vec<(String, Vec<u8>)> {
        let mut out: Vec<_> = fs::read_dir(root)
            .unwrap()
            .map(|e| {
                let e = e.unwrap();
                (
                    e.file_name().to_string_lossy().into_owned(),
                    fs::read(e.path()).unwrap(),
                )
            })
            .collect();
        out.sort();
        out
    }

    #[test]
    fn verificar_integra_sin_lock_ni_escritura() {
        let root = sesion("integra");
        // Con la sesión abierta (lock tomado) verificar sigue
        // funcionando: es solo lectura.
        let s = Session::open(&root).unwrap();
        let informe = verificar(&root).unwrap();
        assert!(informe.integro);
        assert_eq!(informe.revisiones_validas, 4);
        assert_eq!(informe.revisiones_en_disco, 4);
        assert_eq!(
            informe.head_valido.as_deref(),
            Some(s.status().head.as_str())
        );
        assert_eq!(informe.estado.unwrap().deshacer, 3);
        assert!(informe.primer_fallo.is_none());
        drop(s);
        // Y no deja lock ni archivos nuevos al verificar cerrada.
        let antes = bytes_de(&root);
        verificar(&root).unwrap();
        assert_eq!(bytes_de(&root), antes);
        assert!(!root.join("writer.lock").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cola_corrupta_se_localiza_y_se_recupera_el_prefijo() {
        let root = sesion("cola");
        // Corte de luz a mitad de publicar la revisión 3.
        let p = root.join(name(3));
        let bytes = fs::read(&p).unwrap();
        fs::write(&p, &bytes[..bytes.len() / 2]).unwrap();
        let informe = verificar(&root).unwrap();
        assert!(!informe.integro);
        assert_eq!(informe.revisiones_validas, 3);
        let fallo = informe.primer_fallo.clone().unwrap();
        assert_eq!(fallo.seq, 3);
        assert_eq!(fallo.tipo, TipoFallo::Corrupta);
        assert_eq!(informe.estado.unwrap().revision, 2);
        // Abrir tal cual sigue rechazando (sin sustitución silenciosa).
        assert!(Session::open(&root).is_err());

        let antes = bytes_de(&root);
        let destino = dir_tmp("cola-destino");
        let rec = recuperar(&root, &destino).unwrap();
        assert_eq!(rec.revisiones_copiadas, 3);
        assert_eq!(rec.revisiones_descartadas, 1);
        assert_eq!(rec.primer_fallo.unwrap().tipo, TipoFallo::Corrupta);
        // Origen intacto byte a byte.
        assert_eq!(bytes_de(&root), antes);
        // La recuperada abre y el undo es exacto sobre el prefijo.
        let mut s = Session::open(&destino).unwrap();
        assert_eq!(s.project().tracks.len(), 2);
        assert_eq!(s.status().head, rec.head);
        s.undo().unwrap();
        assert_eq!(s.project().tracks.len(), 1);
        s.redo().unwrap();
        assert_eq!(s.project().tracks.len(), 2);
        drop(s);
        fs::remove_dir_all(root).unwrap();
        fs::remove_dir_all(destino).unwrap();
    }

    #[test]
    fn hueco_y_cadena_rota_se_nombran() {
        let root = sesion("hueco");
        fs::remove_file(root.join(name(2))).unwrap();
        let informe = verificar(&root).unwrap();
        assert_eq!(informe.revisiones_validas, 2);
        assert_eq!(informe.revisiones_en_disco, 3);
        assert_eq!(informe.primer_fallo.unwrap().tipo, TipoFallo::Hueco);
        fs::remove_dir_all(&root).unwrap();

        let root = sesion("cadena");
        // Reescribir la revisión 1 con JSON válido pero otro contenido:
        // la 2 ya no encaja por parent.
        let p = root.join(name(1));
        let texto = String::from_utf8(fs::read(&p).unwrap()).unwrap();
        fs::write(&p, texto.replace("\"id\":1", "\"id\":9")).unwrap();
        let informe = verificar(&root).unwrap();
        assert_eq!(informe.revisiones_validas, 2);
        let fallo = informe.primer_fallo.unwrap();
        assert_eq!(fallo.seq, 2);
        assert_eq!(fallo.tipo, TipoFallo::CadenaRota);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn formato_futuro_se_abstiene_nombrado() {
        let root = sesion("formato");
        let p = root.join(name(1));
        let texto = String::from_utf8(fs::read(&p).unwrap()).unwrap();
        fs::write(&p, texto.replace("\"format\":1", "\"format\":99")).unwrap();
        let informe = verificar(&root).unwrap();
        assert_eq!(informe.revisiones_validas, 1);
        let fallo = informe.primer_fallo.unwrap();
        assert_eq!(fallo.tipo, TipoFallo::FormatoNoSoportado);
        assert_eq!(fallo.formato_encontrado, Some(99));
        // El prefijo (solo base) sí es recuperable.
        let destino = dir_tmp("formato-destino");
        let rec = recuperar(&root, &destino).unwrap();
        assert_eq!(rec.revisiones_copiadas, 1);
        let s = Session::open(&destino).unwrap();
        assert!(s.project().tracks.is_empty());
        drop(s);
        fs::remove_dir_all(root).unwrap();
        fs::remove_dir_all(destino).unwrap();
    }

    #[test]
    fn sin_base_valida_no_se_crea_destino() {
        let root = sesion("sinbase");
        fs::write(root.join(name(0)), b"no-json").unwrap();
        let informe = verificar(&root).unwrap();
        assert_eq!(informe.revisiones_validas, 0);
        assert!(informe.head_valido.is_none());
        assert!(informe.estado.is_none());
        let destino = dir_tmp("sinbase-destino");
        let err = recuperar(&root, &destino).unwrap_err().to_string();
        assert!(err.contains("nothing recoverable"), "{err}");
        assert!(!destino.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn recuperar_no_sobrescribe_ni_copia_dentro() {
        let root = sesion("destinos");
        let existente = dir_tmp("existente");
        fs::create_dir(&existente).unwrap();
        assert!(recuperar(&root, &existente).is_err());
        let dentro = root.join("copia");
        let err = recuperar(&root, &dentro).unwrap_err().to_string();
        assert!(err.contains("inside"), "{err}");
        assert!(!dentro.exists());
        fs::remove_dir_all(root).unwrap();
        fs::remove_dir_all(existente).unwrap();
    }

    #[test]
    fn verificar_vacia_e_inexistente() {
        let root = dir_tmp("vacia");
        fs::create_dir(&root).unwrap();
        let informe = verificar(&root).unwrap();
        assert!(!informe.integro);
        assert_eq!(informe.primer_fallo.unwrap().tipo, TipoFallo::Hueco);
        assert!(Session::open(&root).is_err());
        fs::remove_dir_all(&root).unwrap();
        assert!(verificar(&root).is_err());
    }
}

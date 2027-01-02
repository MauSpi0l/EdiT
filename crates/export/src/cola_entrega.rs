//! Cola de exportación multiformato (apartado 14): trabajos
//! secuenciales sobre la entrega real (`entregar_desde_params`,
//! con recibo/QC/sha256 por trabajo), progreso por callback o
//! compartido en segundo plano, cancelación entre trabajos
//! (declarada: no interrumpe un render ya en curso, porque el
//! render nativo no tiene punto de cancelación seguro a mitad
//! de cuadro) y recuperación por manifiesto: cada trabajo
//! terminado se persiste con sus huellas; al reanudar, lo
//! verificado por sha256 se salta, lo corrupto o ausente se
//! nombra y nunca se sobrescribe una salida sin verificar.
//! Reintentos configurables y registrados por trabajo.

use crate::consumidor::entregar_desde_params;
use crate::entrega_preset::{ArchivoQc, PresetNativo, sha256_archivo};
use douno_core::{Project, Result};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

#[derive(Debug, Clone)]
pub struct TrabajoEntrega {
    pub id: String,
    pub preset: PresetNativo,
    pub salida: PathBuf,
    pub draft: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EstadoTrabajo {
    Pendiente,
    Hecho {
        archivos: Vec<ArchivoQc>,
        recibo: PathBuf,
        senal_resumen: String,
        defectos_senal: usize,
        intentos: u32,
        /// Saltado al reanudar tras verificar sha256.
        recuperado: bool,
    },
    Fallido {
        motivo: String,
        intentos: u32,
    },
    Cancelado,
}

impl EstadoTrabajo {
    pub fn nombre(&self) -> &'static str {
        match self {
            Self::Pendiente => "pendiente",
            Self::Hecho { .. } => "hecho",
            Self::Fallido { .. } => "fallido",
            Self::Cancelado => "cancelado",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ProgresoCola {
    pub total: usize,
    pub terminados: usize,
    pub actual: Option<String>,
    pub ultimo_estado: Option<String>,
}

#[derive(Debug, Clone)]
pub struct InformeCola {
    pub trabajos: Vec<(String, EstadoTrabajo)>,
    pub recuperados: usize,
    pub cancelada: bool,
    pub manifiesto: PathBuf,
}

impl InformeCola {
    pub fn hechos(&self) -> usize {
        self.trabajos
            .iter()
            .filter(|(_, e)| matches!(e, EstadoTrabajo::Hecho { .. }))
            .count()
    }
    pub fn a_json(&self) -> serde_json::Value {
        serde_json::json!({
            "manifiesto": self.manifiesto.display().to_string(),
            "cancelada": self.cancelada,
            "recuperados": self.recuperados,
            "trabajos": self.trabajos.iter().map(|(id, e)| {
                let mut v = serde_json::json!({"id": id, "estado": e.nombre()});
                match e {
                    EstadoTrabajo::Hecho { archivos, recibo, senal_resumen, defectos_senal, intentos, recuperado } => {
                        v["recibo"] = serde_json::json!(recibo.display().to_string());
                        v["senal_resumen"] = serde_json::json!(senal_resumen);
                        v["defectos_senal"] = serde_json::json!(defectos_senal);
                        v["intentos"] = serde_json::json!(intentos);
                        v["recuperado"] = serde_json::json!(recuperado);
                        v["archivos"] = serde_json::json!(archivos.iter().map(|a| serde_json::json!({
                            "path": a.path.display().to_string(), "bytes": a.bytes, "sha256": a.sha256
                        })).collect::<Vec<_>>());
                    }
                    EstadoTrabajo::Fallido { motivo, intentos } => {
                        v["motivo"] = serde_json::json!(motivo);
                        v["intentos"] = serde_json::json!(intentos);
                    }
                    _ => {}
                }
                v
            }).collect::<Vec<_>>(),
        })
    }
}

pub struct ColaEntrega {
    pub trabajos: Vec<TrabajoEntrega>,
    /// Manifiesto JSON de recuperación (se crea/actualiza).
    pub manifiesto: PathBuf,
    /// Reintentos extra por trabajo ante fallo (0 = uno solo).
    pub max_reintentos: u32,
}

impl ColaEntrega {
    pub fn nueva(trabajos: Vec<TrabajoEntrega>, manifiesto: PathBuf) -> Self {
        Self {
            trabajos,
            manifiesto,
            max_reintentos: 0,
        }
    }

    fn persistir(
        &self,
        estados: &[(String, EstadoTrabajo)],
        recuperados: usize,
        cancelada: bool,
    ) -> Result<()> {
        let informe = InformeCola {
            trabajos: estados.to_vec(),
            recuperados,
            cancelada,
            manifiesto: self.manifiesto.clone(),
        };
        let mut doc = informe.a_json();
        doc["version"] = serde_json::json!(1);
        let tmp = self.manifiesto.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(&doc)?)?;
        std::fs::rename(&tmp, &self.manifiesto)?;
        Ok(())
    }

    /// Estados `hecho` de un manifiesto anterior, por id, con
    /// su recibo y resumen QC tal como quedaron registrados
    /// (recuperar no inventa un QC limpio: conserva el de
    /// entonces y lo marca recuperado).
    fn hechos_previos(
        &self,
    ) -> std::collections::BTreeMap<String, (Vec<ArchivoQc>, PathBuf, String, usize)> {
        let mut mapa = std::collections::BTreeMap::new();
        let Ok(bytes) = std::fs::read(&self.manifiesto) else {
            return mapa;
        };
        let Ok(doc) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            return mapa;
        };
        if let Some(trabajos) = doc["trabajos"].as_array() {
            for t in trabajos {
                if t["estado"] != "hecho" {
                    continue;
                }
                let (Some(id), Some(archivos)) = (t["id"].as_str(), t["archivos"].as_array())
                else {
                    continue;
                };
                let archivos: Vec<ArchivoQc> = archivos
                    .iter()
                    .filter_map(|a| {
                        Some(ArchivoQc {
                            path: PathBuf::from(a["path"].as_str()?),
                            bytes: a["bytes"].as_u64()?,
                            sha256: a["sha256"].as_str()?.to_string(),
                        })
                    })
                    .collect();
                if !archivos.is_empty() {
                    mapa.insert(
                        id.to_string(),
                        (
                            archivos,
                            PathBuf::from(t["recibo"].as_str().unwrap_or_default()),
                            t["senal_resumen"]
                                .as_str()
                                .unwrap_or("sin resumen en el manifiesto")
                                .to_string(),
                            t["defectos_senal"].as_u64().unwrap_or(0) as usize,
                        ),
                    );
                }
            }
        }
        mapa
    }

    fn verificado(archivos: &[ArchivoQc]) -> bool {
        archivos.iter().all(|a| {
            sha256_archivo(&a.path)
                .is_ok_and(|real| real.sha256 == a.sha256 && real.bytes == a.bytes)
        })
    }

    /// Ejecuta (o reanuda) la cola. `cancelar` se consulta entre
    /// trabajos; el progreso se notifica tras cada cambio.
    pub fn ejecutar(
        &self,
        p: &Project,
        revision: u64,
        cancelar: &AtomicBool,
        progreso: &mut dyn FnMut(&ProgresoCola),
    ) -> Result<InformeCola> {
        let previos = self.hechos_previos();
        let mut estados: Vec<(String, EstadoTrabajo)> = self
            .trabajos
            .iter()
            .map(|t| (t.id.clone(), EstadoTrabajo::Pendiente))
            .collect();
        let mut recuperados = 0usize;
        let mut cancelada = false;
        let total = self.trabajos.len();
        let notificar = |estados: &[(String, EstadoTrabajo)],
                         actual: Option<String>,
                         progreso: &mut dyn FnMut(&ProgresoCola)| {
            let terminados = estados
                .iter()
                .filter(|(_, e)| !matches!(e, EstadoTrabajo::Pendiente))
                .count();
            progreso(&ProgresoCola {
                total,
                terminados,
                actual,
                ultimo_estado: estados
                    .iter()
                    .rev()
                    .find(|(_, e)| !matches!(e, EstadoTrabajo::Pendiente))
                    .map(|(id, e)| format!("{id}:{}", e.nombre())),
            });
        };
        for (i, trabajo) in self.trabajos.iter().enumerate() {
            if cancelar.load(Ordering::Relaxed) {
                cancelada = true;
                for (_, e) in estados.iter_mut().skip(i) {
                    *e = EstadoTrabajo::Cancelado;
                }
                self.persistir(&estados, recuperados, cancelada)?;
                notificar(&estados, None, progreso);
                break;
            }
            // Recuperación: hecho anterior verificado por huella.
            if let Some((archivos, recibo_previo, resumen_previo, defectos_previos)) =
                previos.get(&trabajo.id)
            {
                if Self::verificado(archivos) {
                    recuperados += 1;
                    estados[i].1 = EstadoTrabajo::Hecho {
                        archivos: archivos.clone(),
                        recibo: recibo_previo.clone(),
                        senal_resumen: format!(
                            "recuperado (sha256 verificado, sin re-render): {resumen_previo}"
                        ),
                        defectos_senal: *defectos_previos,
                        intentos: 0,
                        recuperado: true,
                    };
                    self.persistir(&estados, recuperados, cancelada)?;
                    notificar(&estados, Some(trabajo.id.clone()), progreso);
                    continue;
                }
                if trabajo.salida.exists() {
                    estados[i].1 = EstadoTrabajo::Fallido {
                        motivo: format!(
                            "recuperación: {} existe pero su sha256 no casa con el manifiesto; no se sobrescribe",
                            trabajo.salida.display()
                        ),
                        intentos: 0,
                    };
                    self.persistir(&estados, recuperados, cancelada)?;
                    notificar(&estados, Some(trabajo.id.clone()), progreso);
                    continue;
                }
                // Salida ausente: se re-ejecuta abajo.
            }
            notificar(&estados, Some(trabajo.id.clone()), progreso);
            let mut intentos = 0u32;
            let estado = loop {
                intentos += 1;
                match entregar_desde_params(
                    p,
                    &trabajo.salida,
                    Some(trabajo.draft),
                    Some(trabajo.preset),
                    revision,
                ) {
                    Ok((informe, _recibo, recibo_path)) => {
                        break EstadoTrabajo::Hecho {
                            archivos: informe.archivos.clone(),
                            recibo: recibo_path,
                            senal_resumen: informe.qc.senal.resumen(),
                            defectos_senal: informe.qc.senal.defectos.len(),
                            intentos,
                            recuperado: false,
                        };
                    }
                    Err(e) => {
                        if intentos > self.max_reintentos {
                            break EstadoTrabajo::Fallido {
                                motivo: e.to_string(),
                                intentos,
                            };
                        }
                    }
                }
            };
            estados[i].1 = estado;
            self.persistir(&estados, recuperados, cancelada)?;
            notificar(&estados, Some(trabajo.id.clone()), progreso);
        }
        Ok(InformeCola {
            trabajos: estados,
            recuperados,
            cancelada,
            manifiesto: self.manifiesto.clone(),
        })
    }

    /// La misma cola en un hilo: progreso compartido y bandera
    /// de cancelación; el editor sigue usable mientras entrega.
    pub fn ejecutar_en_segundo_plano(
        self,
        p: Project,
        revision: u64,
    ) -> (
        Arc<AtomicBool>,
        Arc<Mutex<ProgresoCola>>,
        std::thread::JoinHandle<Result<InformeCola>>,
    ) {
        let cancelar = Arc::new(AtomicBool::new(false));
        let progreso = Arc::new(Mutex::new(ProgresoCola {
            total: self.trabajos.len(),
            terminados: 0,
            actual: None,
            ultimo_estado: None,
        }));
        let (c, pr) = (cancelar.clone(), progreso.clone());
        let hilo = std::thread::spawn(move || {
            self.ejecutar(&p, revision, &c, &mut |nuevo| {
                if let Ok(mut guard) = pr.lock() {
                    *guard = nuevo.clone();
                }
            })
        });
        (cancelar, progreso, hilo)
    }
}

/// Ruta del manifiesto por defecto junto a las salidas.
pub fn manifiesto_en(dir: &Path) -> PathBuf {
    dir.join("cola-entrega.json")
}

#[cfg(test)]
mod tests {
    use super::*;
    use douno_core::{
        Asset, Clip, ClipMap, MusicMap, OutputProfile, Project, Rational, SCHEMA, Track, TrackKind,
    };
    use douno_media_io::native::{self, Pcm};
    use std::collections::BTreeMap;
    use std::io::Cursor;

    fn proyecto(dir: &Path) -> Project {
        let (w, h, frames) = (64usize, 36usize, 30usize);
        let mut bytes = format!("YUV4MPEG2 W{w} H{h} F30:1 Ip A1:1 C420jpeg\n").into_bytes();
        for i in 0..frames {
            bytes.extend(b"FRAME\n");
            bytes.extend(vec![60 + i as u8; w * h]);
            bytes.extend(vec![128u8; w * h / 2]);
        }
        let video = dir.join("clip.y4m");
        std::fs::write(&video, bytes).unwrap();
        let music = dir.join("musica.wav");
        let mut buf = Cursor::new(Vec::new());
        let pcm: Vec<i16> = (0..48_000)
            .flat_map(|i| {
                let v = ((i as f64 * 0.05).sin() * 6_000.0) as i16;
                [v, v]
            })
            .collect();
        native::write_wav(
            &mut buf,
            &Pcm {
                channels: 2,
                data: pcm,
            },
            48_000,
        )
        .unwrap();
        std::fs::write(&music, buf.into_inner()).unwrap();
        let mapa = ClipMap {
            schema: SCHEMA,
            hash: String::new(),
            analyzer: "cola".into(),
            duration: 48_000,
            motion: vec![],
            scene_candidates: vec![],
            voice_candidates: vec![],
            has_audio: false,
        };
        Project {
            schema: SCHEMA,
            seed: 7,
            tone: "prueba".into(),
            profile: OutputProfile {
                width: w as u32,
                height: h as u32,
                fps: Rational { num: 30, den: 1 },
            },
            music,
            music_map: MusicMap {
                schema: SCHEMA,
                hash: String::new(),
                analyzer: "cola".into(),
                sample_rate: 48_000,
                duration: 48_000,
                bpm: None,
                confidence: 0.0,
                meter_candidate: None,
                beats: vec![],
                energy: vec![],
                sections: vec![],
            },
            assets: vec![Asset {
                id: "video".into(),
                path: video,
                map: mapa,
            }],
            tracks: vec![Track {
                id: 1,
                kind: TrackKind::Video,
                clips: vec![Clip {
                    id: 101,
                    asset_id: "video".into(),
                    start_frame: 0,
                    frames: 30,
                    source_start: 0,
                    locked: false,
                }],
            }],
            commands: vec![],
            notes: vec![],
            params: BTreeMap::new(),
        }
    }

    fn tmpdir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "edit-cola-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn cola(dir: &Path) -> ColaEntrega {
        ColaEntrega::nueva(
            vec![
                TrabajoEntrega {
                    id: "master".into(),
                    preset: PresetNativo::MasterY4mWav,
                    salida: dir.join("master.y4m"),
                    draft: false,
                },
                TrabajoEntrega {
                    id: "mp4".into(),
                    preset: PresetNativo::Mp4Pcm,
                    salida: dir.join("master.mp4"),
                    draft: false,
                },
            ],
            manifiesto_en(dir),
        )
    }

    #[test]
    fn cola_cancelar_reanudar_recuperar_y_corrupto() {
        let dir = tmpdir("ciclo");
        let p = proyecto(&dir);
        // Cancelada antes de empezar: nada se crea, manifiesto queda.
        let cancelar = AtomicBool::new(true);
        let inf = cola(&dir).ejecutar(&p, 1, &cancelar, &mut |_| {}).unwrap();
        assert!(inf.cancelada && inf.hechos() == 0);
        assert!(!dir.join("master.y4m").exists());
        // Reanudar: los dos formatos se entregan con QC de señal.
        let mut eventos = Vec::new();
        let inf = cola(&dir)
            .ejecutar(&p, 1, &AtomicBool::new(false), &mut |pr| {
                eventos.push(pr.terminados)
            })
            .unwrap();
        assert_eq!(inf.hechos(), 2, "{}", inf.a_json());
        assert!(eventos.contains(&2));
        for (_, e) in &inf.trabajos {
            let EstadoTrabajo::Hecho {
                recibo,
                defectos_senal,
                ..
            } = e
            else {
                panic!("no hecho: {e:?}")
            };
            assert!(recibo.exists());
            assert_eq!(*defectos_senal, 0);
        }
        // Reanudar otra vez: recuperados por sha256, sin re-render.
        let inf = cola(&dir)
            .ejecutar(&p, 1, &AtomicBool::new(false), &mut |_| {})
            .unwrap();
        assert_eq!(inf.recuperados, 2);
        // Corromper una salida: se nombra, no se sobrescribe; el
        // otro trabajo sigue recuperado.
        std::fs::write(dir.join("master.mp4"), b"corrupto").unwrap();
        let inf = cola(&dir)
            .ejecutar(&p, 1, &AtomicBool::new(false), &mut |_| {})
            .unwrap();
        assert_eq!(inf.recuperados, 1);
        let (_, mp4) = &inf.trabajos[1];
        assert!(
            matches!(mp4, EstadoTrabajo::Fallido { motivo, .. } if motivo.contains("no se sobrescribe")),
            "{mp4:?}"
        );
        assert_eq!(std::fs::read(dir.join("master.mp4")).unwrap(), b"corrupto");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cola_en_segundo_plano_con_progreso() {
        let dir = tmpdir("fondo");
        let p = proyecto(&dir);
        let (_cancelar, progreso, hilo) = cola(&dir).ejecutar_en_segundo_plano(p, 1);
        let inf = hilo.join().unwrap().unwrap();
        assert_eq!(inf.hechos(), 2);
        assert_eq!(progreso.lock().unwrap().terminados, 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

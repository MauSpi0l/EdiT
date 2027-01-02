//! Caché de evidencias direccionada por contenido, entre sesiones
//! (apartado 13): percepción/mediciones caras se guardan bajo la
//! huella de su entrada exacta (documento + nivel + destino +
//! opciones), no bajo la sesión. Otra sesión —u otro agente— con la
//! misma entrada recupera la misma evidencia sin re-medir ni
//! re-renderizar; entrada distinta = otra clave, nunca evidencia
//! vieja servida como nueva.
//!
//! Formato en disco: `<dir>/<clave>.json` con
//! `{clave, sha256_payload, payload}`; al leer se verifica la
//! huella del payload y una entrada corrupta se nombra y se trata
//! como miss (se sobrescribe al guardar), nunca se sirve. Escritura
//! atómica (tmp + rename). Presupuesto de bytes con poda por
//! antigüedad de modificación (la más vieja sale primero).

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// Presupuesto por defecto de la caché de evidencias (64 MiB).
pub const MAX_BYTES_DEFECTO: u64 = 64 * 1024 * 1024;
/// Payload máximo por evidencia (media acotada del contrato + texto).
pub const MAX_PAYLOAD: usize = 4 * 1024 * 1024;

pub fn sha256_hex(datos: &[u8]) -> String {
    format!("{:x}", Sha256::digest(datos))
}

/// Clave de evidencia: huella de la entrada canónica. El llamador
/// pasa las partes que determinan la medición (huella del
/// documento/proyecto, nivel, destino, opciones); cambiar
/// cualquiera cambia la clave.
pub fn clave(partes: &[&str]) -> String {
    let mut h = Sha256::new();
    for parte in partes {
        h.update((parte.len() as u64).to_le_bytes());
        h.update(parte.as_bytes());
    }
    format!("{:x}", h.finalize())
}

#[derive(Debug, Clone, PartialEq)]
pub enum ResultadoCache {
    /// Evidencia recuperada y verificada por huella.
    Hit(serde_json::Value),
    /// No había evidencia para esta entrada exacta.
    Miss,
    /// Había algo pero no verifica: se nombra, no se sirve.
    Corrupta(String),
}

pub struct CacheEvidencias {
    dir: PathBuf,
    max_bytes: u64,
}

impl CacheEvidencias {
    pub fn nueva(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            max_bytes: MAX_BYTES_DEFECTO,
        }
    }
    pub fn con_presupuesto(dir: impl Into<PathBuf>, max_bytes: u64) -> Self {
        Self {
            dir: dir.into(),
            max_bytes,
        }
    }
    fn ruta(&self, clave: &str) -> Option<PathBuf> {
        // La clave es huella hex de 64: nada de rutas del llamador.
        if clave.len() != 64 || !clave.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        Some(self.dir.join(format!("{clave}.json")))
    }
    pub fn obtener(&self, clave: &str) -> ResultadoCache {
        let Some(ruta) = self.ruta(clave) else {
            return ResultadoCache::Corrupta("clave de evidencia inválida".into());
        };
        let Ok(bytes) = std::fs::read(&ruta) else {
            return ResultadoCache::Miss;
        };
        if bytes.len() > MAX_PAYLOAD + 4096 {
            return ResultadoCache::Corrupta(format!(
                "evidencia {clave} excede el presupuesto de payload"
            ));
        }
        let Ok(doc) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            return ResultadoCache::Corrupta(format!("evidencia {clave} no es JSON"));
        };
        if doc["clave"].as_str() != Some(clave) {
            return ResultadoCache::Corrupta(format!(
                "evidencia {clave}: la clave interna no casa"
            ));
        }
        let payload = &doc["payload"];
        let Ok(serializado) = serde_json::to_vec(payload) else {
            return ResultadoCache::Corrupta(format!("evidencia {clave} no serializa"));
        };
        if doc["sha256_payload"].as_str() != Some(sha256_hex(&serializado).as_str()) {
            return ResultadoCache::Corrupta(format!(
                "evidencia {clave}: huella del payload no verifica"
            ));
        }
        ResultadoCache::Hit(payload.clone())
    }
    /// Guarda la evidencia de una entrada y poda al presupuesto.
    /// Devuelve los bytes escritos.
    pub fn guardar(&self, clave: &str, payload: &serde_json::Value) -> Result<u64, String> {
        let ruta = self.ruta(clave).ok_or("clave de evidencia inválida")?;
        let serializado = serde_json::to_vec(payload).map_err(|e| e.to_string())?;
        if serializado.len() > MAX_PAYLOAD {
            return Err(format!(
                "evidencia de {} bytes excede el presupuesto {MAX_PAYLOAD}",
                serializado.len()
            ));
        }
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let doc = serde_json::json!({
            "clave": clave,
            "sha256_payload": sha256_hex(&serializado),
            "payload": payload,
        });
        let bytes = serde_json::to_vec(&doc).map_err(|e| e.to_string())?;
        let tmp = self.dir.join(format!("{clave}.json.tmp"));
        std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &ruta).map_err(|e| e.to_string())?;
        self.podar();
        Ok(bytes.len() as u64)
    }
    /// Poda por antigüedad hasta caber en el presupuesto. Solo toca
    /// archivos `<hex64>.json` propios; lo demás no se borra.
    fn podar(&self) {
        let Ok(entradas) = std::fs::read_dir(&self.dir) else {
            return;
        };
        let mut archivos: Vec<(std::time::SystemTime, u64, PathBuf)> = Vec::new();
        let mut total: u64 = 0;
        for entrada in entradas.flatten() {
            let nombre = entrada.file_name().to_string_lossy().into_owned();
            let Some(clave) = nombre.strip_suffix(".json") else {
                continue;
            };
            if self.ruta(clave).is_none() {
                continue;
            }
            if let Ok(meta) = entrada.metadata() {
                total += meta.len();
                archivos.push((
                    meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH),
                    meta.len(),
                    entrada.path(),
                ));
            }
        }
        archivos.sort();
        for (_, bytes, ruta) in archivos {
            if total <= self.max_bytes {
                break;
            }
            if std::fs::remove_file(&ruta).is_ok() {
                total = total.saturating_sub(bytes);
            }
        }
    }
    /// Retira una evidencia (desalojo del indice del puente).
    /// Clave invalida o ausente = false, nunca toca otra ruta.
    pub fn borrar(&self, clave: &str) -> bool {
        self.ruta(clave)
            .map(|ruta| std::fs::remove_file(ruta).is_ok())
            .unwrap_or(false)
    }
    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    fn dir_temp(nombre: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "edit-evidencia-{nombre}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
    #[test]
    fn hit_entre_sesiones_y_corrupta_nombrada() {
        let dir = dir_temp("hit");
        let clave = super::clave(&["doc-abc", "lv3", "clip:1", "media=1"]);
        let otra = super::clave(&["doc-abc", "lv3", "clip:2", "media=1"]);
        assert_ne!(clave, otra);
        let payload = serde_json::json!({"lv": 3, "frames": [0, 30, 60]});
        // Sesión 1 guarda; sesión 2 (otra instancia) recupera.
        CacheEvidencias::nueva(&dir)
            .guardar(&clave, &payload)
            .unwrap();
        assert_eq!(
            CacheEvidencias::nueva(&dir).obtener(&clave),
            ResultadoCache::Hit(payload)
        );
        assert_eq!(
            CacheEvidencias::nueva(&dir).obtener(&otra),
            ResultadoCache::Miss
        );
        // Corromper el payload: no se sirve, se nombra.
        let ruta = dir.join(format!("{clave}.json"));
        let mut doc: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&ruta).unwrap()).unwrap();
        doc["payload"]["lv"] = serde_json::json!(6);
        std::fs::write(&ruta, serde_json::to_vec(&doc).unwrap()).unwrap();
        assert!(matches!(
            CacheEvidencias::nueva(&dir).obtener(&clave),
            ResultadoCache::Corrupta(_)
        ));
        // Clave con ruta: rechazada, nunca sale del directorio.
        assert!(matches!(
            CacheEvidencias::nueva(&dir).obtener("../fuera"),
            ResultadoCache::Corrupta(_)
        ));
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn poda_por_presupuesto() {
        let dir = dir_temp("poda");
        let cache = CacheEvidencias::con_presupuesto(&dir, 600);
        for i in 0..6 {
            let c = super::clave(&[&format!("entrada-{i}")]);
            cache
                .guardar(&c, &serde_json::json!({"i": i, "relleno": "x".repeat(120)}))
                .unwrap();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let total: u64 = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.metadata().unwrap().len())
            .sum();
        assert!(total <= 600, "total {total} sobre presupuesto");
        // La más reciente sobrevive.
        let ultima = clave(&["entrada-5"]);
        assert!(matches!(cache.obtener(&ultima), ResultadoCache::Hit(_)));
        std::fs::remove_dir_all(dir).unwrap();
    }
}

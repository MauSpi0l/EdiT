//! Diario transaccional (WAL) con CRC32 propio y recuperación tras corte:
//! lo recuperado es siempre un prefijo comprometido; la cola rasgada o
//! corrupta se descarta nombrada, nunca se inventa estado.
use crate::{Error, Resultado};
use std::path::Path;

const MAGIA: &[u8; 4] = b"EDJ1";
const TIPO_DATOS: u8 = 1;
const TIPO_COMMIT: u8 = 2;
/// magia(4) + longitud(4) + seq(8) + tipo(1) + crc(4)
const CABECERA: usize = 4 + 4 + 8 + 1;
const MAX_PAYLOAD: usize = 64 * 1024 * 1024;

pub fn crc32(datos: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in datos {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

pub struct Diario {
    buf: Vec<u8>,
    seq: u64,
    pendientes: usize,
}

impl Default for Diario {
    fn default() -> Self {
        Self::nuevo()
    }
}

impl Diario {
    pub fn nuevo() -> Self {
        Diario {
            buf: vec![],
            seq: 0,
            pendientes: 0,
        }
    }
    fn registro(&mut self, tipo: u8, payload: &[u8]) {
        self.seq += 1;
        let inicio = self.buf.len();
        self.buf.extend_from_slice(MAGIA);
        self.buf
            .extend_from_slice(&(payload.len() as u32).to_le_bytes());
        self.buf.extend_from_slice(&self.seq.to_le_bytes());
        self.buf.push(tipo);
        self.buf.extend_from_slice(payload);
        let crc = crc32(&self.buf[inicio..]);
        self.buf.extend_from_slice(&crc.to_le_bytes());
    }
    pub fn anexar(&mut self, payload: &[u8]) {
        assert!(payload.len() <= MAX_PAYLOAD);
        self.registro(TIPO_DATOS, payload);
        self.pendientes += 1;
    }
    /// Confirma todo lo anexado desde el último commit.
    pub fn confirmar(&mut self) {
        self.registro(TIPO_COMMIT, &(self.pendientes as u64).to_le_bytes());
        self.pendientes = 0;
    }
    pub fn bytes(&self) -> &[u8] {
        &self.buf
    }
}

#[derive(Clone, Debug, Default)]
pub struct Recuperacion {
    pub confirmados: Vec<Vec<u8>>,
    pub seq: u64,
    pub cola_descartada: usize,
    pub corrupto: bool,
}

/// Recupera solo registros cubiertos por un commit íntegro. Ante cualquier
/// anomalía (corte, magia, longitud, CRC) se detiene y nombra la cola.
pub fn recuperar(bytes: &[u8]) -> Recuperacion {
    let mut rec = Recuperacion::default();
    let mut pendientes: Vec<Vec<u8>> = vec![];
    let mut pos = 0usize;
    while pos < bytes.len() {
        let resto = &bytes[pos..];
        if resto.len() < CABECERA + 4 {
            rec.cola_descartada = resto.len();
            break;
        }
        if &resto[0..4] != MAGIA {
            rec.corrupto = true;
            rec.cola_descartada = resto.len();
            break;
        }
        let longitud = u32::from_le_bytes(resto[4..8].try_into().unwrap()) as usize;
        let seq = u64::from_le_bytes(resto[8..16].try_into().unwrap());
        let tipo = resto[16];
        if longitud > MAX_PAYLOAD || resto.len() < CABECERA + longitud + 4 {
            rec.cola_descartada = resto.len();
            break;
        }
        let fin = CABECERA + longitud;
        let crc_guardado = u32::from_le_bytes(resto[fin..fin + 4].try_into().unwrap());
        if crc32(&resto[..fin]) != crc_guardado {
            rec.corrupto = true;
            rec.cola_descartada = resto.len();
            break;
        }
        let payload = resto[CABECERA..fin].to_vec();
        match tipo {
            TIPO_DATOS => pendientes.push(payload),
            TIPO_COMMIT => {
                let declarados = if payload.len() == 8 {
                    u64::from_le_bytes(payload[..8].try_into().unwrap()) as usize
                } else {
                    usize::MAX
                };
                if declarados != pendientes.len() {
                    rec.corrupto = true;
                    rec.cola_descartada = resto.len();
                    break;
                }
                rec.confirmados.append(&mut pendientes);
                rec.seq = seq;
            }
            _ => {
                rec.corrupto = true;
                rec.cola_descartada = resto.len();
                break;
            }
        }
        pos += fin + 4;
    }
    rec
}

/// Último estado comprometido (cada payload es una foto del documento).
pub fn ultimo_estado(bytes: &[u8]) -> Option<Vec<u8>> {
    recuperar(bytes).confirmados.into_iter().last()
}

/// Guardado atómico de foto: temporal + fsync + rename en el mismo directorio.
pub fn guardar_atomico(ruta: &Path, datos: &[u8]) -> Resultado<()> {
    use std::io::Write;
    let temporal = ruta.with_extension("tmp-edit");
    {
        let mut archivo =
            std::fs::File::create(&temporal).map_err(|e| Error(format!("crear temporal: {e}")))?;
        archivo
            .write_all(datos)
            .map_err(|e| Error(format!("escribir temporal: {e}")))?;
        archivo
            .sync_all()
            .map_err(|e| Error(format!("fsync temporal: {e}")))?;
    }
    std::fs::rename(&temporal, ruta).map_err(|e| Error(format!("rename atómico: {e}")))?;
    Ok(())
}

pub fn cargar(ruta: &Path) -> Resultado<Vec<u8>> {
    std::fs::read(ruta).map_err(|e| Error(format!("leer {}: {e}", ruta.display())))
}

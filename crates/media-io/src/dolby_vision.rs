//! Metadatos dinámicos Dolby Vision (RPU) en HEVC, sin certificación.
//!
//! Lee, extrae, inyecta y retira los metadatos RPU que viajan en el
//! flujo HEVC (Annex B) usando el crate `dolby_vision` 3.5.0 (MIT,
//! dovi_tool de quietvoid; pin y avisos en `third_party/dolby-vision/`).
//! Perfiles detectados 4/5/7/8 y versiones de mapeo CMv2.9/CMv4.0
//! según el propio RPU; generación nueva solo 5, 8.1 y 8.4.
//!
//! Esto es manejo de metadatos, no una promesa de certificación
//! Dolby: la conformidad de un máster Dolby Vision exige licencia y
//! validación de Dolby Laboratories, que EdiT no afirma tener. La
//! capa base y la de mejora no se decodifican ni se reescriben aquí:
//! los NAL ajenos al RPU pasan byte a byte.

use dolby_vision::rpu::dovi_rpu::DoviRpu;
use dolby_vision::rpu::generate::{GenerateConfig, GenerateProfile};
use dolby_vision::rpu::rpu_data_nlq::DoviELType;
use dolby_vision::rpu::vdr_dm_data::CmVersion;
use douno_core::Result;
use serde::Serialize;
use sha2::{Digest, Sha256};

/// Presupuesto de entrada: un flujo elemental HEVC de trabajo, no un
/// contenedor entero sin cota.
pub const MAX_FLUJO_BYTES: usize = 512 * 1024 * 1024;
/// Presupuesto de RPU por flujo (uno por imagen; 4 h a 120 fps).
pub const MAX_RPU: usize = 1_728_000;

fn err<T>(m: impl Into<String>) -> Result<T> {
    Err(m.into().into())
}

/// Versión de mapeo de contenido declarada por el RPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum VersionMapeo {
    /// CMv2.9 (metadatos de extensión clásicos).
    CmV29,
    /// CMv4.0 (extensión CMv4.0 presente).
    CmV40,
    /// Sin metadatos de visualización en este RPU (reusa el previo).
    SinMetadatos,
}

impl VersionMapeo {
    pub fn nombre(&self) -> &'static str {
        match self {
            Self::CmV29 => "CMv2.9",
            Self::CmV40 => "CMv4.0",
            Self::SinMetadatos => "sin metadatos (reusa el anterior)",
        }
    }
}

/// QC de un RPU concreto, en lenguaje de edición.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InformeRpu {
    /// Perfil Dolby Vision detectado: 4, 5, 7 u 8 (0 = no reconocido).
    pub perfil: u8,
    /// Capa de mejora: "MEL", "FEL" o ninguna (perfil 5/8 de una capa).
    pub capa_mejora: Option<&'static str>,
    pub mapeo: VersionMapeo,
    /// Bytes del NAL RPU tal como viaja en el flujo (con cabecera).
    pub bytes: usize,
    /// SHA-256 del NAL RPU: identidad exacta para journal/QC.
    pub digest: String,
}

impl InformeRpu {
    /// Frase para la superficie: qué hay, sin prometer certificación.
    pub fn motivo(&self) -> String {
        let capa = match self.capa_mejora {
            Some(c) => format!(", capa de mejora {c}"),
            None => String::new(),
        };
        format!(
            "metadatos Dolby Vision perfil {}{capa}, mapeo {} ({} bytes); manejo de metadatos sin certificación Dolby",
            self.perfil,
            self.mapeo.nombre(),
            self.bytes
        )
    }
}

/// QC de un flujo HEVC completo respecto a sus metadatos RPU.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InformeFlujo {
    pub nal_total: usize,
    pub rpu: Vec<InformeRpu>,
    /// Perfiles presentes, ordenados y sin repetir.
    pub perfiles: Vec<u8>,
    /// SHA-256 del flujo entero: identidad antes/después de operar.
    pub digest_flujo: String,
}

impl InformeFlujo {
    pub fn motivos(&self) -> Vec<String> {
        if self.rpu.is_empty() {
            return vec![
                "sin metadatos Dolby Vision en el flujo HEVC; nada que extraer ni retirar".into(),
            ];
        }
        let mut m = vec![format!(
            "{} metadatos Dolby Vision en {} unidades del flujo; perfiles {:?}; sin certificación Dolby",
            self.rpu.len(),
            self.nal_total,
            self.perfiles
        )];
        if let Some(primero) = self.rpu.first() {
            m.push(primero.motivo());
        }
        m
    }
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Un NAL Annex B localizado: rango del código de inicio y del NAL.
struct NalAnnexB {
    inicio_codigo: usize,
    inicio_nal: usize,
    fin: usize,
    tipo: u8,
}

/// Localiza los NAL de un flujo Annex B. Exige que el flujo empiece
/// por código de inicio y que cada NAL tenga cabecera HEVC válida
/// (2 bytes, bit prohibido a cero, id temporal no nulo): un flujo
/// corrupto se rechaza entero, no se opera a medias.
fn localizar(flujo: &[u8]) -> Result<Vec<NalAnnexB>> {
    if flujo.len() > MAX_FLUJO_BYTES {
        return err("Dolby Vision: flujo HEVC fuera de presupuesto (512 MiB)");
    }
    let mut inicios: Vec<(usize, usize)> = Vec::new(); // (código, NAL)
    let mut i = 0;
    while i + 3 <= flujo.len() {
        if flujo[i] == 0 && flujo[i + 1] == 0 && flujo[i + 2] == 1 {
            // Código largo 00 00 00 01: el cero extra pertenece al código.
            let codigo =
                if i > 0 && flujo[i - 1] == 0 && inicios.last().is_none_or(|&(_, n)| i - 1 >= n) {
                    i - 1
                } else {
                    i
                };
            inicios.push((codigo, i + 3));
            i += 3;
        } else {
            i += 1;
        }
    }
    if inicios.is_empty() || inicios[0].0 != 0 {
        return err("Dolby Vision: el flujo HEVC no empieza por código de inicio Annex B");
    }
    let mut nals = Vec::with_capacity(inicios.len());
    for (idx, &(codigo, nal)) in inicios.iter().enumerate() {
        let fin = inicios.get(idx + 1).map_or(flujo.len(), |&(c, _)| c);
        if fin - nal < 2 {
            return err("Dolby Vision: unidad HEVC truncada (sin cabecera de 2 bytes)");
        }
        let h = flujo[nal];
        if h & 0x80 != 0 {
            return err("Dolby Vision: bit prohibido activo en una cabecera HEVC");
        }
        if flujo[nal + 1] & 7 == 0 {
            return err("Dolby Vision: id temporal nulo en una cabecera HEVC");
        }
        nals.push(NalAnnexB {
            inicio_codigo: codigo,
            inicio_nal: nal,
            fin,
            tipo: (h >> 1) & 63,
        });
    }
    Ok(nals)
}

/// Tipo de NAL HEVC que transporta el RPU (UNSPEC62).
const NAL_RPU: u8 = 62;

fn informe_rpu(nal: &[u8]) -> Result<InformeRpu> {
    let rpu = DoviRpu::parse_unspec62_nalu(nal)
        .map_err(|e| format!("Dolby Vision: metadatos RPU ilegibles: {e}"))?;
    let mapeo = match &rpu.vdr_dm_data {
        None => VersionMapeo::SinMetadatos,
        Some(dm) if dm.cmv40_metadata.is_some() => VersionMapeo::CmV40,
        Some(_) => VersionMapeo::CmV29,
    };
    Ok(InformeRpu {
        perfil: rpu.dovi_profile,
        capa_mejora: match rpu.el_type {
            Some(DoviELType::MEL) => Some("MEL"),
            Some(DoviELType::FEL) => Some("FEL"),
            None => None,
        },
        mapeo,
        bytes: nal.len(),
        digest: digest(nal),
    })
}

/// Inspecciona los metadatos Dolby Vision de un flujo HEVC Annex B.
/// Un RPU presente pero ilegible es error nombrado, no ausencia.
pub fn inspeccionar(flujo: &[u8]) -> Result<InformeFlujo> {
    let nals = localizar(flujo)?;
    let mut rpu = Vec::new();
    for nal in nals.iter().filter(|n| n.tipo == NAL_RPU) {
        if rpu.len() >= MAX_RPU {
            return err("Dolby Vision: demasiados metadatos RPU en el flujo");
        }
        rpu.push(informe_rpu(&flujo[nal.inicio_nal..nal.fin])?);
    }
    let mut perfiles: Vec<u8> = rpu.iter().map(|r| r.perfil).collect();
    perfiles.sort_unstable();
    perfiles.dedup();
    Ok(InformeFlujo {
        nal_total: nals.len(),
        rpu,
        perfiles,
        digest_flujo: digest(flujo),
    })
}

/// Extrae los NAL RPU en orden de flujo, tal como viajan (cabecera
/// incluida, sin código de inicio): es el `.rpu` que luego se
/// reinyecta. Sin RPU, lista vacía declarada por el informe.
pub fn extraer(flujo: &[u8]) -> Result<Vec<Vec<u8>>> {
    let nals = localizar(flujo)?;
    let mut out = Vec::new();
    for nal in nals.iter().filter(|n| n.tipo == NAL_RPU) {
        if out.len() >= MAX_RPU {
            return err("Dolby Vision: demasiados metadatos RPU en el flujo");
        }
        // Validar antes de entregar: extraer basura como si fuera
        // metadato válido sería pérdida silenciosa al reinyectar.
        informe_rpu(&flujo[nal.inicio_nal..nal.fin])?;
        out.push(flujo[nal.inicio_nal..nal.fin].to_vec());
    }
    Ok(out)
}

/// Retira todos los RPU del flujo. El resto pasa byte a byte con su
/// código de inicio original; el resultado es el mismo HEVC sin
/// metadatos dinámicos (la capa base queda intacta).
pub fn retirar(flujo: &[u8]) -> Result<Vec<u8>> {
    let nals = localizar(flujo)?;
    let mut out = Vec::with_capacity(flujo.len());
    for nal in &nals {
        if nal.tipo != NAL_RPU {
            out.extend_from_slice(&flujo[nal.inicio_codigo..nal.fin]);
        }
    }
    Ok(out)
}

/// Inyecta RPU en un flujo HEVC: cada RPU entra tras la imagen a la
/// que pertenece por orden (tras el NAL de imagen `i`-ésimo, antes
/// del siguiente código de inicio). Si el flujo ya trae RPU, se
/// sustituyen por orden y sobrantes se retiran: nunca quedan dos
/// juegos de metadatos mezclados. Exige tantos RPU como imágenes o
/// menos; más RPU que imágenes es error, no descarte silencioso.
pub fn inyectar(flujo: &[u8], rpus: &[Vec<u8>]) -> Result<Vec<u8>> {
    if rpus.len() > MAX_RPU {
        return err("Dolby Vision: demasiados metadatos RPU para inyectar");
    }
    for r in rpus {
        informe_rpu(r)?;
    }
    let base = retirar(flujo)?;
    let nals = localizar(&base)?;
    // Imagen = NAL VCL (tipos 0..=31). El RPU acompaña a su imagen.
    let imagenes = nals.iter().filter(|n| n.tipo <= 31).count();
    if rpus.len() > imagenes {
        return err(format!(
            "Dolby Vision: {} metadatos RPU para {imagenes} imágenes; no se descartan en silencio",
            rpus.len()
        ));
    }
    let mut out = Vec::with_capacity(base.len() + rpus.iter().map(|r| r.len() + 4).sum::<usize>());
    let mut siguiente = 0;
    for nal in &nals {
        out.extend_from_slice(&base[nal.inicio_codigo..nal.fin]);
        if nal.tipo <= 31 && siguiente < rpus.len() {
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(&rpus[siguiente]);
            siguiente += 1;
        }
    }
    // QC de ida y vuelta: lo inyectado se relee y debe coincidir.
    let releido = extraer(&out)?;
    if releido.len() != rpus.len()
        || releido
            .iter()
            .zip(rpus)
            .any(|(a, b)| digest(a) != digest(b))
    {
        return err("Dolby Vision: la inyección no superó la relectura de QC");
    }
    Ok(out)
}

/// Genera RPU nuevos para un máster propio: perfil 5 (IPT), 8.1
/// (base HDR10) u 8.4 (base HLG), mapeo CMv2.9 o CMv4.0, con los
/// niveles estáticos declarados. Es metadato generado por EdiT, no
/// un máster certificado por Dolby.
pub fn generar(
    perfil: &str,
    mapeo: VersionMapeo,
    cantidad: usize,
    max_masterizacion_nits: u16,
    max_contenido_nits: u16,
    max_promedio_nits: u16,
) -> Result<Vec<Vec<u8>>> {
    if cantidad == 0 || cantidad > MAX_RPU {
        return err("Dolby Vision: cantidad de metadatos fuera de rango");
    }
    let profile = match perfil {
        "5" => GenerateProfile::Profile5,
        "8.1" => GenerateProfile::Profile81,
        "8.4" => GenerateProfile::Profile84,
        otro => {
            return err(format!(
                "Dolby Vision: generar perfil {otro} se abstiene; se genera 5, 8.1 u 8.4 (4 y 7 se leen y se conservan, no se inventan)"
            ));
        }
    };
    let cm_version = match mapeo {
        VersionMapeo::CmV29 => CmVersion::V29,
        VersionMapeo::CmV40 => CmVersion::V40,
        VersionMapeo::SinMetadatos => {
            return err("Dolby Vision: generar exige declarar CMv2.9 o CMv4.0");
        }
    };
    let mut config = GenerateConfig {
        cm_version,
        profile,
        long_play_mode: true,
        ..Default::default()
    };
    if let Some(nivel6) = config.level6.as_mut() {
        nivel6.max_display_mastering_luminance = max_masterizacion_nits;
        nivel6.max_content_light_level = max_contenido_nits;
        nivel6.max_frame_average_light_level = max_promedio_nits;
    }
    let uno = match config.profile {
        GenerateProfile::Profile5 => DoviRpu::profile5_config(&config),
        GenerateProfile::Profile81 => DoviRpu::profile81_config(&config),
        GenerateProfile::Profile84 => DoviRpu::profile84_config(&config),
    }
    .map_err(|e| format!("Dolby Vision: no se pudieron generar los metadatos: {e}"))?;
    let lista = vec![uno; cantidad];
    let mut out = Vec::with_capacity(lista.len());
    for rpu in &lista {
        out.push(
            rpu.write_hevc_unspec62_nalu()
                .map_err(|e| format!("Dolby Vision: metadato generado ilegible: {e}"))?,
        );
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Flujo sintético: VPS/SPS/PPS + dos imágenes (NAL VCL ficticios
    /// con cabecera válida; no se decodifica imagen alguna).
    fn flujo_base() -> Vec<u8> {
        let mut f = Vec::new();
        for tipo in [32u8, 33, 34, 19, 1] {
            f.extend_from_slice(&[0, 0, 0, 1, tipo << 1, 1, 0xAA, 0xBB]);
        }
        f
    }

    #[test]
    fn generar_extraer_inyectar_ida_y_vuelta() {
        for (perfil, esperado) in [("5", 5u8), ("8.1", 8), ("8.4", 8)] {
            for mapeo in [VersionMapeo::CmV29, VersionMapeo::CmV40] {
                let rpus = generar(perfil, mapeo, 2, 1000, 800, 200).unwrap();
                assert_eq!(rpus.len(), 2);
                let flujo = inyectar(&flujo_base(), &rpus).unwrap();
                let informe = inspeccionar(&flujo).unwrap();
                assert_eq!(informe.perfiles, vec![esperado], "{perfil} {mapeo:?}");
                assert_eq!(informe.rpu.len(), 2);
                assert_eq!(informe.rpu[0].mapeo, mapeo, "{perfil}");
                assert!(informe.motivos()[0].contains("sin certificación Dolby"));
                // Extraer devuelve exactamente lo inyectado.
                assert_eq!(extraer(&flujo).unwrap(), rpus);
                // Retirar devuelve la base byte a byte.
                assert_eq!(retirar(&flujo).unwrap(), flujo_base());
                // Reinyectar sustituye, no duplica.
                let otros = generar(perfil, mapeo, 1, 4000, 1000, 300).unwrap();
                let flujo2 = inyectar(&flujo, &otros).unwrap();
                assert_eq!(extraer(&flujo2).unwrap(), otros);
            }
        }
    }

    #[test]
    fn abstenciones_y_errores_nombrados() {
        // Generar 4/7 se abstiene nombrado; leerlos sí se admite.
        for p in ["4", "7", "8.2", "9"] {
            let e = generar(p, VersionMapeo::CmV40, 1, 1000, 0, 0).unwrap_err();
            assert!(e.to_string().contains("se abstiene"), "{p}: {e}");
        }
        // Más RPU que imágenes: error, no descarte.
        let rpus = generar("8.1", VersionMapeo::CmV29, 3, 1000, 0, 0).unwrap();
        assert!(inyectar(&flujo_base(), &rpus).is_err());
        // RPU corrupto (CRC) no se inyecta ni se extrae como válido.
        let mut malo = generar("5", VersionMapeo::CmV40, 1, 1000, 0, 0).unwrap();
        let n = malo[0].len();
        malo[0][n - 3] ^= 0xFF;
        assert!(inyectar(&flujo_base(), &malo).is_err());
        let mut flujo = flujo_base();
        flujo.extend_from_slice(&[0, 0, 0, 1]);
        flujo.extend_from_slice(&malo[0]);
        assert!(inspeccionar(&flujo).is_err());
        // Flujo sin Annex B o truncado: rechazo entero.
        assert!(inspeccionar(&[1, 2, 3]).is_err());
        assert!(inspeccionar(&[0, 0, 0, 1, 0x40]).is_err());
        // Sin RPU: informe vacío declarado, no error.
        let informe = inspeccionar(&flujo_base()).unwrap();
        assert!(informe.rpu.is_empty() && informe.perfiles.is_empty());
        assert!(informe.motivos()[0].contains("sin metadatos"));
    }
}

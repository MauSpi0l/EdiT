//! Rutas verificables de certificación (consol3 formatos):
//! detector + abstención nombrada + qué falta, por ruta. Patrón
//! RAW aplicado a todo lo que depende de fuera (SDK propietario,
//! corpus autorizado, claves de firma, hardware físico): el
//! pipeline queda listo y el estado se declara, nunca se finge.
//! La versión ejecutable para release es
//! `scripts/certificacion-formatos.sh --exigir` (fallo cerrado);
//! este módulo es la misma verdad dentro del programa.

use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RutaCertificacion {
    pub ruta: &'static str,
    /// LISTO | PRESENTE | ABSTIENE | FALTA | NOT_MEASURED
    pub estado: &'static str,
    pub detalle: String,
    pub que_falta: &'static str,
}

fn env_declarada(nombre: &str) -> bool {
    std::env::var_os(nombre).is_some_and(|v| !v.is_empty())
}

fn ruta_sdk(nombre: &'static str, variable: &'static str) -> RutaCertificacion {
    let carpeta = std::env::var_os(variable).filter(|v| !v.is_empty());
    match carpeta {
        Some(dir) if std::path::Path::new(&dir).is_dir() => RutaCertificacion {
            ruta: nombre,
            estado: "PRESENTE",
            detalle: format!(
                "{variable} declarada; adaptador con detección, inventario por hash y carga dinámica en raw-frontera::sdk"
            ),
            que_falta: "certificar el puente de decodificación con el SDK y material de cámara reales",
        },
        Some(_) => RutaCertificacion {
            ruta: nombre,
            estado: "FALTA",
            detalle: format!("{variable} declarada pero la carpeta no existe"),
            que_falta: "instalar el SDK del fabricante y declarar su carpeta real",
        },
        None => RutaCertificacion {
            ruta: nombre,
            estado: "FALTA",
            detalle: format!("{variable} no declarada; abstención sdk_ausente"),
            que_falta: "instalar el SDK del fabricante (EdiT no lo copia ni redistribuye) y declarar la variable",
        },
    }
}

/// Checklist completo en este entorno. No lee valores de secretos:
/// solo si las variables de claves/SDK están declaradas.
pub fn rutas_certificacion() -> Vec<RutaCertificacion> {
    let mut rutas = vec![
        RutaCertificacion {
            ruta: "AAF semántica acotada",
            estado: "LISTO",
            detalle: "CompositionMob → TimelineMobSlot → Sequence → SourceClip/Filler con tiempos racionales e inventario conserva/transforma/abstiene (aaf-inventario)".into(),
            que_falta: "medir contra Avid Media Composer real (AAF de Avid y vuelta)",
        },
        RutaCertificacion {
            ruta: "FCPXML escritor/lector",
            estado: "LISTO",
            detalle: "roundtrip interno probado, vídeo/audio conectado, huecos, roles e inventario (sequence-fcpxml/fcpxml-inspect)".into(),
            que_falta: "importar en Final Cut real y reexportar comparando clips/tiempos",
        },
        ruta_sdk("RAW cine Blackmagic RAW", "EDIT_BRAW_SDK_DIR"),
        ruta_sdk("RAW cine RED R3D", "EDIT_R3D_SDK_DIR"),
        ruta_sdk("RAW cine Canon Cinema RAW", "EDIT_CANON_CRM_SDK_DIR"),
    ];
    for codec in ["VC-1", "DVCPRO HD", "DTS", "Dolby TrueHD", "HE-AAC"] {
        rutas.push(RutaCertificacion {
            ruta: match codec {
                "VC-1" => "Códec VC-1",
                "DVCPRO HD" => "Códec DVCPRO HD",
                "DTS" => "Códec DTS",
                "Dolby TrueHD" => "Códec Dolby TrueHD",
                _ => "Códec HE-AAC",
            },
            estado: "ABSTIENE",
            detalle: format!(
                "{codec} reconocido y nombrado en media-io::camara con su razón de derechos/conformidad; sin decodificador fingido"
            ),
            que_falta: "licencia verificada + corpus de conformidad medido, o SDK autorizado del dueño",
        });
    }
    rutas.push(if env_declarada("EDIT_VOICE_CORPUS_MANIFEST") {
        RutaCertificacion {
            ruta: "EdiT Voice corpus",
            estado: "PRESENTE",
            detalle: "manifiesto declarado; pipeline ingesta/alineación/entrenamiento base/pesos INT8-INT4/medición en gen-audio::pipeline_voz".into(),
            que_falta: "validar licencia/consentimiento del corpus real, entrenar y medir WER/CER + latencia",
        }
    } else {
        RutaCertificacion {
            ruta: "EdiT Voice corpus",
            estado: "FALTA",
            detalle: "sin EDIT_VOICE_CORPUS_MANIFEST; formantes disponibles y modelo base entrenable, neuronal abstiene nombrado".into(),
            que_falta: "corpus abierto/consentido con manifiesto de licencia/consentimiento y hashes",
        }
    });
    rutas.push(
        if env_declarada("EDIT_SIGN_CERT_THUMBPRINT") || env_declarada("EDIT_SIGN_PFX_PATH") {
            RutaCertificacion {
                ruta: "Firma Windows (Authenticode)",
                estado: "PRESENTE",
                detalle: "clave declarada por entorno (valor no leído); pipeline scripts/Sign-Studio.ps1 con verificación".into(),
                que_falta: "ejecutar Sign-Studio.ps1 -RequireSignature en Windows y verificar",
            }
        } else {
            RutaCertificacion {
                ruta: "Firma Windows (Authenticode)",
                estado: "FALTA",
                detalle: "sin clave declarada; instalador sin firmar, declarado (Install-Studio.ps1 -RequireSignature falla cerrado)".into(),
                que_falta: "certificado de firma de código + signtool",
            }
        },
    );
    rutas.push(if env_declarada("EDIT_APPLE_SIGN_IDENTITY") {
        RutaCertificacion {
            ruta: "Firma macOS (codesign/notary)",
            estado: "PRESENTE",
            detalle:
                "identidad declarada por entorno (valor no leído); pipeline scripts/sign-studio.sh"
                    .into(),
            que_falta: "ejecutar sign-studio.sh --exigir en un Mac y notarizar",
        }
    } else {
        RutaCertificacion {
            ruta: "Firma macOS (codesign/notary)",
            estado: "FALTA",
            detalle: "sin EDIT_APPLE_SIGN_IDENTITY".into(),
            que_falta: "cuenta Apple Developer + identidad Developer ID + perfil notarytool",
        }
    });
    let hay_dri = std::path::Path::new("/dev/dri").exists();
    rutas.push(RutaCertificacion {
        ruta: "GPU física / zero-copy / 4K60 / HDR",
        estado: if hay_dri { "PRESENTE" } else { "NOT_MEASURED" },
        detalle: format!(
            "/dev/dri {}; harness reproducible scripts/certificacion-gpu.sh + banco_4k60 (p50/p95/p99, checksum)",
            if hay_dri { "presente" } else { "ausente" }
        ),
        que_falta: "máquina física NVIDIA/AMD/Intel/Apple + monitor HDR: paridad GPU/CPU, p99 4K, residencia zero-copy contada, PQ/HLG medido",
    });
    rutas
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checklist_completo_y_honesto() {
        let rutas = rutas_certificacion();
        assert!(rutas.len() >= 14, "{}", rutas.len());
        for ruta in &rutas {
            assert!(
                matches!(
                    ruta.estado,
                    "LISTO" | "PRESENTE" | "ABSTIENE" | "FALTA" | "NOT_MEASURED"
                ),
                "{}: {}",
                ruta.ruta,
                ruta.estado
            );
            assert!(!ruta.detalle.is_empty() && !ruta.que_falta.is_empty());
        }
        // Los códecs frontera abstienen, nunca se declaran listos.
        for ruta in rutas.iter().filter(|r| r.ruta.starts_with("Códec")) {
            assert_eq!(ruta.estado, "ABSTIENE", "{}", ruta.ruta);
        }
        assert!(rutas.iter().any(|r| r.ruta.contains("AAF")));
        assert!(rutas.iter().any(|r| r.ruta.contains("FCPXML")));
    }
}

//! Runtime RAW de cine opcional, instalado por la persona.
//!
//! Patrón sin copiar SDK propietario: EdiT define un protocolo
//! propio (ABI v1, JSON por línea sobre stdin/stdout + archivo
//! RGB16LE de salida) y la persona aporta un ejecutable *helper*
//! construido por ella —o por el fabricante— contra el SDK que
//! instaló bajo su licencia (Blackmagic RAW / RED R3D / Canon
//! Cinema RAW). EdiT no copia, no descarga y no enlaza ningún
//! SDK: lanza el helper como proceso aislado (un fallo del código
//! propietario no tumba el editor), valida el handshake de
//! capacidades y cada cuadro devuelto (dimensiones acotadas,
//! tamaño exacto, huella SHA-256) antes de aceptarlo. Sin helper
//! declarado, abstención nombrada con la ruta de cierre.
//!
//! Declaración: `EDIT_RAW_RUNTIME_BRAW` / `EDIT_RAW_RUNTIME_R3D` /
//! `EDIT_RAW_RUNTIME_CRM` con la ruta del helper, o
//! `EDIT_RAW_RUNTIME_DIR` con `edit-raw-braw` / `edit-raw-r3d` /
//! `edit-raw-crm` dentro (`.exe` en Windows).
//!
//! Protocolo v1 (una petición por proceso, sin estado):
//! - Capacidades: `{"abi":1,"op":"capabilities"}` →
//!   `{"abi":1,"formatos":["braw"],"sdk":"<nombre y versión>"}`
//! - Decodificar: `{"abi":1,"op":"decode","formato":"braw",
//!   "path":"<clip>","frame":0,"out":"<archivo rgb16le>"}` →
//!   `{"abi":1,"ancho":W,"alto":H,"bytes":W*H*6,"sha256":"<hex>"}`
//!   y el archivo con RGB16 little-endian lineal, sin alfa.

use crate::{AbstencionRaw, FormatoRaw, ResultadoRaw};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const ABI_RUNTIME: u32 = 1;
/// Cotas del cuadro aceptado: ni 0 ni más que 16K por lado / 256 Mpx.
pub const MAX_LADO: u32 = 16_384;
pub const MAX_PIXELES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapacidadesRuntime {
    pub abi: u32,
    pub formatos: Vec<String>,
    pub sdk: String,
}

/// Cuadro decodificado por el runtime de la persona, ya validado.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CuadroRuntime {
    pub formato: FormatoRaw,
    pub ancho: u32,
    pub alto: u32,
    /// RGB16LE lineal (6 bytes/píxel), huella verificada.
    #[serde(skip)]
    pub rgb16le: Vec<u8>,
    pub sha256: String,
    pub sdk: String,
}

fn clave_formato(formato: FormatoRaw) -> Option<&'static str> {
    match formato {
        FormatoRaw::Braw => Some("braw"),
        FormatoRaw::R3d => Some("r3d"),
        FormatoRaw::Crm => Some("crm"),
        _ => None,
    }
}

/// Variable donde la persona declara su helper para este formato.
pub fn variable_runtime(formato: FormatoRaw) -> Option<&'static str> {
    match formato {
        FormatoRaw::Braw => Some("EDIT_RAW_RUNTIME_BRAW"),
        FormatoRaw::R3d => Some("EDIT_RAW_RUNTIME_R3D"),
        FormatoRaw::Crm => Some("EDIT_RAW_RUNTIME_CRM"),
        _ => None,
    }
}

/// Ruta del helper declarado (variable por formato o carpeta
/// común), sin comprobar existencia: eso lo hace el handshake.
pub fn helper_declarado(formato: FormatoRaw) -> Option<PathBuf> {
    let clave = clave_formato(formato)?;
    if let Some(v) = variable_runtime(formato)
        .and_then(std::env::var_os)
        .filter(|v| !v.is_empty())
    {
        return Some(PathBuf::from(v));
    }
    let dir = std::env::var_os("EDIT_RAW_RUNTIME_DIR").filter(|v| !v.is_empty())?;
    let nombre = if cfg!(target_os = "windows") {
        format!("edit-raw-{clave}.exe")
    } else {
        format!("edit-raw-{clave}")
    };
    Some(PathBuf::from(dir).join(nombre))
}

fn abstencion(codigo: &str, motivo: String, formato: FormatoRaw) -> AbstencionRaw {
    let variable = variable_runtime(formato).unwrap_or("EDIT_RAW_RUNTIME_DIR");
    AbstencionRaw::nueva(
        codigo,
        motivo,
        format!(
            "instalar el SDK del fabricante bajo su licencia (EdiT no lo copia ni \
             lo redistribuye), construir/aportar el helper del protocolo \
             edit-raw v{ABI_RUNTIME} contra ese SDK y declarar su ruta en {variable} \
             o EDIT_RAW_RUNTIME_DIR"
        ),
    )
}

fn invocar(helper: &Path, peticion: &serde_json::Value) -> Result<serde_json::Value, String> {
    let mut hijo = Command::new(helper)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("no se pudo lanzar el helper {}: {e}", helper.display()))?;
    hijo.stdin
        .as_mut()
        .ok_or("helper sin stdin")?
        .write_all(format!("{peticion}\n").as_bytes())
        .map_err(|e| format!("helper no aceptó la petición: {e}"))?;
    drop(hijo.stdin.take());
    let salida = hijo
        .wait_with_output()
        .map_err(|e| format!("helper no terminó: {e}"))?;
    if !salida.status.success() {
        return Err(format!(
            "helper salió con {}: {}",
            salida.status,
            String::from_utf8_lossy(&salida.stderr).trim()
        ));
    }
    let texto = String::from_utf8_lossy(&salida.stdout);
    let linea = texto
        .lines()
        .find(|l| !l.trim().is_empty())
        .ok_or("helper no respondió")?;
    serde_json::from_str(linea).map_err(|e| format!("respuesta del helper no es JSON v1: {e}"))
}

/// Handshake de capacidades con un helper concreto.
pub fn capacidades(helper: &Path) -> Result<CapacidadesRuntime, String> {
    let v = invocar(
        helper,
        &serde_json::json!({"abi": ABI_RUNTIME, "op": "capabilities"}),
    )?;
    let caps: CapacidadesRuntime =
        serde_json::from_value(v).map_err(|e| format!("capacidades inválidas: {e}"))?;
    if caps.abi != ABI_RUNTIME {
        return Err(format!(
            "ABI del helper {} incompatible con edit-raw v{ABI_RUNTIME}",
            caps.abi
        ));
    }
    Ok(caps)
}

/// Valida dimensiones/tamaño/huella de un cuadro devuelto. Pura:
/// la misma validación corre en tests sin helper propietario.
pub fn validar_cuadro(
    ancho: u32,
    alto: u32,
    bytes_declarados: u64,
    datos: &[u8],
    sha_declarado: &str,
) -> Result<String, String> {
    if ancho == 0 || alto == 0 || ancho > MAX_LADO || alto > MAX_LADO {
        return Err(format!("dimensiones fuera de cota: {ancho}x{alto}"));
    }
    let pixeles = u64::from(ancho) * u64::from(alto);
    if pixeles > MAX_PIXELES {
        return Err(format!("cuadro de {pixeles} píxeles supera la cota"));
    }
    let esperados = pixeles * 6;
    if bytes_declarados != esperados || datos.len() as u64 != esperados {
        return Err(format!(
            "tamaño RGB16LE {} (declarado {bytes_declarados}) != esperado {esperados}",
            datos.len()
        ));
    }
    let sha = format!("{:x}", Sha256::digest(datos));
    if !sha.eq_ignore_ascii_case(sha_declarado) {
        return Err("huella SHA-256 del cuadro no coincide con la declarada".into());
    }
    Ok(sha)
}

/// Decodifica un cuadro de RAW de cine con el helper declarado
/// por la persona. Sin helper, sin capacidad para el formato o
/// con cuadro inválido: abstención nombrada, nunca imagen fingida.
pub fn decodificar_via_runtime(
    formato: FormatoRaw,
    path: &Path,
    frame: u64,
) -> ResultadoRaw<CuadroRuntime> {
    let Some(clave) = clave_formato(formato) else {
        return Err(AbstencionRaw::nueva(
            "runtime_solo_cine",
            format!(
                "{} no usa runtime de cine; es RAW foto de la frontera propia",
                formato.nombre_editor()
            ),
            "decodificarlo como foto RAW en el editor",
        ));
    };
    let Some(helper) = helper_declarado(formato) else {
        return Err(abstencion(
            "runtime_ausente",
            format!(
                "{} reconocido; decodificarlo exige tu runtime opcional \
                 (helper contra el SDK del fabricante) y no has declarado ninguno",
                formato.nombre_editor()
            ),
            formato,
        ));
    };
    decodificar_con_helper(formato, clave, &helper, path, frame)
}

/// Igual que [`decodificar_via_runtime`] con helper explícito
/// (tests y superficie que ya resolvió la ruta).
pub fn decodificar_con_helper(
    formato: FormatoRaw,
    clave: &str,
    helper: &Path,
    path: &Path,
    frame: u64,
) -> ResultadoRaw<CuadroRuntime> {
    let caps = capacidades(helper).map_err(|e| abstencion("runtime_invalido", e, formato))?;
    if !caps.formatos.iter().any(|f| f == clave) {
        return Err(abstencion(
            "runtime_sin_formato",
            format!(
                "tu runtime ({}) no declara capacidad {clave}: declara {:?}",
                caps.sdk, caps.formatos
            ),
            formato,
        ));
    }
    let salida = std::env::temp_dir().join(format!(
        "edit-raw-{}-{}-{}.rgb16le",
        std::process::id(),
        clave,
        frame
    ));
    let respuesta = invocar(
        helper,
        &serde_json::json!({
            "abi": ABI_RUNTIME, "op": "decode", "formato": clave,
            "path": path.display().to_string(), "frame": frame,
            "out": salida.display().to_string(),
        }),
    );
    let resultado = (|| -> Result<CuadroRuntime, String> {
        let v = respuesta?;
        if v["abi"].as_u64() != Some(u64::from(ABI_RUNTIME)) {
            return Err("respuesta decode con ABI incompatible".into());
        }
        let ancho = v["ancho"].as_u64().ok_or("decode sin ancho")? as u32;
        let alto = v["alto"].as_u64().ok_or("decode sin alto")? as u32;
        let bytes = v["bytes"].as_u64().ok_or("decode sin bytes")?;
        let sha = v["sha256"].as_str().ok_or("decode sin sha256")?;
        let mut datos = Vec::new();
        std::fs::File::open(&salida)
            .and_then(|mut f| f.read_to_end(&mut datos))
            .map_err(|e| format!("cuadro del helper ilegible: {e}"))?;
        let sha = validar_cuadro(ancho, alto, bytes, &datos, sha)?;
        Ok(CuadroRuntime {
            formato,
            ancho,
            alto,
            rgb16le: datos,
            sha256: sha,
            sdk: caps.sdk.clone(),
        })
    })();
    let _ = std::fs::remove_file(&salida);
    resultado.map_err(|e| abstencion("runtime_cuadro_invalido", e, formato))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validacion_de_cuadro_acota_y_verifica_huella() {
        let datos = vec![7u8; 4 * 2 * 6];
        let sha = format!("{:x}", Sha256::digest(&datos));
        assert_eq!(validar_cuadro(4, 2, 48, &datos, &sha).unwrap(), sha);
        assert!(validar_cuadro(0, 2, 0, &[], &sha).is_err());
        assert!(validar_cuadro(4, 2, 47, &datos, &sha).is_err());
        assert!(validar_cuadro(4, 2, 48, &datos, "00").is_err());
        assert!(validar_cuadro(MAX_LADO + 1, 1, 6, &datos[..6], &sha).is_err());
    }

    #[test]
    fn sin_helper_abstencion_nombrada_con_ruta() {
        // Sin variables declaradas en el entorno de test.
        if helper_declarado(FormatoRaw::Braw).is_none() {
            let err =
                decodificar_via_runtime(FormatoRaw::Braw, Path::new("clip.braw"), 0).unwrap_err();
            assert_eq!(err.codigo, "runtime_ausente");
            assert!(err.ruta.contains("EDIT_RAW_RUNTIME_BRAW"), "{}", err.ruta);
            assert!(err.motivo.contains("no has declarado"));
        }
        // Foto no va por runtime de cine.
        let err = decodificar_via_runtime(FormatoRaw::Dng, Path::new("foto.dng"), 0).unwrap_err();
        assert_eq!(err.codigo, "runtime_solo_cine");
    }

    #[cfg(unix)]
    #[test]
    fn helper_de_la_persona_decodifica_y_se_valida_e2e() {
        use std::os::unix::fs::PermissionsExt;
        // Helper falso de la persona (sin SDK): responde el
        // protocolo v1 y escribe un cuadro 4x2 determinista.
        let dir = std::env::temp_dir().join(format!("edit-raw-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let helper = dir.join("edit-raw-braw");
        std::fs::write(
            &helper,
            "#!/bin/sh\n\
             read linea\n\
             case \"$linea\" in\n\
             *capabilities*) echo '{\"abi\":1,\"formatos\":[\"braw\"],\"sdk\":\"SDK falso de test\"}' ;;\n\
             *decode*)\n\
             out=$(echo \"$linea\" | sed -n 's/.*\"out\":\"\\([^\"]*\\)\".*/\\1/p')\n\
             head -c 48 /dev/zero | tr '\\0' '\\007' > \"$out\"\n\
             sha=$(sha256sum \"$out\" | cut -d' ' -f1)\n\
             echo \"{\\\"abi\\\":1,\\\"ancho\\\":4,\\\"alto\\\":2,\\\"bytes\\\":48,\\\"sha256\\\":\\\"$sha\\\"}\" ;;\n\
             esac\n",
        )
        .unwrap();
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
        let cuadro =
            decodificar_con_helper(FormatoRaw::Braw, "braw", &helper, Path::new("clip.braw"), 3)
                .unwrap();
        assert_eq!((cuadro.ancho, cuadro.alto), (4, 2));
        assert_eq!(cuadro.rgb16le.len(), 48);
        assert!(cuadro.rgb16le.iter().all(|b| *b == 7));
        assert_eq!(cuadro.sdk, "SDK falso de test");
        // Formato no declarado por el helper: abstención.
        let err = decodificar_con_helper(FormatoRaw::R3d, "r3d", &helper, Path::new("clip.r3d"), 0)
            .unwrap_err();
        assert_eq!(err.codigo, "runtime_sin_formato");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

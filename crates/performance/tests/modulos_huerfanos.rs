//! Inventario de módulos huérfanos: todo `.rs` de un crate del
//! workspace debe ser alcanzable desde una raíz (`src/lib.rs`,
//! `src/main.rs`, `src/bin/*`, `tests/*`, `examples/*`,
//! `benches/*`, `build.rs` o `path = "...rs"` de su Cargo.toml)
//! siguiendo declaraciones `mod nombre;` y `#[path = "..."]`.
//!
//! Nace de la regresión 2026-12-30: `performance::fisico`
//! (1470 líneas, commit 0e411eb no ancestro) faltaba entero en
//! consol sin que nada fallara. Si un archivo se copia sin su
//! `pub mod`, o un `mod` se borra dejando el archivo, este test
//! falla nombrando el huérfano. Alcance: `crates/*` más
//! `tools/*` y `providers/*` con Cargo.toml; `third_party/`
//! (vendored, manifiestos ajenos) queda fuera a propósito.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn raiz_workspace() -> PathBuf {
    // crates/performance -> raíz del repo.
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("CARGO_MANIFEST_DIR dentro del workspace")
        .to_path_buf()
}

fn crates_auditar(raiz: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    for grupo in ["crates", "tools", "providers"] {
        let dir = raiz.join(grupo);
        let Ok(entradas) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut sub: Vec<PathBuf> = entradas
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.join("Cargo.toml").is_file())
            .collect();
        sub.sort();
        v.extend(sub);
    }
    v
}

fn recoger_rs(dir: &Path, salida: &mut Vec<PathBuf>) {
    let Ok(entradas) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entradas.flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n != "target") {
                recoger_rs(&p, salida);
            }
        } else if p.extension().is_some_and(|x| x == "rs") {
            salida.push(p);
        }
    }
}

fn raices(crate_dir: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    for cand in ["src/lib.rs", "src/main.rs", "build.rs"] {
        let p = crate_dir.join(cand);
        if p.is_file() {
            v.push(p);
        }
    }
    for d in ["src/bin", "tests", "examples", "benches"] {
        let dir = crate_dir.join(d);
        let Ok(entradas) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entradas.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "rs") {
                v.push(p);
            } else if p.join("main.rs").is_file() {
                v.push(p.join("main.rs"));
            }
        }
    }
    // [[bin]]/[[test]]/... con path explícito en Cargo.toml.
    if let Ok(toml) = std::fs::read_to_string(crate_dir.join("Cargo.toml")) {
        for linea in toml.lines() {
            let linea = linea.trim();
            if let Some(resto) = linea.strip_prefix("path")
                && let Some((_, valor)) = resto.split_once('"')
                && let Some(ruta) = valor.split('"').next()
                && ruta.ends_with(".rs")
            {
                let p = crate_dir.join(ruta);
                if p.is_file() && !v.contains(&p) {
                    v.push(p);
                }
            }
        }
    }
    v
}

/// Declaraciones `mod nombre;` con su `#[path]` si lo hay.
/// Ignora líneas de comentario `//`; un `mod` dentro de un literal
/// de cadena daría un falso declarado-sin-archivo, no un falso ok.
fn declaraciones(texto: &str) -> Vec<(String, Option<String>)> {
    let limpio: String = texto
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let bytes = limpio.as_bytes();
    let mut salida = Vec::new();
    let mut i = 0;
    while i + 4 < bytes.len() {
        let es_mod = &bytes[i..i + 3] == b"mod"
            && (i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_'))
            && bytes[i + 3].is_ascii_whitespace();
        if !es_mod {
            i += 1;
            continue;
        }
        let resto = &limpio[i + 3..];
        let nombre: String = resto
            .trim_start()
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        let tras_nombre = resto.trim_start()[nombre.len()..].trim_start();
        if !nombre.is_empty() && tras_nombre.starts_with(';') {
            // #[path = "..."] en la ventana previa, sin ; } ni otro
            // mod entre el atributo y esta declaración.
            let ventana = &limpio[i.saturating_sub(200)..i];
            let path_attr = ventana.rfind("#[path").and_then(|pos| {
                let bloque = &ventana[pos..];
                if bloque.contains(';') || bloque.contains('}') || bloque.contains("mod ") {
                    return None;
                }
                let (_, valor) = bloque.split_once('"')?;
                valor.split('"').next().map(str::to_string)
            });
            salida.push((nombre, path_attr));
        }
        i += 3;
    }
    salida
}

fn resolver(
    archivo: &Path,
    nombre: &str,
    path_attr: &Option<String>,
    es_raiz: bool,
) -> Option<PathBuf> {
    let dir = archivo.parent()?;
    if let Some(p) = path_attr {
        let destino = dir.join(p);
        return destino.is_file().then_some(destino);
    }
    let base = archivo.file_name()?.to_string_lossy().into_owned();
    let mod_dir = if es_raiz || matches!(base.as_str(), "mod.rs" | "lib.rs" | "main.rs") {
        dir.to_path_buf()
    } else {
        dir.join(base.trim_end_matches(".rs"))
    };
    [
        mod_dir.join(format!("{nombre}.rs")),
        mod_dir.join(nombre).join("mod.rs"),
    ]
    .into_iter()
    .find(|cand| cand.is_file())
}

#[test]
fn ningun_rs_huerfano_en_el_workspace() {
    let raiz = raiz_workspace();
    let mut huerfanos: Vec<PathBuf> = Vec::new();
    let mut sin_archivo: Vec<String> = Vec::new();
    let mut total = 0usize;
    for crate_dir in crates_auditar(&raiz) {
        let mut todos = Vec::new();
        recoger_rs(&crate_dir, &mut todos);
        total += todos.len();
        let mut vistos: BTreeSet<PathBuf> = BTreeSet::new();
        let mut pila: Vec<(PathBuf, bool)> =
            raices(&crate_dir).into_iter().map(|r| (r, true)).collect();
        while let Some((archivo, es_raiz)) = pila.pop() {
            let archivo = archivo.canonicalize().unwrap_or_else(|_| archivo.clone());
            if !vistos.insert(archivo.clone()) {
                continue;
            }
            let Ok(texto) = std::fs::read_to_string(&archivo) else {
                continue;
            };
            for (nombre, path_attr) in declaraciones(&texto) {
                match resolver(&archivo, &nombre, &path_attr, es_raiz) {
                    Some(destino) => pila.push((destino, false)),
                    None => sin_archivo.push(format!(
                        "{} declara `mod {nombre};` sin archivo resoluble",
                        archivo.display()
                    )),
                }
            }
        }
        for rs in todos {
            let canon = rs.canonicalize().unwrap_or_else(|_| rs.clone());
            if !vistos.contains(&canon) {
                huerfanos.push(rs);
            }
        }
    }
    eprintln!(
        "inventario: {total} archivos .rs auditados, {} huérfanos",
        huerfanos.len()
    );
    assert!(
        sin_archivo.is_empty(),
        "declaraciones sin archivo:\n{}",
        sin_archivo.join("\n")
    );
    assert!(
        huerfanos.is_empty(),
        "módulos huérfanos (.rs no declarado desde ninguna raíz; \
         declara su `mod` o borra el archivo):\n{}",
        huerfanos
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    );
}

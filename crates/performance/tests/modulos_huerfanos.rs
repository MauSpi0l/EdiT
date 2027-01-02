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

/// Raíces de producto declaradas: ejecutables que el usuario lanza,
/// no librerías a la espera de consumidor. Todo lo demás en
/// `crates/*` debe tener al menos un consumidor real en
/// `[dependencies]` de otro crate del workspace (las
/// dev-dependencies no cuentan: un crate usado solo por tests de
/// otro sigue huérfano en el producto). Un `[[bin]]` de banco
/// (p. ej. el antiguo edit-bench de douno-edit-analysis, huérfano
/// hasta el paquete A) no exime: medir no es consumir.
const RAICES_PRODUCTO: &[(&str, &str)] = &[
    ("douno", "CLI heredada del editor"),
    ("douno-studio", "Studio: escritorio y CLI de journal"),
];

fn nombre_paquete(toml: &str) -> Option<String> {
    let mut en_package = false;
    for linea in toml.lines() {
        let l = linea.trim();
        if l.starts_with('[') {
            en_package = l == "[package]";
            continue;
        }
        if en_package && let Some(resto) = l.strip_prefix("name") {
            let (_, valor) = resto.split_once('"')?;
            return valor.split('"').next().map(str::to_string);
        }
    }
    None
}

/// Dependencias de producción declaradas en un Cargo.toml:
/// claves de `[dependencies]` y `[target.*.dependencies]`, nunca
/// `[dev-dependencies]` ni `[build-dependencies]`.
fn dependencias_produccion(toml: &str) -> Vec<String> {
    let mut salida = Vec::new();
    let mut activa = false;
    for linea in toml.lines() {
        let l = linea.trim();
        if l.starts_with('[') {
            activa = l == "[dependencies]"
                || (l.starts_with("[target.") && l.ends_with(".dependencies]"));
            continue;
        }
        if !activa || l.is_empty() || l.starts_with('#') {
            continue;
        }
        // `nombre = ...` o `nombre.workspace = true`.
        let clave = l.split(['=', ' ', '\t']).next().unwrap_or("");
        let clave = clave
            .trim_matches('"')
            .strip_suffix(".workspace")
            .unwrap_or(clave);
        if !clave.is_empty() {
            salida.push(clave.to_string());
        }
    }
    salida
}

#[test]
fn ningun_crate_sin_consumidor() {
    let raiz = raiz_workspace();
    // Sujetos: crates/* del workspace principal. tools/ y
    // providers/ son workspaces propios con su main (raíces
    // externas); cuentan como consumidores, no como sujetos.
    let mut sujetos: Vec<(String, PathBuf)> = Vec::new();
    let mut consumidores: Vec<(String, Vec<String>)> = Vec::new();
    for crate_dir in crates_auditar(&raiz) {
        let toml =
            std::fs::read_to_string(crate_dir.join("Cargo.toml")).expect("Cargo.toml legible");
        let Some(nombre) = nombre_paquete(&toml) else {
            continue;
        };
        consumidores.push((nombre.clone(), dependencias_produccion(&toml)));
        if crate_dir.parent().is_some_and(|p| p.ends_with("crates")) {
            sujetos.push((nombre, crate_dir));
        }
    }
    assert!(!sujetos.is_empty(), "sin crates que auditar");
    let mut huerfanos = Vec::new();
    for (nombre, dir) in &sujetos {
        if RAICES_PRODUCTO.iter().any(|(n, _)| n == nombre) {
            continue;
        }
        let consumido = consumidores
            .iter()
            .any(|(otro, deps)| otro != nombre && deps.iter().any(|d| d == nombre));
        if !consumido {
            huerfanos.push(format!(
                "{nombre} ({}) sin consumidor en [dependencies] de otro crate",
                dir.display()
            ));
        }
    }
    eprintln!(
        "inventario crates: {} sujetos, {} raíces de producto, {} huérfanos",
        sujetos.len(),
        RAICES_PRODUCTO.len(),
        huerfanos.len()
    );
    assert!(
        huerfanos.is_empty(),
        "crates huérfanos (conéctalos a un consumidor real de \
         studio/CLI o retíralos con evidencia de duplicación; un \
         bin de banco no cuenta como consumidor):\n{}",
        huerfanos.join("\n")
    );
}

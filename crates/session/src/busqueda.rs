//! Búsqueda universal de operaciones con ranking determinista.
//!
//! Existía: atajos y paneles por espacio (Luma/DOUNO) en la
//! superficie, y las operaciones del journal (`Command`) más las de
//! sesión (deshacer/rehacer/snapshot) sin ningún descubrimiento
//! unificado: quien no sabía dónde vivía una operación no la
//! encontraba. No había paleta de comandos ni búsqueda en ningún
//! crate.
//!
//! Esto cierra el núcleo determinista de esa búsqueda, listo para
//! que la superficie lo pinte sin inventar ranking propio:
//!
//! - Catálogo de las operaciones reales que esta sesión ejecuta
//!   (las 11 de `Command` + historia/proyecto), cada una con
//!   espacios donde vive, nivel de divulgación progresiva, atajo
//!   solo cuando ya existe en la superficie (Ctrl+K, Ctrl+Z,
//!   Ctrl+Shift+Z, Supr), reversibilidad por journal y clase de
//!   coste computacional declarada.
//! - Ranking entero y explicable: cada resultado lleva los motivos
//!   de su puntuación. Insensible a mayúsculas y acentos, tokens
//!   con AND, sinónimos en español de editor.
//! - Contexto honesto: lo que no se puede hacer ahora (deshacer sin
//!   historia, cortar sin selección, operación solo-DOUNO buscada
//!   desde Luma) aparece con su motivo nombrado, nunca desaparece
//!   en silencio ni se sustituye por otra cosa. La divulgación
//!   progresiva filtra las sugerencias sin consulta; buscar algo
//!   por su nombre lo revela aunque supere el nivel visible.
//! - Extensible: [`buscar_en`] acepta catálogos de la superficie
//!   (paneles, efectos, plugins) validados en cotas, con el mismo
//!   ranking; ids duplicados o entradas imposibles se rechazan.
//!
//! Sin IA, sin flotantes en el ranking, sin pánicos con Unicode.

use super::Status;
use douno_core::Result;
use serde::{Deserialize, Serialize};

pub const MAX_CONSULTA_CARACTERES: usize = 128;
pub const MAX_CATALOGO: usize = 512;
pub const MAX_RESULTADOS: usize = 50;

/// Espacio del editor. Luma y DOUNO comparten motor y journal;
/// solo cambia qué operaciones se ofrecen en cada sitio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Espacio {
    Luma,
    Douno,
}

impl Espacio {
    pub fn nombre(self) -> &'static str {
        match self {
            Espacio::Luma => "Luma",
            Espacio::Douno => "DOUNO",
        }
    }
}

/// Nivel de divulgación progresiva: lo esencial se ve siempre, lo
/// experto no estorba hasta que se pide o se busca por nombre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Nivel {
    Esencial,
    Profesional,
    Experto,
}

impl Nivel {
    pub fn nombre(self) -> &'static str {
        match self {
            Nivel::Esencial => "esencial",
            Nivel::Profesional => "profesional",
            Nivel::Experto => "experto",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Categoria {
    Edicion,
    Historia,
    Proyecto,
    Pistas,
    /// Sonido y generación de audio (superficie Luma/DOUNO).
    Sonido,
    /// Efectos, movimiento y color del panel experto.
    Efectos,
}

/// Coste computacional declarado de la operación, para que la
/// superficie lo muestre antes de ejecutarla (calidad/velocidad/
/// consumo a la vista, sin medir humo: es la clase, no un tiempo).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaseCoste {
    /// Trabajo constante sobre el journal.
    Instantaneo,
    /// Reaplica o serializa revisiones del journal.
    PorRevision,
}

impl ClaseCoste {
    pub fn descripcion(self) -> &'static str {
        match self {
            ClaseCoste::Instantaneo => "instantáneo",
            ClaseCoste::PorRevision => "proporcional a las revisiones del proyecto",
        }
    }
}

/// Qué necesita la operación para poder ejecutarse ahora.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Requisito {
    Ninguno,
    Seleccion,
    DeshacerDisponible,
    RehacerDisponible,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Operacion {
    pub id: String,
    pub titulo: String,
    pub descripcion: String,
    pub sinonimos: Vec<String>,
    pub categoria: Categoria,
    pub espacios: Vec<Espacio>,
    pub nivel: Nivel,
    /// Solo atajos que ya existen en la superficie; no se inventan.
    pub atajo: Option<String>,
    /// Deshacible exacto por el journal de sesión.
    pub reversible: bool,
    pub coste: ClaseCoste,
    pub requisito: Requisito,
}

/// Contexto vivo contra el que se ordena y se juzga disponibilidad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextoBusqueda {
    pub espacio: Espacio,
    pub nivel_maximo_visible: Nivel,
    pub hay_seleccion: bool,
    pub deshacer: usize,
    pub rehacer: usize,
}

impl ContextoBusqueda {
    /// Contexto desde el estado real de la sesión: deshacer/rehacer
    /// salen del journal, no de una suposición de la superficie.
    pub fn desde_estado(
        espacio: Espacio,
        nivel_maximo_visible: Nivel,
        hay_seleccion: bool,
        estado: &Status,
    ) -> Self {
        Self {
            espacio,
            nivel_maximo_visible,
            hay_seleccion,
            deshacer: estado.undo,
            rehacer: estado.redo,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResultadoBusqueda {
    pub operacion: Operacion,
    /// Entero determinista; mayor primero. Los motivos lo explican.
    pub puntuacion: i64,
    pub motivos: Vec<String>,
    pub disponible: bool,
    /// Abstención nombrada cuando no se puede ejecutar ahora.
    pub motivo_no_disponible: Option<String>,
}

// Constructor interno del catálogo: un argumento por campo
// declarado de la operación, sin estado oculto.
#[allow(clippy::too_many_arguments)]
fn op(
    id: &str,
    titulo: &str,
    descripcion: &str,
    sinonimos: &[&str],
    categoria: Categoria,
    espacios: &[Espacio],
    nivel: Nivel,
    atajo: Option<&str>,
    reversible: bool,
    coste: ClaseCoste,
    requisito: Requisito,
) -> Operacion {
    Operacion {
        id: id.into(),
        titulo: titulo.into(),
        descripcion: descripcion.into(),
        sinonimos: sinonimos.iter().map(|s| s.to_string()).collect(),
        categoria,
        espacios: espacios.to_vec(),
        nivel,
        atajo: atajo.map(str::to_string),
        reversible,
        coste,
        requisito,
    }
}

/// Catálogo de las operaciones que esta sesión ejecuta de verdad:
/// las 11 variantes de `douno_core::Command` y las de historia/
/// proyecto de `Session`. Nada declarado que no exista.
pub fn catalogo_sesion() -> Vec<Operacion> {
    use Categoria::*;
    use ClaseCoste::*;
    use Espacio::*;
    use Nivel::*;
    use Requisito::*;
    let ambos = [Luma, Douno];
    let douno = [Douno];
    vec![
        op(
            "insertar_clip",
            "Insertar clip",
            "Coloca un clip en una pista en el fotograma indicado",
            &["añadir clip", "poner clip", "insert"],
            Edicion,
            &ambos,
            Esencial,
            None,
            true,
            Instantaneo,
            Ninguno,
        ),
        op(
            "quitar_clip",
            "Quitar clip",
            "Retira el clip seleccionado de su pista",
            &["borrar clip", "eliminar clip", "suprimir"],
            Edicion,
            &ambos,
            Esencial,
            Some("Supr"),
            true,
            Instantaneo,
            Seleccion,
        ),
        op(
            "mover_clip",
            "Mover clip",
            "Desplaza el clip seleccionado a otro fotograma",
            &["desplazar clip", "arrastrar clip"],
            Edicion,
            &ambos,
            Esencial,
            None,
            true,
            Instantaneo,
            Seleccion,
        ),
        op(
            "recortar_clip",
            "Recortar clip",
            "Ajusta el inicio y la duración del clip seleccionado",
            &["acortar", "extender", "trim", "bordes"],
            Edicion,
            &ambos,
            Profesional,
            None,
            true,
            Instantaneo,
            Seleccion,
        ),
        op(
            "cortar_clip",
            "Cortar clip en el cursor",
            "Parte el clip seleccionado en dos en el fotograma del cursor",
            &["dividir", "partir", "split", "corte"],
            Edicion,
            &ambos,
            Esencial,
            Some("Ctrl+K"),
            true,
            Instantaneo,
            Seleccion,
        ),
        op(
            "bloquear_clip",
            "Bloquear clip",
            "Protege el clip para que ninguna edición lo mueva",
            &["proteger", "candado", "lock", "fijar"],
            Edicion,
            &ambos,
            Profesional,
            None,
            true,
            Instantaneo,
            Seleccion,
        ),
        op(
            "anadir_pista",
            "Añadir pista",
            "Crea una pista nueva de video o audio",
            &["nueva pista", "track", "canal"],
            Pistas,
            &ambos,
            Profesional,
            None,
            true,
            Instantaneo,
            Ninguno,
        ),
        op(
            "recorte_ripple",
            "Recorte ripple",
            "Recorta el clip y arrastra todo lo que sigue en la pista",
            &["ripple", "arrastrar siguientes", "cerrar hueco"],
            Edicion,
            &douno,
            Experto,
            None,
            true,
            Instantaneo,
            Seleccion,
        ),
        op(
            "desplazar_corte_roll",
            "Desplazar corte entre vecinos (roll)",
            "Mueve el punto de corte entre dos clips vecinos sin mover el resto",
            &["roll", "rodar corte", "punto de edición"],
            Edicion,
            &douno,
            Experto,
            None,
            true,
            Instantaneo,
            Seleccion,
        ),
        op(
            "deslizar_contenido_slip",
            "Deslizar contenido (slip)",
            "Cambia qué parte de la fuente se ve sin mover el clip",
            &["slip", "deslizar fuente"],
            Edicion,
            &douno,
            Experto,
            None,
            true,
            Instantaneo,
            Seleccion,
        ),
        op(
            "desplazar_entre_vecinos_slide",
            "Desplazar clip entre vecinos (slide)",
            "Mueve el clip recortando a sus vecinos para compensar",
            &["slide", "desplazar entre vecinos"],
            Edicion,
            &douno,
            Experto,
            None,
            true,
            Instantaneo,
            Seleccion,
        ),
        op(
            "deshacer",
            "Deshacer",
            "Revierte la última edición del journal, exacta",
            &["undo", "atrás", "revertir"],
            Historia,
            &ambos,
            Esencial,
            Some("Ctrl+Z"),
            true,
            PorRevision,
            DeshacerDisponible,
        ),
        op(
            "rehacer",
            "Rehacer",
            "Vuelve a aplicar la edición deshecha",
            &["redo", "adelante"],
            Historia,
            &ambos,
            Esencial,
            Some("Ctrl+Shift+Z"),
            true,
            PorRevision,
            RehacerDisponible,
        ),
        op(
            "guardar_snapshot",
            "Guardar punto de recuperación",
            "Publica una foto del estado para reabrir sin reaplicar todo; no altera el proyecto",
            &["snapshot", "foto del estado", "checkpoint"],
            Proyecto,
            &ambos,
            Profesional,
            None,
            false,
            PorRevision,
            Ninguno,
        ),
        op(
            "verificar_integridad",
            "Verificar integridad del proyecto",
            "Comprueba la cadena de revisiones sin tocar nada y localiza el primer daño",
            &["integridad", "comprobar", "diagnóstico", "hash"],
            Proyecto,
            &ambos,
            Profesional,
            None,
            false,
            PorRevision,
            Ninguno,
        ),
        op(
            "recuperar_proyecto",
            "Recuperar proyecto dañado",
            "Copia el prefijo válido de revisiones a un proyecto nuevo; el original queda intacto",
            &["recuperar", "rescatar", "reparar"],
            Proyecto,
            &ambos,
            Profesional,
            None,
            false,
            PorRevision,
            Ninguno,
        ),
    ]
}

/// Minúsculas, sin acentos, separadores a espacio. Determinista y
/// total sobre cualquier Unicode (lo desconocido separa tokens).
fn normalizar(texto: &str) -> String {
    let mut out = String::with_capacity(texto.len());
    for c in texto.chars() {
        for minuscula in c.to_lowercase() {
            let simple = match minuscula {
                'á' | 'à' | 'ä' | 'â' => 'a',
                'é' | 'è' | 'ë' | 'ê' => 'e',
                'í' | 'ì' | 'ï' | 'î' => 'i',
                'ó' | 'ò' | 'ö' | 'ô' => 'o',
                'ú' | 'ù' | 'ü' | 'û' => 'u',
                'ñ' => 'n',
                'ç' => 'c',
                c if c.is_alphanumeric() => c,
                _ => ' ',
            };
            if simple == ' ' {
                if !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
            } else {
                out.push(simple);
            }
        }
    }
    out.trim_end().to_string()
}

fn es_subsecuencia(aguja: &str, pajar: &str) -> bool {
    let mut resto = pajar.chars();
    aguja.chars().all(|c| resto.any(|p| p == c))
}

/// Mejor puntuación de un token contra un campo, con su motivo.
fn puntuar_token(token: &str, operacion: &Operacion) -> Option<(i64, String)> {
    let titulo = normalizar(&operacion.titulo);
    let tokens_titulo: Vec<&str> = titulo.split(' ').collect();
    if tokens_titulo.contains(&token) {
        return Some((100, format!("«{token}» está en el título")));
    }
    if tokens_titulo.iter().any(|t| t.starts_with(token)) {
        return Some((70, format!("«{token}» empieza una palabra del título")));
    }
    let sinonimos: Vec<String> = operacion.sinonimos.iter().map(|s| normalizar(s)).collect();
    if sinonimos.iter().any(|s| s.split(' ').any(|t| t == token)) {
        return Some((60, format!("«{token}» es un sinónimo de la operación")));
    }
    if titulo.contains(token) {
        return Some((50, format!("«{token}» aparece en el título")));
    }
    if sinonimos
        .iter()
        .any(|s| s.split(' ').any(|t| t.starts_with(token)))
    {
        return Some((45, format!("«{token}» empieza un sinónimo")));
    }
    if sinonimos.iter().any(|s| s.contains(token)) {
        return Some((30, format!("«{token}» aparece en un sinónimo")));
    }
    if token.chars().count() >= 3 && es_subsecuencia(token, &titulo.replace(' ', "")) {
        return Some((25, format!("«{token}» encaja por letras en el título")));
    }
    let descripcion = normalizar(&operacion.descripcion);
    if descripcion.split(' ').any(|t| t == token) {
        return Some((20, format!("«{token}» está en la descripción")));
    }
    if descripcion.split(' ').any(|t| t.starts_with(token)) {
        return Some((
            12,
            format!("«{token}» empieza una palabra de la descripción"),
        ));
    }
    None
}

fn validar_catalogo(catalogo: &[Operacion]) -> Result<()> {
    if catalogo.len() > MAX_CATALOGO {
        return Err(format!(
            "operation catalog too large ({} > {MAX_CATALOGO})",
            catalogo.len()
        )
        .into());
    }
    let mut ids: Vec<&str> = Vec::with_capacity(catalogo.len());
    for operacion in catalogo {
        if operacion.id.is_empty()
            || operacion.id.len() > 64
            || !operacion
                .id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            return Err(format!("invalid operation id {:?}", operacion.id).into());
        }
        if operacion.titulo.trim().is_empty() || operacion.titulo.chars().count() > 120 {
            return Err(format!("invalid operation title for {}", operacion.id).into());
        }
        if operacion.espacios.is_empty() {
            return Err(format!(
                "operation {} lives in no space; declare Luma and/or DOUNO",
                operacion.id
            )
            .into());
        }
        if ids.contains(&operacion.id.as_str()) {
            return Err(format!("duplicate operation id {}", operacion.id).into());
        }
        ids.push(&operacion.id);
    }
    Ok(())
}

fn disponibilidad(operacion: &Operacion, contexto: &ContextoBusqueda) -> Option<String> {
    if !operacion.espacios.contains(&contexto.espacio) {
        let donde: Vec<&str> = operacion.espacios.iter().map(|e| e.nombre()).collect();
        return Some(format!(
            "solo vive en {}; cambia de espacio para usarla",
            donde.join(" y ")
        ));
    }
    match operacion.requisito {
        Requisito::Ninguno => None,
        Requisito::Seleccion if !contexto.hay_seleccion => {
            Some("selecciona primero un clip".into())
        }
        Requisito::DeshacerDisponible if contexto.deshacer == 0 => {
            Some("no hay ninguna edición que deshacer".into())
        }
        Requisito::RehacerDisponible if contexto.rehacer == 0 => {
            Some("no hay ninguna edición deshecha que rehacer".into())
        }
        _ => None,
    }
}

/// Busca en un catálogo dado (extensibilidad de la superficie) con
/// el mismo ranking determinista. Consulta vacía = sugerencias
/// contextuales dentro del nivel visible y disponibles ahora.
pub fn buscar_en(
    catalogo: &[Operacion],
    consulta: &str,
    contexto: &ContextoBusqueda,
    limite: usize,
) -> Result<Vec<ResultadoBusqueda>> {
    if consulta.chars().count() > MAX_CONSULTA_CARACTERES {
        return Err(
            format!("search query too long (max {MAX_CONSULTA_CARACTERES} characters)").into(),
        );
    }
    validar_catalogo(catalogo)?;
    let limite = limite.clamp(1, MAX_RESULTADOS);
    let consulta_norm = normalizar(consulta);
    let tokens: Vec<&str> = consulta_norm.split(' ').filter(|t| !t.is_empty()).collect();
    let mut resultados: Vec<ResultadoBusqueda> = Vec::new();
    for operacion in catalogo {
        let motivo_no_disponible = disponibilidad(operacion, contexto);
        let disponible = motivo_no_disponible.is_none();
        let (mut puntuacion, mut motivos) = if tokens.is_empty() {
            // Divulgación progresiva: sin consulta solo se sugiere
            // lo visible en el nivel actual y usable ahora.
            if !disponible || operacion.nivel > contexto.nivel_maximo_visible {
                continue;
            }
            let base = match operacion.nivel {
                Nivel::Esencial => 30,
                Nivel::Profesional => 20,
                Nivel::Experto => 10,
            };
            (
                base,
                vec![format!(
                    "sugerencia {} en {}",
                    operacion.nivel.nombre(),
                    contexto.espacio.nombre()
                )],
            )
        } else {
            let mut total = 0i64;
            let mut motivos = Vec::new();
            let mut encaja = true;
            for token in &tokens {
                match puntuar_token(token, operacion) {
                    Some((puntos, motivo)) => {
                        total += puntos;
                        motivos.push(motivo);
                    }
                    None => {
                        encaja = false;
                        break;
                    }
                }
            }
            if !encaja {
                continue;
            }
            let titulo = normalizar(&operacion.titulo);
            if titulo == consulta_norm {
                total += 200;
                motivos.push("coincidencia exacta con el título".into());
            } else if titulo.starts_with(&consulta_norm) {
                total += 120;
                motivos.push("el título empieza por la búsqueda".into());
            } else if titulo.contains(&consulta_norm) {
                total += 60;
                motivos.push("la búsqueda aparece entera en el título".into());
            }
            if operacion.nivel > contexto.nivel_maximo_visible {
                motivos.push(format!(
                    "nivel {} fuera del visible: buscarla por nombre la revela",
                    operacion.nivel.nombre()
                ));
            }
            (total, motivos)
        };
        if operacion.espacios.contains(&contexto.espacio) {
            puntuacion += 15;
            motivos.push(format!("vive en {}", contexto.espacio.nombre()));
        }
        resultados.push(ResultadoBusqueda {
            operacion: operacion.clone(),
            puntuacion,
            motivos,
            disponible,
            motivo_no_disponible,
        });
    }
    // Orden total determinista: puntuación, disponibilidad, título
    // normalizado e id. Mismo catálogo + misma consulta + mismo
    // contexto = mismo orden, siempre.
    resultados.sort_by(|a, b| {
        b.puntuacion
            .cmp(&a.puntuacion)
            .then(b.disponible.cmp(&a.disponible))
            .then(normalizar(&a.operacion.titulo).cmp(&normalizar(&b.operacion.titulo)))
            .then(a.operacion.id.cmp(&b.operacion.id))
    });
    resultados.truncate(limite);
    Ok(resultados)
}

/// Búsqueda universal sobre el catálogo de la sesión.
pub fn buscar(
    consulta: &str,
    contexto: &ContextoBusqueda,
    limite: usize,
) -> Result<Vec<ResultadoBusqueda>> {
    buscar_en(&catalogo_sesion(), consulta, contexto, limite)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contexto() -> ContextoBusqueda {
        ContextoBusqueda {
            espacio: Espacio::Douno,
            nivel_maximo_visible: Nivel::Profesional,
            hay_seleccion: true,
            deshacer: 2,
            rehacer: 1,
        }
    }
    fn ids(resultados: &[ResultadoBusqueda]) -> Vec<&str> {
        resultados.iter().map(|r| r.operacion.id.as_str()).collect()
    }

    #[test]
    fn catalogo_cubre_las_operaciones_reales() {
        let catalogo = catalogo_sesion();
        // 11 Command + deshacer/rehacer/snapshot/verificar/recuperar.
        assert_eq!(catalogo.len(), 16);
        validar_catalogo(&catalogo).unwrap();
        // Atajos solo los que ya existen en la superficie.
        let atajos: Vec<&str> = catalogo.iter().filter_map(|o| o.atajo.as_deref()).collect();
        assert_eq!(atajos, ["Supr", "Ctrl+K", "Ctrl+Z", "Ctrl+Shift+Z"]);
    }

    #[test]
    fn ranking_exacto_acentos_y_sinonimos() {
        let ctx = contexto();
        // Exacta gana; acentos y mayúsculas no importan.
        let r = buscar("DESHACER", &ctx, 10).unwrap();
        assert_eq!(r[0].operacion.id, "deshacer");
        assert!(r[0].motivos.iter().any(|m| m.contains("exacta")));
        // Sinónimo de editor encuentra la operación.
        let r = buscar("dividir", &ctx, 10).unwrap();
        assert_eq!(r[0].operacion.id, "cortar_clip");
        // «añadir pista» con acento y sin él, mismo resultado.
        let con = buscar("añadir pista", &ctx, 10).unwrap();
        let sin = buscar("anadir pista", &ctx, 10).unwrap();
        assert_eq!(ids(&con), ids(&sin));
        assert_eq!(con[0].operacion.id, "anadir_pista");
        // Tokens con AND: «clip» solo da muchos, «cortar clip» afina.
        let r = buscar("cortar clip", &ctx, 10).unwrap();
        assert_eq!(r[0].operacion.id, "cortar_clip");
        assert!(buscar("cortar inexistente", &ctx, 10).unwrap().is_empty());
        // Subsecuencia por letras como último recurso.
        let r = buscar("dshcr", &ctx, 10).unwrap();
        assert!(ids(&r).contains(&"deshacer"));
    }

    #[test]
    fn determinista_y_orden_total() {
        let ctx = contexto();
        let a = buscar("clip", &ctx, 50).unwrap();
        let b = buscar("clip", &ctx, 50).unwrap();
        assert_eq!(a, b);
        assert!(a.len() > 5);
        for par in a.windows(2) {
            assert!(par[0].puntuacion >= par[1].puntuacion);
        }
        // El límite se acota sin pánico.
        assert_eq!(buscar("clip", &ctx, 0).unwrap().len(), 1);
        assert!(buscar("clip", &ctx, usize::MAX).unwrap().len() <= MAX_RESULTADOS);
    }

    #[test]
    fn contexto_abstiene_nombrado_sin_ocultar() {
        // Sin historia ni selección: aparece, no disponible, con motivo.
        let ctx = ContextoBusqueda {
            hay_seleccion: false,
            deshacer: 0,
            rehacer: 0,
            ..contexto()
        };
        let r = buscar("deshacer", &ctx, 10).unwrap();
        assert_eq!(r[0].operacion.id, "deshacer");
        assert!(!r[0].disponible);
        assert!(
            r[0].motivo_no_disponible
                .as_ref()
                .unwrap()
                .contains("deshacer")
        );
        let r = buscar("cortar", &ctx, 10).unwrap();
        assert!(!r[0].disponible);
        assert!(
            r[0].motivo_no_disponible
                .as_ref()
                .unwrap()
                .contains("selecciona")
        );
        // Operación solo-DOUNO buscada desde Luma: visible con motivo.
        let ctx = ContextoBusqueda {
            espacio: Espacio::Luma,
            ..contexto()
        };
        let r = buscar("ripple", &ctx, 10).unwrap();
        assert_eq!(r[0].operacion.id, "recorte_ripple");
        assert!(!r[0].disponible);
        assert!(
            r[0].motivo_no_disponible
                .as_ref()
                .unwrap()
                .contains("DOUNO")
        );
    }

    #[test]
    fn divulgacion_progresiva_en_sugerencias() {
        // Sin consulta: solo nivel visible, disponible y en el espacio.
        let ctx = ContextoBusqueda {
            nivel_maximo_visible: Nivel::Esencial,
            deshacer: 0,
            rehacer: 0,
            hay_seleccion: false,
            ..contexto()
        };
        let r = buscar("", &ctx, 50).unwrap();
        assert!(!r.is_empty());
        assert!(r.iter().all(|x| x.disponible));
        assert!(r.iter().all(|x| x.operacion.nivel == Nivel::Esencial));
        assert!(!ids(&r).contains(&"deshacer"));
        assert!(!ids(&r).contains(&"recorte_ripple"));
        // Pero buscarla por nombre revela la experta, con el motivo.
        let r = buscar("ripple", &ctx, 10).unwrap();
        assert_eq!(r[0].operacion.id, "recorte_ripple");
        assert!(r[0].motivos.iter().any(|m| m.contains("revela")));
    }

    #[test]
    fn catalogo_externo_validado_y_mismo_ranking() {
        let ctx = contexto();
        let mut catalogo = catalogo_sesion();
        catalogo.push(op(
            "panel_color",
            "Panel de color",
            "Ruedas y curvas del plano seleccionado",
            &["color", "etalonaje"],
            Categoria::Edicion,
            &[Espacio::Douno],
            Nivel::Profesional,
            None,
            true,
            ClaseCoste::Instantaneo,
            Requisito::Seleccion,
        ));
        let r = buscar_en(&catalogo, "etalonaje", &ctx, 10).unwrap();
        assert_eq!(r[0].operacion.id, "panel_color");
        // Duplicado e id imposible se rechazan nombrados.
        catalogo.push(catalogo[0].clone());
        assert!(
            buscar_en(&catalogo, "clip", &ctx, 10)
                .unwrap_err()
                .to_string()
                .contains("duplicate")
        );
        let malo = vec![op(
            "Con Mayúsculas",
            "X",
            "y",
            &[],
            Categoria::Edicion,
            &[Espacio::Luma],
            Nivel::Esencial,
            None,
            true,
            ClaseCoste::Instantaneo,
            Requisito::Ninguno,
        )];
        assert!(buscar_en(&malo, "x", &ctx, 10).is_err());
    }

    #[test]
    fn bordes_sin_panico() {
        let ctx = contexto();
        assert!(buscar(&"x".repeat(MAX_CONSULTA_CARACTERES + 1), &ctx, 10).is_err());
        // Unicode, emoji y controles: se normalizan, no explotan.
        let r = buscar("🎬 cortar\u{0} clip ñ", &ctx, 10).unwrap();
        let _ = r;
        assert!(
            buscar("   ", &ctx, 10)
                .unwrap()
                .iter()
                .all(|x| x.disponible)
        );
    }

    #[test]
    fn contexto_desde_estado_real() {
        let estado = Status {
            revision: 5,
            cursor: 3,
            undo: 3,
            redo: 2,
            head: "abc".into(),
            snapshots: 1,
        };
        let ctx = ContextoBusqueda::desde_estado(Espacio::Luma, Nivel::Esencial, true, &estado);
        assert_eq!(ctx.deshacer, 3);
        assert_eq!(ctx.rehacer, 2);
        let r = buscar("rehacer", &ctx, 5).unwrap();
        assert!(r[0].disponible);
    }
}

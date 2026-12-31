//! Paleta / búsqueda universal accionable de la superficie.
//!
//! El núcleo determinista ya existía (`douno_session::busqueda`:
//! ranking entero explicable, acentos, sinónimos, abstenciones
//! nombradas) pero solo cubría las operaciones de sesión y ninguna
//! superficie lo pintaba ni lo hacía accionable. Esto lo cablea:
//!
//! - Catálogo único: operaciones de sesión + filas reales del panel
//!   experto (`superficie_importar::catalogo_accionable`, derivadas
//!   del contrato vivo, incluida la generación de audio y EdiT
//!   Voice) + importar EDL al journal. Nada declarado que no
//!   exista; si una fila desaparece del panel, desaparece aquí.
//! - Cada resultado lleva su siguiente paso accionable en lenguaje
//!   llano (reutiliza `accion_de_catalogo` para el panel), su
//!   disponibilidad con motivo nombrado y los motivos del ranking.
//! - Luma y DOUNO comparten catálogo y motor; solo cambia qué se
//!   ofrece en cada espacio y el nivel de divulgación visible.
//!   Buscar por nombre revela lo experto aunque no se sugiera.
//!
//! La GUI pinta esto tal cual; el CLI `paleta` lo expone igual.

use super::*;
use douno_session::busqueda::{
    Categoria, ClaseCoste, ContextoBusqueda, Espacio, Nivel, Operacion, Requisito,
    ResultadoBusqueda, buscar_en, catalogo_sesion,
};

/// Resultado de la paleta listo para pintar: la operación, por qué
/// salió, si se puede ahora y qué pasa al elegirla.
#[derive(Clone, Debug, Serialize)]
pub struct ResultadoPaleta {
    #[serde(flatten)]
    pub resultado: ResultadoBusqueda,
    pub siguiente_paso: String,
}

/// Título buscable: la palabra que la persona teclea va primero
/// («voz», «música»), el nombre del panel se conserva detrás.
fn titulo_de(clase: &str, nombre: &str) -> String {
    match clase {
        "edit_voice" => "Voz y narración en español (EdiT Voice)".into(),
        "gen_audio" => "Música, banda sonora y Foley generados".into(),
        _ => nombre.chars().take(120).collect(),
    }
}

fn espacios_de(clase: &str) -> Vec<Espacio> {
    // Luma: asistentes que montan por ti. DOUNO: paneles expertos.
    // Lo que vive en ambos se declara en ambos, sin duplicar motor.
    match clase {
        "corrientes"
        | "style_reference"
        | "motion_anuncio"
        | "motion_mapa"
        | "forma_rapida"
        | "morphing"
        | "gen_audio"
        | "edit_voice"
        | "interop"
        | "intercambio_timeline"
        | "web_relieve"
        | "splats"
        | "entrega_nativa" => vec![Espacio::Luma, Espacio::Douno],
        _ => vec![Espacio::Douno],
    }
}

fn nivel_de(clase: &str) -> Nivel {
    match clase {
        "corrientes" | "style_reference" | "motion_anuncio" | "forma_rapida" | "gen_audio"
        | "edit_voice" | "entrega_nativa" => Nivel::Esencial,
        "expression"
        | "scene3d"
        | "planar_warp"
        | "plugin_wasm"
        | "nodal"
        | "ingenieria_compositiva"
        | "raw_frontera"
        | "motor"
        | "video_3d" => Nivel::Experto,
        _ => Nivel::Profesional,
    }
}

fn categoria_de(clase: &str) -> Categoria {
    match clase {
        "audio_cleanup" | "mezcla" | "subtitle_track" | "gen_audio" | "edit_voice" => {
            Categoria::Sonido
        }
        "web_relieve" | "splats" | "planar_warp" | "plugin_wasm" => Categoria::Efectos,
        "interop"
        | "intercambio_timeline"
        | "raw_frontera"
        | "motor"
        | "medicion"
        | "entrega_nativa" => Categoria::Proyecto,
        _ => Categoria::Efectos,
    }
}

fn sinonimos_de(clase: &str) -> Vec<String> {
    let extra: &[&str] = match clase {
        "gen_audio" => &[
            "musica",
            "banda sonora",
            "soundtrack",
            "foley",
            "ambiente",
            "sintesis",
            "generar audio",
        ],
        "edit_voice" => &["voz", "narracion", "locucion", "doblaje", "texto a voz"],
        "intercambio_timeline" => &["edl", "otio", "importar montaje", "exportar montaje"],
        "expression" => &["formula", "wiggle", "enlace", "pick whip"],
        "audio_cleanup" => &["limpiar dialogo", "ruido", "zumbido"],
        "subtitle_track" => &["subtitulos", "captions", "srt"],
        "entrega_nativa" => &["exportar", "entregar", "render final"],
        "corrientes" => &["montaje automatico", "un clic"],
        "splats" => &["gaussian splatting", "splats", "foto 3d", "nube de puntos"],
        "web_relieve" => &["relieve web", "html 3d", "composicion relieve"],
        "planar_warp" => &["perspectiva plana", "homografia", "inclinar plano", "esquina"],
        "plugin_wasm" => &["plugin", "efecto de terceros", "extension aislada"],
        _ => &[],
    };
    let mut sinonimos: Vec<String> = extra.iter().map(|s| s.to_string()).collect();
    sinonimos.push(clase.replace('_', " "));
    sinonimos
}

/// Catálogo completo de la paleta: sesión + panel real + EDL.
pub fn catalogo_paleta() -> Vec<Operacion> {
    let mut catalogo = catalogo_sesion();
    for fila in superficie_importar::catalogo_accionable() {
        catalogo.push(Operacion {
            id: format!("panel_{}", fila.clase),
            titulo: titulo_de(&fila.clase, &fila.nombre),
            descripcion: fila.parametros,
            sinonimos: sinonimos_de(&fila.clase),
            categoria: categoria_de(&fila.clase),
            espacios: espacios_de(&fila.clase),
            nivel: nivel_de(&fila.clase),
            atajo: None,
            reversible: fila.en_journal,
            coste: if fila.clase == "entrega_nativa" {
                ClaseCoste::PorRevision
            } else {
                ClaseCoste::Instantaneo
            },
            requisito: Requisito::Ninguno,
        });
    }
    catalogo.push(Operacion {
        id: "importar_edl".into(),
        titulo: "Importar montaje EDL".into(),
        descripcion: "Trae los cortes de un EDL CMX 3600 al montaje como una sola \
                      edición deshacible, con informe de fidelidad antes de aplicar"
            .into(),
        sinonimos: vec![
            "edl".into(),
            "cmx".into(),
            "importar cortes".into(),
            "lista de decisiones".into(),
        ],
        categoria: Categoria::Proyecto,
        espacios: vec![Espacio::Luma, Espacio::Douno],
        nivel: Nivel::Profesional,
        atajo: None,
        reversible: true,
        coste: ClaseCoste::Instantaneo,
        requisito: Requisito::Ninguno,
    });
    catalogo
}

/// Contexto vivo desde el journal real: deshacer/rehacer salen de
/// su estado, no de una suposición de la superficie.
pub fn contexto_desde_vista(
    v: &commands::View,
    espacio: Espacio,
    nivel_maximo_visible: Nivel,
    hay_seleccion: bool,
) -> ContextoBusqueda {
    ContextoBusqueda {
        espacio,
        nivel_maximo_visible,
        hay_seleccion,
        deshacer: v.status.undo_depth,
        rehacer: v.status.redo_depth,
    }
}

/// Qué pasa al elegir una operación de la paleta, en lenguaje
/// llano. Nada se aplica todavía.
pub fn accion_de_paleta(id: &str) -> Option<String> {
    if id == "importar_edl" {
        return Some(
            "Elige el archivo EDL y el punto del montaje: verás el informe de \
             fidelidad (qué entra, qué queda como corte y qué no entra) y solo \
             se aplica si lo aceptas; entra como una edición deshacible."
                .into(),
        );
    }
    if let Some(clase) = id.strip_prefix("panel_") {
        return match clase {
            "gen_audio" => Some(
                "Describe la banda sonora, el ambiente o el Foley y su semilla: \
                 se genera el audio, lo escuchas y entra en su pista deshacible."
                    .into(),
            ),
            "edit_voice" => Some(
                "Escribe el texto y elige emoción y ritmo: se genera la narración \
                 en español y entra en su pista deshacible."
                    .into(),
            ),
            "web_relieve" => Some(
                "Ajusta la composición y el cuadro capturado en Controles · Relieve y 3D: \
                 el relieve entra en su tramo del montaje y se puede deshacer."
                    .into(),
            ),
            "splats" => Some(
                "Elige la foto y gira la órbita en Controles · Relieve y 3D: los splats \
                 se renderizan al ángulo aprobado y entran deshacibles."
                    .into(),
            ),
            "planar_warp" => Some(
                "En la vista nodal, el nodo Perspectiva plana inclina el plano con \
                 deslizadores; enlázalo al grafo creativo si debe moverse solo."
                    .into(),
            ),
            "plugin_wasm" => Some(
                "Elige el archivo del efecto en Controles · Efectos: corre aislado \
                 sobre el cuadro con presupuesto acotado; si falla, no toca nada."
                    .into(),
            ),
            "intercambio_timeline" => Some(
                "Elige importar o exportar el montaje (EDL/OTIO): antes de tocar \
                 nada verás qué viaja y qué no."
                    .into(),
            ),
            _ => superficie_importar::accion_de_catalogo(clase).map(|a| a.siguiente_paso),
        };
    }
    // Operaciones de sesión: su descripción ya es el siguiente paso.
    catalogo_sesion()
        .into_iter()
        .find(|o| o.id == id)
        .map(|o| format!("«{}»: {}. Todo se puede deshacer.", o.titulo, o.descripcion))
}

/// Busca en la paleta completa con el ranking determinista de
/// sesión. Consulta vacía = sugerencias del espacio y nivel.
pub fn buscar_paleta(
    consulta: &str,
    contexto: &ContextoBusqueda,
    limite: usize,
) -> Result<Vec<ResultadoPaleta>> {
    let resultados = buscar_en(&catalogo_paleta(), consulta, contexto, limite)
        .map_err(|e| err(e.to_string()))?;
    Ok(resultados
        .into_iter()
        .map(|resultado| {
            let siguiente_paso = accion_de_paleta(&resultado.operacion.id)
                .unwrap_or_else(|| "Se abre su panel; nada se aplica todavía.".into());
            ResultadoPaleta {
                resultado,
                siguiente_paso,
            }
        })
        .collect())
}

/// Espacio por nombre, para la superficie y el CLI.
pub fn espacio_por_nombre(nombre: &str) -> Result<Espacio> {
    match nombre.to_ascii_lowercase().as_str() {
        "luma" => Ok(Espacio::Luma),
        "douno" => Ok(Espacio::Douno),
        otro => Err(err(format!("espacio desconocido: {otro} (luma o douno)"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contexto(espacio: Espacio) -> ContextoBusqueda {
        ContextoBusqueda {
            espacio,
            nivel_maximo_visible: Nivel::Profesional,
            hay_seleccion: true,
            deshacer: 2,
            rehacer: 0,
        }
    }

    #[test]
    fn paleta_unifica_sesion_panel_gen_audio_y_edl() {
        let catalogo = catalogo_paleta();
        let ids: Vec<&str> = catalogo.iter().map(|o| o.id.as_str()).collect();
        // Sesión, panel real y las piezas consolidadas.
        for esperado in [
            "deshacer",
            "panel_expression",
            "panel_gen_audio",
            "panel_edit_voice",
            "panel_intercambio_timeline",
            "importar_edl",
        ] {
            assert!(ids.contains(&esperado), "falta {esperado}");
        }
        // Sin duplicados y dentro de cotas del núcleo de búsqueda.
        let mut unicos = ids.clone();
        unicos.sort_unstable();
        unicos.dedup();
        assert_eq!(unicos.len(), ids.len());
        assert!(catalogo.len() <= douno_session::busqueda::MAX_CATALOGO);
    }

    #[test]
    fn buscar_voz_y_edl_desde_luma_es_accionable() {
        let r = buscar_paleta("voz", &contexto(Espacio::Luma), 10).unwrap();
        assert_eq!(r[0].resultado.operacion.id, "panel_edit_voice");
        assert!(r[0].resultado.disponible);
        assert!(r[0].siguiente_paso.contains("narración"));
        let r = buscar_paleta("edl", &contexto(Espacio::Luma), 10).unwrap();
        assert!(
            r.iter()
                .any(|x| x.resultado.operacion.id == "importar_edl" && x.resultado.disponible),
            "{:?}",
            r.iter()
                .map(|x| &x.resultado.operacion.id)
                .collect::<Vec<_>>()
        );
        // Acentos y mayúsculas no importan; sinónimos de editor sí.
        let r = buscar_paleta("MÚSICA", &contexto(Espacio::Douno), 10).unwrap();
        assert_eq!(r[0].resultado.operacion.id, "panel_gen_audio");
    }

    #[test]
    fn lo_experto_se_revela_buscando_y_lo_ajeno_se_abstiene_nombrado() {
        // Expresiones viven en DOUNO experto: desde Luma aparecen
        // con su motivo, nunca desaparecen en silencio.
        let r = buscar_paleta("expresion", &contexto(Espacio::Luma), 10).unwrap();
        let fila = r
            .iter()
            .find(|x| x.resultado.operacion.id == "panel_expression")
            .expect("la expresión aparece nombrada");
        assert!(!fila.resultado.disponible);
        assert!(
            fila.resultado
                .motivo_no_disponible
                .as_deref()
                .unwrap_or_default()
                .contains("DOUNO")
        );
        // Sin consulta, Luma sugiere solo lo esencial disponible.
        let r = buscar_paleta("", &contexto(Espacio::Luma), 50).unwrap();
        assert!(r.iter().all(|x| x.resultado.disponible));
        assert!(
            r.iter()
                .any(|x| x.resultado.operacion.id == "panel_gen_audio")
        );
    }
}

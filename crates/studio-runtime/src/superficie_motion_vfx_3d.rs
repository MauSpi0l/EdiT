//! Superficies Motion / VFX / 3D / IA del rubro Gráficos: modelo
//! probado que pinta `desktop_sequence::motion_vfx_3d`.
//!
//! Nada aquí inventa un motor ni un journal paralelo: cada gesto
//! devuelve la operación existente que ya gobierna preview y
//! entrega — `SetMotion` (canales/keyframes del clip), registros
//! `primitivas` con bypass/reorden/duplicado journalados, piezas
//! `panel` (plantilla compartible, expresión, pick-whip), pieza
//! `scene3d` de `panel3d`, pieza `splats`, grafo creativo de
//! `conexiones`/`grafo_web3d` y contratos MCP de `superficie_mcp`
//! sobre el mismo `commands::Request` del journal. Deshacer es el
//! undo exacto del journal; lo que no puede hacerse se abstiene
//! nombrando el insumo, nunca se sustituye en silencio.

use crate::{
    Result, commands, conexiones, err, grafo_web3d, panel, panel3d, primitivas, superficie_mcp,
    superficie_splats,
    timeline_effects::{Interpolation, Motion, Param},
};
use douno_linear_render::scene3d::{ClaveObjeto, Escena, Geometria, LuzTipo, Material, Transform};

/// Los cuatro espacios de trabajo del rubro Gráficos. Comparten
/// documento, selección, cursor y journal; cambiar de pestaña no
/// pierde estado.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DominioWs {
    #[default]
    Motion,
    Vfx,
    TresD,
    Ia,
}

impl DominioWs {
    pub const TODOS: [Self; 4] = [Self::Motion, Self::Vfx, Self::TresD, Self::Ia];
    pub fn etiqueta(self) -> &'static str {
        match self {
            Self::Motion => "Motion",
            Self::Vfx => "VFX nodal",
            Self::TresD => "3D",
            Self::Ia => "IA / MCP",
        }
    }
    /// Qué gobierna cada espacio, en lenguaje de editor.
    pub fn descripcion(self) -> &'static str {
        match self {
            Self::Motion => {
                "Capas, propiedades, keyframes ◆, curvas de valor y velocidad, expresiones y plantillas"
            }
            Self::Vfx => {
                "Nodos seleccionables con preview, bypass, orden e inspector del nodo activo"
            }
            Self::TresD => {
                "Jerarquía, visor, transformación, geometría, materiales, iluminación, animación y splats"
            }
            Self::Ia => {
                "La IA externa controla cada espacio por MCP sobre el mismo journal; sin ventana fingida"
            }
        }
    }
}

/// Grupo nodal de un registro del journal. Solo entran los grupos
/// de este alcance; audio/entrega/motor/subtítulos viven en sus
/// rubros y aquí ni se listan ni se tocan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrupoVfx {
    Motion,
    RotoTracking,
    ChromaFusion,
    Estabilizacion,
    LucesParticulas,
    Color,
    Wasm,
    TresD,
    Conexiones,
}

impl GrupoVfx {
    pub const TODOS: [Self; 9] = [
        Self::Motion,
        Self::RotoTracking,
        Self::ChromaFusion,
        Self::Estabilizacion,
        Self::LucesParticulas,
        Self::Color,
        Self::Wasm,
        Self::TresD,
        Self::Conexiones,
    ];
    pub fn etiqueta(self) -> &'static str {
        match self {
            Self::Motion => "Motion",
            Self::RotoTracking => "Roto / tracking",
            Self::ChromaFusion => "Croma / fusión",
            Self::Estabilizacion => "Estabilización",
            Self::LucesParticulas => "Luces / partículas",
            Self::Color => "Color",
            Self::Wasm => "Plugin WASM",
            Self::TresD => "3D / splats",
            Self::Conexiones => "Conexiones",
        }
    }
}

/// Grupo de una clase del journal, o `None` si la clase pertenece a
/// otro rubro (audio, entrega, motor, subtítulos, estilo…).
pub fn grupo_de(clase: &str) -> Option<GrupoVfx> {
    Some(match clase {
        "solid" | "motion_template" | "expression" | "motion_mapa" | "motion_anuncio"
        | "composicion_html" | "plantilla_escena" | "title_keyframes" => GrupoVfx::Motion,
        "tracked_mask" | "tracking" | "feather_mask" => GrupoVfx::RotoTracking,
        "keying" | "morphing" | "forma_rapida" | "transition" => GrupoVfx::ChromaFusion,
        "stabilization" | "freeze_reverse" => GrupoVfx::Estabilizacion,
        "humo_titulo" => GrupoVfx::LucesParticulas,
        "color_profesional" | "cuentagotas" | "estilo_animado" => GrupoVfx::Color,
        "plugin_wasm" => GrupoVfx::Wasm,
        "scene3d" | "video_3d" | "splats" | "comp_espacial" => GrupoVfx::TresD,
        "grafo_creativo" | "imagen_web" => GrupoVfx::Conexiones,
        _ => return None,
    })
}

/// Nombre de editor de una clase, para el nodo y su inspector.
pub fn nombre_clase(clase: &str) -> &'static str {
    match clase {
        "solid" => "Sólido",
        "motion_template" => "Plantilla Motion",
        "expression" => "Expresión / enlace",
        "motion_mapa" => "Mapa animado",
        "motion_anuncio" => "Anuncio de producto",
        "composicion_html" => "Composición web",
        "plantilla_escena" => "Plantilla de escena",
        "title_keyframes" => "Keyframes de título",
        "tracked_mask" => "Máscara seguida",
        "tracking" => "Tracking",
        "feather_mask" => "Máscara suave",
        "keying" => "Croma",
        "morphing" => "Morphing",
        "forma_rapida" => "Forma rápida",
        "transition" => "Transición",
        "stabilization" => "Estabilización",
        "freeze_reverse" => "Congelar / reversa",
        "humo_titulo" => "Humo de título",
        "color_profesional" => "Color nodal",
        "cuentagotas" => "Cuentagotas de escena",
        "estilo_animado" => "Estilo animado",
        "plugin_wasm" => "Efecto plugin aislado",
        "scene3d" => "Escena 3D",
        "video_3d" => "Video 3D",
        "splats" => "Splats desde foto",
        "grafo_creativo" => "Grafo de conexiones",
        "imagen_web" => "Imagen ↔ código ↔ web",
        "comp_espacial" => "Composición espacial",
        _ => "Efecto",
    }
}

/// Un nodo del grafo VFX: un registro real del journal, en su orden
/// de pila. La posición es la del registro completo (incluidos los
/// de otros rubros), porque `MovePrimitive` reordena esa pila.
#[derive(Clone, Debug, PartialEq)]
pub struct NodoVfx {
    pub id: String,
    pub clase: String,
    pub grupo: GrupoVfx,
    pub enabled: bool,
    pub item: Option<String>,
    pub motivos: Vec<String>,
    pub posicion: usize,
}

/// Nodos de este alcance en orden de pila; los demás registros no
/// aparecen (ni se desactivan al hacer solo, ni se reordenan).
pub fn nodos(registros: &[primitivas::Registro]) -> Vec<NodoVfx> {
    registros
        .iter()
        .enumerate()
        .filter_map(|(posicion, r)| {
            grupo_de(&r.clase).map(|grupo| NodoVfx {
                id: r.id.clone(),
                clase: r.clase.clone(),
                grupo,
                enabled: r.enabled,
                item: r.item.clone(),
                motivos: r.motivos.clone(),
                posicion,
            })
        })
        .collect()
}

/// Activar/desactivar un nodo: bypass journalado que conserva
/// payload, motivos y procedencia; preview y entrega lo respetan.
pub fn op_alternar(nodo: &NodoVfx) -> commands::Edit {
    commands::Edit::SetPrimitiveEnabled {
        id: nodo.id.clone(),
        enabled: !nodo.enabled,
    }
}

/// Reorganizar: mueve el nodo un paso en la pila completa. En el
/// borde se abstiene (`None`) en vez de envolver en silencio.
pub fn op_mover(
    registros: &[primitivas::Registro],
    id: &str,
    delta: i64,
) -> Option<commands::Edit> {
    let i = registros.iter().position(|r| r.id == id)?;
    let destino = i.checked_add_signed(delta as isize)?;
    if destino >= registros.len() {
        return None;
    }
    Some(commands::Edit::MovePrimitive {
        id: id.into(),
        position: destino,
    })
}

/// Preview en solo: deja activo solo este nodo entre los de este
/// alcance (los de otros rubros no se tocan). Es journalado y
/// deshacible; `ops_restaurar` vuelve a activar el alcance.
pub fn ops_solo(registros: &[primitivas::Registro], id: &str) -> Vec<commands::Edit> {
    nodos(registros)
        .into_iter()
        .filter(|n| n.enabled != (n.id == id))
        .map(|n| {
            let enabled = n.id == id;
            commands::Edit::SetPrimitiveEnabled { id: n.id, enabled }
        })
        .collect()
}

/// Reactiva todos los nodos de este alcance que estén en bypass.
pub fn ops_restaurar(registros: &[primitivas::Registro]) -> Vec<commands::Edit> {
    nodos(registros)
        .into_iter()
        .filter(|n| !n.enabled)
        .map(|n| commands::Edit::SetPrimitiveEnabled {
            id: n.id,
            enabled: true,
        })
        .collect()
}

/// Conexiones automáticas entre dominios que de verdad componen:
/// si hay escena 3D, el grafo canónico modula su luz ambiente en
/// preview y entrega (`panel3d::escenas_de_registros` consume
/// `modular_luces`). Sin escena 3D se abstiene nombrándolo: no se
/// journala un grafo que no mueve nada.
pub fn op_conectar_dominios(registros: &[primitivas::Registro]) -> Result<commands::Edit> {
    if !registros
        .iter()
        .any(|r| r.enabled && matches!(r.clase.as_str(), "scene3d" | "video_3d"))
    {
        return Err(err(
            "Conexiones automáticas: crea primero una escena 3D; sin ella el grafo no movería ninguna luz y no se journala un no-op",
        ));
    }
    let mut doc = conexiones::Documento::from(&conexiones::grafo_canonico());
    doc.modular_luces = true;
    doc.editar()
}

/// Enlaces que ya existen en el proyecto, en lenguaje de editor:
/// modulación de luces, enlaces tipados de la pieza de grafo y
/// pick-whips de expresiones. Solo se nombran los reales.
pub fn enlaces_existentes(registros: &[primitivas::Registro]) -> Vec<String> {
    let mut enlaces = Vec::new();
    for r in registros.iter().filter(|r| r.enabled) {
        match r.clase.as_str() {
            "grafo_creativo" if r.id == "grafo-creativo-v1" => {
                if let Ok(doc) = serde_json::from_value::<conexiones::Documento>(r.payload.clone())
                {
                    if doc.modular_luces {
                        enlaces.push(
                            "Grafo → luz ambiente 3D (preview y entrega comparten la modulación)"
                                .into(),
                        );
                    }
                    for a in &doc.aristas {
                        enlaces.push(format!("{} → {} (×{:.2})", a.desde, a.hacia, a.ganancia));
                    }
                }
            }
            "grafo_creativo" => {
                if let Ok(pieza) =
                    serde_json::from_value::<grafo_web3d::PiezaGrafo>(r.payload.clone())
                {
                    for enlace in &pieza.enlaces {
                        enlaces.push(format!("{} → {}", enlace.nodo, enlace.destino.etiqueta()));
                    }
                }
            }
            "expression" => {
                if let Ok(pieza) =
                    serde_json::from_value::<panel::PiezaExpresion>(r.payload.clone())
                {
                    if let Some(enlace) = &pieza.enlace {
                        enlaces.push(format!(
                            "«{}» sigue a {} de «{}» (pick-whip)",
                            panel::etiqueta_parametro(&enlace.parametro),
                            panel::etiqueta_parametro(&enlace.parametro_origen),
                            enlace.registro_origen
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    enlaces
}

// ---------------------------------------------------------------- Motion

/// Una propiedad animable del clip con sus keyframes ◆ y el valor
/// evaluado en el cursor (la misma interpolación que compone).
#[derive(Clone, Debug, PartialEq)]
pub struct PropiedadMotion {
    pub param: Param,
    pub etiqueta: &'static str,
    pub valor_en_cursor: f32,
    pub claves: Vec<ClaveMotion>,
    pub diamante_en_cursor: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClaveMotion {
    pub frame_local: u64,
    pub valor: f32,
    pub interpolacion: Interpolation,
}

pub fn etiqueta_param(param: Param) -> &'static str {
    match param {
        Param::X => "Horizontal",
        Param::Y => "Vertical",
        Param::Scale => "Escala",
        Param::Rotation => "Rotación",
        Param::Opacity => "Opacidad",
    }
}

fn valor_base(m: &Motion, param: Param) -> f32 {
    match param {
        Param::X => m.x_ppm as f32 / 1e6,
        Param::Y => m.y_ppm as f32 / 1e6,
        Param::Scale => m.zoom_ppm as f32 / 1e6,
        Param::Rotation => m.rotation_mdeg as f32 / 1000.,
        Param::Opacity => m.opacity_ppm as f32 / 1e6,
    }
}

/// Propiedades del borrador Motion del clip seleccionado. `at` es el
/// cuadro local del cursor (o `None` fuera del clip) y `n` la
/// duración del clip; las claves `end` se resuelven al último cuadro.
pub fn propiedades_motion(m: &Motion, at: Option<u64>, n: u64) -> Vec<PropiedadMotion> {
    [
        Param::X,
        Param::Y,
        Param::Scale,
        Param::Rotation,
        Param::Opacity,
    ]
    .into_iter()
    .map(|param| {
        let claves: Vec<ClaveMotion> = m
            .channels
            .get(&param)
            .map(|c| {
                c.points
                    .iter()
                    .map(|k| ClaveMotion {
                        frame_local: if k.end { n.saturating_sub(1) } else { k.frame },
                        valor: k.value as f32 / param.unit(),
                        interpolacion: k.ease,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let valor_en_cursor = match (at, claves.is_empty()) {
            (Some(at), false) => {
                let i = claves.partition_point(|k| k.frame_local <= at);
                if i == 0 {
                    claves[0].valor
                } else if i == claves.len() {
                    claves[i - 1].valor
                } else {
                    let (a, b) = (claves[i - 1], claves[i]);
                    let t =
                        (at - a.frame_local) as f32 / (b.frame_local - a.frame_local).max(1) as f32;
                    a.valor
                        + (b.valor - a.valor)
                            * douno_linear_render::layer_fx::progress(a.interpolacion, t)
                }
            }
            _ => valor_base(m, param),
        };
        PropiedadMotion {
            param,
            etiqueta: etiqueta_param(param),
            valor_en_cursor,
            diamante_en_cursor: at.is_some_and(|at| claves.iter().any(|k| k.frame_local == at)),
            claves,
        }
    })
    .collect()
}

/// Capas Motion ya journaladas (plantillas con sus capas,
/// expresiones, sólidos…), para la lista de capas del espacio.
#[derive(Clone, Debug, PartialEq)]
pub struct CapaMotion {
    pub id: String,
    pub clase: String,
    pub enabled: bool,
    pub detalle: String,
}

pub fn capas_motion(registros: &[primitivas::Registro]) -> Vec<CapaMotion> {
    registros
        .iter()
        .filter(|r| grupo_de(&r.clase) == Some(GrupoVfx::Motion))
        .map(|r| {
            let detalle = match r.clase.as_str() {
                "motion_template" => {
                    serde_json::from_value::<panel::InstanciaPlantilla>(r.payload.clone())
                        .map(|i| {
                            format!(
                                "«{}» · {} capa(s) · {} cuadros desde {}",
                                i.plantilla.nombre,
                                i.plantilla.capas.len(),
                                i.plantilla.duracion,
                                i.start
                            )
                        })
                        .unwrap_or_else(|_| "plantilla ilegible".into())
                }
                "expression" => serde_json::from_value::<panel::PiezaExpresion>(r.payload.clone())
                    .map(|p| match (&p.expresion, &p.enlace) {
                        (Some(e), _) => format!(
                            "{} = {} (cuadros {}..{})",
                            panel::etiqueta_parametro(&e.parametro),
                            e.expresion,
                            p.start,
                            p.end
                        ),
                        (_, Some(e)) => format!(
                            "{} sigue a «{}» (cuadros {}..{})",
                            panel::etiqueta_parametro(&e.parametro),
                            e.registro_origen,
                            p.start,
                            p.end
                        ),
                        _ => "sin fórmula ni enlace".into(),
                    })
                    .unwrap_or_else(|_| "expresión ilegible".into()),
                _ => r.motivos.first().cloned().unwrap_or_default(),
            };
            CapaMotion {
                id: r.id.clone(),
                clase: r.clase.clone(),
                enabled: r.enabled,
                detalle,
            }
        })
        .collect()
}

/// Plantilla compartible desde el borrador Motion del clip: los
/// canales con keyframes viajan como scalars animados (con su
/// Bézier), el resto como constantes. La plantilla entra por
/// `panel::op_plantilla` con digest firmado, como cualquier otra.
pub fn op_plantilla_desde_motion(
    id: &str,
    nombre: &str,
    m: &Motion,
    start: u64,
    duracion: u64,
) -> Result<commands::Edit> {
    use douno_motion_graphics as motion;
    if duracion == 0 || duracion > 3600 {
        return Err(err(
            "Plantilla Motion: la duración del clip debe estar entre 1 y 3600 cuadros",
        ));
    }
    let scalar = |param: Param| -> motion::Scalar {
        match m.channels.get(&param) {
            Some(c) if !c.points.is_empty() => motion::Scalar::Animated(
                c.points
                    .iter()
                    .map(|k| motion::Key {
                        frame: if k.end {
                            duracion - 1
                        } else {
                            k.frame.min(duracion - 1)
                        },
                        value: k.value as f32 / param.unit(),
                        bezier: match k.ease {
                            Interpolation::Bezier(p) => p.map(|v| v as f32 / 1e6),
                            Interpolation::Hold => [0., 0., 0., 0.],
                            _ => [0.42, 0., 0.58, 1.],
                        },
                    })
                    .collect(),
            ),
            _ => motion::Scalar::Constant(valor_base(m, param)),
        }
    };
    let capa = motion::Layer {
        id: "capa-clip".into(),
        start: 0,
        end: duracion,
        shape: motion::Shape::RoundedRect { radius: 0.15 },
        paint: motion::Paint::Solid {
            rgb: [0.65, 0.63, 0.96],
        },
        x: scalar(Param::X),
        y: scalar(Param::Y),
        width: scalar(Param::Scale),
        height: scalar(Param::Scale),
        rotation: scalar(Param::Rotation),
        opacity: scalar(Param::Opacity),
        blend: motion::Blend::Normal,
    };
    let plantilla = panel::Plantilla::nueva(
        if nombre.trim().is_empty() {
            "Mi plantilla".into()
        } else {
            nombre.trim().into()
        },
        duracion,
        vec![panel::CapaPlantilla {
            capa,
            expresion: None,
        }],
    )?;
    panel::op_plantilla(id, &panel::InstanciaPlantilla { start, plantilla })
}

/// Expresión rápida sobre una capa nueva: se compila y muestrea
/// completa antes de journalar (si explota en un cuadro se abstiene
/// ahora, no a mitad de la entrega).
pub fn op_expresion_rapida(
    id: &str,
    start: u64,
    end: u64,
    parametro: &str,
    expresion: &str,
) -> Result<commands::Edit> {
    use douno_motion_graphics as motion;
    let rango_milli = match parametro {
        "opacity" => [0, 1000],
        "x" | "y" => [-1000, 1000],
        "width" | "height" => [10, 2000],
        "rotation" => [-180_000, 180_000],
        _ => {
            return Err(err(format!(
                "Expresión: parámetro desconocido {parametro} (opacity, x, y, width, height, rotation)"
            )));
        }
    };
    if start >= end || end - start > 3600 {
        return Err(err("Expresión: el tramo debe durar entre 1 y 3600 cuadros"));
    }
    panel::compilar_expresion(expresion)?.muestrear(
        end - start,
        rango_milli[0] as f64 / 1000.,
        rango_milli[1] as f64 / 1000.,
    )?;
    panel::op_expresion(
        id,
        &panel::PiezaExpresion {
            start,
            end,
            forma: panel::FormaBase {
                shape: motion::Shape::Ellipse,
                paint: motion::Paint::Solid {
                    rgb: [0.65, 0.63, 0.96],
                },
                x_milli: 0,
                y_milli: 0,
                width_milli: 200,
                height_milli: 200,
                rotation_milli: 0,
                opacity_milli: 1000,
                blend: "normal".into(),
            },
            expresion: Some(panel::ExpresionCapa {
                parametro: parametro.into(),
                expresion: expresion.into(),
                rango_milli,
            }),
            enlace: None,
        },
    )
}

// ------------------------------------------------------------------- 3D

/// Fila de jerarquía 3D en orden de árbol (padre antes que hijos).
#[derive(Clone, Debug, PartialEq)]
pub struct FilaJerarquia {
    pub id: String,
    pub nombre: String,
    pub profundidad: usize,
    pub padre: Option<String>,
    pub visible: bool,
    pub geometria: Option<String>,
    pub claves: usize,
}

pub fn jerarquia(escena: &Escena) -> Vec<FilaJerarquia> {
    fn bajar(
        escena: &Escena,
        padre: Option<&str>,
        profundidad: usize,
        filas: &mut Vec<FilaJerarquia>,
        vistos: &mut std::collections::BTreeSet<String>,
    ) {
        for o in escena
            .objetos
            .iter()
            .filter(|o| o.padre.as_deref() == padre)
        {
            if !vistos.insert(o.id.clone()) {
                continue;
            }
            filas.push(FilaJerarquia {
                id: o.id.clone(),
                nombre: if o.nombre.is_empty() {
                    o.id.clone()
                } else {
                    o.nombre.clone()
                },
                profundidad,
                padre: o.padre.clone(),
                visible: o.visible,
                geometria: o.geometria.as_ref().map(|g| g.nombre().to_string()),
                claves: o.claves.len(),
            });
            bajar(escena, Some(&o.id), profundidad + 1, filas, vistos);
        }
    }
    let mut filas = Vec::new();
    let mut vistos = std::collections::BTreeSet::new();
    bajar(escena, None, 0, &mut filas, &mut vistos);
    // Huérfanos (padre inexistente): la validación de la escena los
    // rechaza al journalar, pero la lista no los esconde.
    for o in &escena.objetos {
        if !vistos.contains(&o.id) {
            filas.push(FilaJerarquia {
                id: o.id.clone(),
                nombre: if o.nombre.is_empty() {
                    o.id.clone()
                } else {
                    o.nombre.clone()
                },
                profundidad: 0,
                padre: o.padre.clone(),
                visible: o.visible,
                geometria: o.geometria.as_ref().map(|g| g.nombre().to_string()),
                claves: o.claves.len(),
            });
        }
    }
    filas
}

fn editar_objeto(
    registro: &str,
    pieza: &panel3d::PiezaEscena3d,
    objeto: &str,
    editar: impl FnOnce(&mut douno_linear_render::scene3d::Objeto),
) -> Result<commands::Edit> {
    let mut pieza = pieza.clone();
    let o = pieza
        .escena
        .objetos
        .iter_mut()
        .find(|o| o.id == objeto)
        .ok_or_else(|| err(format!("3D: objeto inexistente {objeto}")))?;
    editar(o);
    panel3d::validar_pieza(&pieza)?;
    panel3d::op_escena3d(registro, &pieza)
}

/// Transformación base del objeto (posición/rotación/escala).
pub fn op_transform_objeto(
    registro: &str,
    pieza: &panel3d::PiezaEscena3d,
    objeto: &str,
    transform: Transform,
) -> Result<commands::Edit> {
    editar_objeto(registro, pieza, objeto, |o| o.transform = transform)
}

/// Edición completa del objeto activo en una sola operación:
/// transformación, material y geometría viajan en la misma pieza
/// (dos ops `scene3d` seguidas se pisarían, cada una lleva la
/// escena entera).
pub fn op_editar_objeto(
    registro: &str,
    pieza: &panel3d::PiezaEscena3d,
    objeto: &str,
    transform: Transform,
    material: Material,
    geometria: Option<Geometria>,
) -> Result<commands::Edit> {
    editar_objeto(registro, pieza, objeto, |o| {
        o.transform = transform;
        o.material = material;
        o.geometria = geometria;
    })
}

/// Clave de animación ◆ en el cuadro local τ: sustituye la clave de
/// ese cuadro si existe, con su Bézier y modo de interpolación.
pub fn op_clave_objeto(
    registro: &str,
    pieza: &panel3d::PiezaEscena3d,
    objeto: &str,
    clave: ClaveObjeto,
) -> Result<commands::Edit> {
    if clave.frame >= pieza.end - pieza.start {
        return Err(err("3D: la clave cae fuera de la pieza"));
    }
    editar_objeto(registro, pieza, objeto, |o| {
        match o.claves.binary_search_by_key(&clave.frame, |k| k.frame) {
            Ok(i) => o.claves[i] = clave,
            Err(i) => o.claves.insert(i, clave),
        }
    })
}

/// Geometría del objeto (`None` = vacío/grupo de jerarquía).
pub fn op_geometria_objeto(
    registro: &str,
    pieza: &panel3d::PiezaEscena3d,
    objeto: &str,
    geometria: Option<Geometria>,
) -> Result<commands::Edit> {
    editar_objeto(registro, pieza, objeto, |o| o.geometria = geometria)
}

/// Material completo del objeto (base, metal, rugosidad, opacidad,
/// emisivo, doble cara, texturas que ya traiga).
pub fn op_material_objeto(
    registro: &str,
    pieza: &panel3d::PiezaEscena3d,
    objeto: &str,
    material: Material,
) -> Result<commands::Edit> {
    editar_objeto(registro, pieza, objeto, |o| o.material = material)
}

/// Reparentar en la jerarquía; un ciclo lo rechaza la validación de
/// la escena nombrándolo, no se aplica a medias.
pub fn op_padre_objeto(
    registro: &str,
    pieza: &panel3d::PiezaEscena3d,
    objeto: &str,
    padre: Option<String>,
) -> Result<commands::Edit> {
    if padre.as_deref() == Some(objeto) {
        return Err(err("3D: un objeto no puede ser su propio padre"));
    }
    editar_objeto(registro, pieza, objeto, |o| o.padre = padre)
}

pub fn op_visible_objeto(
    registro: &str,
    pieza: &panel3d::PiezaEscena3d,
    objeto: &str,
    visible: bool,
) -> Result<commands::Edit> {
    editar_objeto(registro, pieza, objeto, |o| o.visible = visible)
}

/// Iluminación: intensidad y color de una luz existente, conservando
/// su tipo (ambiente/direccional/puntual/spot) y sus claves.
pub fn op_luz(
    registro: &str,
    pieza: &panel3d::PiezaEscena3d,
    luz: &str,
    intensidad: f32,
    color: [f32; 3],
) -> Result<commands::Edit> {
    let mut pieza = pieza.clone();
    let l = pieza
        .escena
        .luces
        .iter_mut()
        .find(|l| l.id == luz)
        .ok_or_else(|| err(format!("3D: luz inexistente {luz}")))?;
    match &mut l.tipo {
        LuzTipo::Ambiente {
            color: c,
            intensidad: i,
        }
        | LuzTipo::Direccional {
            color: c,
            intensidad: i,
            ..
        }
        | LuzTipo::Puntual {
            color: c,
            intensidad: i,
            ..
        }
        | LuzTipo::Spot {
            color: c,
            intensidad: i,
            ..
        } => {
            *c = color;
            *i = intensidad;
        }
    }
    panel3d::validar_pieza(&pieza)?;
    panel3d::op_escena3d(registro, &pieza)
}

/// Intensidad/color actuales de una luz, para el inspector.
pub fn luz_actual(escena: &Escena, luz: &str) -> Option<(f32, [f32; 3], &'static str)> {
    escena
        .luces
        .iter()
        .find(|l| l.id == luz)
        .map(|l| match &l.tipo {
            LuzTipo::Ambiente { color, intensidad } => (*intensidad, *color, "ambiente"),
            LuzTipo::Direccional {
                color, intensidad, ..
            } => (*intensidad, *color, "direccional"),
            LuzTipo::Puntual {
                color, intensidad, ..
            } => (*intensidad, *color, "puntual"),
            LuzTipo::Spot {
                color, intensidad, ..
            } => (*intensidad, *color, "spot"),
        })
}

/// Reconstrucción/splats: ajuste orbital de una pieza ya journalada
/// (la foto y su rejilla no se tocan; órbita, inclinación, distancia
/// y opacidad sí, con la validación de la pieza).
pub fn op_splats_ajuste(
    registro: &str,
    pieza: &superficie_splats::PiezaSplats,
    orbita_grados: i32,
    inclinacion_grados: i32,
    distancia_milli: u32,
    opacidad_milli: u32,
) -> Result<commands::Edit> {
    let mut pieza = pieza.clone();
    pieza.orbita_grados = orbita_grados;
    pieza.inclinacion_grados = inclinacion_grados;
    pieza.distancia_milli = distancia_milli;
    pieza.opacidad_milli = opacidad_milli;
    superficie_splats::validar_pieza(&pieza)?;
    superficie_splats::op_splats(registro, &pieza)
}

// ---------------------------------------------------------------- IA/MCP

/// Contrato IA de un espacio: herramientas MCP existentes que lo
/// controlan y la operación del journal que las respalda. La IA
/// vive fuera (Muse/Codex/Claude Code por stdio); aquí no hay
/// ventana fingida ni IA dentro del producto.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContratoIa {
    pub dominio: DominioWs,
    pub herramientas: &'static [&'static str],
    pub que_controla: &'static str,
}

pub fn contrato_ia(dominio: DominioWs) -> ContratoIa {
    // Todas las herramientas son las que `local_agent` ya sirve y
    // `superficie_mcp::HERRAMIENTAS` cataloga; editar es siempre
    // preview → commit sobre el journal vinculado.
    let herramientas: &'static [&'static str] = &[
        "project_status",
        "project_preview",
        "project_commit",
        "discover_compact",
    ];
    ContratoIa {
        dominio,
        herramientas,
        que_controla: match dominio {
            DominioWs::Motion => {
                "capas, keyframes, curvas, expresiones y plantillas como ops del journal (SetMotion y registros panel)"
            }
            DominioWs::Vfx => {
                "nodos del grafo: activar, desactivar, reorganizar y conectar como registros primitivas"
            }
            DominioWs::TresD => {
                "jerarquía, transformación, geometría, materiales, luces, animación y splats como pieza scene3d/splats"
            }
            DominioWs::Ia => {
                "descubrimiento e inventario entra/cambia/no entra, sin aprobación por operación en modo autónomo"
            }
        },
    }
}

/// Solicitud que la IA (o la GUI) manda al journal: el mismo
/// `commands::Request` con revisión esperada. Se valida contra el
/// contrato MCP `project_preview` antes de existir, para que lo que
/// la superficie promete y lo que el transporte acepta coincidan.
pub fn solicitud_ia(
    revision: u64,
    request_id: &str,
    ops: Vec<commands::Edit>,
) -> Result<commands::Request> {
    if ops.is_empty() {
        return Err(err("IA: una solicitud sin operaciones no se journala"));
    }
    let request = commands::Request {
        expected_revision: revision,
        request_id: request_id.into(),
        change: commands::Action::Edit { ops },
    };
    let args = serde_json::to_value(&request)?;
    superficie_mcp::validar_entrada("project_preview", &args).map_err(|e| err(e.to_string()))?;
    Ok(request)
}

/// Estado MCP real para pintar en el espacio IA: descubrimiento de
/// la sesión (qué entra y qué no, con motivo) y snippets de
/// conexión listos para pegar. El permiso lo fija Mau al arrancar
/// el servidor; esta superficie no lo sube ni lo finge.
pub fn estado_mcp(
    espacio: superficie_mcp::Espacio,
    journal: Option<&str>,
    autonomo: bool,
) -> (serde_json::Value, serde_json::Value) {
    let sesion = if autonomo && journal.is_some() {
        superficie_mcp::Sesion::autonoma(espacio, superficie_mcp::GestoOperador::activacion_local())
    } else {
        superficie_mcp::Sesion::lectura(espacio, journal.is_some())
    };
    (
        superficie_mcp::descubrimiento(&sesion),
        superficie_mcp::snippets_conexion("douno-studio", journal, autonomo),
    )
}

/// Resumen llano del descubrimiento para la superficie: cuántas
/// herramientas entran y cuántas se abstienen con motivo.
pub fn resumen_descubrimiento(descubrimiento: &serde_json::Value) -> String {
    let entra = descubrimiento["entra"].as_array().map_or(0, Vec::len);
    let no_entra = descubrimiento["no_entra"].as_array().map_or(0, Vec::len);
    format!(
        "{entra} herramienta(s) disponibles · {no_entra} se abstienen con motivo · aprobación por operación: no"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline_effects::{Curve, Point};
    use douno_linear_render::scene3d::Interpolacion;
    use serde_json::json;
    use std::collections::BTreeMap;

    fn registro(id: &str, clase: &str, enabled: bool) -> primitivas::Registro {
        let mut r = primitivas::Registro::nuevo(
            id.into(),
            clase.into(),
            None,
            None,
            json!({}),
            vec!["motivo de prueba".into()],
        )
        .unwrap();
        r.enabled = enabled;
        r
    }

    #[test]
    fn grupos_cubren_el_alcance_y_excluyen_otros_rubros() {
        for clase in primitivas::CLASES_CLIP
            .iter()
            .chain(primitivas::CLASES_GRAFICO.iter())
            .chain(primitivas::CLASES_SECUENCIA.iter())
        {
            let grupo = grupo_de(clase);
            match *clase {
                "audio_cleanup" | "subtitle_track" | "motor" | "entrega_nativa"
                | "style_reference" | "corrientes" | "raw_frontera" => {
                    assert_eq!(grupo, None, "{clase} es de otro rubro")
                }
                _ => assert!(grupo.is_some(), "{clase} sin grupo nodal"),
            }
        }
        assert_eq!(grupo_de("tracked_mask"), Some(GrupoVfx::RotoTracking));
        assert_eq!(grupo_de("keying"), Some(GrupoVfx::ChromaFusion));
        assert_eq!(grupo_de("stabilization"), Some(GrupoVfx::Estabilizacion));
        assert_eq!(grupo_de("humo_titulo"), Some(GrupoVfx::LucesParticulas));
        assert_eq!(grupo_de("color_profesional"), Some(GrupoVfx::Color));
        assert_eq!(grupo_de("plugin_wasm"), Some(GrupoVfx::Wasm));
        assert_eq!(grupo_de("splats"), Some(GrupoVfx::TresD));
    }

    #[test]
    fn nodos_solo_alcance_con_posicion_de_pila_completa() {
        let registros = vec![
            registro("a", "keying", true),
            registro("audio", "audio_cleanup", true),
            registro("b", "plugin_wasm", false),
        ];
        let nodos = nodos(&registros);
        assert_eq!(nodos.len(), 2);
        assert_eq!(nodos[1].posicion, 2);
        // Reorganizar respeta la pila completa y se abstiene en el borde.
        assert!(matches!(
            op_mover(&registros, "b", -1),
            Some(commands::Edit::MovePrimitive { position: 1, .. })
        ));
        assert_eq!(op_mover(&registros, "a", -1), None);
        assert_eq!(op_mover(&registros, "b", 1), None);
        // Solo preview: no toca el registro de audio.
        let ops = ops_solo(&registros, "b");
        assert_eq!(ops.len(), 2);
        assert!(ops.iter().all(|op| !matches!(
            op,
            commands::Edit::SetPrimitiveEnabled { id, .. } if id == "audio"
        )));
        assert_eq!(ops_restaurar(&registros).len(), 1);
        assert!(matches!(
            op_alternar(&nodos[0]),
            commands::Edit::SetPrimitiveEnabled { enabled: false, .. }
        ));
    }

    #[test]
    fn conectar_dominios_exige_escena_3d_y_modula_luces() {
        let sin = vec![registro("k", "keying", true)];
        assert!(op_conectar_dominios(&sin).is_err());
        let con = vec![registro("e", "scene3d", true)];
        let op = op_conectar_dominios(&con).unwrap();
        let commands::Edit::SetPrimitive { registro } = op else {
            panic!("debe ser registro del journal")
        };
        assert_eq!(registro.id, "grafo-creativo-v1");
        let doc: conexiones::Documento = serde_json::from_value(registro.payload.clone()).unwrap();
        assert!(doc.modular_luces);
        assert!(
            enlaces_existentes(&[registro])
                .iter()
                .any(|e| e.contains("luz ambiente 3D"))
        );
    }

    #[test]
    fn propiedades_motion_evaluan_curva_y_diamante() {
        let mut m = Motion::default();
        m.channels = BTreeMap::from([(
            Param::X,
            Curve {
                content: false,
                points: vec![
                    Point {
                        frame: 0,
                        end: false,
                        value: 0,
                        ease: Interpolation::Linear,
                    },
                    Point {
                        frame: 10,
                        end: false,
                        value: 1_000_000,
                        ease: Interpolation::Bezier([420000, 0, 580000, 1000000]),
                    },
                ],
            },
        )]);
        let props = propiedades_motion(&m, Some(5), 30);
        let x = &props[0];
        assert_eq!(x.claves.len(), 2);
        assert!((x.valor_en_cursor - 0.5).abs() < 1e-6);
        assert!(!x.diamante_en_cursor);
        assert!(propiedades_motion(&m, Some(10), 30)[0].diamante_en_cursor);
        // Sin canal, el valor base manda.
        assert_eq!(props[2].valor_en_cursor, 1.0);
    }

    #[test]
    fn plantilla_y_expresion_entran_por_panel() {
        let mut m = Motion::default();
        m.channels.insert(
            Param::Opacity,
            Curve {
                content: false,
                points: vec![
                    Point {
                        frame: 0,
                        end: false,
                        value: 0,
                        ease: Interpolation::Linear,
                    },
                    Point {
                        frame: 0,
                        end: true,
                        value: 1_000_000,
                        ease: Interpolation::Linear,
                    },
                ],
            },
        );
        let op = op_plantilla_desde_motion("plantilla:1", "Subida", &m, 0, 90).unwrap();
        assert!(matches!(
            op,
            commands::Edit::SetPrimitive { ref registro } if registro.clase == "motion_template"
        ));
        assert!(op_plantilla_desde_motion("p", "x", &m, 0, 0).is_err());
        let op = op_expresion_rapida("expr:1", 0, 90, "opacity", "0.5 + 0.5*sin(pi*t)").unwrap();
        assert!(matches!(
            op,
            commands::Edit::SetPrimitive { ref registro } if registro.clase == "expression"
        ));
        assert!(op_expresion_rapida("e", 0, 90, "opacity", "1/(t-t)").is_err());
        assert!(op_expresion_rapida("e", 0, 90, "inventado", "t").is_err());
    }

    #[test]
    fn jerarquia_y_ops_3d_validan_antes_de_journalar() {
        let pieza = panel3d::pieza_inicial(0, 90);
        let filas = jerarquia(&pieza.escena);
        assert_eq!(filas.len(), 2);
        assert_eq!(filas[0].geometria.as_deref(), Some("esfera"));
        // Reparentar suelo bajo esfera y clave ◆ en τ=10.
        let op = op_padre_objeto("escena3d-0", &pieza, "suelo", Some("esfera".into())).unwrap();
        let commands::Edit::SetPrimitive { registro } = op else {
            panic!("registro")
        };
        let pieza2: panel3d::PiezaEscena3d = serde_json::from_value(registro.payload).unwrap();
        let filas = jerarquia(&pieza2.escena);
        assert_eq!(filas[1].profundidad, 1);
        assert!(op_padre_objeto("e", &pieza, "esfera", Some("esfera".into())).is_err());
        let clave = ClaveObjeto {
            frame: 10,
            pos: [1., 0., 0.],
            rot_deg: [0.; 3],
            scale: [1.; 3],
            bezier: [0.42, 0., 0.58, 1.],
            modo: Interpolacion::Bezier,
        };
        assert!(op_clave_objeto("e", &pieza, "esfera", clave).is_ok());
        let fuera = ClaveObjeto { frame: 90, ..clave };
        assert!(op_clave_objeto("e", &pieza, "esfera", fuera).is_err());
        // Material, geometría, visibilidad y luz por la misma puerta.
        let mut material = Material::default();
        material.metalness = 0.5;
        assert!(op_material_objeto("e", &pieza, "esfera", material).is_ok());
        assert!(
            op_geometria_objeto(
                "e",
                &pieza,
                "esfera",
                Some(Geometria::Cubo {
                    tamano: [1.; 3],
                    subdiv: 1
                })
            )
            .is_ok()
        );
        assert!(op_visible_objeto("e", &pieza, "esfera", false).is_ok());
        assert!(op_transform_objeto("e", &pieza, "esfera", Transform::default()).is_ok());
        let (intensidad, _, tipo) = luz_actual(&pieza.escena, "sol").unwrap();
        assert_eq!(tipo, "direccional");
        assert!(op_luz("e", &pieza, "sol", intensidad + 0.5, [1., 0.9, 0.8]).is_ok());
        assert!(op_luz("e", &pieza, "inexistente", 1., [1.; 3]).is_err());
    }

    #[test]
    fn splats_ajuste_valida_cotas() {
        let foto =
            douno_nucleos::foto3d::Foto::desde_fn(16, 12, |x, y| [x as u8 * 8, y as u8 * 8, 128]);
        let pieza = superficie_splats::PiezaSplats::desde_foto(&foto, 0, 90);
        assert!(op_splats_ajuste("splats:1", &pieza, 30, 10, 2000, 800).is_ok());
        assert!(op_splats_ajuste("splats:1", &pieza, 90, 10, 2000, 800).is_err());
    }

    #[test]
    fn ia_controla_cada_espacio_por_contratos_existentes() {
        for dominio in DominioWs::TODOS {
            let contrato = contrato_ia(dominio);
            for herramienta in contrato.herramientas {
                assert!(
                    superficie_mcp::herramienta(herramienta).is_ok(),
                    "{herramienta} no existe en el catálogo MCP"
                );
            }
        }
        // La solicitud IA es el Request del journal y pasa la
        // validación del contrato project_preview.
        let op = op_alternar(&nodos(&[registro("k", "keying", true)])[0]);
        let solicitud = solicitud_ia(3, "ia-1", vec![op]).unwrap();
        assert_eq!(solicitud.expected_revision, 3);
        assert!(solicitud_ia(3, "ia-2", vec![]).is_err());
        let (descubrimiento, snippets) =
            estado_mcp(superficie_mcp::Espacio::Douno, Some("/proyecto.edit"), true);
        assert_eq!(descubrimiento["modo_autonomo"], true);
        assert_eq!(descubrimiento["aprobacion_por_operacion"], false);
        assert!(
            snippets["claude_code"]["mcpServers"]["edit"]["args"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a == "--allow-edits")
        );
        assert!(resumen_descubrimiento(&descubrimiento).contains("herramienta"));
        // Sin journal no hay autonomía fingida.
        let (lectura, _) = estado_mcp(superficie_mcp::Espacio::Luma, None, true);
        assert_eq!(lectura["modo_autonomo"], false);
    }

    #[test]
    fn journal_real_solo_mover_conectar_y_deshacer() -> Result<()> {
        // Ida y vuelta por el journal de verdad: escena 3D + sólido
        // entran, el solo y el reorden se journalan, conectar
        // dominios modula luces y undo restaura exacto.
        let path = std::env::temp_dir().join(format!(
            "edit-ws-mv3d-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        commands::create(&path, "test")?;
        let aplicar = |ops: Vec<commands::Edit>| -> Result<()> {
            let revision = commands::view(&path)?.status.revision;
            let request = solicitud_ia(revision, &format!("ws-{revision}"), ops)?;
            commands::preview(&path, &request)?;
            commands::commit(&path, request)?;
            Ok(())
        };
        aplicar(vec![
            panel3d::op_escena3d("escena3d-0", &panel3d::pieza_inicial(0, 90))?,
            panel::op_solido(
                "solid:1",
                &panel::Solido {
                    start: 0,
                    end: 90,
                    rgb_milli: [650, 630, 960],
                    blend: "screen".into(),
                    easing: "geodesica".into(),
                    opacity_keys: vec![panel::ClaveMilli {
                        frame: 0,
                        valor_milli: 500,
                    }],
                },
            )?,
        ])?;
        let registros = primitivas::read(&commands::view(&path)?.document)?;
        assert_eq!(nodos(&registros).len(), 2);
        let base = commands::view(&path)?.status.document_sha256;
        aplicar(ops_solo(&registros, "solid:1"))?;
        let registros = primitivas::read(&commands::view(&path)?.document)?;
        assert!(
            nodos(&registros)
                .iter()
                .all(|n| n.enabled == (n.id == "solid:1"))
        );
        aplicar(ops_restaurar(&registros))?;
        aplicar(vec![op_mover(&registros, "solid:1", -1).unwrap()])?;
        let registros = primitivas::read(&commands::view(&path)?.document)?;
        assert_eq!(registros[0].id, "solid:1");
        aplicar(vec![op_conectar_dominios(&registros)?])?;
        let registros = primitivas::read(&commands::view(&path)?.document)?;
        assert!(
            enlaces_existentes(&registros)
                .iter()
                .any(|e| e.contains("luz ambiente 3D"))
        );
        // Undo de conectar, mover y restaurar: vuelve la base exacta
        // tras deshacer también el solo (4 transacciones).
        for _ in 0..4 {
            let revision = commands::view(&path)?.status.revision;
            let request = commands::Request {
                expected_revision: revision,
                request_id: format!("ws-undo-{revision}"),
                change: commands::Action::Undo,
            };
            commands::preview(&path, &request)?;
            commands::commit(&path, request)?;
        }
        assert_eq!(commands::view(&path)?.status.document_sha256, base);
        std::fs::remove_dir_all(path)?;
        Ok(())
    }
}

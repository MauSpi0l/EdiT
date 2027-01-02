//! Escena 3D en el panel del editor (fase 3D, 2026-12-28).
//!
//! Clase journalada `scene3d` del mismo registro que el resto del
//! panel VFX · Motion: preview con motivos → digest de aprobación →
//! commit → undo/redo exactos, multi-instancia. El payload es la
//! escena completa de `douno_linear_render::scene3d` (cámara, luces,
//! primitivas/OBJ, materiales, jerarquía, keyframes en τ local) más
//! expresiones seguras del panel que gobiernan canales de objeto o
//! cámara. Al preparar la secuencia (preview y export comparten
//! `sequence::prepare`) las expresiones se muestrean deterministas
//! frame a frame y se hornean en claves de la escena en memoria: el
//! journal guarda la expresión, no el horneado, y quitar el registro
//! o deshacer restaura el documento exacto.
//!
//! Abstenciones: escena fuera de cotas/presupuesto, expresión que
//! explota en algún frame, canal/objeto desconocido o pieza fuera de
//! la secuencia. Nunca se aplica otra cosa en silencio.
//!
//! Viewport/autoría: selección por píxel sobre la escena preparada
//! (con expresiones horneadas, lo que se ve es lo que se selecciona)
//! y gizmo mover/rotar/escalar que convierte el arrastre en pantalla
//! a una clave del objeto en el frame actual, journalada con motivos
//! y digest como cualquier registro `scene3d` (undo/redo exactos).
//! Arrastrar un canal gobernado por una expresión se abstiene
//! nombrándolo: la expresión mandaría sobre la clave al preparar.
use super::{Result, commands, err, panel, primitivas};
use douno_linear_render::scene3d::{self, Escena, Seleccion3d, Transform};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const MAX_DURACION: u64 = 3600;
const MAX_EXPRESIONES: usize = 64;

/// Expresión que gobierna un canal: `pos.x|y|z`, `rot.x|y|z`,
/// `scale.x|y|z` de un objeto, o `cam.pos.*`, `cam.target.*`,
/// `cam.fov` de la cámara (`objeto: None`). El valor de la expresión
/// está en unidades del canal (mundo/grados); el rango declarado va
/// en milésimas como el resto del panel.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ExpresionEscena {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub objeto: Option<String>,
    pub canal: String,
    pub expresion: String,
    pub rango_milli: [i32; 2],
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PiezaEscena3d {
    pub start: u64,
    pub end: u64,
    /// Escena con animación en τ local (su start/end se fijan desde
    /// la pieza al componer; en el payload van a 0/duración).
    pub escena: Escena,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expresiones: Vec<ExpresionEscena>,
}

fn cotas_canal(canal: &str) -> Option<[i32; 2]> {
    Some(match canal {
        "pos.x" | "pos.y" | "pos.z" | "cam.pos.x" | "cam.pos.y" | "cam.pos.z" | "cam.target.x"
        | "cam.target.y" | "cam.target.z" => [-100_000, 100_000],
        "rot.x" | "rot.y" | "rot.z" => [-3_600_000, 3_600_000],
        "scale.x" | "scale.y" | "scale.z" => [-10_000, 10_000],
        "cam.fov" => [1_000, 179_000],
        _ => return None,
    })
}

pub fn validar_pieza(p: &PiezaEscena3d) -> Result<()> {
    if p.start >= p.end || p.end - p.start > MAX_DURACION {
        return Err(err(
            "Escena 3D: pieza fuera de cotas (duración máx. 3600 frames)",
        ));
    }
    let dur = p.end - p.start;
    let mut escena = p.escena.clone();
    escena.start = 0;
    escena.end = dur;
    escena.validar()?;
    if p.expresiones.len() > MAX_EXPRESIONES {
        return Err(err("Escena 3D: presupuesto de expresiones"));
    }
    let mut canales = std::collections::BTreeSet::new();
    for e in &p.expresiones {
        let cotas = cotas_canal(&e.canal)
            .ok_or_else(|| err(format!("Escena 3D: canal desconocido {}", e.canal)))?;
        let es_camara = e.canal.starts_with("cam.");
        match (&e.objeto, es_camara) {
            (None, true) => {}
            (Some(id), false) => {
                if !escena.objetos.iter().any(|o| &o.id == id) {
                    return Err(err(format!(
                        "Escena 3D: expresión sobre objeto inexistente {id}"
                    )));
                }
            }
            _ => {
                return Err(err(
                    "Escena 3D: canal de cámara sin objeto, canal de objeto con objeto",
                ));
            }
        }
        if !canales.insert((e.objeto.clone(), e.canal.clone())) {
            return Err(err(format!(
                "Escena 3D: canal gobernado dos veces {}",
                e.canal
            )));
        }
        if e.rango_milli[0] > e.rango_milli[1]
            || e.rango_milli[0] < cotas[0]
            || e.rango_milli[1] > cotas[1]
            || (e.canal.starts_with("scale.") && e.rango_milli[0] <= 0 && e.rango_milli[1] >= 0)
        {
            return Err(err(format!(
                "Escena 3D: rango de {} fuera de cotas {cotas:?} (escala no cruza 0)",
                e.canal
            )));
        }
        // Muestreo completo al aprobar: si explota en el frame 900 se
        // abstiene ahora, no a mitad del export.
        panel::compilar_expresion(&e.expresion)?.muestrear(
            dur,
            e.rango_milli[0] as f64 / 1000.,
            e.rango_milli[1] as f64 / 1000.,
        )?;
    }
    Ok(())
}

pub fn validar_payload(payload: &Value) -> Result<()> {
    let p: PiezaEscena3d = serde_json::from_value(payload.clone())?;
    validar_pieza(&p)
}

pub fn motivos_de(payload: &Value) -> Vec<String> {
    serde_json::from_value::<PiezaEscena3d>(payload.clone()).map_or(vec![], |p| {
        let e = &p.escena;
        let primitivas: Vec<String> = e
            .objetos
            .iter()
            .filter_map(|o| o.geometria.as_ref().map(|g| g.nombre().to_string()))
            .collect();
        let sombras = e
            .luces
            .iter()
            .filter(|l| {
                matches!(
                    l.tipo,
                    scene3d::LuzTipo::Direccional { sombra: true, .. }
                )
            })
            .count();
        let claves_luz: usize = e.luces.iter().map(|l| l.claves.len()).sum();
        let texturas: Vec<String> = e
            .objetos
            .iter()
            .filter_map(|o| {
                o.material.textura.as_ref().map(|t| {
                    format!(
                        "«{}» {}×{} en {}",
                        if t.nombre.is_empty() { "imagen" } else { &t.nombre },
                        t.ancho,
                        t.alto,
                        o.id
                    )
                })
            })
            .collect();
        let relieves: Vec<String> = e
            .objetos
            .iter()
            .filter_map(|o| {
                o.material.textura_normal.as_ref().map(|t| {
                    format!(
                        "«{}» {}×{} en {} (fuerza {})",
                        if t.nombre.is_empty() { "relieve" } else { &t.nombre },
                        t.ancho,
                        t.alto,
                        o.id,
                        o.material.fuerza_normal
                    )
                })
            })
            .collect();
        vec![format!(
            "escena 3D frames {}..{}: {} objetos ({}), {} triángulos, {} luces ({} con sombra {}px, {} claves de luz), cámara fov {:.0}°{} SSAA{}x, {} expresiones",
            p.start,
            p.end,
            e.objetos.len(),
            primitivas.join("/"),
            e.triangulos(),
            e.luces.len(),
            sombras,
            e.res_sombra,
            claves_luz,
            e.camara.fov_deg,
            if e.camara.ortografica { " ortográfica" } else { "" },
            e.muestras,
            p.expresiones.len(),
        )]
        .into_iter()
        .chain((!texturas.is_empty()).then(|| {
            format!(
                "textura de color en {} objeto(s): {}",
                texturas.len(),
                texturas.join(", ")
            )
        }))
        .chain((!relieves.is_empty()).then(|| {
            format!(
                "relieve de superficie en {} objeto(s): {}",
                relieves.len(),
                relieves.join(", ")
            )
        }))
        .collect()
    })
}

pub fn op_escena3d(id: &str, p: &PiezaEscena3d) -> Result<commands::Edit> {
    panel::op_registro(id, "scene3d", serde_json::to_value(p)?)
}

/// Escenas que los registros aportan a la secuencia, con expresiones
/// horneadas en claves por frame (solo en memoria). Lo consume
/// `sequence::prepare`: preview y export comparten la preparación.
pub fn escenas_de_registros(
    registros: &[primitivas::Registro],
    frames: u64,
) -> Result<Vec<Escena>> {
    let mut escenas = Vec::new();
    for r in registros.iter().filter(|r| r.enabled) {
        // Paquete 4: el video 3D programable genera su escena del
        // motor propio y entra por el mismo camino que scene3d.
        if r.clase == "video_3d" {
            let v: panel::Video3dPanel = serde_json::from_value(r.payload.clone())?;
            panel::validar_video_3d(&v)?;
            let fin = v
                .start
                .checked_add(v.video.duracion)
                .ok_or_else(|| err("Video 3D: desbordamiento de frames"))?;
            if fin > frames {
                return Err(err(format!(
                    "Video 3D {} fuera de la secuencia ({fin} > {frames} frames)",
                    r.id
                )));
            }
            let (mut escena, _) = v.video.generar().map_err(err)?;
            escena.start = v.start;
            escena.end = fin;
            escena.validar()?;
            escenas.push(escena);
            continue;
        }
        // Gaussian Splatting ya no se hornea como textura de escena:
        // se renderiza por cuadro como capa (`superficie_splats::
        // capas_de_registros` → Style/entrega nativa). Aquí solo se
        // valida el rango para que ninguna ruta lo descarte en
        // silencio si olvida recoger la capa.
        if r.clase == "splats" {
            let p: super::superficie_splats::PiezaSplats =
                serde_json::from_value(r.payload.clone())?;
            super::superficie_splats::validar_pieza(&p)?;
            if p.end > frames {
                return Err(err(format!(
                    "Splats {} fuera de la secuencia ({} > {} frames)",
                    r.id, p.end, frames
                )));
            }
            continue;
        }
        if r.clase != "scene3d" {
            continue;
        }
        let p: PiezaEscena3d = serde_json::from_value(r.payload.clone())?;
        validar_pieza(&p)?;
        if p.end > frames {
            return Err(err(format!(
                "Escena 3D {} fuera de la secuencia ({} > {} frames)",
                r.id, p.end, frames
            )));
        }
        let dur = p.end - p.start;
        let mut escena = p.escena.clone();
        escena.start = p.start;
        escena.end = p.end;
        hornear_expresiones(&mut escena, &p.expresiones, dur)?;
        escena.validar()?;
        escenas.push(escena);
    }
    // Formas rápidas (paquete 5): misma preparación y presupuesto.
    escenas.extend(super::morph_formas::escenas_forma_de_registros(
        registros, frames,
    )?);
    if escenas.len() > 8 {
        return Err(err("Presupuesto de escenas 3D simultáneas: 8"));
    }
    if let Some(r) = registros.iter().find(|r| r.enabled && r.clase == "grafo_creativo" && r.id == "grafo-creativo-v1") {
        let doc: crate::conexiones::Documento = serde_json::from_value(r.payload.clone())?;
        if doc.modular_luces {
            let factor = doc.reconstruir()?.evaluar(&[])?.valor("luz_intensidad")
                .ok_or("Falta la intensidad de luz")? as f32;
            for escena in &mut escenas {
                for luz in &mut escena.luces {
                    if let scene3d::LuzTipo::Ambiente { intensidad, .. } = &mut luz.tipo {
                        *intensidad *= factor;
                    }
                }
                escena.validar()?;
            }
        }
    }
    Ok(escenas)
}

fn hornear_expresiones(
    escena: &mut Escena,
    expresiones: &[ExpresionEscena],
    dur: u64,
) -> Result<()> {
    // Valores muestreados por (objeto, canal).
    let mut valores: Vec<(&ExpresionEscena, Vec<f32>)> = Vec::new();
    for e in expresiones {
        let v = panel::compilar_expresion(&e.expresion)?.muestrear(
            dur,
            e.rango_milli[0] as f64 / 1000.,
            e.rango_milli[1] as f64 / 1000.,
        )?;
        valores.push((e, v));
    }
    let lineal = [0., 0., 1., 1.];
    for objeto in &mut escena.objetos {
        let suyas: Vec<_> = valores
            .iter()
            .filter(|(e, _)| e.objeto.as_deref() == Some(objeto.id.as_str()))
            .collect();
        if suyas.is_empty() {
            continue;
        }
        let base = objeto.clone();
        objeto.claves = (0..dur)
            .map(|tau| {
                let t = base.transform_en(tau);
                let mut clave = scene3d::ClaveObjeto {
                    frame: tau,
                    pos: t.pos,
                    rot_deg: t.rot_deg,
                    scale: t.scale,
                    bezier: lineal,
                    modo: scene3d::Interpolacion::Lineal,
                };
                for (e, v) in &suyas {
                    let valor = v[tau as usize] as f64;
                    let (grupo, eje) = e.canal.split_once('.').unwrap();
                    let i = match eje {
                        "x" => 0,
                        "y" => 1,
                        _ => 2,
                    };
                    match grupo {
                        "pos" => clave.pos[i] = valor,
                        "rot" => clave.rot_deg[i] = valor,
                        _ => clave.scale[i] = valor,
                    }
                }
                clave
            })
            .collect();
    }
    let de_camara: Vec<_> = valores.iter().filter(|(e, _)| e.objeto.is_none()).collect();
    if !de_camara.is_empty() {
        let base = escena.camara.clone();
        escena.camara.claves = (0..dur)
            .map(|tau| {
                let (pos, target, fov) = base.en(tau);
                let mut clave = scene3d::ClaveCamara {
                    frame: tau,
                    pos,
                    target,
                    fov_deg: fov,
                    bezier: lineal,
                    modo: scene3d::Interpolacion::Lineal,
                };
                for (e, v) in &de_camara {
                    let valor = v[tau as usize] as f64;
                    match e.canal.as_str() {
                        "cam.fov" => clave.fov_deg = valor,
                        canal => {
                            let (grupo, eje) = canal.rsplit_once('.').unwrap();
                            let i = match eje {
                                "x" => 0,
                                "y" => 1,
                                _ => 2,
                            };
                            if grupo == "cam.pos" {
                                clave.pos[i] = valor;
                            } else {
                                clave.target[i] = valor;
                            }
                        }
                    }
                }
                clave
            })
            .collect();
    }
    Ok(())
}

// ------------------------------------------------------- viewport/gizmo
/// Modo del gizmo de autoría en el viewport.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ModoGizmo {
    Mover,
    Rotar,
    Escalar,
}

/// Arrastre del gizmo tal como lo entrega la interfaz: objeto, modo,
/// eje (0=X, 1=Y, 2=Z; `None` = mover libre en el plano de cámara o
/// escalar uniforme; rotar exige eje), frame de la secuencia,
/// píxeles desde/hasta y tamaño del viewport. `ajuste` es el paso de
/// imán opcional: unidades de mundo al mover, grados al rotar,
/// paso de factor al escalar.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ArrastreGizmo {
    pub objeto: String,
    pub modo: ModoGizmo,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eje: Option<usize>,
    pub frame: u64,
    pub desde: [f64; 2],
    pub hasta: [f64; 2],
    pub ancho: usize,
    pub alto: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ajuste: Option<f64>,
}

/// Resultado de aplicar el gizmo: pieza nueva (la anterior no se
/// toca), motivos visibles y la clave escrita con antes/después.
#[derive(Clone, Debug)]
pub struct ResultadoGizmo {
    pub pieza: PiezaEscena3d,
    pub motivos: Vec<String>,
    pub clave_frame: u64,
    pub antes: Transform,
    pub despues: Transform,
}

fn escena_preparada(pieza: &PiezaEscena3d) -> Result<Escena> {
    validar_pieza(pieza)?;
    let registro = primitivas::Registro::nuevo(
        "viewport".into(),
        "scene3d".into(),
        None,
        None,
        serde_json::to_value(pieza)?,
        motivos_de(&serde_json::to_value(pieza)?),
    )?;
    Ok(escenas_de_registros(&[registro], pieza.end)?.remove(0))
}

/// Selección en el viewport: objeto visible bajo el píxel en el
/// frame dado, sobre la escena tal como se prepara para preview y
/// salida (expresiones horneadas incluidas).
pub fn viewport_seleccionar(
    pieza: &PiezaEscena3d,
    frame: u64,
    ancho: usize,
    alto: usize,
    x: usize,
    y: usize,
) -> Result<Option<Seleccion3d>> {
    escena_preparada(pieza)?.seleccionar(frame, ancho, alto, x, y)
}

/// Centro del gizmo en píxeles para un objeto (donde la interfaz
/// dibuja los ejes); `None` si queda tras la cámara.
pub fn viewport_centro(
    pieza: &PiezaEscena3d,
    objeto: &str,
    frame: u64,
    ancho: usize,
    alto: usize,
) -> Result<Option<[f64; 2]>> {
    let escena = escena_preparada(pieza)?;
    if frame < pieza.start || frame >= pieza.end {
        return Err(err("Viewport 3D: frame fuera de la pieza"));
    }
    let centro = escena.posicion_mundo(objeto, frame - pieza.start)?;
    escena.proyectar_punto(frame, ancho, alto, centro)
}

fn nombre_eje(eje: usize) -> &'static str {
    ["X", "Y", "Z"][eje]
}

/// Aplica un arrastre del gizmo y devuelve la pieza con la clave
/// escrita en el frame del arrastre (τ local). La pose de partida es
/// la evaluada en ese frame (claves/base); el resto de canales de la
/// clave conservan esa pose, así insertar la clave no mueve nada más.
/// Abstenciones nombradas: objeto/frame/eje fuera de cotas, eje de
/// frente a la cámara, arrastre desde el centro al rotar/escalar, o
/// canal gobernado por una expresión de la pieza.
pub fn aplicar_gizmo(pieza: &PiezaEscena3d, a: &ArrastreGizmo) -> Result<ResultadoGizmo> {
    validar_pieza(pieza)?;
    if a.frame < pieza.start || a.frame >= pieza.end {
        return Err(err("Gizmo 3D: frame fuera de la pieza"));
    }
    if a.ancho == 0 || a.alto == 0 || a.ancho > 16384 || a.alto > 16384 {
        return Err(err("Gizmo 3D: viewport fuera de cotas"));
    }
    if a.desde.iter().chain(&a.hasta).any(|v| !v.is_finite()) {
        return Err(err("Gizmo 3D: píxeles de arrastre no finitos"));
    }
    if a.ajuste.is_some_and(|p| !p.is_finite() || p <= 0.) {
        return Err(err("Gizmo 3D: paso de ajuste inválido"));
    }
    if a.eje.is_some_and(|e| e > 2) {
        return Err(err("Gizmo 3D: eje fuera de cotas (0=X, 1=Y, 2=Z)"));
    }
    if a.modo == ModoGizmo::Rotar && a.eje.is_none() {
        return Err(err("Gizmo 3D: rotar exige un eje (X, Y o Z)"));
    }
    let tau = a.frame - pieza.start;
    let indice = pieza
        .escena
        .objetos
        .iter()
        .position(|o| o.id == a.objeto)
        .ok_or_else(|| err(format!("Gizmo 3D: objeto inexistente {}", a.objeto)))?;
    // Canal gobernado por expresión: la clave quedaría tapada al
    // preparar; se abstiene en vez de escribir algo que no manda.
    // Solo bloquea el canal exacto que el arrastre escribe: mover
    // en X convive con una expresión en pos.y.
    let grupo = match a.modo {
        ModoGizmo::Mover => "pos",
        ModoGizmo::Rotar => "rot",
        ModoGizmo::Escalar => "scale",
    };
    let canales: Vec<String> = match a.eje {
        Some(eje) => vec![format!("{grupo}.{}", ["x", "y", "z"][eje])],
        None => ["x", "y", "z"]
            .iter()
            .map(|e| format!("{grupo}.{e}"))
            .collect(),
    };
    if let Some(e) = pieza
        .expresiones
        .iter()
        .find(|e| e.objeto.as_deref() == Some(a.objeto.as_str()) && canales.contains(&e.canal))
    {
        return Err(err(format!(
            "Gizmo 3D: el canal {} de «{}» lo gobierna una expresión; ajusta la expresión o quítala antes de arrastrar",
            e.canal, a.objeto
        )));
    }
    // Geometría del arrastre sobre la escena preparada (la que se
    // ve); la clave se escribe sobre la pieza original.
    let preparada = escena_preparada(pieza)?;
    let centro_mundo = preparada.posicion_mundo(&a.objeto, tau)?;
    let centro_px = preparada
        .proyectar_punto(a.frame, a.ancho, a.alto, centro_mundo)?
        .ok_or_else(|| err("Gizmo 3D: el objeto queda tras la cámara"))?;
    let arrastre = [a.hasta[0] - a.desde[0], a.hasta[1] - a.desde[1]];
    let antes = pieza.escena.objetos[indice].transform_en(tau);
    let mut despues = antes;
    let mut motivo;
    let ajustar = |v: f64| match a.ajuste {
        Some(paso) => (v / paso).round() * paso,
        None => v,
    };
    match a.modo {
        ModoGizmo::Mover => {
            let delta_mundo = match a.eje {
                Some(eje) => {
                    let mut eje_mundo = [0.; 3];
                    eje_mundo[eje] = 1.;
                    let punta = preparada
                        .proyectar_punto(
                            a.frame,
                            a.ancho,
                            a.alto,
                            [
                                centro_mundo[0] + eje_mundo[0],
                                centro_mundo[1] + eje_mundo[1],
                                centro_mundo[2] + eje_mundo[2],
                            ],
                        )?
                        .ok_or_else(|| err("Gizmo 3D: el eje sale tras la cámara"))?;
                    let dir_px = [punta[0] - centro_px[0], punta[1] - centro_px[1]];
                    let px_por_unidad = (dir_px[0].powi(2) + dir_px[1].powi(2)).sqrt();
                    if px_por_unidad < 1. {
                        return Err(err(format!(
                            "Gizmo 3D: el eje {} apunta a la cámara en este encuadre; mueve libre o gira la cámara",
                            nombre_eje(eje)
                        )));
                    }
                    let avance_px =
                        (arrastre[0] * dir_px[0] + arrastre[1] * dir_px[1]) / px_por_unidad;
                    let avance = ajustar(avance_px / px_por_unidad);
                    motivo = format!(
                        "mover «{}» en {} {:+.3} en el frame {}",
                        a.objeto,
                        nombre_eje(eje),
                        avance,
                        a.frame
                    );
                    let mut d = [0.; 3];
                    d[eje] = avance;
                    d
                }
                None => {
                    // Plano por el centro perpendicular a la mirada:
                    // intersectar los rayos desde/hasta con él.
                    let (cam_pos, target, _) = preparada.camara.en(tau);
                    let frente = {
                        let f = [
                            target[0] - cam_pos[0],
                            target[1] - cam_pos[1],
                            target[2] - cam_pos[2],
                        ];
                        let n = (f[0].powi(2) + f[1].powi(2) + f[2].powi(2)).sqrt();
                        [f[0] / n, f[1] / n, f[2] / n]
                    };
                    let en_plano = |px: [f64; 2]| -> Result<[f64; 3]> {
                        let x = px[0].floor().clamp(0., (a.ancho - 1) as f64) as usize;
                        let y = px[1].floor().clamp(0., (a.alto - 1) as f64) as usize;
                        // Rayo por el píxel entero más cercano y
                        // corrección subpíxel: se usa el rayo del
                        // centro del píxel elegido; el arrastre fino
                        // lo da el ajuste si se pide.
                        let (origen, dir) =
                            preparada.rayo_viewport(a.frame, a.ancho, a.alto, x, y)?;
                        let denominador =
                            dir[0] * frente[0] + dir[1] * frente[1] + dir[2] * frente[2];
                        if denominador.abs() < 1e-12 {
                            return Err(err("Gizmo 3D: rayo paralelo al plano de arrastre"));
                        }
                        let t = ((centro_mundo[0] - origen[0]) * frente[0]
                            + (centro_mundo[1] - origen[1]) * frente[1]
                            + (centro_mundo[2] - origen[2]) * frente[2])
                            / denominador;
                        Ok([
                            origen[0] + dir[0] * t,
                            origen[1] + dir[1] * t,
                            origen[2] + dir[2] * t,
                        ])
                    };
                    let (p0, p1) = (en_plano(a.desde)?, en_plano(a.hasta)?);
                    let d = [
                        ajustar(p1[0] - p0[0]),
                        ajustar(p1[1] - p0[1]),
                        ajustar(p1[2] - p0[2]),
                    ];
                    motivo = format!(
                        "mover «{}» libre ({:+.3}, {:+.3}, {:+.3}) en el frame {}",
                        a.objeto, d[0], d[1], d[2], a.frame
                    );
                    d
                }
            };
            let delta_local = pieza
                .escena
                .delta_mundo_a_local(&a.objeto, tau, delta_mundo)?;
            despues.pos = [
                antes.pos[0] + delta_local[0],
                antes.pos[1] + delta_local[1],
                antes.pos[2] + delta_local[2],
            ];
        }
        ModoGizmo::Rotar => {
            let eje = a.eje.unwrap();
            let v0 = [a.desde[0] - centro_px[0], a.desde[1] - centro_px[1]];
            let v1 = [a.hasta[0] - centro_px[0], a.hasta[1] - centro_px[1]];
            if (v0[0].powi(2) + v0[1].powi(2)).sqrt() < 4.
                || (v1[0].powi(2) + v1[1].powi(2)).sqrt() < 4.
            {
                return Err(err(
                    "Gizmo 3D: arrastra desde el anillo, no desde el centro, para rotar",
                ));
            }
            // Ángulo visual (pantalla y hacia abajo): positivo =
            // antihorario visto desde la cámara. El signo se invierte
            // si el eje local apunta alejándose de la cámara.
            let giro_visual = (v0[1].atan2(v0[0]) - v1[1].atan2(v1[0])).to_degrees();
            let mut eje_local = [0.; 3];
            eje_local[eje] = 1.;
            let padre = pieza.escena.objetos[indice].padre.clone();
            let eje_mundo = match &padre {
                None => eje_local,
                Some(p) => {
                    let matrices = pieza.escena.matrices_mundo(tau)?;
                    let m = &matrices[p];
                    let v = [
                        m[0][0] * eje_local[0] + m[0][1] * eje_local[1] + m[0][2] * eje_local[2],
                        m[1][0] * eje_local[0] + m[1][1] * eje_local[1] + m[1][2] * eje_local[2],
                        m[2][0] * eje_local[0] + m[2][1] * eje_local[1] + m[2][2] * eje_local[2],
                    ];
                    let n = (v[0].powi(2) + v[1].powi(2) + v[2].powi(2)).sqrt();
                    if n < 1e-12 {
                        return Err(err("Gizmo 3D: padre con transformada singular"));
                    }
                    [v[0] / n, v[1] / n, v[2] / n]
                }
            };
            let (cam_pos, target, _) = preparada.camara.en(tau);
            let hacia_camara = [
                cam_pos[0] - target[0],
                cam_pos[1] - target[1],
                cam_pos[2] - target[2],
            ];
            let signo = if eje_mundo[0] * hacia_camara[0]
                + eje_mundo[1] * hacia_camara[1]
                + eje_mundo[2] * hacia_camara[2]
                >= 0.
            {
                1.
            } else {
                -1.
            };
            let grados = ajustar(giro_visual * signo);
            despues.rot_deg[eje] = antes.rot_deg[eje] + grados;
            motivo = format!(
                "rotar «{}» en {} {:+.2}° en el frame {}",
                a.objeto,
                nombre_eje(eje),
                grados,
                a.frame
            );
        }
        ModoGizmo::Escalar => {
            let d0 =
                ((a.desde[0] - centro_px[0]).powi(2) + (a.desde[1] - centro_px[1]).powi(2)).sqrt();
            let d1 =
                ((a.hasta[0] - centro_px[0]).powi(2) + (a.hasta[1] - centro_px[1]).powi(2)).sqrt();
            if d0 < 4. {
                return Err(err(
                    "Gizmo 3D: arrastra desde el asa, no desde el centro, para escalar",
                ));
            }
            let factor = ajustar(d1 / d0);
            if factor <= 0. {
                return Err(err("Gizmo 3D: factor de escala no positivo"));
            }
            match a.eje {
                Some(eje) => {
                    despues.scale[eje] = antes.scale[eje] * factor;
                    motivo = format!(
                        "escalar «{}» en {} ×{:.3} en el frame {}",
                        a.objeto,
                        nombre_eje(eje),
                        factor,
                        a.frame
                    );
                }
                None => {
                    despues.scale = antes.scale.map(|v| v * factor);
                    motivo = format!(
                        "escalar «{}» uniforme ×{:.3} en el frame {}",
                        a.objeto, factor, a.frame
                    );
                }
            }
        }
    }
    if let Some(paso) = a.ajuste {
        motivo.push_str(&format!(" (ajuste a {paso})"));
    }
    let mut nueva = pieza.clone();
    let objeto = &mut nueva.escena.objetos[indice];
    let unica = objeto.claves.is_empty();
    match objeto.claves.iter_mut().find(|c| c.frame == tau) {
        Some(clave) => {
            // Se conserva el easing/modo de la clave que ya había.
            clave.pos = despues.pos;
            clave.rot_deg = despues.rot_deg;
            clave.scale = despues.scale;
            motivo.push_str("; clave existente actualizada");
        }
        None => {
            let clave = scene3d::ClaveObjeto {
                frame: tau,
                pos: despues.pos,
                rot_deg: despues.rot_deg,
                scale: despues.scale,
                bezier: [0.42, 0., 0.58, 1.],
                modo: scene3d::Interpolacion::Bezier,
            };
            let pos = objeto.claves.partition_point(|c| c.frame < tau);
            objeto.claves.insert(pos, clave);
            motivo.push_str(if unica {
                "; primera clave: pose constante en toda la pieza hasta añadir otra"
            } else {
                "; clave nueva insertada"
            });
        }
    }
    validar_pieza(&nueva)?;
    Ok(ResultadoGizmo {
        pieza: nueva,
        motivos: vec![motivo],
        clave_frame: tau,
        antes,
        despues,
    })
}

/// Operación journalada del gizmo: mismo registro `scene3d` (mismo
/// id sustituye), motivos del arrastre + de la escena, digest de
/// aprobación sobre el payload exacto; undo restaura la pieza previa.
pub fn op_gizmo(id: &str, pieza: &PiezaEscena3d, a: &ArrastreGizmo) -> Result<commands::Edit> {
    let r = aplicar_gizmo(pieza, a)?;
    let payload = serde_json::to_value(&r.pieza)?;
    let mut motivos = r.motivos;
    motivos.extend(motivos_de(&payload));
    motivos.truncate(32);
    Ok(commands::Edit::SetPrimitive {
        registro: primitivas::Registro::nuevo(
            id.into(),
            "scene3d".into(),
            None,
            None,
            payload,
            motivos,
        )?,
    })
}

// ------------------------------------------------- pintado del viewport
/// Forma de un asa del gizmo tal como se pinta: segmento del centro a
/// la punta (mover/escalar por eje) o anillo alrededor del centro
/// (rotar; `hasta` marca el radio sobre la horizontal).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormaAsa {
    Linea,
    Anillo,
    Centro,
}

/// Asa visible del gizmo en píxeles del viewport, con etiqueta en
/// lenguaje de editor («X», «Libre»…) y color propio por eje. La
/// ventana la pinta tal cual y el arrastre se convierte con
/// `arrastre_desde_asa`: la geometría manda aquí, no en la ventana.
#[derive(Clone, Debug, PartialEq)]
pub struct AsaGizmo {
    /// Eje 0=X, 1=Y, 2=Z; `None` = libre (mover) o uniforme (escalar).
    pub eje: Option<usize>,
    pub etiqueta: &'static str,
    pub forma: FormaAsa,
    pub desde: [f64; 2],
    pub hasta: [f64; 2],
    pub color: [u8; 3],
}

/// Viewport pintado a buffer: la escena compuesta sobre fondo oscuro
/// (lo mismo que se ve en el monitor, sin el resto de la secuencia)
/// con la selección y el gizmo rasterizados encima, más la geometría
/// de las asas para que la ventana etiquete y recoja el puntero sin
/// recalcular nada. Sin selección no hay asas: primero se elige.
#[derive(Clone, Debug)]
pub struct PintadoViewport {
    pub ancho: usize,
    pub alto: usize,
    pub rgba: Vec<u8>,
    pub seleccionado: Option<String>,
    pub centro: Option<[f64; 2]>,
    pub asas: Vec<AsaGizmo>,
    /// Ejes que apuntan a la cámara en este encuadre: no se pintan
    /// asa y se nombran para que la interfaz lo explique.
    pub ejes_ocultos: Vec<&'static str>,
    /// Objetos elegibles (id, nombre visible) en orden de escena.
    pub objetos: Vec<(String, String)>,
}

const COLOR_EJE: [[u8; 3]; 3] = [[235, 87, 87], [111, 207, 151], [86, 156, 246]];
const COLOR_LIBRE: [u8; 3] = [166, 160, 244];
const FONDO_VIEWPORT: [f32; 3] = [0.004, 0.004, 0.006];

fn pintar_pixel(rgba: &mut [u8], ancho: usize, alto: usize, x: i64, y: i64, color: [u8; 3]) {
    if x < 0 || y < 0 || x as usize >= ancho || y as usize >= alto {
        return;
    }
    let i = (y as usize * ancho + x as usize) * 4;
    rgba[i..i + 3].copy_from_slice(&color);
    rgba[i + 3] = 255;
}

fn pintar_linea(
    rgba: &mut [u8],
    ancho: usize,
    alto: usize,
    a: [f64; 2],
    b: [f64; 2],
    color: [u8; 3],
) {
    let pasos = ((b[0] - a[0]).abs().max((b[1] - a[1]).abs()) * 2.).ceil() as i64;
    for s in 0..=pasos.max(1) {
        let t = s as f64 / pasos.max(1) as f64;
        let (x, y) = (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t);
        for dy in -1..=1 {
            for dx in -1..=1 {
                if dx * dx + dy * dy <= 1 {
                    pintar_pixel(
                        rgba,
                        ancho,
                        alto,
                        x.round() as i64 + dx,
                        y.round() as i64 + dy,
                        color,
                    );
                }
            }
        }
    }
}

fn pintar_anillo(
    rgba: &mut [u8],
    ancho: usize,
    alto: usize,
    centro: [f64; 2],
    radio: f64,
    color: [u8; 3],
) {
    let pasos = (radio * 8.).ceil() as i64;
    for s in 0..pasos.max(8) {
        let a = s as f64 / pasos.max(8) as f64 * std::f64::consts::TAU;
        pintar_pixel(
            rgba,
            ancho,
            alto,
            (centro[0] + radio * a.cos()).round() as i64,
            (centro[1] + radio * a.sin()).round() as i64,
            color,
        );
    }
}

/// Pinta el viewport de una pieza en un frame: render de la escena
/// preparada (expresiones horneadas, lo que se ve es lo que se
/// selecciona) compuesto sobre fondo oscuro, y si hay objeto
/// seleccionado, su centro, anillo de selección y las asas del modo
/// pedido rasterizados encima. Abstenciones: frame fuera de la
/// pieza, dimensiones fuera de cotas u objeto inexistente.
pub fn pintar_viewport(
    pieza: &PiezaEscena3d,
    frame: u64,
    ancho: usize,
    alto: usize,
    seleccionado: Option<&str>,
    modo: ModoGizmo,
) -> Result<PintadoViewport> {
    if ancho == 0 || alto == 0 || ancho > 1920 || alto > 1920 {
        return Err(err("Viewport 3D: tamaño fuera de cotas (máx. 1920)"));
    }
    if frame < pieza.start || frame >= pieza.end {
        return Err(err("Viewport 3D: frame fuera de la pieza"));
    }
    let preparada = escena_preparada(pieza)?;
    let (pixeles, _, _) = preparada.render(frame, ancho, alto, &|| false)?;
    let mut rgba = vec![0u8; ancho * alto * 4];
    for (dst, p) in rgba.chunks_exact_mut(4).zip(&pixeles) {
        // Alfa premultiplicado sobre el fondo del editor, a sRGB.
        for c in 0..3 {
            let v = p.rgb[c] + FONDO_VIEWPORT[c] * (1. - p.a);
            dst[c] = (douno_linear_render::compositor::encode_srgb(v) * 255.).round() as u8;
        }
        dst[3] = 255;
    }
    let objetos = pieza
        .escena
        .objetos
        .iter()
        .map(|o| {
            (
                o.id.clone(),
                if o.nombre.is_empty() {
                    o.id.clone()
                } else {
                    o.nombre.clone()
                },
            )
        })
        .collect();
    let mut pintado = PintadoViewport {
        ancho,
        alto,
        rgba,
        seleccionado: None,
        centro: None,
        asas: vec![],
        ejes_ocultos: vec![],
        objetos,
    };
    let Some(objeto) = seleccionado else {
        return Ok(pintado);
    };
    if !pieza.escena.objetos.iter().any(|o| o.id == objeto) {
        return Err(err(format!("Viewport 3D: objeto inexistente {objeto}")));
    }
    pintado.seleccionado = Some(objeto.into());
    let tau = frame - pieza.start;
    let centro_mundo = preparada.posicion_mundo(objeto, tau)?;
    let Some(centro) = preparada.proyectar_punto(frame, ancho, alto, centro_mundo)? else {
        // Tras la cámara: selección nombrada, sin asas que pintar.
        pintado.ejes_ocultos = vec!["X", "Y", "Z"];
        return Ok(pintado);
    };
    pintado.centro = Some(centro);
    let largo = (ancho.min(alto) as f64 * 0.22).clamp(36., 96.);
    // Anillo de selección bajo las asas.
    pintar_anillo(
        &mut pintado.rgba,
        ancho,
        alto,
        centro,
        largo * 0.45,
        COLOR_LIBRE,
    );
    for eje in 0..3 {
        let mut dir_mundo = [0.; 3];
        dir_mundo[eje] = 1.;
        let punta = preparada.proyectar_punto(
            frame,
            ancho,
            alto,
            [
                centro_mundo[0] + dir_mundo[0],
                centro_mundo[1] + dir_mundo[1],
                centro_mundo[2] + dir_mundo[2],
            ],
        )?;
        let dir_px = punta.map(|p| [p[0] - centro[0], p[1] - centro[1]]);
        let norma = dir_px.map_or(0., |d| (d[0].powi(2) + d[1].powi(2)).sqrt());
        if norma < 1. {
            pintado.ejes_ocultos.push(nombre_eje(eje));
            continue;
        }
        let dir = [dir_px.unwrap()[0] / norma, dir_px.unwrap()[1] / norma];
        let asa = match modo {
            ModoGizmo::Rotar => AsaGizmo {
                eje: Some(eje),
                etiqueta: nombre_eje(eje),
                forma: FormaAsa::Anillo,
                desde: centro,
                hasta: [centro[0] + largo * (0.62 + 0.19 * eje as f64), centro[1]],
                color: COLOR_EJE[eje],
            },
            _ => AsaGizmo {
                eje: Some(eje),
                etiqueta: nombre_eje(eje),
                forma: FormaAsa::Linea,
                desde: centro,
                hasta: [centro[0] + dir[0] * largo, centro[1] + dir[1] * largo],
                color: COLOR_EJE[eje],
            },
        };
        match asa.forma {
            FormaAsa::Linea => {
                pintar_linea(
                    &mut pintado.rgba,
                    ancho,
                    alto,
                    asa.desde,
                    asa.hasta,
                    asa.color,
                );
                pintar_anillo(&mut pintado.rgba, ancho, alto, asa.hasta, 5., asa.color);
            }
            FormaAsa::Anillo => {
                pintar_anillo(
                    &mut pintado.rgba,
                    ancho,
                    alto,
                    centro,
                    asa.hasta[0] - centro[0],
                    asa.color,
                );
            }
            FormaAsa::Centro => {}
        }
        pintado.asas.push(asa);
    }
    if modo != ModoGizmo::Rotar {
        // Asa central: mover libre en el plano de cámara o escalar
        // uniforme, según el modo.
        pintado.asas.push(AsaGizmo {
            eje: None,
            etiqueta: if modo == ModoGizmo::Mover {
                "Libre"
            } else {
                "Uniforme"
            },
            forma: FormaAsa::Centro,
            desde: centro,
            hasta: centro,
            color: COLOR_LIBRE,
        });
        for dy in -3..=3 {
            for dx in -3..=3 {
                if dx * dx + dy * dy <= 9 {
                    pintar_pixel(
                        &mut pintado.rgba,
                        ancho,
                        alto,
                        centro[0].round() as i64 + dx,
                        centro[1].round() as i64 + dy,
                        COLOR_LIBRE,
                    );
                }
            }
        }
    }
    Ok(pintado)
}

fn distancia_segmento(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let t = if ab[0] == 0. && ab[1] == 0. {
        0.
    } else {
        (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / (ab[0].powi(2) + ab[1].powi(2)))
            .clamp(0., 1.)
    };
    let q = [a[0] + ab[0] * t, a[1] + ab[1] * t];
    ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt()
}

/// Asa bajo el puntero (índice en `pintado.asas`), si alguna queda a
/// `tolerancia` píxeles. El asa central manda cerca del centro; en
/// rotar manda el anillo más cercano. `None` = clic de selección.
pub fn asa_en(pintado: &PintadoViewport, punto: [f64; 2], tolerancia: f64) -> Option<usize> {
    let centro = pintado.centro?;
    let dist_centro = ((punto[0] - centro[0]).powi(2) + (punto[1] - centro[1]).powi(2)).sqrt();
    let mut mejor: Option<(usize, f64)> = None;
    for (i, asa) in pintado.asas.iter().enumerate() {
        let d = match asa.forma {
            FormaAsa::Centro => {
                if dist_centro <= tolerancia + 4. {
                    return Some(i);
                }
                continue;
            }
            FormaAsa::Linea => distancia_segmento(punto, asa.desde, asa.hasta),
            FormaAsa::Anillo => (dist_centro - (asa.hasta[0] - centro[0])).abs(),
        };
        if d <= tolerancia && mejor.is_none_or(|(_, m)| d < m) {
            mejor = Some((i, d));
        }
    }
    mejor.map(|(i, _)| i)
}

/// Convierte el arrastre de un asa en el `ArrastreGizmo` del modelo
/// probado: desde el punto donde se agarró hasta donde se soltó, en
/// píxeles del viewport pintado. El ajuste (imán) lo decide la
/// interfaz según el modo; aquí solo se transporta.
pub fn arrastre_desde_asa(
    pintado: &PintadoViewport,
    asa: usize,
    modo: ModoGizmo,
    frame: u64,
    desde: [f64; 2],
    hasta: [f64; 2],
    ajuste: Option<f64>,
) -> Result<ArrastreGizmo> {
    let (Some(objeto), Some(asa)) = (&pintado.seleccionado, pintado.asas.get(asa)) else {
        return Err(err("Viewport 3D: arrastre sin selección o sin asa"));
    };
    Ok(ArrastreGizmo {
        objeto: objeto.clone(),
        modo,
        eje: asa.eje,
        frame,
        desde,
        hasta,
        ancho: pintado.ancho,
        alto: pintado.alto,
        ajuste,
    })
}

/// Pieza de escena 3D activa en un frame según los registros del
/// documento (habilitada y cubriendo el frame), con su id de
/// registro para sustituirla al arrastrar. `None` si en ese frame
/// no hay escena: la interfaz lo dice, no inventa una.
pub fn pieza_en_frame(
    registros: &[primitivas::Registro],
    frame: u64,
) -> Result<Option<(String, PiezaEscena3d)>> {
    for r in registros
        .iter()
        .filter(|r| r.clase == "scene3d" && r.enabled)
    {
        let p: PiezaEscena3d = serde_json::from_value(r.payload.clone())?;
        if frame >= p.start && frame < p.end {
            validar_pieza(&p)?;
            return Ok(Some((r.id.clone(), p)));
        }
    }
    Ok(None)
}

/// Escena inicial para crear desde la ventana: esfera metálica sobre
/// suelo con sol y sombra, sin expresiones (todo arrastrable). Es el
/// punto de partida de autoría, no una plantilla cerrada.
pub fn pieza_inicial(start: u64, end: u64) -> PiezaEscena3d {
    use scene3d::{Geometria, Luz, LuzTipo, Material, Objeto, Transform};
    let objeto = |id: &str, nombre: &str, g: Geometria, pos: [f64; 3], base: [f32; 3]| Objeto {
        id: id.into(),
        nombre: nombre.into(),
        padre: None,
        geometria: Some(g),
        material: Material {
            base,
            ..Default::default()
        },
        transform: Transform {
            pos,
            ..Default::default()
        },
        claves: vec![],
        visible: true,
        proyecta_sombra: true,
        recibe_sombra: true,
    };
    let mut esfera = objeto(
        "esfera",
        "Esfera",
        Geometria::Esfera {
            radio: 0.8,
            segmentos: 32,
            anillos: 24,
        },
        [0., 0., 0.],
        [0.65, 0.63, 0.96],
    );
    esfera.material.metalness = 0.9;
    esfera.material.roughness = 0.25;
    PiezaEscena3d {
        start,
        end,
        escena: Escena {
            start: 0,
            end: end.saturating_sub(start),
            luces: vec![Luz {
                id: "sol".into(),
                tipo: LuzTipo::Direccional {
                    dir: [-0.5, -1., -0.4],
                    color: [1.; 3],
                    intensidad: 1.2,
                    sombra: true,
                },
                claves_intensidad: vec![],
                claves: vec![],
            }],
            objetos: vec![
                esfera,
                objeto(
                    "suelo",
                    "Suelo",
                    Geometria::Plano {
                        tamano: [8., 8.],
                        subdiv: 1,
                    },
                    [0., -0.9, 0.],
                    [0.4; 3],
                ),
            ],
            ..Default::default()
        },
        expresiones: vec![],
    }
}

// ------------------------------------------------------------------- CLI
/// `panel3d-obj ARCHIVO.obj`: geometría JSON lista para incrustar en
/// una pieza scene3d (el journal queda autocontenido).
pub fn cli_obj(ruta: &std::path::Path) -> Result<Value> {
    let texto = std::fs::read_to_string(ruta)?;
    let g = scene3d::importar_obj(&texto)?;
    Ok(json!({
        "triangulos": g.triangulos(),
        "geometria": serde_json::to_value(&g)?,
    }))
}

/// `panel3d-render PIEZA.json FRAME W H SALIDA.ppm`: render de la
/// pieza (con expresiones) a PPM sRGB + estadísticas medidas. La
/// salida no se sobrescribe.
pub fn cli_render(
    pieza: &PiezaEscena3d,
    frame: u64,
    w: usize,
    h: usize,
    salida: &std::path::Path,
) -> Result<Value> {
    validar_pieza(pieza)?;
    if frame < pieza.start || frame >= pieza.end {
        return Err(err("panel3d-render: frame fuera de la pieza"));
    }
    if salida.exists() {
        return Err(err("panel3d-render: la salida ya existe"));
    }
    let registro = primitivas::Registro::nuevo(
        "cli".into(),
        "scene3d".into(),
        None,
        None,
        serde_json::to_value(pieza)?,
        motivos_de(&serde_json::to_value(pieza)?),
    )?;
    let escenas = escenas_de_registros(&[registro], pieza.end)?;
    let (pixeles, stats, render) = escenas[0].render(frame, w, h, &|| false)?;
    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
    for p in &pixeles {
        // Compuesto sobre negro para la prueba visual; alfa en stats.
        for c in p.rgb {
            ppm.push((douno_linear_render::compositor::encode_srgb(c) * 255.).round() as u8);
        }
    }
    std::fs::write(salida, ppm)?;
    Ok(json!({
        "frame": frame, "ancho": w, "alto": h,
        "triangulos_entrada": stats.triangulos_entrada,
        "triangulos_descartados_frustum": stats.triangulos_descartados_frustum,
        "mapas_sombra": stats.mapas_sombra,
        "pixeles_testeados": render.pixeles_testeados,
        "pixeles_sombreados": render.pixeles_sombreados,
        "cobertura": pixeles.iter().filter(|p| p.a > 0.5).count(),
    }))
}

/// Exporta la pieza a glTF 2.0 (JSON con buffer embebido) con
/// caller de superficie: escena preparada (expresiones horneadas),
/// primitivas convertidas a malla con la teselación del render
/// (declarado en el inventario) y el exportador de interop.
/// La salida no se sobrescribe.
pub fn exportar_pieza_gltf(
    pieza: &PiezaEscena3d,
    fps: f64,
    salida: &std::path::Path,
) -> Result<Value> {
    if salida.exists() {
        return Err(err("panel3d-gltf: la salida ya existe; elige otra ruta"));
    }
    let mut escena = escena_preparada(pieza)?;
    let mut convertidas: Vec<String> = Vec::new();
    for objeto in escena.objetos.iter_mut() {
        if let Some(g) = &objeto.geometria {
            if !matches!(g, scene3d::Geometria::Malla { .. }) {
                convertidas.push(format!(
                    "objeto «{}»: primitiva {} convertida a malla ({} triángulos, teselación del render)",
                    objeto.id, g.nombre(), g.triangulos()
                ));
                objeto.geometria = Some(g.a_malla());
            }
        }
    }
    let (texto, mut inventario) = super::interop::exportar_gltf(&escena, fps)?;
    inventario.transforma.extend(convertidas);
    let inventario = inventario.firmar_publico()?;
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(salida)?;
    use std::io::Write;
    f.write_all(texto.as_bytes())?;
    f.sync_all()?;
    Ok(json!({
        "salida": salida.display().to_string(),
        "bytes": texto.len(),
        "fps": fps,
        "objetos": escena.objetos.len(),
        "triangulos": escena.triangulos(),
        "inventario": {
            "conserva": inventario.conserva,
            "transforma": inventario.transforma,
            "abstiene": inventario.abstiene,
            "digest": inventario.digest,
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use scene3d::{Geometria, Luz, LuzTipo, Material, Objeto, Transform};

    pub fn pieza_demo() -> PiezaEscena3d {
        let objeto = |id: &str, g: Geometria, pos: [f64; 3], base: [f32; 3]| Objeto {
            id: id.into(),
            nombre: String::new(),
            padre: None,
            geometria: Some(g),
            material: Material {
                base,
                ..Default::default()
            },
            transform: Transform {
                pos,
                ..Default::default()
            },
            claves: vec![],
            visible: true,
            proyecta_sombra: true,
            recibe_sombra: true,
        };
        let mut esfera = objeto(
            "esfera",
            Geometria::Esfera {
                radio: 0.8,
                segmentos: 32,
                anillos: 24,
            },
            [0., 0., 0.],
            [0.65, 0.63, 0.96],
        );
        esfera.material.metalness = 0.9;
        esfera.material.roughness = 0.25;
        PiezaEscena3d {
            start: 0,
            end: 90,
            escena: Escena {
                start: 0,
                end: 90,
                luces: vec![Luz {
                    id: "sol".into(),
                    tipo: LuzTipo::Direccional {
                        dir: [-0.5, -1., -0.4],
                        color: [1.; 3],
                        intensidad: 1.2,
                        sombra: true,
                    },
                    claves_intensidad: vec![],
                    claves: vec![],
                }],
                objetos: vec![
                    esfera,
                    objeto(
                        "suelo",
                        Geometria::Plano {
                            tamano: [8., 8.],
                            subdiv: 1,
                        },
                        [0., -0.9, 0.],
                        [0.4; 3],
                    ),
                ],
                ..Default::default()
            },
            expresiones: vec![ExpresionEscena {
                objeto: Some("esfera".into()),
                canal: "rot.y".into(),
                expresion: "frame * 4".into(),
                rango_milli: [0, 360_000],
            }],
        }
    }

    #[test]
    fn pieza_valida_motivos_y_horneado() {
        let p = pieza_demo();
        validar_pieza(&p).unwrap();
        let op = op_escena3d("esc:1", &p).unwrap();
        let commands::Edit::SetPrimitive { registro } = op else {
            panic!("op de panel")
        };
        assert!(registro.motivos[0].contains("escena 3D"));
        let escenas = escenas_de_registros(&[registro.clone()], 90).unwrap();
        assert_eq!(escenas.len(), 1);
        let claves = &escenas[0].objetos[0].claves;
        assert_eq!(claves.len(), 90, "expresión horneada por frame");
        assert!((claves[45].rot_deg[1] - 180.).abs() < 1e-9);
        // Fuera de secuencia: abstención al componer.
        assert!(escenas_de_registros(&[registro], 60).is_err());
    }

    #[test]
    fn abstenciones_expresion_y_canal() {
        let mut p = pieza_demo();
        p.expresiones[0].canal = "pos.w".into();
        assert!(validar_pieza(&p).is_err());
        let mut p = pieza_demo();
        p.expresiones[0].expresion = "1/(frame-45)".into();
        assert!(validar_pieza(&p).is_err(), "explota en frame 45");
        let mut p = pieza_demo();
        p.expresiones[0].objeto = Some("fantasma".into());
        assert!(validar_pieza(&p).is_err());
        let mut p = pieza_demo();
        p.expresiones.push(p.expresiones[0].clone());
        assert!(validar_pieza(&p).is_err(), "canal duplicado");
    }

    fn arrastre(
        objeto: &str,
        modo: ModoGizmo,
        eje: Option<usize>,
        desde: [f64; 2],
        hasta: [f64; 2],
    ) -> ArrastreGizmo {
        ArrastreGizmo {
            objeto: objeto.into(),
            modo,
            eje,
            frame: 45,
            desde,
            hasta,
            ancho: 200,
            alto: 200,
            ajuste: None,
        }
    }

    #[test]
    fn viewport_seleccion_y_centro() {
        let p = pieza_demo();
        let centro = viewport_centro(&p, "esfera", 45, 200, 200)
            .unwrap()
            .unwrap();
        assert!((centro[0] - 100.).abs() < 1e-9 && (centro[1] - 100.).abs() < 1e-9);
        let sel = viewport_seleccionar(&p, 45, 200, 200, 100, 100)
            .unwrap()
            .unwrap();
        assert_eq!(sel.objeto, "esfera");
        assert!(
            viewport_seleccionar(&p, 45, 200, 200, 2, 2)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn gizmo_mover_rotar_escalar_escribe_claves() {
        let p = pieza_demo();
        // Mover en X con ajuste a 0.25: clave en τ=45, Y/Z intactos.
        let mut a = arrastre(
            "esfera",
            ModoGizmo::Mover,
            Some(0),
            [100., 100.],
            [140., 100.],
        );
        a.ajuste = Some(0.25);
        let r = aplicar_gizmo(&p, &a).unwrap();
        println!("gizmo mover: {:?} pos {:?}", r.motivos, r.despues.pos);
        assert_eq!(r.clave_frame, 45);
        assert!(r.despues.pos[0] > 0.4 && (r.despues.pos[0] / 0.25).fract().abs() < 1e-9);
        assert_eq!(r.despues.pos[1..], [0., 0.]);
        let claves = &r.pieza.escena.objetos[0].claves;
        assert_eq!(claves.len(), 1);
        assert_eq!(claves[0].frame, 45);
        assert_eq!(claves[0].pos, r.despues.pos);
        // La pieza original no se tocó (undo = registro anterior).
        assert!(p.escena.objetos[0].claves.is_empty());
        // Op journalada: motivos del arrastre + escena, digest firmado.
        let op = op_gizmo("esc:1", &p, &a).unwrap();
        let commands::Edit::SetPrimitive { registro } = op else {
            panic!("op de gizmo")
        };
        assert!(registro.motivos[0].contains("mover «esfera» en X"));
        assert_eq!(
            registro.digest,
            primitivas::Registro::digest_de(
                &registro.clase,
                None,
                None,
                &registro.payload,
                &registro.motivos
            )
            .unwrap()
        );
        // Rotar el suelo 90° en Y arrastrando del este al norte.
        let centro_suelo = viewport_centro(&p, "suelo", 45, 200, 200).unwrap().unwrap();
        let mut a = arrastre(
            "suelo",
            ModoGizmo::Rotar,
            Some(1),
            [centro_suelo[0] + 30., centro_suelo[1]],
            [centro_suelo[0], centro_suelo[1] - 30.],
        );
        a.ajuste = Some(15.);
        let r = aplicar_gizmo(&p, &a).unwrap();
        assert!((r.despues.rot_deg[1] - 90.).abs() < 1e-9, "{:?}", r.despues);
        // Escalar uniforme ×2 alejando el asa del centro.
        let a = arrastre(
            "esfera",
            ModoGizmo::Escalar,
            None,
            [110., 100.],
            [120., 100.],
        );
        let r = aplicar_gizmo(&p, &a).unwrap();
        assert_eq!(r.despues.scale, [2., 2., 2.]);
        // Mover libre en el plano de cámara: solo X/Y de mundo.
        let a = arrastre("esfera", ModoGizmo::Mover, None, [100., 100.], [120., 90.]);
        let r = aplicar_gizmo(&p, &a).unwrap();
        assert!(r.despues.pos[0] > 0.2 && r.despues.pos[1] > 0.1);
        assert!(r.despues.pos[2].abs() < 1e-9, "{:?}", r.despues.pos);
    }

    #[test]
    fn gizmo_abstenciones_nombradas() {
        let p = pieza_demo();
        // rot.y de la esfera lo gobierna la expresión de la demo.
        let a = arrastre(
            "esfera",
            ModoGizmo::Rotar,
            Some(1),
            [130., 100.],
            [100., 70.],
        );
        let e = aplicar_gizmo(&p, &a).unwrap_err().to_string();
        assert!(e.contains("expresión"), "{e}");
        // Eje Z de frente a la cámara.
        let a = arrastre(
            "esfera",
            ModoGizmo::Mover,
            Some(2),
            [100., 100.],
            [140., 100.],
        );
        let e = aplicar_gizmo(&p, &a).unwrap_err().to_string();
        assert!(e.contains("apunta a la cámara"), "{e}");
        // Rotar sin eje, escalar desde el centro, objeto/frame malos.
        let a = arrastre("suelo", ModoGizmo::Rotar, None, [130., 100.], [100., 70.]);
        assert!(aplicar_gizmo(&p, &a).is_err());
        let a = arrastre(
            "esfera",
            ModoGizmo::Escalar,
            None,
            [100., 100.],
            [120., 100.],
        );
        assert!(aplicar_gizmo(&p, &a).is_err());
        let a = arrastre("fantasma", ModoGizmo::Mover, Some(0), [0., 0.], [10., 0.]);
        assert!(aplicar_gizmo(&p, &a).is_err());
        let mut a = arrastre(
            "esfera",
            ModoGizmo::Mover,
            Some(0),
            [100., 100.],
            [140., 100.],
        );
        a.frame = 500;
        assert!(aplicar_gizmo(&p, &a).is_err());
    }

    #[test]
    fn pintar_viewport_buffer_asas_y_seleccion() {
        let p = pieza_inicial(0, 90);
        validar_pieza(&p).unwrap();
        // Sin selección: escena pintada, sin asas.
        let sin = pintar_viewport(&p, 45, 200, 200, None, ModoGizmo::Mover).unwrap();
        assert_eq!(sin.rgba.len(), 200 * 200 * 4);
        assert!(sin.asas.is_empty() && sin.centro.is_none());
        let cobertura = sin
            .rgba
            .chunks_exact(4)
            .filter(|px| px[0] > 40 || px[1] > 40 || px[2] > 40)
            .count();
        assert!(
            cobertura > 1_000,
            "escena visible en el buffer: {cobertura}"
        );
        assert_eq!(sin.objetos.len(), 2);
        // Con la esfera elegida: centro al medio, X a la derecha,
        // Y hacia arriba, Z de frente a la cámara queda oculta y
        // nombrada; el asa central es «Libre».
        let con = pintar_viewport(&p, 45, 200, 200, Some("esfera"), ModoGizmo::Mover).unwrap();
        let centro = con.centro.unwrap();
        assert!((centro[0] - 100.).abs() < 1e-9 && (centro[1] - 100.).abs() < 1e-9);
        assert_eq!(con.ejes_ocultos, vec!["Z"]);
        let asa = |e: &str| con.asas.iter().find(|a| a.etiqueta == e).unwrap().clone();
        assert!(asa("X").hasta[0] > centro[0] + 30. && (asa("X").hasta[1] - centro[1]).abs() < 1.);
        assert!(asa("Y").hasta[1] < centro[1] - 30. && (asa("Y").hasta[0] - centro[0]).abs() < 1.);
        assert_eq!(asa("Libre").forma, FormaAsa::Centro);
        // El gizmo está rasterizado en el buffer: píxel del asa X en
        // su color y centro iris; sin selección esos píxeles difieren.
        let px = |img: &PintadoViewport, x: usize, y: usize| {
            let i = (y * img.ancho + x) * 4;
            [img.rgba[i], img.rgba[i + 1], img.rgba[i + 2]]
        };
        let medio_x = ((centro[0] + asa("X").hasta[0]) / 2.) as usize;
        assert_eq!(px(&con, medio_x, 100), COLOR_EJE[0]);
        assert_eq!(px(&con, 100, 100), COLOR_LIBRE);
        assert_ne!(px(&sin, medio_x, 100), COLOR_EJE[0]);
        // Hit-test: punta X, centro libre, esquina ninguna.
        let i_x = con.asas.iter().position(|a| a.etiqueta == "X").unwrap();
        assert_eq!(asa_en(&con, asa("X").hasta, 8.), Some(i_x));
        let i_libre = con.asas.iter().position(|a| a.etiqueta == "Libre").unwrap();
        assert_eq!(asa_en(&con, centro, 8.), Some(i_libre));
        assert_eq!(asa_en(&con, [4., 4.], 8.), None);
        // El arrastre del asa X escribe la clave por el modelo probado.
        let a = arrastre_desde_asa(
            &con,
            i_x,
            ModoGizmo::Mover,
            45,
            asa("X").hasta,
            [asa("X").hasta[0] + 40., asa("X").hasta[1]],
            Some(0.25),
        )
        .unwrap();
        let r = aplicar_gizmo(&p, &a).unwrap();
        assert_eq!(r.clave_frame, 45);
        assert!(r.despues.pos[0] > 0.4 && r.despues.pos[1] == 0.);
        // Rotar pinta anillos concéntricos y el hit-test elige el suyo.
        let rot = pintar_viewport(&p, 45, 200, 200, Some("suelo"), ModoGizmo::Rotar).unwrap();
        assert!(rot.asas.iter().all(|a| a.forma == FormaAsa::Anillo));
        let anillo_y = rot.asas.iter().find(|a| a.etiqueta == "Y").unwrap();
        let radio = anillo_y.hasta[0] - rot.centro.unwrap()[0];
        let i_y = rot.asas.iter().position(|a| a.etiqueta == "Y").unwrap();
        assert_eq!(
            asa_en(
                &rot,
                [rot.centro.unwrap()[0] + radio, rot.centro.unwrap()[1]],
                6.
            ),
            Some(i_y)
        );
        // Abstenciones: frame fuera, objeto fantasma, tamaño enorme.
        assert!(pintar_viewport(&p, 500, 200, 200, None, ModoGizmo::Mover).is_err());
        assert!(pintar_viewport(&p, 45, 200, 200, Some("fantasma"), ModoGizmo::Mover).is_err());
        assert!(pintar_viewport(&p, 45, 4000, 200, None, ModoGizmo::Mover).is_err());
    }

    #[test]
    fn pieza_en_frame_desde_registros() {
        let p = pieza_inicial(30, 120);
        let commands::Edit::SetPrimitive { registro } = op_escena3d("escena3d-1", &p).unwrap()
        else {
            panic!("op de escena")
        };
        let (id, leida) = pieza_en_frame(std::slice::from_ref(&registro), 45)
            .unwrap()
            .unwrap();
        assert_eq!(id, "escena3d-1");
        assert_eq!(leida, p);
        assert!(pieza_en_frame(&[registro.clone()], 10).unwrap().is_none());
        let mut apagado = registro;
        apagado.enabled = false;
        assert!(pieza_en_frame(&[apagado], 45).unwrap().is_none());
    }

    #[test]
    fn motivos_nombran_la_textura() {
        let mut p = pieza_demo();
        p.escena.objetos[0].material.textura =
            Some(scene3d::TexturaImagen::desde_rgba("piel", 2, 2, &[255; 16]).unwrap());
        p.escena.objetos[0].material.textura_normal = Some(
            scene3d::TexturaImagen::desde_rgba("relieve", 2, 2, &[128, 128, 255, 255].repeat(4))
                .unwrap(),
        );
        p.escena.objetos[0].material.fuerza_normal = 1.5;
        validar_pieza(&p).unwrap();
        let motivos = motivos_de(&serde_json::to_value(&p).unwrap());
        assert!(
            motivos
                .iter()
                .any(|m| m.contains("textura de color") && m.contains("«piel» 2×2 en esfera")),
            "{motivos:?}"
        );
        assert!(
            motivos.iter().any(|m| {
                m.contains("relieve de superficie")
                    && m.contains("«relieve» 2×2 en esfera (fuerza 1.5)")
            }),
            "{motivos:?}"
        );
    }

    #[test]
    fn exportar_gltf_convierte_primitivas_y_no_sobrescribe() {
        let dir = std::env::temp_dir().join(format!(
            "edit-panel3d-gltf-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let salida = dir.join("pieza.gltf");
        let informe = exportar_pieza_gltf(&pieza_demo(), 30.0, &salida).unwrap();
        assert_eq!(informe["objetos"], 2);
        assert!(informe["triangulos"].as_u64().unwrap() > 1000, "{informe}");
        let transforma = informe["inventario"]["transforma"].to_string();
        assert!(transforma.contains("convertida a malla"), "{transforma}");
        assert!(!informe["inventario"]["digest"].as_str().unwrap().is_empty());
        let texto = std::fs::read_to_string(&salida).unwrap();
        let doc: Value = serde_json::from_str(&texto).unwrap();
        assert_eq!(doc["asset"]["version"], "2.0");
        assert!(doc["meshes"].as_array().is_some_and(|m| m.len() == 2), "meshes glTF");
        // Segunda escritura sobre la misma salida: rechazo nombrado.
        let err = exportar_pieza_gltf(&pieza_demo(), 30.0, &salida).unwrap_err();
        assert!(err.to_string().contains("ya existe"), "{err}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}

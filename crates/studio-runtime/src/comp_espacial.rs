//! Composición espacial fase 4 en la superficie: pieza journalada
//! `comp_espacial` cuyo payload es la `ComposicionEspacial`
//! serializable de `douno_linear_render::espacial_fase4` (escena
//! 2.5D/3D con extrusión Bézier, procedural, booleanas SDF,
//! modificadores, PBR/sombras, volumétrica, DOF, motion blur,
//! reflejos/refracción, partículas, tracking, Gaussian, morphing,
//! capas 2.5D, intención viva y memoria de ramas creativas).
//!
//! Consumidor único: el render de secuencia la pone en
//! `Style::composiciones` (etapa final del Engine, preview/proof/
//! entrega SDR) y la entrega nativa en
//! `OpcionesNativas::composiciones`; ambos ejecutan el mismo
//! `render_frame`, así preview=export por construcción y nada se
//! descarta en silencio. En HDR PQ la etapa es SDR y se abstiene
//! nombrándolo (mismo contrato que pipeline/WASM).

use super::*;
use douno_linear_render::espacial_fase4::ComposicionEspacial;

/// Clase del journal para la pieza.
pub const CLASE: &str = "comp_espacial";

pub fn validar_pieza(p: &ComposicionEspacial) -> Result<()> {
    p.validate().map_err(|e| err(e.to_string()))
}

pub fn validar_payload(payload: &Value) -> Result<()> {
    let p: ComposicionEspacial = serde_json::from_value(payload.clone())?;
    validar_pieza(&p)
}

pub fn motivos_de(p: &ComposicionEspacial) -> Vec<String> {
    let mut motivos = vec![format!(
        "composición espacial «{}» cuadros {}..{} opacidad {:.2}: {} objetos, {} capas 2.5D, {} splats, {} emisores, {} luces; mismo render en revisión y entrega",
        p.nombre,
        p.inicio,
        p.fin,
        p.opacidad,
        p.escena.objects.len(),
        p.escena.layers25.len(),
        p.escena.splats.len(),
        p.escena.emitters.len(),
        p.escena.lights.len()
    )];
    if p.escena.fog_density > 0. {
        motivos.push(format!(
            "volumétrica densidad {:.3} con caída por altura",
            p.escena.fog_density
        ));
    }
    if let Some(i) = &p.intent {
        motivos.push(format!(
            "intención viva: «{}» (sujeto {}, ánimo {}, energía {:.2}, profundidad {:.2})",
            i.objetivo,
            i.sujeto,
            i.mood.id(),
            i.energia,
            i.profundidad
        ));
    }
    if let Some(m) = &p.memoria {
        motivos.push(format!(
            "memoria del proyecto: {} ramas creativas por deltas, cadena verificable {}",
            m.branches.len(),
            if m.verify_chain() { "íntegra" } else { "ROTA" }
        ));
    }
    motivos
}

/// Operación del journal para la pieza (panel-op comp_espacial).
pub fn op_comp(id: &str, p: &ComposicionEspacial) -> Result<commands::Edit> {
    crate::panel::op_registro(id, CLASE, serde_json::to_value(p)?)
}

/// Composiciones activas del journal para el render/entrega.
pub fn composiciones_de_registros(
    registros: &[primitivas::Registro],
    frames: u64,
) -> Result<Vec<ComposicionEspacial>> {
    let mut comps = Vec::new();
    for r in registros.iter().filter(|r| r.enabled && r.clase == CLASE) {
        let pieza: ComposicionEspacial = serde_json::from_value(r.payload.clone())?;
        validar_pieza(&pieza)?;
        if pieza.fin > frames {
            return Err(err(format!(
                "Composición espacial {} fuera de la secuencia ({} > {} cuadros)",
                r.id, pieza.fin, frames
            )));
        }
        comps.push(pieza);
    }
    if comps.len() > 8 {
        return Err(err("Presupuesto de composiciones espaciales simultáneas: 8"));
    }
    Ok(comps)
}

#[cfg(test)]
mod tests {
    use super::*;
    use douno_linear_render::espacial_fase4::*;

    fn pieza() -> ComposicionEspacial {
        let mut escena = Scene::default();
        escena
            .objects
            .push(Object::new("cubo", prim_box([1.4, 1.4, 1.4])));
        escena.lights.push(Light::Directional {
            dir: V3::new(-0.5, -1., -0.4),
            color: [1., 0.95, 0.9],
            intensity: 2.2,
            shadow: true,
        });
        let mut comp = ComposicionEspacial {
            nombre: "demo".into(),
            inicio: 0,
            fin: 30,
            opacidad: 0.9,
            escena,
            intent: None,
            memoria: None,
        };
        comp.dirigir(Intent {
            objetivo: "producto flotando".into(),
            sujeto: "cubo".into(),
            mood: Mood::Producto,
            energia: 0.6,
            profundidad: 0.8,
            duracion_frames: 30,
            protegidos: vec![],
        })
        .unwrap();
        comp.ramificar("v1", vec!["opacidad=0.9".into()]).unwrap();
        comp
    }

    #[test]
    fn pieza_journalada_entra_y_se_consume() {
        let p = pieza();
        let payload = serde_json::to_value(&p).unwrap();
        validar_payload(&payload).unwrap();
        assert!(!motivos_de(&p).is_empty());
        let _op = op_comp("comp1", &p).unwrap();
        let registros = vec![primitivas::Registro::nuevo(
            "comp1".into(),
            CLASE.into(),
            None,
            None,
            payload,
            motivos_de(&p),
        )
        .unwrap()];
        let comps = composiciones_de_registros(&registros, 60).unwrap();
        assert_eq!(comps.len(), 1);
        assert!(comps[0].memoria.as_ref().unwrap().verify_chain());
        // fuera de secuencia abstiene nombrando, no se descarta
        assert!(composiciones_de_registros(&registros, 10).is_err());
        // payload inválido abstiene
        assert!(validar_payload(&serde_json::json!({"fin": 0})).is_err());
    }
}

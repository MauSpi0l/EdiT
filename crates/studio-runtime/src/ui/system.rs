//! Sistema visual integral de EdiT: modernismo suizo, diseño
//! editorial, brutalismo moderado y precisión tecnológica.
//!
//! Solo presentación. No posee documento, selección, historial ni
//! comandos. La banda de contexto que pintaba intención/flujo se
//! retiró (ruido duplicado: deshacer vive en la timeline, el estado
//! en el pie); queda el modelo de flujo y densidad. LUMA y DOUNO
//! comparten por tanto el mismo proyecto, selección, cursor e
//! historial; cambia la densidad y la
//! divulgación, nunca la autoridad.
//!
//! Fundamentos aplicados, no citados como decoración:
//! Müller-Brockmann (retícula de 12 columnas), Tschichold
//! (jerarquía tipográfica), Vignelli (sistema y consistencia),
//! Rams (reducción funcional) y Norman (visibilidad, feedback,
//! correspondencia y reversibilidad).

// Modelo conservado tras retirar la banda: lo ejercitan los tests y
// la densidad Luma/DOUNO; sin pintor propio no todo se usa en vivo.
#![allow(dead_code)]

use crate::desktop_ui;

pub const COLUMNAS: usize = 12;
pub const ESCALA_ESPACIAL: [f32; 7] = [4.0, 8.0, 16.0, 24.0, 32.0, 48.0, 64.0];

/// Ancho de un tramo de la retícula adaptable de 12 columnas.
/// Los canales son constantes; el espacio negativo forma parte del
/// sistema y no se rellena con tarjetas.
pub fn ancho_columnas(ancho_total: f32, columnas: usize) -> f32 {
    desktop_ui::ancho_columnas(ancho_total, columnas.min(COLUMNAS))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Espacio {
    Luma,
    Douno,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PerfilEspacio {
    pub nombre: &'static str,
    pub proposito: &'static str,
    /// Hick: LUMA limita decisiones simultáneas; DOUNO expone el
    /// repertorio profesional sin cambiar de posición los controles.
    pub decisiones_visibles: usize,
    pub alto_control: f32,
    pub separacion: f32,
    pub titulo: f32,
    pub cuerpo: f32,
    pub etiqueta: f32,
    pub divulgacion_progresiva: bool,
    pub densidad_alta: bool,
}

impl Espacio {
    pub fn perfil(self) -> PerfilEspacio {
        match self {
            Self::Luma => PerfilEspacio {
                nombre: "LUMA",
                proposito: "Editar con intención, ver el resultado y decidir.",
                decisiones_visibles: 5,
                alto_control: 40.0,
                separacion: 16.0,
                titulo: 22.0,
                cuerpo: 13.0,
                etiqueta: 11.0,
                divulgacion_progresiva: true,
                densidad_alta: false,
            },
            Self::Douno => PerfilEspacio {
                nombre: "DOUNO",
                proposito: "Estación profesional: precisión, densidad y control total.",
                decisiones_visibles: 12,
                alto_control: 32.0,
                separacion: 8.0,
                titulo: 18.0,
                cuerpo: 12.5,
                etiqueta: 10.5,
                divulgacion_progresiva: false,
                densidad_alta: true,
            },
        }
    }
}

/// Flujo continuo Norman: explorar → seleccionar → editar →
/// comprobar → exportar. El paso se deriva del estado real; no es
/// un asistente que bloquee ni una segunda máquina de estados.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paso {
    Explorar,
    Seleccionar,
    Editar,
    Comprobar,
    Exportar,
}

impl Paso {
    pub const TODOS: [Self; 5] = [
        Self::Explorar,
        Self::Seleccionar,
        Self::Editar,
        Self::Comprobar,
        Self::Exportar,
    ];
    pub fn nombre(self) -> &'static str {
        match self {
            Self::Explorar => "Explorar",
            Self::Seleccionar => "Seleccionar",
            Self::Editar => "Editar",
            Self::Comprobar => "Comprobar",
            Self::Exportar => "Exportar",
        }
    }
    pub fn indice(self) -> usize {
        Self::TODOS.iter().position(|p| *p == self).unwrap_or(0)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct EstadoFlujo {
    pub hay_proyecto: bool,
    pub hay_material: bool,
    pub hay_seleccion: bool,
    pub hay_borrador: bool,
    pub puede_deshacer: bool,
    pub puede_rehacer: bool,
    pub en_entrega: bool,
}

impl EstadoFlujo {
    pub fn paso(self) -> Paso {
        if self.en_entrega {
            Paso::Exportar
        } else if self.hay_borrador {
            Paso::Comprobar
        } else if self.hay_seleccion {
            Paso::Editar
        } else if self.hay_material {
            Paso::Seleccionar
        } else {
            Paso::Explorar
        }
    }
    pub fn intencion(self) -> &'static str {
        match self.paso() {
            Paso::Explorar => "Trae tu material. EdiT lo inventaría sin perder elementos.",
            Paso::Seleccionar => "Elige una toma o un clip. El inspector se adapta a esa elección.",
            Paso::Editar => "Edita sobre la selección. Cada cambio entra al historial reversible.",
            Paso::Comprobar => "Comprueba el borrador en el visor antes de aplicarlo.",
            Paso::Exportar => "Elige destino y preset. El QC dice qué salió, sin humo.",
        }
    }
}

/// Bézier cúbica de movimiento funcional. Comunica cambio de estado;
/// con movimiento reducido el resultado es inmediato y equivalente.
pub fn bezier_funcional(t: f32, reducido: bool) -> f32 {
    if reducido {
        return if t > 0.5 { 1.0 } else { 0.0 };
    }
    let t = t.clamp(0.0, 1.0);
    // Control points (0.2, 0) y (0, 1): salida precisa, sin rebote.
    let u = 1.0 - t;
    3.0 * u * u * t * 0.0 + 3.0 * u * t * t * 1.0 + t * t * t
}

/// Presupuesto de acciones de tareas editoriales frecuentes.
/// Mide el camino visible, no promete tiempo humano.
pub fn acciones_tarea(tarea: &str) -> Option<usize> {
    match tarea {
        "importar" => Some(2),       // Importar → elegir archivos
        "cortar" => Some(2),         // seleccionar → Cortar/Ctrl+K
        "deshacer" => Some(1),       // botón o Ctrl+Z
        "exportar" => Some(3),       // Exportar → preset → Entregar
        "cambiar_espacio" => Some(1),
        "ayuda" => Some(1),          // F1
        _ => None,
    }
}

/// RSS del proceso en MiB cuando el sistema lo expone. `None` es
/// NOT_MEASURED: nunca se inventa memoria.
pub fn rss_mib() -> Option<f64> {
    let estado = std::fs::read_to_string("/proc/self/status").ok()?;
    let linea = estado.lines().find(|l| l.starts_with("VmRSS:"))?;
    let kib: f64 = linea.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib / 1024.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reticula_12_columnas_y_escala_espacial_exactas() {
        assert_eq!(COLUMNAS, 12);
        assert_eq!(ESCALA_ESPACIAL, [4.0, 8.0, 16.0, 24.0, 32.0, 48.0, 64.0]);
        let total = 1280.0;
        assert!((ancho_columnas(total, 12) - total).abs() < 0.01);
        assert!(ancho_columnas(total, 3) < ancho_columnas(total, 6));
        assert_eq!(ancho_columnas(total, 99), ancho_columnas(total, 12));
    }

    #[test]
    fn luma_asistido_y_douno_denso_comparten_flujo() {
        let luma = Espacio::Luma.perfil();
        let douno = Espacio::Douno.perfil();
        assert!(luma.decisiones_visibles < douno.decisiones_visibles);
        assert!(luma.alto_control > douno.alto_control);
        assert!(luma.divulgacion_progresiva && !douno.divulgacion_progresiva);
        assert!(!luma.densidad_alta && douno.densidad_alta);
        // Misma identidad, distinta densidad de controles.
        assert!(luma.separacion > douno.separacion);
        let estado = EstadoFlujo {
            hay_proyecto: true,
            hay_material: true,
            hay_seleccion: true,
            ..Default::default()
        };
        assert_eq!(estado.paso(), Paso::Editar);
        assert_eq!(
            EstadoFlujo { en_entrega: true, ..estado }.paso(),
            Paso::Exportar
        );
        assert_eq!(EstadoFlujo::default().paso(), Paso::Explorar);
    }

    #[test]
    fn movimiento_funcional_bezier_y_reducido_equivalente() {
        assert_eq!(bezier_funcional(0.0, false), 0.0);
        assert_eq!(bezier_funcional(1.0, false), 1.0);
        let mut anterior = 0.0;
        for i in 1..=20 {
            let v = bezier_funcional(i as f32 / 20.0, false);
            assert!(v >= anterior && v <= 1.0);
            anterior = v;
        }
        assert_eq!(bezier_funcional(0.2, true), 0.0);
        assert_eq!(bezier_funcional(0.8, true), 1.0);
    }

    #[test]
    fn presupuesto_acciones_hick_fitts_y_reversibilidad() {
        assert_eq!(acciones_tarea("deshacer"), Some(1));
        assert_eq!(acciones_tarea("cambiar_espacio"), Some(1));
        assert!(acciones_tarea("exportar").unwrap() <= 3);
        assert!(acciones_tarea("importar").unwrap() <= 2);
        assert_eq!(acciones_tarea("inventada"), None);
    }
}

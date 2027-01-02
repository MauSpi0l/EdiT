//! Entrega por destino: el perfil que fija geometría, loudness y texto.
//!
//! Elegir destino es la decisión de intención de la persona; todo lo demás
//! se deriva. El perfil mapea a `douno_core::OutputProfile`, que el export
//! existente ya consume, y declara los objetivos que Sonido y Subtítulos
//! usan sin adivinar.

use douno_core::{OutputProfile, Rational};
use serde::{Deserialize, Serialize};

use crate::subtitulos::ReglasCue;
use crate::{Capa, CorrienteId};

/// Destinos de entrega declarados.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Destino {
    Horizontal,
    Vertical,
    Cuadrado,
}

/// Perfil de destino tipado: salida de Entrega, entrada de Sonido/Subtítulos.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PerfilDestino {
    pub destino: Destino,
    pub ancho: u32,
    pub alto: u32,
    pub fps: Rational,
    pub objetivo_lufs: f64,
    pub techo_dbfs: f64,
    pub reglas_cue: ReglasCue,
}

impl PerfilDestino {
    pub fn de(destino: Destino) -> Self {
        let (ancho, alto, objetivo_lufs, caracteres) = match destino {
            // Horizontal: -14 LUFS, subtítulo ancho.
            Destino::Horizontal => (1920, 1080, -14.0, 42),
            // Vertical: -14 LUFS, subtítulo estrecho para móvil.
            Destino::Vertical => (1080, 1920, -14.0, 32),
            // Cuadrado: -16 LUFS (feeds), ancho intermedio.
            Destino::Cuadrado => (1080, 1080, -16.0, 36),
        };
        Self {
            destino,
            ancho,
            alto,
            fps: Rational { num: 30, den: 1 },
            objetivo_lufs,
            techo_dbfs: -1.0,
            reglas_cue: ReglasCue {
                max_caracteres_linea: caracteres,
                ..ReglasCue::default()
            },
        }
    }

    /// Perfil que consume el export existente.
    pub fn output_profile(&self) -> OutputProfile {
        OutputProfile {
            width: self.ancho,
            height: self.alto,
            fps: self.fps,
        }
    }

    /// Conformidad: reglas cumplidas / totales (métrica de Entrega).
    pub fn conformidad(&self) -> f64 {
        let reglas = [
            self.ancho.is_multiple_of(2) && self.alto.is_multiple_of(2),
            self.fps.num > 0 && self.fps.den > 0,
            self.objetivo_lufs.is_finite() && (-24.0..=-9.0).contains(&self.objetivo_lufs),
            self.techo_dbfs <= -0.3,
            self.reglas_cue.max_caracteres_linea >= 24,
        ];
        reglas.iter().filter(|r| **r).count() as f64 / reglas.len() as f64
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct InversaEntrega {
    pub destino_previo: Option<Destino>,
}

pub fn proponer(
    destino: Destino,
    destino_previo: Option<Destino>,
) -> Capa<PerfilDestino, InversaEntrega> {
    let perfil = PerfilDestino::de(destino);
    Capa {
        corriente: CorrienteId::Entrega,
        explicacion: format!(
            "destino {destino:?}: {}×{} a {}/{} fps, {:.0} LUFS, techo {:.1} dBFS, subtítulos de {} caracteres",
            perfil.ancho,
            perfil.alto,
            perfil.fps.num,
            perfil.fps.den,
            perfil.objetivo_lufs,
            perfil.techo_dbfs,
            perfil.reglas_cue.max_caracteres_linea
        ),
        metrica: perfil.conformidad(),
        datos: perfil,
        inversa: InversaEntrega { destino_previo },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perfiles_conformes_y_mapeables() {
        for destino in [Destino::Horizontal, Destino::Vertical, Destino::Cuadrado] {
            let capa = proponer(destino, None);
            assert_eq!(capa.metrica, 1.0);
            let p = capa.datos.output_profile();
            assert_eq!((p.width, p.height), (capa.datos.ancho, capa.datos.alto));
        }
        // El vertical estrecha el subtítulo: Entrega compone con Subtítulos.
        assert!(
            PerfilDestino::de(Destino::Vertical)
                .reglas_cue
                .max_caracteres_linea
                < PerfilDestino::de(Destino::Horizontal)
                    .reglas_cue
                    .max_caracteres_linea
        );
    }
}

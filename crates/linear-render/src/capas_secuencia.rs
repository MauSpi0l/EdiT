//! Capas de secuencia ejecutadas por cuadro en el render: efecto
//! plugin WASM aislado y Gaussian Splatting con cámara interpolada.
//!
//! Ambas viven en `Style` (preparadas desde el journal por studio) y
//! se ejecutan en `Engine::frame` tras motion/escenas 3D y antes del
//! pipeline de color, así preview, proof y entrega componen lo mismo
//! cuadro a cuadro. Nada se hornea a un ángulo ni a una vista previa:
//! el splat se renderiza con la cámara del cuadro (órbita/inclinación/
//! distancia interpoladas con suavizado entre el valor aprobado
//! inicial y el final) y el orden por profundidad es el del núcleo
//! `foto3d` (atrás→adelante, desempate por índice). El plugin corre
//! con el intérprete aislado de `douno-estabilidad`: sin imports, sin
//! acceso al host, memoria lineal acotada y fuel por instrucción; un
//! trap o un módulo inválido abstiene nombrándolo y el cuadro queda
//! intacto (se trabaja sobre copia y solo se escribe si todo pasa).

use crate::compositor::{Pixel, decode_srgb, encode_srgb};
use douno_core::Result;
use douno_estabilidad::wasm_plugin::PluginWasm;
use douno_nucleos::foto3d::{Camara, Splat, renderizar_splats};
use serde::{Deserialize, Serialize};

/// Fuel por byte por defecto (mismo presupuesto que el control nodal).
pub const FUEL_POR_BYTE_DEFECTO: u64 = 64;
/// Techo absoluto de fuel por banda aplicada.
pub const FUEL_MAXIMO_BANDA: u64 = 64_000_000;
/// Lado máximo del render de splats por cuadro; se compone escalado
/// bilineal al lienzo. Preview y entrega usan el mismo tope, así el
/// resultado compuesto no depende de la resolución de revisión.
pub const LADO_RENDER_SPLATS: u32 = 512;
pub const MAX_SPLATS_CAPA: usize = 8192;

// ------------------------------------------------------------ plugin WASM

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CapaPluginWasm {
    pub start: u64,
    pub end: u64,
    pub nombre: String,
    /// Módulo WASM en hexadecimal (≤ 1 MiB, el tope del cargador).
    pub modulo_hex: String,
    #[serde(default = "fuel_defecto")]
    pub fuel_por_byte: u64,
}

fn fuel_defecto() -> u64 {
    FUEL_POR_BYTE_DEFECTO
}

#[derive(Clone, Debug, Serialize)]
pub struct InformeCapaWasm {
    pub nombre: String,
    pub bandas: usize,
    pub instrucciones: u64,
    pub retorno_ultimo: i32,
    /// Contrato de bytes declarado: RGB8 sRGB del lienzo compuesto,
    /// en bandas que caben en la memoria lineal del módulo.
    pub contrato: &'static str,
}

pub fn decodificar_hex(texto: &str, max_bytes: usize) -> Result<Vec<u8>> {
    if texto.len() % 2 != 0 || texto.len() > max_bytes * 2 {
        return Err("hexadecimal fuera de cotas".into());
    }
    let valor = |b: u8| -> Result<u8> {
        match b {
            b'0'..=b'9' => Ok(b - b'0'),
            b'a'..=b'f' => Ok(b - b'a' + 10),
            _ => Err("no es hexadecimal minúscula".into()),
        }
    };
    texto
        .as_bytes()
        .chunks_exact(2)
        .map(|c| Ok(valor(c[0])? * 16 + valor(c[1])?))
        .collect()
}

pub fn codificar_hex(bytes: &[u8]) -> String {
    let mut salida = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        salida.push_str(&format!("{b:02x}"));
    }
    salida
}

impl CapaPluginWasm {
    pub fn activa(&self, frame: u64) -> bool {
        self.start <= frame && frame < self.end
    }
    /// Carga y valida el módulo con el cargador aislado: import,
    /// memoria, opcode o export fuera del subconjunto abstienen
    /// nombrados aquí, al aprobar/preparar, no a mitad de la entrega.
    pub fn cargar(&self) -> Result<PluginWasm> {
        if self.start >= self.end || self.end - self.start > 3600 {
            return Err(format!(
                "plugin «{}»: cuadros {}..{} fuera de cotas (1..=3600)",
                self.nombre, self.start, self.end
            )
            .into());
        }
        if self.nombre.trim().is_empty() || self.nombre.chars().count() > 80 {
            return Err("plugin: nombre fuera de cotas".into());
        }
        if self.fuel_por_byte == 0 || self.fuel_por_byte > 4096 {
            return Err(format!("plugin «{}»: fuel por byte fuera de cotas", self.nombre).into());
        }
        let bytes = decodificar_hex(&self.modulo_hex, 1024 * 1024).map_err(
            |e| -> Box<dyn std::error::Error + Send + Sync> {
                format!("plugin «{}»: módulo {e}", self.nombre).into()
            },
        )?;
        PluginWasm::cargar(&bytes).map_err(|e| -> Box<dyn std::error::Error + Send + Sync> {
            format!("plugin «{}» abstención: {e}", self.nombre).into()
        })
    }
    pub fn validate(&self) -> Result<()> {
        self.cargar().map(|_| ())
    }

    /// Aplica el plugin al lienzo compuesto. Contrato determinista:
    /// RGB8 sRGB empaquetado, bandas de bytes que caben en la memoria
    /// lineal declarada por el módulo (múltiplo de 3), fuel acotado
    /// por banda. En trap/fuel el lienzo queda intacto.
    pub fn aplicar(&self, plugin: &PluginWasm, pixeles: &mut [Pixel]) -> Result<InformeCapaWasm> {
        if pixeles.is_empty() {
            return Err(format!("plugin «{}»: sin píxeles que procesar", self.nombre).into());
        }
        let mut bytes: Vec<u8> = Vec::with_capacity(pixeles.len() * 3);
        for p in pixeles.iter() {
            for v in p.rgb {
                bytes.push((encode_srgb(v) * 255.0).round() as u8);
            }
        }
        let capacidad = plugin.capacidad_memoria();
        let banda = (capacidad / 3 * 3).max(3);
        let mut instrucciones = 0u64;
        let mut retorno_ultimo = 0i32;
        let mut bandas = 0usize;
        for trozo in bytes.chunks_mut(banda) {
            let fuel = (trozo.len() as u64)
                .saturating_mul(self.fuel_por_byte)
                .min(FUEL_MAXIMO_BANDA);
            let informe = plugin.procesar(trozo, fuel).map_err(
                |e| -> Box<dyn std::error::Error + Send + Sync> {
                    format!(
                        "plugin «{}» abstención en entrega: {e}; el cuadro queda intacto",
                        self.nombre
                    )
                    .into()
                },
            )?;
            instrucciones += informe.instrucciones;
            retorno_ultimo = informe.retorno;
            bandas += 1;
        }
        for (p, rgb) in pixeles.iter_mut().zip(bytes.chunks_exact(3)) {
            p.rgb = [
                decode_srgb(rgb[0] as f32 / 255.0),
                decode_srgb(rgb[1] as f32 / 255.0),
                decode_srgb(rgb[2] as f32 / 255.0),
            ];
        }
        Ok(InformeCapaWasm {
            nombre: self.nombre.clone(),
            bandas,
            instrucciones,
            retorno_ultimo,
            contrato: "RGB8 sRGB por bandas acotadas a la memoria lineal del módulo",
        })
    }
}

// ------------------------------------------------------------ splats

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SplatDatos {
    pub posicion: [f32; 3],
    pub covarianza: [f32; 6],
    pub color: [f32; 3],
    pub opacidad: f32,
}

impl From<&Splat> for SplatDatos {
    fn from(s: &Splat) -> Self {
        Self {
            posicion: s.posicion,
            covarianza: s.covarianza,
            color: s.color,
            opacidad: s.opacidad,
        }
    }
}
impl From<&SplatDatos> for Splat {
    fn from(s: &SplatDatos) -> Self {
        Splat {
            posicion: s.posicion,
            covarianza: s.covarianza,
            color: s.color,
            opacidad: s.opacidad,
        }
    }
}

/// Capa de splats con cámara orbital interpolada entre el encuadre
/// inicial aprobado y el final (si no hay final, inicial = final y el
/// render es el ángulo aprobado, cuadro a cuadro igualmente).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CapaSplats {
    pub start: u64,
    pub end: u64,
    pub opacidad: f32,
    pub splats: Vec<SplatDatos>,
    /// [inicial, final] en grados.
    pub orbita_grados: [f32; 2],
    pub inclinacion_grados: [f32; 2],
    /// [inicial, final] distancia en unidades de escena.
    pub distancia: [f32; 2],
}

#[derive(Clone, Debug, Serialize)]
pub struct InformeCapaSplats {
    pub splats: usize,
    pub orbita_grados: f32,
    pub inclinacion_grados: f32,
    pub distancia: f32,
    pub render: [u32; 2],
    pub profundidad: &'static str,
}

impl CapaSplats {
    pub fn activa(&self, frame: u64) -> bool {
        self.start <= frame && frame < self.end
    }
    pub fn validate(&self) -> Result<()> {
        if self.start >= self.end || self.end - self.start > 3600 {
            return Err("splats: rango de cuadros fuera de cotas (1..=3600)".into());
        }
        if self.splats.is_empty() || self.splats.len() > MAX_SPLATS_CAPA {
            return Err(format!(
                "splats: {} splats fuera de presupuesto 1..={MAX_SPLATS_CAPA}",
                self.splats.len()
            )
            .into());
        }
        if !self.opacidad.is_finite() || !(0.0..=1.0).contains(&self.opacidad) {
            return Err("splats: opacidad fuera de cotas".into());
        }
        for (nombre, valores, rango) in [
            ("órbita", self.orbita_grados, -60.0..=60.0),
            ("inclinación", self.inclinacion_grados, -45.0..=45.0),
            ("distancia", self.distancia, 1.2..=4.0),
        ] {
            if valores.iter().any(|v| !v.is_finite() || !rango.contains(v)) {
                return Err(format!("splats: {nombre} fuera de cotas").into());
            }
        }
        for s in &self.splats {
            let valido = s
                .posicion
                .iter()
                .chain(&s.covarianza)
                .chain(&s.color)
                .all(|v| v.is_finite())
                && s.opacidad.is_finite()
                && (0.0..=1.0).contains(&s.opacidad)
                && Splat::desde_covarianza(s.posicion, s.covarianza, s.color, s.opacidad).is_ok();
            if !valido {
                return Err("splats: splat inválido o covarianza no definida positiva".into());
            }
        }
        Ok(())
    }

    /// Parámetros de cámara del cuadro: interpolación con suavizado
    /// (smoothstep) sobre el intervalo de la pieza; fuera del
    /// intervalo se acota al extremo, nunca extrapola.
    pub fn camara_en(&self, frame: u64) -> (f32, f32, f32) {
        let dur = (self.end - self.start).max(1);
        let t = if dur <= 1 {
            0.0
        } else {
            (frame.saturating_sub(self.start) as f32 / (dur - 1) as f32).clamp(0.0, 1.0)
        };
        let s = t * t * (3.0 - 2.0 * t);
        let mezcla = |v: [f32; 2]| v[0] + (v[1] - v[0]) * s;
        (
            mezcla(self.orbita_grados),
            mezcla(self.inclinacion_grados),
            mezcla(self.distancia),
        )
    }

    fn camara(&self, frame: u64, ancho: u32, alto: u32) -> (Camara, f32, f32, f32) {
        let (orbita_g, inclinacion_g, distancia) = self.camara_en(frame);
        let orbita = orbita_g.to_radians();
        let inclinacion = inclinacion_g.to_radians();
        (
            Camara {
                ojo: [
                    distancia * inclinacion.cos() * orbita.sin(),
                    distancia * inclinacion.sin(),
                    distancia * inclinacion.cos() * orbita.cos(),
                ],
                mira: [0.0, 0.0, 0.0],
                arriba: [0.0, 1.0, 0.0],
                focal_px: alto as f32 * 1.2,
                ancho,
                alto,
            },
            orbita_g,
            inclinacion_g,
            distancia,
        )
    }

    /// Renderiza los splats con la cámara del cuadro y compone
    /// source-over en luz lineal sobre el lienzo (alfa medida del
    /// núcleo, no inferida del negro).
    pub fn aplicar(
        &self,
        frame: u64,
        pixeles: &mut [Pixel],
        ancho: usize,
        alto: usize,
    ) -> Result<InformeCapaSplats> {
        if ancho == 0 || alto == 0 || pixeles.len() != ancho * alto {
            return Err("splats: geometría de lienzo inválida".into());
        }
        let escala = (LADO_RENDER_SPLATS as f32 / ancho.max(alto) as f32).min(1.0);
        let rw = ((ancho as f32 * escala).round() as u32).clamp(16, LADO_RENDER_SPLATS);
        let rh = ((alto as f32 * escala).round() as u32).clamp(16, LADO_RENDER_SPLATS);
        let (camara, orbita_g, inclinacion_g, distancia) = self.camara(frame, rw, rh);
        let splats: Vec<Splat> = self.splats.iter().map(Splat::from).collect();
        let imagen = renderizar_splats(&splats, &camara, [0.0, 0.0, 0.0])
            .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.motivo.into() })?;
        // Muestreo bilineal premultiplicado del render al lienzo.
        for y in 0..alto {
            let v = (y as f32 + 0.5) * rh as f32 / alto as f32 - 0.5;
            let y0 = v.floor().clamp(0.0, (rh - 1) as f32) as usize;
            let y1 = (y0 + 1).min(rh as usize - 1);
            let fy = (v - y0 as f32).clamp(0.0, 1.0);
            for x in 0..ancho {
                let u = (x as f32 + 0.5) * rw as f32 / ancho as f32 - 0.5;
                let x0 = u.floor().clamp(0.0, (rw - 1) as f32) as usize;
                let x1 = (x0 + 1).min(rw as usize - 1);
                let fx = (u - x0 as f32).clamp(0.0, 1.0);
                let muestra = |xx: usize, yy: usize| {
                    let i = yy * rw as usize + xx;
                    (imagen.pixeles[i], imagen.alfa[i])
                };
                let (c00, a00) = muestra(x0, y0);
                let (c10, a10) = muestra(x1, y0);
                let (c01, a01) = muestra(x0, y1);
                let (c11, a11) = muestra(x1, y1);
                let mezcla = |a: f32, b: f32, c: f32, d: f32| {
                    a * (1.0 - fx) * (1.0 - fy)
                        + b * fx * (1.0 - fy)
                        + c * (1.0 - fx) * fy
                        + d * fx * fy
                };
                let alfa = mezcla(a00, a10, a01, a11) * self.opacidad;
                if alfa <= 0.0 {
                    continue;
                }
                let p = &mut pixeles[y * ancho + x];
                for i in 0..3 {
                    let src = mezcla(c00[i], c10[i], c01[i], c11[i]) * self.opacidad;
                    p.rgb[i] = src + p.rgb[i] * (1.0 - alfa);
                }
                p.a = alfa + p.a * (1.0 - alfa);
            }
        }
        Ok(InformeCapaSplats {
            splats: self.splats.len(),
            orbita_grados: orbita_g,
            inclinacion_grados: inclinacion_g,
            distancia,
            render: [rw, rh],
            profundidad: "orden atrás→adelante por profundidad de cámara, desempate por índice",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capa_inversora() -> CapaPluginWasm {
        CapaPluginWasm {
            start: 0,
            end: 60,
            nombre: "inversor".into(),
            modulo_hex: codificar_hex(&douno_estabilidad::wasm_plugin::modulo_inversor_ejemplo()),
            fuel_por_byte: FUEL_POR_BYTE_DEFECTO,
        }
    }

    #[test]
    fn wasm_aplica_por_bandas_y_modulo_invalido_abstiene() {
        let capa = capa_inversora();
        let plugin = capa.cargar().unwrap();
        // Lienzo mayor que la memoria del ejemplo (8 páginas): bandas.
        let mut lienzo = vec![
            Pixel {
                rgb: [1.0, 0.0, 0.5],
                a: 1.0
            };
            200_000
        ];
        let informe = capa.aplicar(&plugin, &mut lienzo).unwrap();
        assert!(informe.bandas > 1, "bandas: {}", informe.bandas);
        assert!(
            lienzo[0].rgb[0] < 0.01 && lienzo[0].rgb[1] > 0.99,
            "invertido: {:?}",
            lienzo[0].rgb
        );
        let mala = CapaPluginWasm {
            modulo_hex: "00ff".into(),
            ..capa_inversora()
        };
        let error = mala.cargar().err().unwrap().to_string();
        assert!(error.contains("abstención"), "{error}");
    }

    fn capa_splats() -> CapaSplats {
        let splat = |pos: [f32; 3], color: [f32; 3]| {
            SplatDatos::from(
                &Splat::nueva(
                    pos,
                    [0.2, 0.2, 0.1],
                    douno_nucleos::geometria::Cuaternion::IDENTIDAD,
                    color,
                    0.95,
                )
                .unwrap(),
            )
        };
        CapaSplats {
            start: 10,
            end: 70,
            opacidad: 1.0,
            splats: vec![
                splat([-0.3, 0.0, 0.0], [1.0, 0.2, 0.1]),
                splat([0.3, 0.1, 0.2], [0.1, 0.3, 1.0]),
            ],
            orbita_grados: [-40.0, 40.0],
            inclinacion_grados: [0.0, 20.0],
            distancia: [2.6, 1.8],
        }
    }

    #[test]
    fn splats_interpolan_camara_por_cuadro() {
        let capa = capa_splats();
        capa.validate().unwrap();
        assert_eq!(capa.camara_en(10), (-40.0, 0.0, 2.6));
        assert_eq!(capa.camara_en(69), (40.0, 20.0, 1.8));
        let (orbita_media, _, _) = capa.camara_en(40);
        assert!(orbita_media.abs() < 5.0, "mitad ~0: {orbita_media}");
        let render = |frame: u64| {
            let mut lienzo = vec![
                Pixel {
                    rgb: [0.0; 3],
                    a: 1.0
                };
                64 * 48
            ];
            let informe = capa.aplicar(frame, &mut lienzo, 64, 48).unwrap();
            (lienzo.iter().map(|p| p.rgb).collect::<Vec<_>>(), informe)
        };
        let (inicio, informe) = render(10);
        let (mitad, _) = render(40);
        let (fin, _) = render(69);
        assert_ne!(inicio, mitad);
        assert_ne!(mitad, fin);
        assert_eq!(informe.orbita_grados, -40.0);
        // Determinista: mismo cuadro, mismo render.
        assert_eq!(render(40).0, mitad);
    }
}

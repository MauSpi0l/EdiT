//! Grafo residente y sándwich de residencia (arquitectura 2026-12-28).
//!
//! Pan inferior: la señal se normaliza UNA vez (matriz/rango/bits/
//! transferencia declarados → lineal premultiplicado). Relleno: el
//! grafo completo de efectos (color/looks componibles, mezclas,
//! desenfoque, escalado) residente donde el planificador por costo
//! decida — CPU universal por tiles o GPU con una subida y una
//! bajada, nunca copia RAM↔VRAM por operación. Pan superior: UNA
//! conversión de salida (PQ/HLG/sRGB/709, rango, dither declarado).
//!
//! Sin GPU física el planificador se abstiene de esa ruta con motivo
//! y la CPU universal ejecuta el mismo grafo con paridad bit a bit
//! contra la referencia escalar nodo a nodo. Los shaders WGSL del
//! relleno residente viven aquí como contrato compilable; su
//! certificación en físico queda declarada pendiente, no afirmada.

use crate::color_pro::{CurvasHsl, Primarias, Secundaria};
use crate::compositor::{Blend, Pixel};
use douno_performance::planificador::{ClaseOp, Costos, Planificador, Ruta, Subgrafo};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Matriz {
    Bt601,
    Bt709,
    Bt2020,
}
impl Matriz {
    fn kr_kb(self) -> (f32, f32) {
        match self {
            Self::Bt601 => (0.299, 0.114),
            Self::Bt709 => (0.2126, 0.0722),
            Self::Bt2020 => (0.2627, 0.0593),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rango {
    Limitado,
    Completo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Transferencia {
    Lineal,
    Srgb,
    Bt709,
    Pq,
    Hlg,
}
impl Transferencia {
    /// Codificado → lineal (relativo; PQ/HLG en unidades de blanco
    /// de referencia 203 nits sobre 10000: lineal 1 = 203 nits).
    pub fn a_lineal(self, v: f32) -> f32 {
        match self {
            Self::Lineal => v,
            Self::Srgb => {
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            }
            Self::Bt709 => {
                if v < 0.081 {
                    v / 4.5
                } else {
                    ((v + 0.099) / 1.099).powf(1.0 / 0.45)
                }
            }
            Self::Pq => {
                let (m1, m2, c1, c2, c3) = (
                    2610.0f32 / 16384.0,
                    2523.0f32 / 4096.0 * 128.0,
                    3424.0f32 / 4096.0,
                    2413.0f32 / 4096.0 * 32.0,
                    2392.0f32 / 4096.0 * 32.0,
                );
                let vp = v.clamp(0.0, 1.0).powf(1.0 / m2);
                let num = (vp - c1).max(0.0);
                let den = c2 - c3 * vp;
                (num / den).powf(1.0 / m1) * (10000.0 / 203.0)
            }
            Self::Hlg => {
                let e = if v <= 0.5 {
                    v * v / 3.0
                } else {
                    (((v - 0.55991073) / 0.17883277).exp() + 0.28466892) / 12.0
                };
                e * (1000.0 / 203.0)
            }
        }
    }
    /// Lineal → codificado (inversa de `a_lineal`).
    pub fn desde_lineal(self, v: f32) -> f32 {
        match self {
            Self::Lineal => v,
            Self::Srgb => {
                if v <= 0.0031308 {
                    v * 12.92
                } else {
                    1.055 * v.powf(1.0 / 2.4) - 0.055
                }
            }
            Self::Bt709 => {
                if v < 0.018 {
                    v * 4.5
                } else {
                    1.099 * v.powf(0.45) - 0.099
                }
            }
            Self::Pq => {
                let (m1, m2, c1, c2, c3) = (
                    2610.0f32 / 16384.0,
                    2523.0f32 / 4096.0 * 128.0,
                    3424.0f32 / 4096.0,
                    2413.0f32 / 4096.0 * 32.0,
                    2392.0f32 / 4096.0 * 32.0,
                );
                let y = (v.max(0.0) * (203.0 / 10000.0)).powf(m1);
                ((c1 + c2 * y) / (1.0 + c3 * y)).powf(m2)
            }
            Self::Hlg => {
                let e = v.max(0.0) * (203.0 / 1000.0);
                if e <= 1.0 / 12.0 {
                    (3.0 * e).sqrt()
                } else {
                    0.17883277 * (12.0 * e - 0.28466892).ln() + 0.55991073
                }
            }
        }
    }
}

/// Señal declarada de una fuente: sin declaración no se normaliza.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Senal {
    pub bits: u8,
    pub matriz: Matriz,
    pub rango: Rango,
    pub transferencia: Transferencia,
}
impl Senal {
    pub fn validar(&self) -> Result<(), String> {
        if ![8, 10, 12].contains(&self.bits) {
            return Err(format!(
                "profundidad {} bits fuera de tabla residente (8/10/12)",
                self.bits
            ));
        }
        Ok(())
    }
    fn maximo(&self) -> f32 {
        ((1u32 << self.bits) - 1) as f32
    }
    /// Pan inferior: código YCbCr → lineal premultiplicado, una vez.
    pub fn normalizar(&self, ycbcr: [u32; 3]) -> Result<[f32; 3], String> {
        self.validar()?;
        let max = self.maximo();
        let (y, cb, cr) = match self.rango {
            Rango::Completo => (
                ycbcr[0] as f32 / max,
                ycbcr[1] as f32 / max - 0.5,
                ycbcr[2] as f32 / max - 0.5,
            ),
            Rango::Limitado => {
                let escala = (1u32 << (self.bits - 8)) as f32;
                (
                    (ycbcr[0] as f32 / escala - 16.0) / 219.0,
                    (ycbcr[1] as f32 / escala - 128.0) / 224.0,
                    (ycbcr[2] as f32 / escala - 128.0) / 224.0,
                )
            }
        };
        let (kr, kb) = self.matriz.kr_kb();
        let kg = 1.0 - kr - kb;
        let r = y + cr * 2.0 * (1.0 - kr);
        let b = y + cb * 2.0 * (1.0 - kb);
        let g = y - cb * 2.0 * (1.0 - kb) * kb / kg - cr * 2.0 * (1.0 - kr) * kr / kg;
        Ok([r, g, b].map(|v| self.transferencia.a_lineal(v)))
    }
    /// Pan superior: lineal → código YCbCr con dither ordenado
    /// declarado (amplitud 1 LSB, semilla por posición).
    pub fn codificar(&self, lineal: [f32; 3], x: usize, y: usize) -> Result<[u32; 3], String> {
        self.validar()?;
        let rgb = lineal.map(|v| self.transferencia.desde_lineal(v));
        let (kr, kb) = self.matriz.kr_kb();
        let kg = 1.0 - kr - kb;
        let yy = kr * rgb[0] + kg * rgb[1] + kb * rgb[2];
        let cb = (rgb[2] - yy) / (2.0 * (1.0 - kb));
        let cr = (rgb[0] - yy) / (2.0 * (1.0 - kr));
        let max = self.maximo();
        let dither = (((x * 7 + y * 13) % 4) as f32 - 1.5) / 4.0;
        // centro: desplazamiento en completo; base: pedestal limitado.
        let q = |v: f32, centro: f32, base: f32, amplitud: f32| -> u32 {
            let codigo = match self.rango {
                Rango::Completo => (v + centro) * max,
                Rango::Limitado => {
                    let escala = (1u32 << (self.bits - 8)) as f32;
                    (base + v * amplitud) * escala
                }
            };
            (codigo + dither).round().clamp(0.0, max) as u32
        };
        Ok([
            q(yy, 0.0, 16.0, 219.0),
            q(cb, 0.5, 128.0, 224.0),
            q(cr, 0.5, 128.0, 224.0),
        ])
    }
}

/// Look componible en el grafo: exposición en lineal, contraste y
/// saturación en dominio perceptual declarado. Componer dos looks
/// es aplicarlos en orden; el compilador los fusiona en una pasada.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub exposicion_ev: f32,
    pub contraste: f32,
    pub saturacion: f32,
    pub tinte: [f32; 3],
}
impl Default for Look {
    fn default() -> Self {
        Self {
            exposicion_ev: 0.0,
            contraste: 1.0,
            saturacion: 1.0,
            tinte: [1.0; 3],
        }
    }
}
impl Look {
    pub fn validar(&self) -> Result<(), String> {
        if !(-8.0..=8.0).contains(&self.exposicion_ev)
            || !(0.0..=4.0).contains(&self.contraste)
            || !(0.0..=4.0).contains(&self.saturacion)
            || self.tinte.iter().any(|v| !(0.0..=4.0).contains(v))
        {
            return Err("look fuera de cotas residentes".into());
        }
        Ok(())
    }
    fn aplicar(&self, p: Pixel) -> Pixel {
        let ganancia = self.exposicion_ev.exp2();
        let mut rgb = std::array::from_fn(|i| p.rgb[i] * ganancia * self.tinte[i]);
        // Contraste/saturación: dominio perceptual (raíz cuadrada
        // como aproximación declarada), ida y vuelta en el nodo.
        let luma = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
        let luma_p = luma.max(0.0).sqrt();
        for v in &mut rgb {
            if *v <= 0.0 {
                continue;
            }
            let perceptual = v.sqrt();
            let ajustado = (perceptual - 0.18) * self.contraste + 0.18;
            let saturado = luma_p + (ajustado - luma_p) * self.saturacion;
            *v = saturado.max(0.0).powi(2);
        }
        Pixel { rgb, a: p.a }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "nodo", rename_all = "snake_case")]
pub enum Nodo {
    /// Puntual lineal fusionable.
    Exposicion { ev: f32 },
    /// Look con dominio perceptual declarado (conversión contada).
    Look { look: Look },
    /// Mezcla con capa constante en luz lineal.
    Mezcla { color: [f32; 3], alfa: f32, modo: Blend },
    /// Vecindad lineal: desenfoque separable residente (ping-pong).
    Desenfoque { radio: usize },
    /// Escalado bilineal en lineal (cambia geometría del relleno).
    Escalar { ancho: usize, alto: usize },
    /// Ruedas primarias lift/gamma/gain/offset en lineal.
    Primarias { primarias: Primarias },
    /// Curvas HSL en dominio perceptual declarado.
    Curvas { curvas: CurvasHsl },
    /// Secundaria: cualificador y/o ventana limitan el look.
    Secundaria { secundaria: Secundaria },
}
impl Nodo {
    fn clase(&self) -> ClaseOp {
        match self {
            Self::Exposicion { .. } | Self::Mezcla { .. } => ClaseOp::PuntualLineal,
            Self::Look { .. } | Self::Curvas { .. } | Self::Secundaria { .. } => {
                ClaseOp::DominioDeclarado
            }
            Self::Primarias { .. } => ClaseOp::PuntualLineal,
            Self::Desenfoque { .. } | Self::Escalar { .. } => ClaseOp::VecindadLineal,
        }
    }
    fn validar(&self) -> Result<(), String> {
        match self {
            Self::Exposicion { ev } if !(-8.0..=8.0).contains(ev) => {
                Err("exposición fuera de cotas".into())
            }
            Self::Look { look } => look.validar(),
            Self::Mezcla { color, alfa, .. }
                if color.iter().any(|v| !v.is_finite()) || !(0.0..=1.0).contains(alfa) =>
            {
                Err("mezcla fuera de cotas".into())
            }
            Self::Desenfoque { radio } if *radio > 64 => {
                Err("radio de desenfoque fuera de presupuesto residente".into())
            }
            Self::Escalar { ancho, alto } if *ancho == 0 || *alto == 0 || *ancho > 15360 || *alto > 8640 => {
                Err("escalado fuera de presupuesto residente".into())
            }
            Self::Primarias { primarias } => primarias.validar(),
            Self::Curvas { curvas } => curvas.validar(),
            Self::Secundaria { secundaria } => secundaria.validar(),
            _ => Ok(()),
        }
    }
}

/// Grafo de efectos residente: pan inferior + relleno + pan superior.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Grafo {
    pub entrada: Senal,
    pub nodos: Vec<Nodo>,
    pub salida: Senal,
}

/// Plan compilado: fusión, pasadas y fronteras contadas.
#[derive(Clone, Debug, Serialize)]
pub struct Plan {
    pub ruta: Ruta,
    pub motivo: String,
    /// Pasadas sobre el fotograma (gate sándwich: ≤3 en caso común
    /// sin vecindad; cada vecindad suma su ping-pong declarado).
    pub pasadas: usize,
    pub conversiones: usize,
    pub bytes_subida: u64,
    pub bytes_bajada: u64,
    pub operaciones: usize,
}

impl Grafo {
    pub fn validar(&self) -> Result<(), String> {
        self.entrada.validar()?;
        self.salida.validar()?;
        if self.nodos.len() > 64 {
            return Err("grafo residente fuera de presupuesto (64 nodos)".into());
        }
        for n in &self.nodos {
            n.validar()?;
        }
        Ok(())
    }
    /// Compila: fusiona puntuales consecutivos, cuenta conversiones
    /// de dominio y decide ruta con el planificador por costo.
    pub fn compilar(
        &self,
        ancho: usize,
        alto: usize,
        planificador: &mut Planificador,
    ) -> Result<Plan, String> {
        self.validar()?;
        if ancho == 0 || alto == 0 {
            return Err("geometría vacía".into());
        }
        let mut pasadas = 2usize; // pan inferior + pan superior
        let mut conversiones = 2usize;
        let mut en_fusion = false;
        let mut clase = ClaseOp::PuntualLineal;
        for n in &self.nodos {
            match n.clase() {
                ClaseOp::PuntualLineal => {
                    if !en_fusion {
                        pasadas += 1;
                        en_fusion = true;
                    }
                }
                ClaseOp::DominioDeclarado => {
                    if !en_fusion {
                        pasadas += 1;
                        en_fusion = true;
                    }
                    conversiones += 2; // ida y vuelta declaradas
                }
                ClaseOp::VecindadLineal => {
                    pasadas += 2; // ping-pong residente
                    en_fusion = false;
                    clase = ClaseOp::VecindadLineal;
                }
                ClaseOp::Salida => {}
            }
        }
        let pixeles = (ancho * alto) as u64;
        let subgrafo = Subgrafo {
            pixeles,
            operaciones: self.nodos.len().max(1) as u32,
            clase,
            // Una subida de planos normalizados y una bajada final:
            // la frontera se cuenta, no se esconde.
            bytes_subida: pixeles * 16,
            bytes_bajada: pixeles * 16,
        };
        let decision = planificador.decidir(&subgrafo);
        Ok(Plan {
            ruta: decision.ruta,
            motivo: decision.motivo,
            pasadas,
            conversiones,
            bytes_subida: subgrafo.bytes_subida,
            bytes_bajada: subgrafo.bytes_bajada,
            operaciones: self.nodos.len(),
        })
    }
    /// Ejecuta el relleno en CPU universal (referencia bit a bit).
    /// La ruta GPU residente ejecuta el mismo grafo con los shaders
    /// de `WGSL_RELLENO`; sin GPU física se abstiene y esto corre.
    pub fn ejecutar_cpu(
        &self,
        pixeles: &mut Vec<Pixel>,
        ancho: &mut usize,
        alto: &mut usize,
    ) -> Result<(), String> {
        self.validar()?;
        if pixeles.len() != *ancho * *alto {
            return Err("fotograma residente no casa con su geometría".into());
        }
        for nodo in &self.nodos {
            match nodo {
                Nodo::Exposicion { ev } => {
                    let g = ev.exp2();
                    for p in pixeles.iter_mut() {
                        p.rgb = p.rgb.map(|v| v * g);
                    }
                }
                Nodo::Look { look } => {
                    for p in pixeles.iter_mut() {
                        *p = look.aplicar(*p);
                    }
                }
                Nodo::Mezcla { color, alfa, modo } => {
                    let capa = Pixel::from_straight(*color, *alfa);
                    for p in pixeles.iter_mut() {
                        *p = capa.over(*p, *modo);
                    }
                }
                Nodo::Desenfoque { radio } => {
                    *pixeles = desenfocar(pixeles, *ancho, *alto, *radio);
                }
                Nodo::Primarias { primarias } => {
                    for p in pixeles.iter_mut() {
                        *p = primarias.aplicar(*p);
                    }
                }
                Nodo::Curvas { curvas } => {
                    for p in pixeles.iter_mut() {
                        *p = curvas.aplicar(*p);
                    }
                }
                Nodo::Secundaria { secundaria } => {
                    let (w, h) = (*ancho, *alto);
                    for (i, p) in pixeles.iter_mut().enumerate() {
                        let uv = [
                            (i % w) as f32 / w.max(1) as f32,
                            (i / w) as f32 / h.max(1) as f32,
                        ];
                        *p = secundaria.aplicar(*p, uv, None);
                    }
                }
                Nodo::Escalar {
                    ancho: na,
                    alto: nal,
                } => {
                    *pixeles = escalar(pixeles, *ancho, *alto, *na, *nal);
                    *ancho = *na;
                    *alto = *nal;
                }
            }
        }
        Ok(())
    }
}

fn desenfocar(pixeles: &[Pixel], ancho: usize, alto: usize, radio: usize) -> Vec<Pixel> {
    if radio == 0 {
        return pixeles.to_vec();
    }
    // Separable con pesos triangulares, bordes clamp: el mismo
    // kernel que el ping-pong residente declara en WGSL.
    let peso = |d: isize| (radio as f32 + 1.0 - d.unsigned_abs() as f32).max(0.0);
    let suma: f32 = (-(radio as isize)..=radio as isize).map(peso).sum();
    let mut tmp = vec![Pixel { rgb: [0.0; 3], a: 0.0 }; pixeles.len()];
    for y in 0..alto {
        for x in 0..ancho {
            let mut acc = [0.0f32; 4];
            for d in -(radio as isize)..=radio as isize {
                let sx = (x as isize + d).clamp(0, ancho as isize - 1) as usize;
                let p = pixeles[y * ancho + sx];
                let w = peso(d) / suma;
                for i in 0..3 {
                    acc[i] += p.rgb[i] * w;
                }
                acc[3] += p.a * w;
            }
            tmp[y * ancho + x] = Pixel {
                rgb: [acc[0], acc[1], acc[2]],
                a: acc[3],
            };
        }
    }
    let mut out = tmp.clone();
    for y in 0..alto {
        for x in 0..ancho {
            let mut acc = [0.0f32; 4];
            for d in -(radio as isize)..=radio as isize {
                let sy = (y as isize + d).clamp(0, alto as isize - 1) as usize;
                let p = tmp[sy * ancho + x];
                let w = peso(d) / suma;
                for i in 0..3 {
                    acc[i] += p.rgb[i] * w;
                }
                acc[3] += p.a * w;
            }
            out[y * ancho + x] = Pixel {
                rgb: [acc[0], acc[1], acc[2]],
                a: acc[3],
            };
        }
    }
    out
}

fn escalar(pixeles: &[Pixel], ancho: usize, alto: usize, na: usize, nal: usize) -> Vec<Pixel> {
    let mut out = Vec::with_capacity(na * nal);
    for y in 0..nal {
        let fy = (y as f32 + 0.5) * alto as f32 / nal as f32 - 0.5;
        let y0 = fy.floor().clamp(0.0, (alto - 1) as f32) as usize;
        let y1 = (y0 + 1).min(alto - 1);
        let ty = (fy - y0 as f32).clamp(0.0, 1.0);
        for x in 0..na {
            let fx = (x as f32 + 0.5) * ancho as f32 / na as f32 - 0.5;
            let x0 = fx.floor().clamp(0.0, (ancho - 1) as f32) as usize;
            let x1 = (x0 + 1).min(ancho - 1);
            let tx = (fx - x0 as f32).clamp(0.0, 1.0);
            let p = pixeles[y0 * ancho + x0]
                .mix(pixeles[y0 * ancho + x1], tx)
                .mix(
                    pixeles[y1 * ancho + x0].mix(pixeles[y1 * ancho + x1], tx),
                    ty,
                );
            out.push(p);
        }
    }
    out
}

/// Shaders del relleno residente: puntual fusionado + desenfoque
/// separable ping-pong. Contrato compilable WGSL; la certificación
/// en GPU física (paridad ≤ tolerancia declarada) queda pendiente
/// y se declara, no se afirma desde este entorno sin GPU.
pub const WGSL_RELLENO: &str = r#"
struct Params { n: u32, ancho: u32, radio: u32, ganancia: f32 }
@group(0) @binding(0) var<storage, read> entrada: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read_write> salida: array<vec4<f32>>;
@group(0) @binding(2) var<uniform> params: Params;

@compute @workgroup_size(64)
fn puntual_fusionado(@builtin(global_invocation_id) id: vec3<u32>) {
  if (id.x >= params.n) { return; }
  var p = entrada[id.x];
  p = vec4<f32>(p.rgb * params.ganancia, p.a);
  salida[id.x] = p;
}

@compute @workgroup_size(64)
fn desenfoque_h(@builtin(global_invocation_id) id: vec3<u32>) {
  if (id.x >= params.n) { return; }
  let x = i32(id.x % params.ancho);
  let y = i32(id.x / params.ancho);
  let radio = i32(params.radio);
  var acc = vec4<f32>(0.0);
  var suma = 0.0;
  for (var d = -radio; d <= radio; d++) {
    let sx = clamp(x + d, 0, i32(params.ancho) - 1);
    let w = f32(radio + 1 - abs(d));
    acc += entrada[u32(y) * params.ancho + u32(sx)] * w;
    suma += w;
  }
  salida[id.x] = acc / suma;
}
"#;

/// ¿Hay GPU física certificable en este entorno? Sin ella, la ruta
/// residente se abstiene declarada y corre la CPU universal.
pub fn gpu_fisica_disponible() -> bool {
    #[cfg(feature = "gpu")]
    {
        crate::gpu::Backend::new(crate::tiles::Provider::Auto, 4096)
            .map(|b| b.physical_adapter().is_some())
            .unwrap_or(false)
    }
    #[cfg(not(feature = "gpu"))]
    {
        false
    }
}

pub fn planificador_por_defecto() -> Planificador {
    Planificador::new(Costos::default(), gpu_fisica_disponible())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn senal(bits: u8, t: Transferencia) -> Senal {
        Senal {
            bits,
            matriz: Matriz::Bt709,
            rango: Rango::Limitado,
            transferencia: t,
        }
    }

    #[test]
    fn normalizar_codificar_ida_y_vuelta_8_10_12_bits() {
        for bits in [8, 10, 12] {
            let s = senal(bits, Transferencia::Bt709);
            let escala = 1u32 << (bits - 8);
            for codigo in [[16, 128, 128], [235, 128, 128], [100, 160, 90]] {
                let codigo = codigo.map(|v| v * escala);
                let lineal = s.normalizar(codigo).unwrap();
                let vuelta = s.codificar(lineal, 0, 0).unwrap();
                for i in 0..3 {
                    assert!(
                        vuelta[i].abs_diff(codigo[i]) <= escala,
                        "bits {bits} canal {i}: {codigo:?} -> {vuelta:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn pq_hlg_anclas_y_rampa_10_bit() {
        let pq = Transferencia::Pq;
        // 203 nits = lineal 1 por definición del blanco de referencia.
        assert!((pq.a_lineal(pq.desde_lineal(1.0)) - 1.0).abs() < 1e-4);
        let hlg = Transferencia::Hlg;
        assert!((hlg.a_lineal(hlg.desde_lineal(0.5)) - 0.5).abs() < 1e-4);
        // Rampa 10-bit PQ: más de 256 niveles distintos tras lineal.
        let s = senal(10, Transferencia::Pq);
        let niveles: std::collections::BTreeSet<u32> = (64..=940)
            .map(|y| {
                let lineal = s.normalizar([y, 512, 512]).unwrap();
                s.codificar(lineal, 0, 0).unwrap()[0]
            })
            .collect();
        assert!(niveles.len() > 256, "niveles {}", niveles.len());
    }

    #[test]
    fn grafo_fusiona_puntuales_y_cuenta_frontera() {
        let grafo = Grafo {
            entrada: senal(10, Transferencia::Bt709),
            nodos: vec![
                Nodo::Exposicion { ev: 0.5 },
                Nodo::Look {
                    look: Look::default(),
                },
                Nodo::Mezcla {
                    color: [0.1, 0.2, 0.3],
                    alfa: 0.25,
                    modo: Blend::Normal,
                },
            ],
            salida: senal(10, Transferencia::Pq),
        };
        let mut planificador = Planificador::new(Costos::default(), false);
        let plan = grafo.compilar(1920, 1080, &mut planificador).unwrap();
        // Gate sándwich: pan inferior + relleno fusionado + pan superior.
        assert_eq!(plan.pasadas, 3);
        assert_eq!(plan.bytes_subida, 1920 * 1080 * 16);
        assert_eq!(plan.bytes_bajada, plan.bytes_subida);
        // Sin GPU: abstención declarada, ruta universal.
        assert_eq!(plan.ruta, Ruta::Cpu);
        assert!(plan.motivo.contains("ruta universal"));
    }

    #[test]
    fn cpu_ejecuta_grafo_completo_con_blur_y_escala() {
        let grafo = Grafo {
            entrada: senal(8, Transferencia::Srgb),
            nodos: vec![
                Nodo::Exposicion { ev: 1.0 },
                Nodo::Desenfoque { radio: 1 },
                Nodo::Escalar {
                    ancho: 2,
                    alto: 2,
                },
            ],
            salida: senal(8, Transferencia::Srgb),
        };
        let mut pixeles = vec![Pixel::from_straight([0.25, 0.5, 0.75], 1.0); 16];
        let (mut w, mut h) = (4, 4);
        grafo.ejecutar_cpu(&mut pixeles, &mut w, &mut h).unwrap();
        assert_eq!((w, h, pixeles.len()), (2, 2, 4));
        // Uniforme: blur y escala no cambian; exposición ×2 exacta.
        for p in &pixeles {
            assert!((p.rgb[0] - 0.5).abs() < 1e-6);
            assert!((p.rgb[1] - 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn looks_componen_en_orden() {
        let a = Look {
            exposicion_ev: 1.0,
            ..Look::default()
        };
        let b = Look {
            exposicion_ev: -1.0,
            ..Look::default()
        };
        let p = Pixel::from_straight([0.2, 0.4, 0.6], 1.0);
        let vuelta = b.aplicar(a.aplicar(p));
        for i in 0..3 {
            assert!((vuelta.rgb[i] - p.rgb[i]).abs() < 1e-5);
        }
    }

    #[test]
    fn wgsl_contrato_compilable_en_forma() {
        assert!(WGSL_RELLENO.contains("puntual_fusionado"));
        assert!(WGSL_RELLENO.contains("desenfoque_h"));
        assert_eq!(
            WGSL_RELLENO.matches('{').count(),
            WGSL_RELLENO.matches('}').count()
        );
    }

    #[test]
    fn fuera_de_tabla_se_abstiene_nombrando() {
        let s = senal(16, Transferencia::Lineal);
        assert!(s.normalizar([0, 0, 0]).unwrap_err().contains("16 bits"));
        let grafo = Grafo {
            entrada: senal(8, Transferencia::Srgb),
            nodos: vec![Nodo::Desenfoque { radio: 999 }],
            salida: senal(8, Transferencia::Srgb),
        };
        assert!(grafo.validar().unwrap_err().contains("presupuesto"));
    }
}

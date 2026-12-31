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

use crate::color_pro::{Cualificador, CurvasHsl, Primarias, Secundaria, Ventana};
use crate::compositor::{Blend, Pixel};
use douno_performance::planificador::{
    ClaseOp, Costos, Cuello, Frontera, Planificador, Precision, PresupuestoRuta, Ruta, Subgrafo,
    elegir_precision,
};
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
    Mezcla {
        color: [f32; 3],
        alfa: f32,
        modo: Blend,
    },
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
    /// Curva fílmica ACES (aproximación ajustada de Narkowicz) en
    /// lineal: hombro suave HDR sin recorte duro, puntual fusionable.
    Aces { exposicion_ev: f32 },
    /// Nodo paralelo: cada rama recibe la MISMA entrada y el
    /// mezclador combina las salidas por media ponderada declarada
    /// (pesos normalizados; rama vacía = paso directo). Es la
    /// semántica propia declarada, no la matemática privada de
    /// otro editor: corregir sombras en una rama y luces en otra
    /// no se pisa porque ninguna ve la salida de la otra.
    Paralelo { ramas: Vec<RamaParalela> },
    /// Nodo capa: base y capa parten de la misma entrada; la capa
    /// se compone sobre la base con modo, opacidad y máscara
    /// (cualificador/ventana sobre la entrada, `outside` invierte).
    /// Normal + opacidad 1 + sin máscara = la capa manda entera;
    /// opacidad 0 = base exacta.
    Capa {
        base: Vec<Nodo>,
        capa: Vec<Nodo>,
        modo: Blend,
        opacidad: f32,
        #[serde(default)]
        mascara: Option<MascaraNodo>,
    },
}

/// Rama de un nodo paralelo: cadena serial propia + peso del
/// mezclador (0 = rama silenciada, declarada, no borrada).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RamaParalela {
    pub nodos: Vec<Nodo>,
    pub peso: f32,
}

/// Máscara de nodo (key): selección por cualificador HSL y/o
/// ventana de poder; `outside` = todo menos la selección.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MascaraNodo {
    pub cualificador: Option<Cualificador>,
    pub ventana: Option<Ventana>,
    pub outside: bool,
}
impl MascaraNodo {
    fn validar(&self) -> Result<(), String> {
        if let Some(c) = &self.cualificador {
            c.validar()?;
        }
        if let Some(v) = &self.ventana {
            v.validar()?;
        }
        Ok(())
    }
    /// Selección 0..=1 sobre el píxel de ENTRADA del nodo capa.
    pub fn mascara(&self, p: Pixel, uv: [f32; 2]) -> f32 {
        let mut m = 1.0f32;
        if let Some(c) = &self.cualificador {
            m *= c.mascara(p);
        }
        if let Some(v) = &self.ventana {
            m *= v.mascara(uv, None);
        }
        if self.outside {
            1.0 - m
        } else {
            m
        }
    }
}
impl Nodo {
    fn clase(&self) -> ClaseOp {
        match self {
            Self::Exposicion { .. } | Self::Mezcla { .. } | Self::Aces { .. } => {
                ClaseOp::PuntualLineal
            }
            Self::Look { .. }
            | Self::Curvas { .. }
            | Self::Secundaria { .. }
            // Superficies de rama residentes: fronteras contadas.
            | Self::Paralelo { .. }
            | Self::Capa { .. } => ClaseOp::DominioDeclarado,
            Self::Primarias { .. } => ClaseOp::PuntualLineal,
            Self::Desenfoque { .. } | Self::Escalar { .. } => ClaseOp::VecindadLineal,
        }
    }
    fn validar(&self) -> Result<(), String> {
        self.validar_en(0, false)
    }
    /// `en_rama`: dentro de paralelo/capa la geometría es la del
    /// mezclador; escalar ahí se abstiene declarado (cambiaría el
    /// tamaño de una sola rama y el mezclador no casa).
    fn validar_en(&self, profundidad: usize, en_rama: bool) -> Result<(), String> {
        if profundidad > 4 {
            return Err("anidamiento nodal fuera de presupuesto (4)".into());
        }
        match self {
            Self::Exposicion { ev } if !(-8.0..=8.0).contains(ev) => {
                Err("exposición fuera de cotas".into())
            }
            Self::Aces { exposicion_ev } if !(-8.0..=8.0).contains(exposicion_ev) => {
                Err("exposición ACES fuera de cotas".into())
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
            Self::Escalar { ancho, alto }
                if *ancho == 0 || *alto == 0 || *ancho > 15360 || *alto > 8640 =>
            {
                Err("escalado fuera de presupuesto residente".into())
            }
            Self::Primarias { primarias } => primarias.validar(),
            Self::Curvas { curvas } => curvas.validar(),
            Self::Secundaria { secundaria } => secundaria.validar(),
            Self::Escalar { .. } if en_rama => {
                Err("escalar dentro de rama paralela/capa: abstención declarada".into())
            }
            Self::Paralelo { ramas } => {
                if !(2..=8).contains(&ramas.len()) {
                    return Err("nodo paralelo fuera de presupuesto (2..=8 ramas)".into());
                }
                if ramas
                    .iter()
                    .any(|r| !r.peso.is_finite() || !(0.0..=4.0).contains(&r.peso))
                    || ramas.iter().map(|r| r.peso).sum::<f32>() <= 0.0
                {
                    return Err("pesos del mezclador paralelo fuera de cotas".into());
                }
                for r in ramas {
                    for n in &r.nodos {
                        n.validar_en(profundidad + 1, true)?;
                    }
                }
                Ok(())
            }
            Self::Capa {
                base,
                capa,
                opacidad,
                mascara,
                ..
            } => {
                if !(0.0..=1.0).contains(opacidad) {
                    return Err("opacidad de nodo capa fuera de cotas".into());
                }
                if let Some(m) = mascara {
                    m.validar()?;
                }
                for n in base.iter().chain(capa.iter()) {
                    n.validar_en(profundidad + 1, true)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
    /// Nodos totales contando ramas (denominador del plan).
    fn contar(&self) -> usize {
        match self {
            Self::Paralelo { ramas } => {
                1 + ramas
                    .iter()
                    .flat_map(|r| &r.nodos)
                    .map(Nodo::contar)
                    .sum::<usize>()
            }
            Self::Capa { base, capa, .. } => {
                1 + base.iter().chain(capa.iter()).map(Nodo::contar).sum::<usize>()
            }
            _ => 1,
        }
    }
    /// Superficies extra que el mezclador exige sobre la pasada
    /// fusionada: cada rama salvo la primera, y la cadena capa.
    fn pasadas_extra(&self) -> usize {
        match self {
            Self::Paralelo { ramas } => ramas.len().saturating_sub(1),
            Self::Capa { .. } => 1,
            _ => 0,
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
    /// Latencia estimada de la ruta elegida y memoria residente que
    /// exige; si hay plazo y no se cumple, escala de vista declarada.
    pub latencia_estimada_ns: f64,
    pub memoria_bytes: u64,
    pub cumple_plazo: Option<bool>,
    pub escala_sugerida: f64,
    /// Precisión nodal elegida, frontera declarada y cuello Roofline.
    pub precision: Precision,
    pub frontera: Frontera,
    pub cuello: Cuello,
}

/// Informe de ejecución residente con denominador (nodos/despachos).
#[derive(Clone, Debug, Serialize)]
pub struct InformeResidente {
    pub ruta: Ruta,
    pub motivo: String,
    pub despachos: usize,
    pub envios: u64,
    pub nodos: usize,
}

impl Grafo {
    pub fn validar(&self) -> Result<(), String> {
        self.entrada.validar()?;
        self.salida.validar()?;
        if self.nodos.len() > 64 {
            return Err("grafo residente fuera de presupuesto (64 nodos)".into());
        }
        if self.nodos.iter().map(Nodo::contar).sum::<usize>() > 256 {
            return Err("grafo nodal fuera de presupuesto (256 nodos con ramas)".into());
        }
        for n in &self.nodos {
            n.validar()?;
        }
        Ok(())
    }
    /// Huella exacta del grafo completo (señal + nodos con ramas):
    /// identidad para journal/digest; cambiar una rama la cambia.
    pub fn huella(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        serde_json::to_string(&self.entrada)
            .unwrap_or_default()
            .hash(&mut h);
        serde_json::to_string(&self.salida)
            .unwrap_or_default()
            .hash(&mut h);
        let mut previa = h.finish();
        for n in &self.nodos {
            previa = huella_nodo(previa, n, 0, 0);
        }
        previa
    }
    /// Compila: fusiona puntuales consecutivos, cuenta conversiones
    /// de dominio y decide ruta con el planificador por costo.
    pub fn compilar(
        &self,
        ancho: usize,
        alto: usize,
        planificador: &mut Planificador,
    ) -> Result<Plan, String> {
        self.compilar_con(ancho, alto, planificador, &PresupuestoRuta::default())
    }

    /// Compila respetando plazo de fotograma y memoria por ruta.
    pub fn compilar_con(
        &self,
        ancho: usize,
        alto: usize,
        planificador: &mut Planificador,
        presupuesto: &PresupuestoRuta,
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
        pasadas += self.nodos.iter().map(Nodo::pasadas_extra).sum::<usize>();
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
        let decision = planificador.decidir_con(&subgrafo, presupuesto);
        let memoria_bytes = match decision.ruta {
            Ruta::Cpu => decision.estimacion.memoria_cpu_bytes,
            Ruta::GpuResidente => decision.estimacion.memoria_gpu_bytes.unwrap_or(0),
        };
        Ok(Plan {
            ruta: decision.ruta,
            motivo: decision.motivo,
            pasadas,
            conversiones,
            bytes_subida: subgrafo.bytes_subida,
            bytes_bajada: subgrafo.bytes_bajada,
            operaciones: self.nodos.iter().map(Nodo::contar).sum(),
            latencia_estimada_ns: decision.latencia_ns,
            memoria_bytes,
            cumple_plazo: decision.cumple_plazo,
            escala_sugerida: decision.escala_sugerida,
            precision: elegir_precision(
                clase,
                self.nodos.len() as u32,
                matches!(
                    self.salida.transferencia,
                    Transferencia::Pq | Transferencia::Hlg
                ),
            ),
            frontera: decision.estimacion.frontera,
            cuello: match decision.ruta {
                Ruta::Cpu => decision.estimacion.cuello_cpu,
                Ruta::GpuResidente => decision.estimacion.cuello_gpu.unwrap_or(Cuello::Computo),
            },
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
        self.ejecutar_precision(pixeles, ancho, alto, Precision::Fp32)
            .map(|_| ())
    }

    /// Segmentos fusionados del grafo (puntuales en un programa).
    pub fn segmentos(&self) -> Vec<crate::programa_residente::Segmento> {
        crate::programa_residente::compilar_segmentos(&self.nodos)
    }

    /// Ejecuta el grafo completo residente: el planificador Roofline
    /// del backend decide CPU universal o GPU residente con medición
    /// real que aprende (EWMA). Sin adaptador real la abstención va
    /// nombrada en el informe y corre la CPU fusionada; nunca se
    /// sustituye en silencio ni se baja calidad. Backend oculto: el
    /// informe habla en lenguaje de editor.
    pub fn ejecutar_residente(
        &self,
        pixeles: &mut Vec<Pixel>,
        ancho: &mut usize,
        alto: &mut usize,
        backend: &mut crate::gpu::Backend,
    ) -> Result<InformeResidente, String> {
        self.validar()?;
        if pixeles.len() != *ancho * *alto {
            return Err("fotograma residente no casa con su geometría".into());
        }
        let segmentos = self.segmentos();
        let operaciones = self.nodos.iter().map(Nodo::contar).sum::<usize>().max(1);
        let clase = if self
            .nodos
            .iter()
            .any(|n| n.clase() == ClaseOp::VecindadLineal)
        {
            ClaseOp::VecindadLineal
        } else if self
            .nodos
            .iter()
            .any(|n| n.clase() == ClaseOp::DominioDeclarado)
        {
            ClaseOp::DominioDeclarado
        } else {
            ClaseOp::PuntualLineal
        };
        let decision = backend.decidir(pixeles.len(), operaciones, clase);
        let inicio = std::time::Instant::now();
        let quiere_gpu = backend.enabled()
            && (backend.estricto() || decision.ruta == Ruta::GpuResidente);
        if quiere_gpu {
            match backend.ejecutar_grafo(&segmentos, pixeles, ancho, alto) {
                Ok((despachos, envios)) => {
                    backend.observar(
                        pixeles.len(),
                        operaciones,
                        clase,
                        Ruta::GpuResidente,
                        inicio.elapsed().as_nanos() as f64,
                    );
                    return Ok(InformeResidente {
                        ruta: Ruta::GpuResidente,
                        motivo: decision.motivo,
                        despachos,
                        envios,
                        nodos: operaciones,
                    });
                }
                Err(e) if backend.estricto() => return Err(e.to_string()),
                Err(e) => {
                    // Abstención nombrada: el grafo corre entero en CPU.
                    let motivo = format!(
                        "aceleración no disponible para este grafo ({e}); ruta universal"
                    );
                    crate::programa_residente::ejecutar_segmentos_cpu(
                        &segmentos, pixeles, ancho, alto,
                    )?;
                    backend.observar(
                        pixeles.len(),
                        operaciones,
                        clase,
                        Ruta::Cpu,
                        inicio.elapsed().as_nanos() as f64,
                    );
                    return Ok(InformeResidente {
                        ruta: Ruta::Cpu,
                        motivo,
                        despachos: segmentos.iter().map(|s| s.despachos()).sum(),
                        envios: 0,
                        nodos: operaciones,
                    });
                }
            }
        }
        crate::programa_residente::ejecutar_segmentos_cpu(&segmentos, pixeles, ancho, alto)?;
        backend.observar(
            pixeles.len(),
            operaciones,
            clase,
            Ruta::Cpu,
            inicio.elapsed().as_nanos() as f64,
        );
        Ok(InformeResidente {
            ruta: Ruta::Cpu,
            motivo: backend
                .abstencion()
                .map(str::to_string)
                .unwrap_or(decision.motivo),
            despachos: segmentos.iter().map(|s| s.despachos()).sum(),
            envios: 0,
            nodos: operaciones,
        })
    }

    /// Ejecuta con la precisión nodal elegida. En FP16 cada salida
    /// de nodo se cuantiza a half (como la superficie residente) y
    /// se devuelve el error máximo de cuantización observado: la
    /// precisión se mide, no se afirma.
    pub fn ejecutar_precision(
        &self,
        pixeles: &mut Vec<Pixel>,
        ancho: &mut usize,
        alto: &mut usize,
        precision: Precision,
    ) -> Result<f32, String> {
        self.validar()?;
        if pixeles.len() != *ancho * *alto {
            return Err("fotograma residente no casa con su geometría".into());
        }
        let mut error_max = 0.0f32;
        aplicar_cadena(&self.nodos, pixeles, ancho, alto, precision, &mut error_max);
        Ok(error_max)
    }

    /// DAG incremental: la huella de cada nodo encadena la del
    /// anterior (huella de entrada + nodo + geometría), así que
    /// cambiar un nodo solo recalcula su sufijo y cambiar el
    /// fotograma recalcula todo. La caché está acotada en bytes y
    /// el informe cuenta recalculados/reutilizados con denominador.
    pub fn ejecutar_incremental(
        &self,
        pixeles: &mut Vec<Pixel>,
        ancho: &mut usize,
        alto: &mut usize,
        huella_entrada: u64,
        cache: &mut CacheDag,
    ) -> Result<InformeDag, String> {
        self.validar()?;
        if pixeles.len() != *ancho * *alto {
            return Err("fotograma residente no casa con su geometría".into());
        }
        let mut informe = InformeDag {
            totales: self.nodos.len(),
            recalculados: 0,
            reutilizados: 0,
        };
        let mut huella = huella_entrada;
        for nodo in &self.nodos {
            huella = huella_nodo(huella, nodo, *ancho, *alto);
            if let Some((guardados, w, h)) = cache.buscar(huella) {
                *pixeles = guardados;
                *ancho = w;
                *alto = h;
                informe.reutilizados += 1;
                continue;
            }
            let mut sin_error = 0.0f32;
            aplicar_nodo(nodo, pixeles, ancho, alto, Precision::Fp32, &mut sin_error);
            informe.recalculados += 1;
            cache.guardar(huella, pixeles.clone(), *ancho, *alto);
        }
        Ok(informe)
    }
}

/// Informe del DAG incremental con denominador (totales).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct InformeDag {
    pub totales: usize,
    pub recalculados: usize,
    pub reutilizados: usize,
}

/// Caché de salidas de nodo acotada en bytes (expulsa lo más viejo).
pub struct CacheDag {
    entradas: Vec<(u64, Vec<Pixel>, usize, usize)>,
    bytes: usize,
    pub max_bytes: usize,
}

impl Default for CacheDag {
    fn default() -> Self {
        Self {
            entradas: Vec::new(),
            bytes: 0,
            max_bytes: 64 * 1024 * 1024,
        }
    }
}

impl CacheDag {
    fn buscar(&self, huella: u64) -> Option<(Vec<Pixel>, usize, usize)> {
        self.entradas
            .iter()
            .rev()
            .find(|(h, _, _, _)| *h == huella)
            .map(|(_, p, w, h)| (p.clone(), *w, *h))
    }
    fn guardar(&mut self, huella: u64, pixeles: Vec<Pixel>, ancho: usize, alto: usize) {
        let bytes = pixeles.len() * std::mem::size_of::<Pixel>();
        if bytes > self.max_bytes {
            return;
        }
        while self.bytes + bytes > self.max_bytes && !self.entradas.is_empty() {
            let (_, viejos, _, _) = self.entradas.remove(0);
            self.bytes -= viejos.len() * std::mem::size_of::<Pixel>();
        }
        self.bytes += bytes;
        self.entradas.push((huella, pixeles, ancho, alto));
    }
    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

fn huella_nodo(previa: u64, nodo: &Nodo, ancho: usize, alto: usize) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    previa.hash(&mut h);
    ancho.hash(&mut h);
    alto.hash(&mut h);
    // Serialización del nodo: identidad exacta de parámetros.
    serde_json::to_string(nodo).unwrap_or_default().hash(&mut h);
    h.finish()
}

/// Cuantización a FP16 (half) con redondeo al más cercano, pares.
pub fn cuantizar_f16(v: f32) -> f32 {
    if !v.is_finite() {
        return v;
    }
    let bits = v.to_bits();
    let signo = (bits >> 16) & 0x8000;
    let exponente = ((bits >> 23) & 0xff) as i32 - 127;
    let mantisa = bits & 0x7f_ffff;
    let half: u16 = if exponente >= 16 {
        (signo | 0x7c00) as u16 // infinito half
    } else if exponente <= -25 {
        signo as u16
    } else if exponente < -14 {
        // Subnormal half.
        let m = mantisa | 0x80_0000;
        let desplazamiento = (-14 - exponente) as u32;
        let redondeo = 1u32 << (desplazamiento + 12);
        let mut h = m >> (desplazamiento + 13);
        if m & redondeo != 0 && (m & (redondeo - 1) != 0 || h & 1 == 1) {
            h += 1;
        }
        (signo | h) as u16
    } else {
        let mut h = signo | (((exponente + 15) as u32) << 10) | (mantisa >> 13);
        if mantisa & 0x1000 != 0 && (mantisa & 0xfff != 0 || h & 1 == 1) {
            h += 1;
        }
        h as u16
    };
    f16_a_f32(half)
}

fn f16_a_f32(half: u16) -> f32 {
    let signo = ((half as u32 & 0x8000) << 16) as i32;
    let exponente = ((half >> 10) & 0x1f) as i32;
    let mantisa = (half & 0x3ff) as u32;
    let bits: u32 = if exponente == 0 {
        if mantisa == 0 {
            signo as u32
        } else {
            // Subnormal: normalizar.
            let mut m = mantisa;
            let mut e = -14;
            while m & 0x400 == 0 {
                m <<= 1;
                e -= 1;
            }
            (signo as u32) | (((e + 127) as u32) << 23) | ((m & 0x3ff) << 13)
        }
    } else if exponente == 31 {
        (signo as u32) | 0x7f80_0000 | (mantisa << 13)
    } else {
        (signo as u32) | (((exponente - 15 + 127) as u32) << 23) | (mantisa << 13)
    };
    f32::from_bits(bits)
}

/// Curva ACES ajustada (Narkowicz): lineal HDR → lineal de salida
/// con hombro suave; 0→0, monótona, tiende a 1.
pub fn aces(v: f32) -> f32 {
    let x = v.max(0.0);
    ((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0)
}

/// Cadena serial con precisión nodal: en FP16 cada salida de nodo
/// —también dentro de ramas— se cuantiza a half, como la
/// superficie residente, y el error máximo se acumula medido.
fn aplicar_cadena(
    nodos: &[Nodo],
    pixeles: &mut Vec<Pixel>,
    ancho: &mut usize,
    alto: &mut usize,
    precision: Precision,
    error_max: &mut f32,
) {
    for nodo in nodos {
        aplicar_nodo(nodo, pixeles, ancho, alto, precision, error_max);
        if precision == Precision::Fp16 {
            for p in pixeles.iter_mut() {
                for v in p.rgb.iter_mut().chain(std::iter::once(&mut p.a)) {
                    let q = cuantizar_f16(*v);
                    *error_max = error_max.max((q - *v).abs());
                    *v = q;
                }
            }
        }
    }
}

fn aplicar_nodo(
    nodo: &Nodo,
    pixeles: &mut Vec<Pixel>,
    ancho: &mut usize,
    alto: &mut usize,
    precision: Precision,
    error_max: &mut f32,
) {
    match nodo {
        Nodo::Exposicion { ev } => {
            let g = ev.exp2();
            for p in pixeles.iter_mut() {
                p.rgb = p.rgb.map(|v| v * g);
            }
        }
        Nodo::Aces { exposicion_ev } => {
            let g = exposicion_ev.exp2();
            for p in pixeles.iter_mut() {
                p.rgb = p.rgb.map(|v| aces(v * g));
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
        Nodo::Paralelo { ramas } => {
            // Cada rama parte de la misma entrada; el mezclador es
            // media ponderada en premultiplicado lineal (alfa
            // incluida): pesos normalizados, orden declarado.
            let entrada = pixeles.clone();
            let suma: f32 = ramas.iter().map(|r| r.peso).sum();
            let mut salida = vec![Pixel::default(); entrada.len()];
            for rama in ramas {
                if rama.peso == 0.0 {
                    continue;
                }
                let mut rama_px = entrada.clone();
                let (mut w, mut h) = (*ancho, *alto);
                aplicar_cadena(&rama.nodos, &mut rama_px, &mut w, &mut h, precision, error_max);
                let peso = rama.peso / suma;
                for (o, p) in salida.iter_mut().zip(&rama_px) {
                    for i in 0..3 {
                        o.rgb[i] += p.rgb[i] * peso;
                    }
                    o.a += p.a * peso;
                }
            }
            *pixeles = salida;
        }
        Nodo::Capa {
            base,
            capa,
            modo,
            opacidad,
            mascara,
        } => {
            let entrada = pixeles.clone();
            let (w, h) = (*ancho, *alto);
            let mut base_px = entrada.clone();
            let (mut bw, mut bh) = (w, h);
            aplicar_cadena(base, &mut base_px, &mut bw, &mut bh, precision, error_max);
            let mut capa_px = entrada.clone();
            let (mut cw, mut ch) = (w, h);
            aplicar_cadena(capa, &mut capa_px, &mut cw, &mut ch, precision, error_max);
            for (i, p) in pixeles.iter_mut().enumerate() {
                let m = mascara.as_ref().map_or(1.0, |m| {
                    let uv = [
                        (i % w) as f32 / w.max(1) as f32,
                        (i / w) as f32 / h.max(1) as f32,
                    ];
                    m.mascara(entrada[i], uv)
                });
                *p = capa_px[i]
                    .opacity(opacidad * m)
                    .over(base_px[i], *modo);
            }
        }
    }
}

pub(crate) fn desenfocar(pixeles: &[Pixel], ancho: usize, alto: usize, radio: usize) -> Vec<Pixel> {
    if radio == 0 {
        return pixeles.to_vec();
    }
    // Separable con pesos triangulares, bordes clamp: el mismo
    // kernel que el ping-pong residente declara en WGSL.
    let peso = |d: isize| (radio as f32 + 1.0 - d.unsigned_abs() as f32).max(0.0);
    let suma: f32 = (-(radio as isize)..=radio as isize).map(peso).sum();
    let mut tmp = vec![
        Pixel {
            rgb: [0.0; 3],
            a: 0.0
        };
        pixeles.len()
    ];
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

pub(crate) fn escalar(pixeles: &[Pixel], ancho: usize, alto: usize, na: usize, nal: usize) -> Vec<Pixel> {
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

/// Shaders del relleno residente: el mismo WGSL que despacha el
/// backend (programa fusionado modo 11, desenfoque H/V, escala y
/// mezcladores). Ya no es un contrato aparte: es el código ejecutado.
pub const WGSL_RELLENO: &str = include_str!("../shaders/tile_blend.wgsl");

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
                Nodo::Escalar { ancho: 2, alto: 2 },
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
    fn aces_anclas_y_fp16_error_acotado_medido() {
        assert_eq!(aces(0.0), 0.0);
        assert!(aces(0.18) > 0.1 && aces(0.18) < 0.35);
        assert!(aces(10.0) > 0.95 && aces(10.0) <= 1.0);
        assert!(aces(1.0) < aces(2.0));
        // FP16: valores exactos y error ≤ media ulp en [0, 4].
        assert_eq!(cuantizar_f16(1.0), 1.0);
        assert_eq!(cuantizar_f16(0.5), 0.5);
        assert_eq!(cuantizar_f16(-2.0), -2.0);
        let mut error_max = 0.0f32;
        for i in 0..=4000 {
            let v = i as f32 / 1000.0;
            error_max = error_max.max((cuantizar_f16(v) - v).abs());
        }
        assert!(error_max <= 0.001, "error FP16 {error_max}");
        eprintln!("FP16 error máximo en [0,4]: {error_max:.6}");
    }

    #[test]
    fn dag_incremental_recalcula_solo_el_sufijo_con_paridad() {
        let grafo = |ev: f32| Grafo {
            entrada: senal(10, Transferencia::Bt709),
            nodos: vec![
                Nodo::Exposicion { ev: 0.5 },
                Nodo::Desenfoque { radio: 1 },
                Nodo::Aces { exposicion_ev: ev },
            ],
            salida: senal(10, Transferencia::Pq),
        };
        let entrada: Vec<Pixel> = (0..64)
            .map(|i| Pixel {
                rgb: [i as f32 / 32.0, 0.25, 0.5],
                a: 1.0,
            })
            .collect();
        let mut cache = CacheDag::default();
        let (mut px, mut w, mut h) = (entrada.clone(), 8, 8);
        let informe = grafo(0.0)
            .ejecutar_incremental(&mut px, &mut w, &mut h, 7, &mut cache)
            .unwrap();
        assert_eq!(
            informe,
            InformeDag {
                totales: 3,
                recalculados: 3,
                reutilizados: 0
            }
        );
        // Cambia solo el último nodo: 2 reutilizados, 1 recalculado.
        let (mut px2, mut w, mut h) = (entrada.clone(), 8, 8);
        let informe = grafo(1.0)
            .ejecutar_incremental(&mut px2, &mut w, &mut h, 7, &mut cache)
            .unwrap();
        assert_eq!(
            informe,
            InformeDag {
                totales: 3,
                recalculados: 1,
                reutilizados: 2
            }
        );
        // Paridad exacta contra la ejecución completa.
        let (mut referencia, mut w, mut h) = (entrada.clone(), 8, 8);
        grafo(1.0)
            .ejecutar_cpu(&mut referencia, &mut w, &mut h)
            .unwrap();
        assert_eq!(px2.len(), referencia.len());
        for (a, b) in px2.iter().zip(&referencia) {
            assert_eq!(a.rgb, b.rgb);
            assert_eq!(a.a, b.a);
        }
        // Otro fotograma (huella distinta): todo se recalcula.
        let (mut px3, mut w, mut h) = (entrada, 8, 8);
        let informe = grafo(1.0)
            .ejecutar_incremental(&mut px3, &mut w, &mut h, 8, &mut cache)
            .unwrap();
        assert_eq!(informe.recalculados, 3);
        // Precisión FP16 medida sobre el mismo grafo.
        let (mut px4, mut w, mut h) = (
            (0..64)
                .map(|i| Pixel {
                    rgb: [i as f32 / 32.0, 0.25, 0.5],
                    a: 1.0,
                })
                .collect::<Vec<_>>(),
            8,
            8,
        );
        let error = grafo(0.0)
            .ejecutar_precision(&mut px4, &mut w, &mut h, Precision::Fp16)
            .unwrap();
        assert!(error > 0.0 && error < 0.01, "error {error}");
        // Plan: salida PQ ⇒ precisión nodal FP16 declarada.
        let mut planificador = Planificador::new(Costos::default(), false);
        let plan = grafo(0.0).compilar(1920, 1080, &mut planificador).unwrap();
        assert_eq!(plan.precision, Precision::Fp16);
        assert_eq!(plan.frontera, Frontera::CopiaDeclarada);
    }

    #[test]
    fn wgsl_contrato_compilable_en_forma() {
        assert!(WGSL_RELLENO.contains("programa_apply"));
        assert!(WGSL_RELLENO.contains("p.mode==12u"));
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

#[cfg(test)]
mod nodal_paralelo_capa_tests {
    use super::*;

    fn senal() -> Senal {
        Senal {
            bits: 10,
            matriz: Matriz::Bt709,
            rango: Rango::Limitado,
            transferencia: Transferencia::Bt709,
        }
    }
    fn grafo(nodos: Vec<Nodo>) -> Grafo {
        Grafo {
            entrada: senal(),
            nodos,
            salida: senal(),
        }
    }
    fn correr(g: &Grafo, px: Vec<Pixel>, w: usize, h: usize) -> Vec<Pixel> {
        let (mut px, mut w, mut h) = (px, w, h);
        g.ejecutar_cpu(&mut px, &mut w, &mut h).unwrap();
        px
    }
    fn rama(nodos: Vec<Nodo>, peso: f32) -> RamaParalela {
        RamaParalela { nodos, peso }
    }

    #[test]
    fn paralelo_media_ponderada_exacta_y_rama_vacia_pasa() {
        // Rama A: ×2 exposición; rama B vacía (paso directo).
        // Pesos 1:1 ⇒ salida = 1.5× entrada, alfa intacta.
        let g = grafo(vec![Nodo::Paralelo {
            ramas: vec![
                rama(vec![Nodo::Exposicion { ev: 1.0 }], 1.0),
                rama(vec![], 1.0),
            ],
        }]);
        let out = correr(&g, vec![Pixel::from_straight([0.2, 0.4, 0.6], 1.0)], 1, 1);
        for (v, e) in out[0].rgb.iter().zip([0.3, 0.6, 0.9]) {
            assert!((v - e).abs() < 1e-6, "{v} vs {e}");
        }
        assert_eq!(out[0].a, 1.0);
        // Pesos 3:1 ⇒ (3·2 + 1·1)/4 = 1.75×; peso 0 silencia.
        let g = grafo(vec![Nodo::Paralelo {
            ramas: vec![
                rama(vec![Nodo::Exposicion { ev: 1.0 }], 3.0),
                rama(vec![], 1.0),
                rama(vec![Nodo::Exposicion { ev: 4.0 }], 0.0),
            ],
        }]);
        let out = correr(&g, vec![Pixel::from_straight([0.2, 0.4, 0.6], 1.0)], 1, 1);
        assert!((out[0].rgb[0] - 0.35).abs() < 1e-6);
    }

    #[test]
    fn paralelo_ramas_no_se_pisan_sombras_y_luces() {
        // Sombras en una rama (lift), luces en otra (gain): cada
        // una ve la entrada original, no la salida de la otra.
        let sombras = Primarias {
            lift: [0.2; 3],
            ..Primarias::default()
        };
        let luces = Primarias {
            gain: [2.0; 3],
            ..Primarias::default()
        };
        let g = grafo(vec![Nodo::Paralelo {
            ramas: vec![
                rama(vec![Nodo::Primarias { primarias: sombras }], 1.0),
                rama(vec![Nodo::Primarias { primarias: luces }], 1.0),
            ],
        }]);
        let p = Pixel::from_straight([0.25, 0.25, 0.25], 1.0);
        let out = correr(&g, vec![p], 1, 1);
        let esperado = (sombras.aplicar(p).rgb[0] + luces.aplicar(p).rgb[0]) / 2.0;
        assert!((out[0].rgb[0] - esperado).abs() < 1e-6);
    }

    #[test]
    fn capa_manda_opacidad_cero_y_modo_multiply() {
        let capa = |opacidad: f32, modo: Blend| {
            grafo(vec![Nodo::Capa {
                base: vec![Nodo::Exposicion { ev: -1.0 }],
                capa: vec![Nodo::Exposicion { ev: 1.0 }],
                modo,
                opacidad,
                mascara: None,
            }])
        };
        let p = vec![Pixel::from_straight([0.2, 0.4, 0.6], 1.0)];
        // Normal opacidad 1: la capa (×2) manda entera.
        let out = correr(&capa(1.0, Blend::Normal), p.clone(), 1, 1);
        assert!((out[0].rgb[0] - 0.4).abs() < 1e-6);
        // Opacidad 0: base exacta (×0.5), bit a bit.
        let out = correr(&capa(0.0, Blend::Normal), p.clone(), 1, 1);
        assert_eq!(out[0].rgb, [0.1, 0.2, 0.3]);
        // Multiply opacidad 1 sobre base: capa×base por canal.
        let out = correr(&capa(1.0, Blend::Multiply), p, 1, 1);
        assert!((out[0].rgb[0] - 0.4 * 0.1).abs() < 1e-6);
    }

    #[test]
    fn capa_con_mascara_cualificador_y_outside() {
        // Cualificador centrado en rojo: el píxel rojo recibe la
        // capa (×2), el verde queda en base; outside invierte.
        let mascara = |outside: bool| MascaraNodo {
            cualificador: Some(Cualificador {
                tono_centro: 0.0,
                tono_ancho: 0.1,
                sat_min: 0.3,
                sat_max: 1.0,
                lum_min: 0.0,
                lum_max: 1.0,
                suavidad: 0.05,
            }),
            ventana: None,
            outside,
        };
        let g = |outside: bool| {
            grafo(vec![Nodo::Capa {
                base: vec![],
                capa: vec![Nodo::Exposicion { ev: 1.0 }],
                modo: Blend::Normal,
                opacidad: 1.0,
                mascara: Some(mascara(outside)),
            }])
        };
        let px = vec![
            Pixel::from_straight([0.8, 0.1, 0.1], 1.0),
            Pixel::from_straight([0.1, 0.8, 0.1], 1.0),
        ];
        let out = correr(&g(false), px.clone(), 2, 1);
        assert!(out[0].rgb[0] > 1.2, "rojo corregido {}", out[0].rgb[0]);
        assert!((out[1].rgb[1] - 0.8).abs() < 0.05, "verde intacto {}", out[1].rgb[1]);
        let out = correr(&g(true), px, 2, 1);
        assert!((out[0].rgb[0] - 0.8).abs() < 0.05, "outside deja el rojo");
        assert!(out[1].rgb[1] > 1.2, "outside corrige el verde");
    }

    #[test]
    fn anidado_fp16_por_rama_y_aces_en_rama() {
        // Paralelo dentro de capa, ACES en una rama: FP16 cuantiza
        // superficies de rama y el error queda acotado y medido;
        // FP32 es la referencia y la diferencia es solo cuantización.
        let g = grafo(vec![Nodo::Capa {
            base: vec![],
            capa: vec![Nodo::Paralelo {
                ramas: vec![
                    rama(vec![Nodo::Aces { exposicion_ev: 1.0 }], 1.0),
                    rama(vec![Nodo::Exposicion { ev: 0.5 }], 1.0),
                ],
            }],
            modo: Blend::Normal,
            opacidad: 0.75,
            mascara: None,
        }]);
        let px: Vec<Pixel> = (0..64)
            .map(|i| {
                let v = i as f32 / 63.0 * 4.0;
                Pixel::from_straight([v, v * 0.5, v * 0.25], 1.0)
            })
            .collect();
        let (mut a, mut w, mut h) = (px.clone(), 8, 8);
        g.ejecutar_precision(&mut a, &mut w, &mut h, Precision::Fp32)
            .unwrap();
        let (mut b, mut w, mut h) = (px, 8, 8);
        let error = g
            .ejecutar_precision(&mut b, &mut w, &mut h, Precision::Fp16)
            .unwrap();
        assert!(error > 0.0 && error <= 0.002, "error FP16 {error}");
        for (x, y) in a.iter().zip(&b) {
            for i in 0..3 {
                assert!((x.rgb[i] - y.rgb[i]).abs() <= 0.01);
            }
        }
        // Plan: operaciones cuentan ramas; pasadas cuentan superficies.
        let mut planificador = Planificador::new(Costos::default(), false);
        let plan = g.compilar(8, 8, &mut planificador).unwrap();
        assert_eq!(plan.operaciones, 4); // capa + paralelo + aces + exposición
        assert!(plan.pasadas >= 4, "pasadas {}", plan.pasadas);
    }

    #[test]
    fn abstenciones_declaradas_y_presupuestos() {
        // Escalar dentro de rama: abstención nombrada, no silencio.
        let g = grafo(vec![Nodo::Paralelo {
            ramas: vec![
                rama(vec![Nodo::Escalar { ancho: 2, alto: 2 }], 1.0),
                rama(vec![], 1.0),
            ],
        }]);
        assert!(g.validar().unwrap_err().contains("abstención declarada"));
        // Una sola rama no es paralelo; pesos todos cero tampoco.
        let g = grafo(vec![Nodo::Paralelo {
            ramas: vec![rama(vec![], 1.0)],
        }]);
        assert!(g.validar().is_err());
        let g = grafo(vec![Nodo::Paralelo {
            ramas: vec![rama(vec![], 0.0), rama(vec![], 0.0)],
        }]);
        assert!(g.validar().is_err());
        // Opacidad fuera de cotas.
        let g = grafo(vec![Nodo::Capa {
            base: vec![],
            capa: vec![],
            modo: Blend::Normal,
            opacidad: 1.5,
            mascara: None,
        }]);
        assert!(g.validar().is_err());
    }

    #[test]
    fn huella_digest_cambia_con_la_rama_y_serde_roundtrip() {
        let mk = |ev: f32| {
            grafo(vec![
                Nodo::Exposicion { ev: 0.25 },
                Nodo::Paralelo {
                    ramas: vec![
                        rama(vec![Nodo::Exposicion { ev }], 1.0),
                        rama(vec![], 2.0),
                    ],
                },
            ])
        };
        assert_ne!(mk(1.0).huella(), mk(2.0).huella());
        assert_eq!(mk(1.0).huella(), mk(1.0).huella());
        let json = serde_json::to_string(&mk(1.0)).unwrap();
        let vuelta: Grafo = serde_json::from_str(&json).unwrap();
        assert_eq!(vuelta.huella(), mk(1.0).huella());
        // Incremental: cambiar la rama recalcula solo ese nodo.
        let mut cache = CacheDag::default();
        let px = vec![Pixel::from_straight([0.2, 0.4, 0.6], 1.0); 4];
        let (mut a, mut w, mut h) = (px.clone(), 2, 2);
        let inf = mk(1.0)
            .ejecutar_incremental(&mut a, &mut w, &mut h, 7, &mut cache)
            .unwrap();
        assert_eq!((inf.recalculados, inf.reutilizados), (2, 0));
        let (mut b, mut w, mut h) = (px, 2, 2);
        let inf = mk(2.0)
            .ejecutar_incremental(&mut b, &mut w, &mut h, 7, &mut cache)
            .unwrap();
        assert_eq!((inf.recalculados, inf.reutilizados), (1, 1));
    }
}

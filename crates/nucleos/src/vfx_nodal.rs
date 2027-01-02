//! VFX nodal tipado, tracking por correlación e inpainting difusivo
//! (paquete 2 evolución). Determinista y sin IA: correlación cruzada
//! normalizada exhaustiva, difusión armónica de Jacobi y un grafo de
//! nodos con puertos tipados que se valida antes de ejecutar.
//!
//! Reusa lo existente: [`crate::flujo::flujo_piramidal`] como
//! consenso independiente del tracking (si correlación y flujo
//! discrepan con confianza, abstención nombrada en vez de elegir en
//! silencio), [`crate::video::muestra_bicubica`] para desplazar y
//! [`crate::video::convolucion_separable`] para el desenfoque.
//!
//! Reversibilidad por parámetros: cada operación es pura (entradas →
//! salida nueva, sin mutar la entrada) y sus parámetros viven en el
//! nodo; [`GrafoVfx::reemplazar_operacion`] devuelve la operación
//! anterior para que el diario del editor deshaga restaurándola, y
//! restaurar parámetros reproduce la salida bit a bit (probado).
//! Identidades exactas declaradas: máscara vacía en inpainting,
//! mezcla α=0/1, desplazamiento 0 y ganancia 1 no alteran ni un bit.
//!
//! Frontera declarada: planos de un canal ([`Plano`]); el color viaja
//! canal a canal por el llamador, como el resto de núcleos. El
//! tracking es traslación de plantilla rectangular (sin rotación ni
//! escala inventadas); el inpainting es difusión armónica con los
//! píxeles conocidos como frontera de Dirichlet — rellena de forma
//! suave y honesta, no sintetiza textura.

use crate::flujo::flujo_piramidal;
use crate::video::{Plano, convolucion_separable, muestra_bicubica};
use std::collections::HashMap;
use std::fmt;

/// Rectángulo en píxeles (plantilla de tracking, máscara rectangular).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rect {
    pub x: usize,
    pub y: usize,
    pub ancho: usize,
    pub alto: usize,
}

impl Rect {
    fn dentro_de(&self, plano: &Plano) -> bool {
        self.ancho > 0
            && self.alto > 0
            && self.x + self.ancho <= plano.ancho
            && self.y + self.alto <= plano.alto
    }
}

/// Tipo de puerto del grafo nodal. Conectar tipos distintos es error
/// de validación nombrado, nunca conversión silenciosa.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TipoPuerto {
    Imagen,
    Mascara,
    Escalar,
    Trayectoria,
    /// Profundidad por píxel (distancia declarada por el llamador,
    /// misma unidad en todo el plano; no es cobertura de máscara).
    Profundidad,
    /// Normal de superficie por píxel (vector unitario o cero =
    /// sin superficie medida; nunca se inventa una normal).
    Normal,
}

/// Punto de trayectoria de tracking con su confianza medida.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PuntoTrack {
    /// Desplazamiento acumulado desde la plantilla inicial (px).
    pub dx: f32,
    pub dy: f32,
    /// Correlación normalizada del pico, -1..=1.
    pub confianza: f32,
    /// Margen del pico sobre el mejor pico rival fuera de su vecindad.
    pub margen: f32,
}

/// Valor que viaja por una arista del grafo.
#[derive(Clone, Debug, PartialEq)]
pub enum ValorVfx {
    Imagen(Plano),
    Mascara(Plano),
    Escalar(f32),
    Trayectoria(Vec<PuntoTrack>),
    Profundidad(Plano),
    Normal { ancho: usize, alto: usize, datos: Vec<[f32; 3]> },
}

impl ValorVfx {
    pub fn tipo(&self) -> TipoPuerto {
        match self {
            Self::Imagen(_) => TipoPuerto::Imagen,
            Self::Mascara(_) => TipoPuerto::Mascara,
            Self::Escalar(_) => TipoPuerto::Escalar,
            Self::Trayectoria(_) => TipoPuerto::Trayectoria,
            Self::Profundidad(_) => TipoPuerto::Profundidad,
            Self::Normal { .. } => TipoPuerto::Normal,
        }
    }
    fn imagen(&self) -> &Plano {
        match self {
            Self::Imagen(p) | Self::Mascara(p) => p,
            _ => unreachable!("tipo comprobado en validación"),
        }
    }
}

/// Operación de un nodo, con sus parámetros (la unidad reversible).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum OperacionVfx {
    /// Entrada externa por nombre; el tipo se declara y se comprueba.
    Entrada { nombre: String, tipo: TipoPuerto },
    /// Constante escalar.
    Constante { valor: f32 },
    /// Máscara rectangular (1 dentro, 0 fuera) del tamaño declarado.
    MascaraRect {
        ancho: usize,
        alto: usize,
        rect: Rect,
    },
    /// Ganancia + desplazamiento afín por píxel: `salida = g·x + d`.
    Ganancia { ganancia: f32, desplazamiento: f32 },
    /// Mezcla `a·(1-α) + b·α` de dos imágenes del mismo tamaño.
    Mezcla { alfa: f32 },
    /// Desenfoque de caja separable de radio dado (bordes por clamp,
    /// como [`convolucion_separable`]).
    Desenfoque { radio: usize },
    /// Desplazamiento subpíxel bicúbico (bordes por clamp declarado).
    Desplazar { dx: f32, dy: f32 },
    /// Inpainting difusivo: entradas (imagen, máscara).
    Inpainting {
        iteraciones: usize,
        paso: f32,
        tolerancia: f32,
    },
    /// Tracking de plantilla: entradas (previo, actual) → trayectoria
    /// de un punto (desplazamiento de la plantilla).
    Tracking {
        plantilla: Rect,
        radio_busqueda: usize,
        umbral_confianza: f32,
    },
    /// Relighting lambertiano: entradas (imagen, normal). La imagen
    /// es albedo por canal; salida = albedo·(ambiente + intensidad·
    /// máx(0, n·luz)) en luz lineal. Normal cero = solo ambiente.
    Reluz {
        direccion: [f32; 3],
        intensidad: f32,
        ambiente: f32,
    },
    /// Profundidad de campo: entradas (imagen, profundidad). Mezcla
    /// con la imagen desenfocada según |z−foco|/rango acotado.
    DesenfoqueProfundidad {
        foco: f32,
        rango: f32,
        radio: usize,
    },
}

impl OperacionVfx {
    /// Firma tipada: (tipos de entrada, tipo de salida).
    pub fn firma(&self) -> (Vec<TipoPuerto>, TipoPuerto) {
        use TipoPuerto::*;
        match self {
            Self::Entrada { tipo, .. } => (vec![], *tipo),
            Self::Constante { .. } => (vec![], Escalar),
            Self::MascaraRect { .. } => (vec![], Mascara),
            Self::Ganancia { .. } | Self::Desenfoque { .. } | Self::Desplazar { .. } => {
                (vec![Imagen], Imagen)
            }
            Self::Mezcla { .. } => (vec![Imagen, Imagen], Imagen),
            Self::Inpainting { .. } => (vec![Imagen, Mascara], Imagen),
            Self::Tracking { .. } => (vec![Imagen, Imagen], Trayectoria),
            Self::Reluz { .. } => (vec![Imagen, Normal], Imagen),
            Self::DesenfoqueProfundidad { .. } => (vec![Imagen, Profundidad], Imagen),
        }
    }

    fn validar_parametros(&self, nodo: &str) -> Result<(), ErrorVfx> {
        let invalido = |detalle: &str| ErrorVfx::ParametroInvalido {
            nodo: nodo.to_string(),
            detalle: detalle.to_string(),
        };
        match self {
            Self::Constante { valor } if !valor.is_finite() => Err(invalido("constante no finita")),
            Self::MascaraRect { ancho, alto, rect }
                if *ancho == 0
                    || *alto == 0
                    || rect.x + rect.ancho > *ancho
                    || rect.y + rect.alto > *alto =>
            {
                Err(invalido("máscara rectangular fuera de su plano"))
            }
            Self::Ganancia {
                ganancia,
                desplazamiento,
            } if !ganancia.is_finite() || !desplazamiento.is_finite() => {
                Err(invalido("ganancia/desplazamiento no finitos"))
            }
            Self::Mezcla { alfa } if !alfa.is_finite() || !(0.0..=1.0).contains(alfa) => {
                Err(invalido("alfa de mezcla fuera de 0..=1"))
            }
            Self::Desplazar { dx, dy } if !dx.is_finite() || !dy.is_finite() => {
                Err(invalido("desplazamiento no finito"))
            }
            Self::Inpainting {
                paso, tolerancia, ..
            } if !paso.is_finite()
                || *paso <= 0.0
                || *paso > 0.25
                || !tolerancia.is_finite()
                || *tolerancia < 0.0 =>
            {
                Err(invalido(
                    "paso de difusión fuera de (0, 0.25] o tolerancia inválida",
                ))
            }
            Self::Tracking {
                umbral_confianza, ..
            } if !umbral_confianza.is_finite() || !(0.0..=1.0).contains(umbral_confianza) => {
                Err(invalido("umbral de confianza fuera de 0..=1"))
            }
            Self::Reluz { direccion, intensidad, ambiente }
                if direccion.iter().any(|v| !v.is_finite())
                    || direccion.iter().map(|v| v * v).sum::<f32>() <= 0.0
                    || !intensidad.is_finite() || !(0.0..=8.0).contains(intensidad)
                    || !ambiente.is_finite() || !(0.0..=2.0).contains(ambiente) =>
            {
                Err(invalido("reluz: dirección nula o intensidad/ambiente fuera de rango"))
            }
            Self::DesenfoqueProfundidad { foco, rango, radio }
                if !foco.is_finite() || !rango.is_finite() || *rango <= 0.0 || *radio > 64 =>
            {
                Err(invalido("DOF: foco/rango/radio fuera de rango declarado"))
            }
            _ => Ok(()),
        }
    }
}

/// Nodo del grafo: id único, operación y ids de nodos de entrada en
/// el orden de la firma.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodoVfx {
    pub id: String,
    pub operacion: OperacionVfx,
    pub entradas: Vec<String>,
}

/// Error/abstención nombrada del grafo, el tracking o el inpainting.
#[derive(Clone, Debug, PartialEq)]
pub enum ErrorVfx {
    NodoDuplicado {
        id: String,
    },
    EntradaDesconocida {
        nodo: String,
        entrada: String,
    },
    AridadIncorrecta {
        nodo: String,
        esperadas: usize,
        recibidas: usize,
    },
    TipoIncorrecto {
        nodo: String,
        entrada: String,
        esperado: TipoPuerto,
        recibido: TipoPuerto,
    },
    Ciclo {
        nodo: String,
    },
    ParametroInvalido {
        nodo: String,
        detalle: String,
    },
    EntradaExternaAusente {
        nombre: String,
    },
    TamanoIncompatible {
        nodo: String,
        detalle: String,
    },
    /// Plantilla sin varianza: correlación indefinida, no se inventa.
    PlantillaPlana,
    PlantillaFueraDePlano,
    /// Pico de correlación bajo el umbral declarado.
    ConfianzaInsuficiente {
        confianza: f32,
        umbral: f32,
    },
    /// Dos picos rivales casi iguales: desplazamiento ambiguo.
    TrackingAmbiguo {
        confianza: f32,
        rival: f32,
    },
    /// Correlación y flujo piramidal discrepan con confianza.
    DiscrepanciaFlujo {
        correlacion: (f32, f32),
        flujo: (f32, f32),
    },
    /// Toda la imagen enmascarada: no hay frontera conocida.
    MascaraTotal,
    SecuenciaVacia,
}

impl fmt::Display for ErrorVfx {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NodoDuplicado { id } => write!(f, "VFX: nodo duplicado «{id}»"),
            Self::EntradaDesconocida { nodo, entrada } => {
                write!(
                    f,
                    "VFX: nodo «{nodo}» depende de «{entrada}», que no existe"
                )
            }
            Self::AridadIncorrecta {
                nodo,
                esperadas,
                recibidas,
            } => {
                write!(
                    f,
                    "VFX: nodo «{nodo}» espera {esperadas} entradas, recibió {recibidas}"
                )
            }
            Self::TipoIncorrecto {
                nodo,
                entrada,
                esperado,
                recibido,
            } => write!(
                f,
                "VFX: nodo «{nodo}» entrada «{entrada}» es {recibido:?}, se esperaba {esperado:?}"
            ),
            Self::Ciclo { nodo } => write!(f, "VFX: ciclo de dependencias en «{nodo}»"),
            Self::ParametroInvalido { nodo, detalle } => {
                write!(f, "VFX: parámetros inválidos en «{nodo}»: {detalle}")
            }
            Self::EntradaExternaAusente { nombre } => {
                write!(f, "VFX: entrada externa «{nombre}» no suministrada")
            }
            Self::TamanoIncompatible { nodo, detalle } => {
                write!(f, "VFX: tamaños incompatibles en «{nodo}»: {detalle}")
            }
            Self::PlantillaPlana => write!(
                f,
                "tracking: plantilla sin varianza, correlación indefinida"
            ),
            Self::PlantillaFueraDePlano => write!(f, "tracking: plantilla fuera del plano"),
            Self::ConfianzaInsuficiente { confianza, umbral } => {
                write!(
                    f,
                    "tracking: confianza {confianza:.3} < umbral {umbral:.3}, abstención"
                )
            }
            Self::TrackingAmbiguo { confianza, rival } => {
                write!(
                    f,
                    "tracking ambiguo: pico {confianza:.3} con rival {rival:.3}, abstención"
                )
            }
            Self::DiscrepanciaFlujo { correlacion, flujo } => write!(
                f,
                "tracking: correlación {correlacion:?} y flujo piramidal {flujo:?} discrepan, abstención"
            ),
            Self::MascaraTotal => write!(f, "inpainting: máscara total, sin frontera conocida"),
            Self::SecuenciaVacia => write!(f, "tracking: secuencia de cuadros vacía"),
        }
    }
}

impl std::error::Error for ErrorVfx {}

/// Grafo nodal de VFX. Se valida completo (ids, aridad, tipos,
/// parámetros, aciclicidad) antes de ejecutar nada.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrafoVfx {
    pub nodos: Vec<NodoVfx>,
}

impl GrafoVfx {
    /// Orden topológico determinista (Kahn respetando el orden de
    /// declaración) tras validar ids/aridad/tipos/parámetros.
    pub fn validar(&self) -> Result<Vec<String>, ErrorVfx> {
        let mut por_id: HashMap<&str, &NodoVfx> = HashMap::new();
        for nodo in &self.nodos {
            if por_id.insert(nodo.id.as_str(), nodo).is_some() {
                return Err(ErrorVfx::NodoDuplicado {
                    id: nodo.id.clone(),
                });
            }
            nodo.operacion.validar_parametros(&nodo.id)?;
        }
        for nodo in &self.nodos {
            let (tipos, _) = nodo.operacion.firma();
            if nodo.entradas.len() != tipos.len() {
                return Err(ErrorVfx::AridadIncorrecta {
                    nodo: nodo.id.clone(),
                    esperadas: tipos.len(),
                    recibidas: nodo.entradas.len(),
                });
            }
            for (entrada, esperado) in nodo.entradas.iter().zip(&tipos) {
                let origen =
                    por_id
                        .get(entrada.as_str())
                        .ok_or_else(|| ErrorVfx::EntradaDesconocida {
                            nodo: nodo.id.clone(),
                            entrada: entrada.clone(),
                        })?;
                let recibido = origen.operacion.firma().1;
                if recibido != *esperado {
                    return Err(ErrorVfx::TipoIncorrecto {
                        nodo: nodo.id.clone(),
                        entrada: entrada.clone(),
                        esperado: *esperado,
                        recibido,
                    });
                }
            }
        }
        // Kahn determinista: en cada paso, el primer nodo declarado
        // cuyas dependencias ya están en el orden.
        let mut orden: Vec<String> = Vec::with_capacity(self.nodos.len());
        let mut hecho: HashMap<&str, bool> = HashMap::new();
        while orden.len() < self.nodos.len() {
            let siguiente = self.nodos.iter().find(|n| {
                !hecho.contains_key(n.id.as_str())
                    && n.entradas.iter().all(|e| hecho.contains_key(e.as_str()))
            });
            match siguiente {
                Some(nodo) => {
                    hecho.insert(nodo.id.as_str(), true);
                    orden.push(nodo.id.clone());
                }
                None => {
                    let bloqueado = self
                        .nodos
                        .iter()
                        .find(|n| !hecho.contains_key(n.id.as_str()))
                        .expect("queda al menos un nodo sin ordenar");
                    return Err(ErrorVfx::Ciclo {
                        nodo: bloqueado.id.clone(),
                    });
                }
            }
        }
        Ok(orden)
    }

    /// Sustituye la operación de un nodo y devuelve la anterior: la
    /// unidad de deshacer del diario. Restaurar la anterior reproduce
    /// la salida bit a bit porque toda operación es pura.
    pub fn reemplazar_operacion(
        &mut self,
        id: &str,
        nueva: OperacionVfx,
    ) -> Result<OperacionVfx, ErrorVfx> {
        nueva.validar_parametros(id)?;
        let nodo = self.nodos.iter_mut().find(|n| n.id == id).ok_or_else(|| {
            ErrorVfx::EntradaDesconocida {
                nodo: id.to_string(),
                entrada: id.to_string(),
            }
        })?;
        // La firma no puede cambiar en silencio: rompería el tipado.
        if nueva.firma() != nodo.operacion.firma() {
            return Err(ErrorVfx::ParametroInvalido {
                nodo: id.to_string(),
                detalle: "la nueva operación cambia la firma tipada del nodo".into(),
            });
        }
        Ok(std::mem::replace(&mut nodo.operacion, nueva))
    }

    /// Ejecuta el grafo validado y devuelve la salida de cada nodo en
    /// orden topológico. Las entradas externas se suministran por
    /// nombre y se comprueba su tipo declarado.
    pub fn ejecutar(
        &self,
        externas: &[(String, ValorVfx)],
    ) -> Result<Vec<(String, ValorVfx)>, ErrorVfx> {
        let orden = self.validar()?;
        let por_id: HashMap<&str, &NodoVfx> =
            self.nodos.iter().map(|n| (n.id.as_str(), n)).collect();
        let mut valores: HashMap<String, ValorVfx> = HashMap::new();
        let mut salida = Vec::with_capacity(orden.len());
        for id in &orden {
            let nodo = por_id[id.as_str()];
            let entradas: Vec<&ValorVfx> = nodo.entradas.iter().map(|e| &valores[e]).collect();
            let valor = ejecutar_nodo(nodo, &entradas, externas)?;
            valores.insert(id.clone(), valor.clone());
            salida.push((id.clone(), valor));
        }
        Ok(salida)
    }

    /// Forma journalable del grafo: `{"nodos":[...],"salida":"id"}`.
    /// Es la unidad que viaja en params del journal (puente y nativo
    /// SetParam) y se ejecuta en preview/export; sin salida imagen
    /// declarada no hay grafo que componer.
    pub fn a_json(&self, salida: &str) -> Result<serde_json::Value, String> {
        self.validar().map_err(|e| e.to_string())?;
        Ok(serde_json::json!({"nodos": self.nodos, "salida": salida}))
    }
    /// Parsea y valida completo (tipos/ciclo/parámetros + salida
    /// imagen existente): un grafo inválido nunca entra al journal
    /// como si compusiera.
    pub fn desde_json(v: &serde_json::Value) -> Result<(Self, String), String> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Forma { nodos: Vec<NodoVfx>, salida: String }
        let forma: Forma = serde_json::from_value(v.clone())
            .map_err(|e| format!("grafo VFX JSON inválido: {e}"))?;
        if forma.nodos.is_empty() || forma.nodos.len() > 256 {
            return Err("grafo VFX: nodos fuera de 1..=256".into());
        }
        let grafo = GrafoVfx { nodos: forma.nodos };
        grafo.validar().map_err(|e| e.to_string())?;
        let nodo = grafo.nodos.iter().find(|n| n.id == forma.salida)
            .ok_or_else(|| format!("grafo VFX: salida «{}» no existe", forma.salida))?;
        if nodo.operacion.firma().1 != TipoPuerto::Imagen {
            return Err(format!("grafo VFX: la salida «{}» no es imagen", forma.salida));
        }
        Ok((grafo, forma.salida))
    }
}

fn mismo_tamano(nodo: &str, a: &Plano, b: &Plano) -> Result<(), ErrorVfx> {
    if (a.ancho, a.alto) != (b.ancho, b.alto) {
        return Err(ErrorVfx::TamanoIncompatible {
            nodo: nodo.to_string(),
            detalle: format!("{}x{} contra {}x{}", a.ancho, a.alto, b.ancho, b.alto),
        });
    }
    Ok(())
}

fn ejecutar_nodo(
    nodo: &NodoVfx,
    entradas: &[&ValorVfx],
    externas: &[(String, ValorVfx)],
) -> Result<ValorVfx, ErrorVfx> {
    match &nodo.operacion {
        OperacionVfx::Entrada { nombre, tipo } => {
            let valor = externas
                .iter()
                .find(|(n, _)| n == nombre)
                .map(|(_, v)| v.clone())
                .ok_or_else(|| ErrorVfx::EntradaExternaAusente {
                    nombre: nombre.clone(),
                })?;
            if valor.tipo() != *tipo {
                return Err(ErrorVfx::TipoIncorrecto {
                    nodo: nodo.id.clone(),
                    entrada: nombre.clone(),
                    esperado: *tipo,
                    recibido: valor.tipo(),
                });
            }
            Ok(valor)
        }
        OperacionVfx::Constante { valor } => Ok(ValorVfx::Escalar(*valor)),
        OperacionVfx::MascaraRect { ancho, alto, rect } => {
            let mut datos = vec![0.0f32; ancho * alto];
            for y in rect.y..rect.y + rect.alto {
                for x in rect.x..rect.x + rect.ancho {
                    datos[y * ancho + x] = 1.0;
                }
            }
            Ok(ValorVfx::Mascara(Plano {
                ancho: *ancho,
                alto: *alto,
                datos,
            }))
        }
        OperacionVfx::Ganancia {
            ganancia,
            desplazamiento,
        } => {
            let p = entradas[0].imagen();
            if *ganancia == 1.0 && *desplazamiento == 0.0 {
                return Ok(ValorVfx::Imagen(p.clone())); // identidad exacta
            }
            Ok(ValorVfx::Imagen(Plano {
                ancho: p.ancho,
                alto: p.alto,
                datos: p
                    .datos
                    .iter()
                    .map(|v| v * ganancia + desplazamiento)
                    .collect(),
            }))
        }
        OperacionVfx::Mezcla { alfa } => {
            let (a, b) = (entradas[0].imagen(), entradas[1].imagen());
            mismo_tamano(&nodo.id, a, b)?;
            if *alfa == 0.0 {
                return Ok(ValorVfx::Imagen(a.clone()));
            }
            if *alfa == 1.0 {
                return Ok(ValorVfx::Imagen(b.clone()));
            }
            Ok(ValorVfx::Imagen(Plano {
                ancho: a.ancho,
                alto: a.alto,
                datos: a
                    .datos
                    .iter()
                    .zip(&b.datos)
                    .map(|(x, y)| x * (1.0 - alfa) + y * alfa)
                    .collect(),
            }))
        }
        OperacionVfx::Desenfoque { radio } => {
            let p = entradas[0].imagen();
            if *radio == 0 {
                return Ok(ValorVfx::Imagen(p.clone()));
            }
            let k = vec![1.0f32 / (2 * radio + 1) as f32; 2 * radio + 1];
            Ok(ValorVfx::Imagen(convolucion_separable(p, &k, &k)))
        }
        OperacionVfx::Desplazar { dx, dy } => {
            let p = entradas[0].imagen();
            if *dx == 0.0 && *dy == 0.0 {
                return Ok(ValorVfx::Imagen(p.clone()));
            }
            let mut datos = vec![0.0f32; p.ancho * p.alto];
            for y in 0..p.alto {
                for x in 0..p.ancho {
                    datos[y * p.ancho + x] = muestra_bicubica(p, x as f32 - dx, y as f32 - dy);
                }
            }
            Ok(ValorVfx::Imagen(Plano {
                ancho: p.ancho,
                alto: p.alto,
                datos,
            }))
        }
        OperacionVfx::Inpainting {
            iteraciones,
            paso,
            tolerancia,
        } => {
            let (imagen, mascara) = (entradas[0].imagen(), entradas[1].imagen());
            mismo_tamano(&nodo.id, imagen, mascara)?;
            let informe = inpainting_difusivo(imagen, mascara, *iteraciones, *paso, *tolerancia)?;
            Ok(ValorVfx::Imagen(informe.imagen))
        }
        OperacionVfx::Tracking {
            plantilla,
            radio_busqueda,
            umbral_confianza,
        } => {
            let (previo, actual) = (entradas[0].imagen(), entradas[1].imagen());
            mismo_tamano(&nodo.id, previo, actual)?;
            let punto = rastrear_plantilla(
                previo,
                actual,
                *plantilla,
                *radio_busqueda,
                *umbral_confianza,
            )?;
            Ok(ValorVfx::Trayectoria(vec![punto]))
        }
        OperacionVfx::Reluz { direccion, intensidad, ambiente } => {
            let imagen = entradas[0].imagen();
            let ValorVfx::Normal { ancho, alto, datos } = entradas[1] else {
                return Err(ErrorVfx::TipoIncorrecto {
                    nodo: nodo.id.clone(), entrada: nodo.entradas[1].clone(),
                    esperado: TipoPuerto::Normal, recibido: entradas[1].tipo(),
                });
            };
            if (*ancho, *alto) != (imagen.ancho, imagen.alto) || datos.len() != imagen.datos.len() {
                return Err(ErrorVfx::TamanoIncompatible {
                    nodo: nodo.id.clone(),
                    detalle: format!("normal {ancho}x{alto} contra imagen {}x{}",
                                      imagen.ancho, imagen.alto),
                });
            }
            let norma = direccion.iter().map(|v| v * v).sum::<f32>().sqrt();
            let luz = direccion.map(|v| v / norma);
            let datos = imagen.datos.iter().zip(datos).map(|(albedo, n)| {
                let nl = n.iter().map(|v| v * v).sum::<f32>().sqrt();
                let difusa = if nl > 1e-6 {
                    (n[0] / nl * luz[0] + n[1] / nl * luz[1] + n[2] / nl * luz[2]).max(0.0)
                } else { 0.0 };
                albedo * (ambiente + intensidad * difusa)
            }).collect();
            Ok(ValorVfx::Imagen(Plano { ancho: imagen.ancho, alto: imagen.alto, datos }))
        }
        OperacionVfx::DesenfoqueProfundidad { foco, rango, radio } => {
            let imagen = entradas[0].imagen();
            let ValorVfx::Profundidad(profundidad) = entradas[1] else {
                return Err(ErrorVfx::TipoIncorrecto {
                    nodo: nodo.id.clone(), entrada: nodo.entradas[1].clone(),
                    esperado: TipoPuerto::Profundidad, recibido: entradas[1].tipo(),
                });
            };
            mismo_tamano(&nodo.id, imagen, profundidad)?;
            if *radio == 0 {
                return Ok(ValorVfx::Imagen(imagen.clone()));
            }
            let k = vec![1.0f32 / (2 * radio + 1) as f32; 2 * radio + 1];
            let borrosa = convolucion_separable(imagen, &k, &k);
            let datos = imagen.datos.iter().zip(&borrosa.datos).zip(&profundidad.datos)
                .map(|((nitido, borroso), z)| {
                    // Profundidad no finita = sin medida: se conserva
                    // el píxel nítido, no se desenfoca a ciegas.
                    let a = if z.is_finite() {
                        ((z - foco).abs() / rango).clamp(0.0, 1.0)
                    } else { 0.0 };
                    nitido * (1.0 - a) + borroso * a
                }).collect();
            Ok(ValorVfx::Imagen(Plano { ancho: imagen.ancho, alto: imagen.alto, datos }))
        }
    }
}

// ------------------------------------------------------------ tracking

/// Correlación cruzada normalizada (NCC) de la plantilla de `previo`
/// en la posición `(x, y)` de `actual`. -1..=1; ventana plana en
/// `actual` ⇒ 0 declarado (sin correlación que medir).
fn ncc_en(
    previo: &Plano,
    actual: &Plano,
    plantilla: Rect,
    x: usize,
    y: usize,
    media_p: f64,
    norma_p: f64,
) -> f64 {
    let n = (plantilla.ancho * plantilla.alto) as f64;
    let mut suma_a = 0.0f64;
    for j in 0..plantilla.alto {
        for i in 0..plantilla.ancho {
            suma_a += f64::from(actual.en(x + i, y + j));
        }
    }
    let media_a = suma_a / n;
    let (mut numerador, mut norma_a) = (0.0f64, 0.0f64);
    for j in 0..plantilla.alto {
        for i in 0..plantilla.ancho {
            let dp = f64::from(previo.en(plantilla.x + i, plantilla.y + j)) - media_p;
            let da = f64::from(actual.en(x + i, y + j)) - media_a;
            numerador += dp * da;
            norma_a += da * da;
        }
    }
    if norma_a <= 0.0 {
        return 0.0;
    }
    numerador / (norma_p * norma_a.sqrt())
}

/// Refinamiento subpíxel parabólico 1D sobre el pico y sus vecinos.
fn refinamiento_parabolico(antes: f64, pico: f64, despues: f64) -> f64 {
    let denominador = antes - 2.0 * pico + despues;
    if denominador >= 0.0 {
        return 0.0;
    }
    (0.5 * (antes - despues) / denominador).clamp(-0.5, 0.5)
}

/// Rastrea la plantilla de `previo` en `actual` por NCC exhaustiva en
/// ±`radio_busqueda` px, con refinamiento subpíxel parabólico.
/// Abstención nombrada si la plantilla es plana, si el pico no llega
/// al umbral, o si un rival fuera de la vecindad 3×3 del pico queda
/// a menos de 0.02 de correlación (ambiguo: textura repetida).
pub fn rastrear_plantilla(
    previo: &Plano,
    actual: &Plano,
    plantilla: Rect,
    radio_busqueda: usize,
    umbral_confianza: f32,
) -> Result<PuntoTrack, ErrorVfx> {
    if (previo.ancho, previo.alto) != (actual.ancho, actual.alto) || !plantilla.dentro_de(previo) {
        return Err(ErrorVfx::PlantillaFueraDePlano);
    }
    let n = (plantilla.ancho * plantilla.alto) as f64;
    let media_p: f64 = (0..plantilla.alto)
        .flat_map(|j| (0..plantilla.ancho).map(move |i| (i, j)))
        .map(|(i, j)| f64::from(previo.en(plantilla.x + i, plantilla.y + j)))
        .sum::<f64>()
        / n;
    let norma_p: f64 = (0..plantilla.alto)
        .flat_map(|j| (0..plantilla.ancho).map(move |i| (i, j)))
        .map(|(i, j)| (f64::from(previo.en(plantilla.x + i, plantilla.y + j)) - media_p).powi(2))
        .sum::<f64>()
        .sqrt();
    if norma_p <= 1e-12 {
        return Err(ErrorVfx::PlantillaPlana);
    }
    let x_min = plantilla.x.saturating_sub(radio_busqueda);
    let y_min = plantilla.y.saturating_sub(radio_busqueda);
    let x_max = (plantilla.x + radio_busqueda).min(actual.ancho - plantilla.ancho);
    let y_max = (plantilla.y + radio_busqueda).min(actual.alto - plantilla.alto);
    // Superficie NCC completa: determinista, y permite rival y subpíxel.
    let (sw, sh) = (x_max - x_min + 1, y_max - y_min + 1);
    let mut superficie = vec![0.0f64; sw * sh];
    for y in y_min..=y_max {
        for x in x_min..=x_max {
            superficie[(y - y_min) * sw + (x - x_min)] =
                ncc_en(previo, actual, plantilla, x, y, media_p, norma_p);
        }
    }
    let (pico_idx, &pico) = superficie
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .expect("superficie no vacía: la plantilla cabe");
    let (px, py) = (x_min + pico_idx % sw, y_min + pico_idx / sw);
    let rival = superficie
        .iter()
        .enumerate()
        .filter(|(idx, _)| {
            let (x, y) = (x_min + idx % sw, y_min + idx / sw);
            (x as i64 - px as i64).abs() > 1 || (y as i64 - py as i64).abs() > 1
        })
        .map(|(_, v)| *v)
        .fold(f64::NEG_INFINITY, f64::max);
    let confianza = pico as f32;
    if confianza < umbral_confianza {
        return Err(ErrorVfx::ConfianzaInsuficiente {
            confianza,
            umbral: umbral_confianza,
        });
    }
    if rival > pico - 0.02 {
        return Err(ErrorVfx::TrackingAmbiguo {
            confianza,
            rival: rival as f32,
        });
    }
    let en = |x: i64, y: i64| -> f64 {
        if x < x_min as i64 || x > x_max as i64 || y < y_min as i64 || y > y_max as i64 {
            pico // borde de búsqueda: sin vecino, sin refinamiento
        } else {
            superficie[(y as usize - y_min) * sw + (x as usize - x_min)]
        }
    };
    let sub_x = refinamiento_parabolico(
        en(px as i64 - 1, py as i64),
        pico,
        en(px as i64 + 1, py as i64),
    );
    let sub_y = refinamiento_parabolico(
        en(px as i64, py as i64 - 1),
        pico,
        en(px as i64, py as i64 + 1),
    );
    Ok(PuntoTrack {
        dx: (px as f64 - plantilla.x as f64 + sub_x) as f32,
        dy: (py as f64 - plantilla.y as f64 + sub_y) as f32,
        confianza,
        margen: (pico - rival.max(-1.0)) as f32,
    })
}

/// Mediana del flujo piramidal dentro de la plantilla y confianza
/// media: el consenso independiente que reusa [`crate::flujo`].
pub fn consenso_flujo(previo: &Plano, actual: &Plano, plantilla: Rect) -> Option<(f32, f32, f32)> {
    if (previo.ancho, previo.alto) != (actual.ancho, actual.alto) || !plantilla.dentro_de(previo) {
        return None;
    }
    let flujo = flujo_piramidal(previo, actual, 4, 3, 3);
    let (mut dxs, mut dys, mut confianzas) = (Vec::new(), Vec::new(), Vec::new());
    for y in plantilla.y..plantilla.y + plantilla.alto {
        for x in plantilla.x..plantilla.x + plantilla.ancho {
            let v = flujo[y * previo.ancho + x];
            dxs.push(v.dx);
            dys.push(v.dy);
            confianzas.push(v.confianza);
        }
    }
    let mediana = |v: &mut Vec<f32>| {
        v.sort_by(f32::total_cmp);
        v[v.len() / 2]
    };
    let confianza_media = confianzas.iter().sum::<f32>() / confianzas.len() as f32;
    Some((mediana(&mut dxs), mediana(&mut dys), confianza_media))
}

/// Tracking con consenso: correlación NCC + flujo piramidal. Si el
/// flujo tiene confianza media ≥ 0.2 y discrepa del pico NCC en más
/// de 2 px, abstención nombrada en vez de elegir en silencio.
pub fn rastrear_con_consenso(
    previo: &Plano,
    actual: &Plano,
    plantilla: Rect,
    radio_busqueda: usize,
    umbral_confianza: f32,
) -> Result<PuntoTrack, ErrorVfx> {
    let punto = rastrear_plantilla(previo, actual, plantilla, radio_busqueda, umbral_confianza)?;
    if let Some((fdx, fdy, confianza_flujo)) = consenso_flujo(previo, actual, plantilla) {
        let discrepancia = ((punto.dx - fdx).powi(2) + (punto.dy - fdy).powi(2)).sqrt();
        if confianza_flujo >= 0.2 && discrepancia > 2.0 {
            return Err(ErrorVfx::DiscrepanciaFlujo {
                correlacion: (punto.dx, punto.dy),
                flujo: (fdx, fdy),
            });
        }
    }
    Ok(punto)
}

/// Rastrea la plantilla cuadro a cuadro: la plantilla se desplaza con
/// el redondeo del desplazamiento medido y la trayectoria acumula el
/// desplazamiento subpíxel desde el inicio. Si un cuadro se abstiene,
/// se propaga la abstención (la trayectoria parcial no se disfraza
/// de completa).
pub fn rastrear_secuencia(
    cuadros: &[Plano],
    plantilla_inicial: Rect,
    radio_busqueda: usize,
    umbral_confianza: f32,
) -> Result<Vec<PuntoTrack>, ErrorVfx> {
    if cuadros.is_empty() {
        return Err(ErrorVfx::SecuenciaVacia);
    }
    let mut trayectoria = vec![PuntoTrack {
        dx: 0.0,
        dy: 0.0,
        confianza: 1.0,
        margen: 1.0,
    }];
    let mut plantilla = plantilla_inicial;
    let (mut acumulado_x, mut acumulado_y) = (0.0f32, 0.0f32);
    for par in cuadros.windows(2) {
        let paso = rastrear_plantilla(
            &par[0],
            &par[1],
            plantilla,
            radio_busqueda,
            umbral_confianza,
        )?;
        acumulado_x += paso.dx;
        acumulado_y += paso.dy;
        trayectoria.push(PuntoTrack {
            dx: acumulado_x,
            dy: acumulado_y,
            confianza: paso.confianza,
            margen: paso.margen,
        });
        plantilla.x = (plantilla.x as i64 + paso.dx.round() as i64).max(0) as usize;
        plantilla.y = (plantilla.y as i64 + paso.dy.round() as i64).max(0) as usize;
        if !plantilla.dentro_de(&par[1]) {
            return Err(ErrorVfx::PlantillaFueraDePlano);
        }
    }
    Ok(trayectoria)
}

// ------------------------------------------------------------ inpainting

/// Informe del inpainting difusivo.
#[derive(Clone, Debug, PartialEq)]
pub struct InformeInpainting {
    pub imagen: Plano,
    pub pixeles_rellenados: usize,
    pub iteraciones_realizadas: usize,
    /// Mayor cambio absoluto en la última iteración.
    pub delta_max_final: f32,
    /// `delta_max_final <= tolerancia` antes de agotar iteraciones.
    pub convergio: bool,
}

/// Inpainting difusivo armónico (Jacobi): los píxeles con máscara
/// mayor que 0.5 se rellenan difundiendo desde la frontera conocida
/// (Dirichlet: los conocidos no se tocan, bit a bit). Bordes del
/// plano por Neumann (solo vecinos existentes: nada se inventa
/// fuera). Inicialización determinista: media de los conocidos.
/// `paso` ∈ (0, 0.25] es la condición de estabilidad declarada del
/// esquema explícito 2D; fuera de ahí, error nombrado vía grafo o
/// abstención aquí devolviendo el mismo error de parámetro.
pub fn inpainting_difusivo(
    imagen: &Plano,
    mascara: &Plano,
    iteraciones: usize,
    paso: f32,
    tolerancia: f32,
) -> Result<InformeInpainting, ErrorVfx> {
    if (imagen.ancho, imagen.alto) != (mascara.ancho, mascara.alto) {
        return Err(ErrorVfx::TamanoIncompatible {
            nodo: "inpainting".into(),
            detalle: format!(
                "imagen {}x{} contra máscara {}x{}",
                imagen.ancho, imagen.alto, mascara.ancho, mascara.alto
            ),
        });
    }
    if !paso.is_finite()
        || paso <= 0.0
        || paso > 0.25
        || !tolerancia.is_finite()
        || tolerancia < 0.0
    {
        return Err(ErrorVfx::ParametroInvalido {
            nodo: "inpainting".into(),
            detalle: "paso fuera de (0, 0.25] o tolerancia inválida".into(),
        });
    }
    let rellenar: Vec<bool> = mascara.datos.iter().map(|v| *v > 0.5).collect();
    let pixeles_rellenados = rellenar.iter().filter(|r| **r).count();
    if pixeles_rellenados == 0 {
        // Identidad exacta declarada.
        return Ok(InformeInpainting {
            imagen: imagen.clone(),
            pixeles_rellenados: 0,
            iteraciones_realizadas: 0,
            delta_max_final: 0.0,
            convergio: true,
        });
    }
    if pixeles_rellenados == imagen.datos.len() {
        return Err(ErrorVfx::MascaraTotal);
    }
    let (suma_conocidos, n_conocidos) = imagen
        .datos
        .iter()
        .zip(&rellenar)
        .filter(|(_, r)| !**r)
        .fold((0.0f64, 0usize), |(s, n), (v, _)| {
            (s + f64::from(*v), n + 1)
        });
    let media_conocidos = (suma_conocidos / n_conocidos as f64) as f32;
    let mut actual = imagen.clone();
    for (v, r) in actual.datos.iter_mut().zip(&rellenar) {
        if *r {
            *v = media_conocidos;
        }
    }
    let (w, h) = (imagen.ancho, imagen.alto);
    let mut delta_max_final = f32::INFINITY;
    let mut realizadas = 0usize;
    for _ in 0..iteraciones {
        // Jacobi: se lee `actual` y se escribe `siguiente`; el orden
        // de recorrido no afecta al resultado (determinista).
        let mut siguiente = actual.clone();
        delta_max_final = 0.0;
        for y in 0..h {
            for x in 0..w {
                let idx = y * w + x;
                if !rellenar[idx] {
                    continue;
                }
                let mut suma = 0.0f32;
                let mut vecinos = 0usize;
                if x > 0 {
                    suma += actual.en(x - 1, y);
                    vecinos += 1;
                }
                if x + 1 < w {
                    suma += actual.en(x + 1, y);
                    vecinos += 1;
                }
                if y > 0 {
                    suma += actual.en(x, y - 1);
                    vecinos += 1;
                }
                if y + 1 < h {
                    suma += actual.en(x, y + 1);
                    vecinos += 1;
                }
                // Laplaciano discreto con paso: v += paso·(media_vecinos·4 − 4v)
                // reescalado a los vecinos existentes en el borde.
                let media_vecinos = suma / vecinos as f32;
                let nuevo = actual.datos[idx] + paso * 4.0 * (media_vecinos - actual.datos[idx]);
                delta_max_final = delta_max_final.max((nuevo - actual.datos[idx]).abs());
                siguiente.datos[idx] = nuevo;
            }
        }
        actual = siguiente;
        realizadas += 1;
        if delta_max_final <= tolerancia {
            break;
        }
    }
    Ok(InformeInpainting {
        imagen: actual,
        pixeles_rellenados,
        iteraciones_realizadas: realizadas,
        delta_max_final: if realizadas == 0 {
            0.0
        } else {
            delta_max_final
        },
        convergio: realizadas > 0 && delta_max_final <= tolerancia,
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn textura(w: usize, h: usize) -> Plano {
        let mut datos = vec![0.0f32; w * h];
        for y in 0..h {
            for x in 0..w {
                let (x, y) = (x as f32, y as f32);
                datos[y as usize * w + x as usize] = 0.5
                    + 0.22 * (x * 0.045 + 1.7).sin() * (y * 0.038 + 0.4).cos()
                    + 0.16 * (x * 0.11).sin() * (y * 0.09 + 2.0).cos()
                    + 0.10 * ((x + y) * 0.21).sin()
                    + 0.06 * (x * 0.37).sin() * (y * 0.29).cos();
            }
        }
        Plano {
            ancho: w,
            alto: h,
            datos,
        }
    }

    fn desplazada(p: &Plano, dx: i64, dy: i64) -> Plano {
        // Desplazamiento entero exacto con clamp de bordes.
        let mut datos = vec![0.0f32; p.ancho * p.alto];
        for y in 0..p.alto {
            for x in 0..p.ancho {
                let sx = (x as i64 - dx).clamp(0, p.ancho as i64 - 1) as usize;
                let sy = (y as i64 - dy).clamp(0, p.alto as i64 - 1) as usize;
                datos[y * p.ancho + x] = p.en(sx, sy);
            }
        }
        Plano {
            ancho: p.ancho,
            alto: p.alto,
            datos,
        }
    }

    #[test]
    fn tracking_recupera_desplazamiento_con_confianza() {
        let previo = textura(96, 80);
        let actual = desplazada(&previo, 5, -3);
        let plantilla = Rect {
            x: 30,
            y: 30,
            ancho: 24,
            alto: 20,
        };
        let punto = rastrear_plantilla(&previo, &actual, plantilla, 10, 0.8).unwrap();
        println!(
            "tracking: dx {:.2} dy {:.2} confianza {:.4} margen {:.4}",
            punto.dx, punto.dy, punto.confianza, punto.margen
        );
        assert!((punto.dx - 5.0).abs() < 0.5);
        assert!((punto.dy + 3.0).abs() < 0.5);
        assert!(punto.confianza > 0.99);
        assert!(punto.margen > 0.02);
        // Consenso con flujo piramidal: no debe abstenerse aquí.
        let con = rastrear_con_consenso(&previo, &actual, plantilla, 10, 0.8).unwrap();
        assert!((con.dx - 5.0).abs() < 0.5);
        let (fdx, fdy, cf) = consenso_flujo(&previo, &actual, plantilla).unwrap();
        println!("flujo mediano: ({fdx:.2},{fdy:.2}) confianza media {cf:.3}");
    }

    #[test]
    fn tracking_abstiene_en_plana_y_en_sin_correlacion() {
        let plana = Plano::ceros(64, 64);
        let plantilla = Rect {
            x: 10,
            y: 10,
            ancho: 16,
            alto: 16,
        };
        assert_eq!(
            rastrear_plantilla(&plana, &plana, plantilla, 8, 0.5).unwrap_err(),
            ErrorVfx::PlantillaPlana
        );
        // Actual sin relación con la plantilla: confianza insuficiente.
        let previo = textura(96, 80);
        let mut ajena = textura(96, 80);
        for (i, v) in ajena.datos.iter_mut().enumerate() {
            *v = ((i * 2654435761usize) % 1000) as f32 / 1000.0;
        }
        let err = rastrear_plantilla(
            &previo,
            &ajena,
            Rect {
                x: 30,
                y: 30,
                ancho: 24,
                alto: 20,
            },
            10,
            0.9,
        )
        .unwrap_err();
        assert!(
            matches!(err, ErrorVfx::ConfianzaInsuficiente { .. }),
            "{err}"
        );
        // Plantilla fuera de plano.
        assert_eq!(
            rastrear_plantilla(
                &previo,
                &previo,
                Rect {
                    x: 90,
                    y: 0,
                    ancho: 24,
                    alto: 20
                },
                4,
                0.5
            )
            .unwrap_err(),
            ErrorVfx::PlantillaFueraDePlano
        );
    }

    #[test]
    fn secuencia_acumula_trayectoria() {
        let base = textura(128, 96);
        let cuadros: Vec<Plano> = (0..5).map(|i| desplazada(&base, i * 3, -i)).collect();
        let trayectoria = rastrear_secuencia(
            &cuadros,
            Rect {
                x: 40,
                y: 40,
                ancho: 24,
                alto: 20,
            },
            8,
            0.8,
        )
        .unwrap();
        assert_eq!(trayectoria.len(), 5);
        let ultimo = trayectoria.last().unwrap();
        println!("trayectoria final: ({:.2},{:.2})", ultimo.dx, ultimo.dy);
        assert!((ultimo.dx - 12.0).abs() < 1.0);
        assert!((ultimo.dy + 4.0).abs() < 1.0);
        assert_eq!(rastrea_vacia(), ErrorVfx::SecuenciaVacia);
    }

    fn rastrea_vacia() -> ErrorVfx {
        rastrear_secuencia(
            &[],
            Rect {
                x: 0,
                y: 0,
                ancho: 4,
                alto: 4,
            },
            2,
            0.5,
        )
        .unwrap_err()
    }

    #[test]
    fn inpainting_constante_y_gradiente_con_bordes_intactos() {
        // Constante con agujero: relleno constante, conocidos intactos.
        let imagen = Plano {
            ancho: 32,
            alto: 32,
            datos: vec![0.7; 32 * 32],
        };
        let mut mascara = Plano::ceros(32, 32);
        for y in 10..22 {
            for x in 10..22 {
                mascara.datos[y * 32 + x] = 1.0;
            }
        }
        let informe = inpainting_difusivo(&imagen, &mascara, 200, 0.25, 1e-7).unwrap();
        assert_eq!(informe.pixeles_rellenados, 144);
        assert!(informe.imagen.datos.iter().all(|v| (v - 0.7).abs() < 1e-6));
        // Gradiente lineal: la solución armónica discreta lo reproduce.
        let mut grad = Plano::ceros(48, 32);
        for y in 0..32 {
            for x in 0..48 {
                grad.datos[y * 48 + x] = x as f32 / 47.0;
            }
        }
        let mut mascara_g = Plano::ceros(48, 32);
        for y in 8..24 {
            for x in 18..32 {
                mascara_g.datos[y * 48 + x] = 1.0;
            }
        }
        let informe_g = inpainting_difusivo(&grad, &mascara_g, 4000, 0.25, 1e-8).unwrap();
        let mut error_max = 0.0f32;
        for (i, (a, b)) in informe_g.imagen.datos.iter().zip(&grad.datos).enumerate() {
            if mascara_g.datos[i] > 0.5 {
                error_max = error_max.max((a - b).abs());
            } else {
                assert_eq!(a.to_bits(), b.to_bits(), "conocido alterado en {i}");
            }
        }
        println!(
            "inpainting gradiente: error max {error_max:.6}, iteraciones {}, delta {:.2e}, convergió {}",
            informe_g.iteraciones_realizadas, informe_g.delta_max_final, informe_g.convergio
        );
        assert!(error_max < 0.01);
        // Máscara vacía: identidad bit a bit. Total: abstención.
        let vacia = inpainting_difusivo(&grad, &Plano::ceros(48, 32), 10, 0.25, 0.0).unwrap();
        assert_eq!(vacia.imagen, grad);
        assert_eq!(vacia.pixeles_rellenados, 0);
        let total = Plano {
            ancho: 48,
            alto: 32,
            datos: vec![1.0; 48 * 32],
        };
        assert_eq!(
            inpainting_difusivo(&grad, &total, 10, 0.25, 0.0).unwrap_err(),
            ErrorVfx::MascaraTotal
        );
        // Paso inestable: error nombrado, no explosión silenciosa.
        assert!(matches!(
            inpainting_difusivo(&grad, &mascara_g, 10, 0.5, 0.0).unwrap_err(),
            ErrorVfx::ParametroInvalido { .. }
        ));
    }

    fn grafo_demo() -> GrafoVfx {
        GrafoVfx {
            nodos: vec![
                NodoVfx {
                    id: "fuente".into(),
                    operacion: OperacionVfx::Entrada {
                        nombre: "plano".into(),
                        tipo: TipoPuerto::Imagen,
                    },
                    entradas: vec![],
                },
                NodoVfx {
                    id: "mascara".into(),
                    operacion: OperacionVfx::MascaraRect {
                        ancho: 64,
                        alto: 48,
                        rect: Rect {
                            x: 20,
                            y: 14,
                            ancho: 20,
                            alto: 16,
                        },
                    },
                    entradas: vec![],
                },
                NodoVfx {
                    id: "relleno".into(),
                    operacion: OperacionVfx::Inpainting {
                        iteraciones: 300,
                        paso: 0.25,
                        tolerancia: 1e-6,
                    },
                    entradas: vec!["fuente".into(), "mascara".into()],
                },
                NodoVfx {
                    id: "suave".into(),
                    operacion: OperacionVfx::Desenfoque { radio: 1 },
                    entradas: vec!["relleno".into()],
                },
                NodoVfx {
                    id: "salida".into(),
                    operacion: OperacionVfx::Mezcla { alfa: 0.5 },
                    entradas: vec!["fuente".into(), "suave".into()],
                },
            ],
        }
    }

    #[test]
    fn grafo_tipado_ejecuta_y_es_reversible_por_parametros() {
        let plano = textura(64, 48);
        let externas = vec![("plano".to_string(), ValorVfx::Imagen(plano.clone()))];
        let mut grafo = grafo_demo();
        let orden = grafo.validar().unwrap();
        assert_eq!(orden.last().unwrap(), "salida");
        let salida_a = grafo.ejecutar(&externas).unwrap();
        // Determinismo: misma ejecución, mismos bits.
        assert_eq!(salida_a, grafo.ejecutar(&externas).unwrap());
        // Cambiar un parámetro cambia la salida; restaurar la
        // operación anterior la reproduce bit a bit (deshacer).
        let anterior = grafo
            .reemplazar_operacion("salida", OperacionVfx::Mezcla { alfa: 0.25 })
            .unwrap();
        let salida_b = grafo.ejecutar(&externas).unwrap();
        assert_ne!(salida_a.last().unwrap().1, salida_b.last().unwrap().1);
        grafo.reemplazar_operacion("salida", anterior).unwrap();
        assert_eq!(salida_a, grafo.ejecutar(&externas).unwrap());
        // Alfa 0 = identidad exacta de la primera entrada.
        grafo
            .reemplazar_operacion("salida", OperacionVfx::Mezcla { alfa: 0.0 })
            .unwrap();
        let salida_id = grafo.ejecutar(&externas).unwrap();
        assert_eq!(salida_id.last().unwrap().1, ValorVfx::Imagen(plano));
        // Cambiar la firma en silencio está prohibido.
        assert!(
            grafo
                .reemplazar_operacion("salida", OperacionVfx::Constante { valor: 1.0 })
                .is_err()
        );
    }

    #[test]
    fn grafo_rechaza_ciclo_tipos_y_duplicados_nombrando() {
        let ciclo = GrafoVfx {
            nodos: vec![
                NodoVfx {
                    id: "a".into(),
                    operacion: OperacionVfx::Ganancia {
                        ganancia: 1.0,
                        desplazamiento: 0.0,
                    },
                    entradas: vec!["b".into()],
                },
                NodoVfx {
                    id: "b".into(),
                    operacion: OperacionVfx::Ganancia {
                        ganancia: 1.0,
                        desplazamiento: 0.0,
                    },
                    entradas: vec!["a".into()],
                },
            ],
        };
        assert!(matches!(
            ciclo.validar().unwrap_err(),
            ErrorVfx::Ciclo { .. }
        ));
        // Máscara donde va imagen: tipo incorrecto nombrado.
        let tipos = GrafoVfx {
            nodos: vec![
                NodoVfx {
                    id: "m".into(),
                    operacion: OperacionVfx::MascaraRect {
                        ancho: 8,
                        alto: 8,
                        rect: Rect {
                            x: 0,
                            y: 0,
                            ancho: 2,
                            alto: 2,
                        },
                    },
                    entradas: vec![],
                },
                NodoVfx {
                    id: "g".into(),
                    operacion: OperacionVfx::Ganancia {
                        ganancia: 2.0,
                        desplazamiento: 0.0,
                    },
                    entradas: vec!["m".into()],
                },
            ],
        };
        match tipos.validar().unwrap_err() {
            ErrorVfx::TipoIncorrecto {
                esperado, recibido, ..
            } => {
                assert_eq!(esperado, TipoPuerto::Imagen);
                assert_eq!(recibido, TipoPuerto::Mascara);
            }
            otro => panic!("error inesperado: {otro}"),
        }
        let duplicado = GrafoVfx {
            nodos: vec![
                NodoVfx {
                    id: "x".into(),
                    operacion: OperacionVfx::Constante { valor: 1.0 },
                    entradas: vec![],
                },
                NodoVfx {
                    id: "x".into(),
                    operacion: OperacionVfx::Constante { valor: 2.0 },
                    entradas: vec![],
                },
            ],
        };
        assert_eq!(
            duplicado.validar().unwrap_err(),
            ErrorVfx::NodoDuplicado { id: "x".into() }
        );
        // Entrada externa ausente al ejecutar.
        let grafo = grafo_demo();
        assert!(matches!(
            grafo.ejecutar(&[]).unwrap_err(),
            ErrorVfx::EntradaExternaAusente { .. }
        ));
    }

    #[test]
    fn nodo_tracking_en_grafo() {
        let previo = textura(96, 80);
        let actual = desplazada(&previo, 4, 2);
        let grafo = GrafoVfx {
            nodos: vec![
                NodoVfx {
                    id: "prev".into(),
                    operacion: OperacionVfx::Entrada {
                        nombre: "prev".into(),
                        tipo: TipoPuerto::Imagen,
                    },
                    entradas: vec![],
                },
                NodoVfx {
                    id: "act".into(),
                    operacion: OperacionVfx::Entrada {
                        nombre: "act".into(),
                        tipo: TipoPuerto::Imagen,
                    },
                    entradas: vec![],
                },
                NodoVfx {
                    id: "track".into(),
                    operacion: OperacionVfx::Tracking {
                        plantilla: Rect {
                            x: 30,
                            y: 30,
                            ancho: 24,
                            alto: 20,
                        },
                        radio_busqueda: 10,
                        umbral_confianza: 0.8,
                    },
                    entradas: vec!["prev".into(), "act".into()],
                },
            ],
        };
        let salida = grafo
            .ejecutar(&[
                ("prev".to_string(), ValorVfx::Imagen(previo)),
                ("act".to_string(), ValorVfx::Imagen(actual)),
            ])
            .unwrap();
        match &salida.last().unwrap().1 {
            ValorVfx::Trayectoria(puntos) => {
                assert_eq!(puntos.len(), 1);
                assert!((puntos[0].dx - 4.0).abs() < 0.5);
                assert!((puntos[0].dy - 2.0).abs() < 0.5);
            }
            otro => panic!("salida inesperada: {otro:?}"),
        }
    }

    #[test]
    fn reluz_y_dof_con_puertos_tipados() {
        // Albedo 0.5; mitad izquierda normal hacia la luz (+z),
        // mitad derecha normal opuesta: salida 0.5*(0.1+1)=0.55 y
        // 0.5*0.1=0.05 exactos.
        let imagen = Plano { ancho: 4, alto: 1, datos: vec![0.5; 4] };
        let normales = ValorVfx::Normal { ancho: 4, alto: 1,
            datos: vec![[0., 0., 1.], [0., 0., 1.], [0., 0., -1.], [0., 0., 0.]] };
        let grafo = GrafoVfx { nodos: vec![
            NodoVfx { id: "img".into(), entradas: vec![],
                operacion: OperacionVfx::Entrada { nombre: "img".into(), tipo: TipoPuerto::Imagen } },
            NodoVfx { id: "nrm".into(), entradas: vec![],
                operacion: OperacionVfx::Entrada { nombre: "nrm".into(), tipo: TipoPuerto::Normal } },
            NodoVfx { id: "luz".into(), entradas: vec!["img".into(), "nrm".into()],
                operacion: OperacionVfx::Reluz { direccion: [0., 0., 2.],
                    intensidad: 1.0, ambiente: 0.1 } },
        ]};
        let salida = grafo.ejecutar(&[("img".into(), ValorVfx::Imagen(imagen.clone())),
                                      ("nrm".into(), normales)]).unwrap();
        let ValorVfx::Imagen(p) = &salida.last().unwrap().1 else { panic!("imagen") };
        assert!((p.datos[0] - 0.55).abs() < 1e-6 && (p.datos[2] - 0.05).abs() < 1e-6
                && (p.datos[3] - 0.05).abs() < 1e-6, "{:?}", p.datos);
        // Conectar una máscara donde va la normal: error de tipos.
        let mut malo = grafo.clone();
        malo.nodos[1].operacion = OperacionVfx::Entrada {
            nombre: "nrm".into(), tipo: TipoPuerto::Mascara };
        assert!(matches!(malo.validar(), Err(ErrorVfx::TipoIncorrecto { .. })));
        // DOF: impulso en el centro; en foco queda nítido, lejos se
        // reparte al desenfoque (pico menor, vecinos mayores).
        let mut datos = vec![0.0f32; 25]; datos[12] = 1.0;
        let impulso = Plano { ancho: 5, alto: 5, datos };
        let dof = |z: f32| {
            let g = GrafoVfx { nodos: vec![
                NodoVfx { id: "img".into(), entradas: vec![],
                    operacion: OperacionVfx::Entrada { nombre: "img".into(), tipo: TipoPuerto::Imagen } },
                NodoVfx { id: "z".into(), entradas: vec![],
                    operacion: OperacionVfx::Entrada { nombre: "z".into(), tipo: TipoPuerto::Profundidad } },
                NodoVfx { id: "dof".into(), entradas: vec!["img".into(), "z".into()],
                    operacion: OperacionVfx::DesenfoqueProfundidad {
                        foco: 2.0, rango: 1.0, radio: 1 } },
            ]};
            let prof = Plano { ancho: 5, alto: 5, datos: vec![z; 25] };
            let s = g.ejecutar(&[("img".into(), ValorVfx::Imagen(impulso.clone())),
                                 ("z".into(), ValorVfx::Profundidad(prof))]).unwrap();
            let ValorVfx::Imagen(p) = &s.last().unwrap().1 else { panic!("imagen") };
            p.datos.clone()
        };
        assert_eq!(dof(2.0)[12], 1.0, "en foco: nítido exacto");
        let lejos = dof(5.0);
        assert!(lejos[12] < 0.2 && lejos[11] > 0.05, "lejos: {lejos:?}");
        // Profundidad sin medida (NaN): nítido, no desenfoque a ciegas.
        assert_eq!(dof(f32::NAN)[12], 1.0);
    }

    #[test]
    fn grafo_json_ida_y_vuelta_journalable() {
        // Forma journalada exacta de vfx|proyecto|grafo.
        let json = serde_json::json!({
            "nodos": [
                {"id": "in", "operacion": {"op": "entrada", "nombre": "imagen", "tipo": "imagen"}, "entradas": []},
                {"id": "g", "operacion": {"op": "ganancia", "ganancia": 0.5, "desplazamiento": 0.1}, "entradas": ["in"]}
            ],
            "salida": "g"
        });
        let (grafo, salida) = GrafoVfx::desde_json(&json).unwrap();
        assert_eq!(salida, "g");
        let vuelta = grafo.a_json(&salida).unwrap();
        let (grafo2, salida2) = GrafoVfx::desde_json(&vuelta).unwrap();
        assert_eq!(salida2, "g");
        assert_eq!(grafo2.nodos.len(), 2);
        // Ejecuta igual tras la ida y vuelta.
        let plano = Plano { ancho: 2, alto: 1, datos: vec![0.4, 0.8] };
        let r = grafo2.ejecutar(&[("imagen".into(), ValorVfx::Imagen(plano))]).unwrap();
        let ValorVfx::Imagen(p) = &r.last().unwrap().1 else { panic!("imagen") };
        assert!((p.datos[0] - 0.3).abs() < 1e-6 && (p.datos[1] - 0.5).abs() < 1e-6, "{:?}", p.datos);
        // Salida no-imagen, nodo desconocido y campo extra rechazan.
        let mala = serde_json::json!({"nodos": [
            {"id": "c", "operacion": {"op": "constante", "valor": 1.0}, "entradas": []}
        ], "salida": "c"});
        assert!(GrafoVfx::desde_json(&mala).unwrap_err().contains("no es imagen"));
        let extra = serde_json::json!({"nodos": [], "salida": "x", "sorpresa": 1});
        assert!(GrafoVfx::desde_json(&extra).is_err());
    }
}

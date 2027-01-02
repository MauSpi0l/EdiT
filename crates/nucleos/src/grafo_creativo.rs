//! Grafo creativo multidimensional: acoplamiento determinista entre
//! dominios de EdiT que hasta ahora solo se tocaban por pares sueltos
//! (el video→música y sonido→montaje de `douno-gen-audio::grafo`, las
//! expresiones de propiedades de Motion, el DAG incremental de
//! [`crate::dag`]). Aquí una señal de cualquier dominio puede dirigir
//! parámetros de otro con una curva y una ganancia declaradas, y las
//! cadenas se componen: montaje → intensidad musical → partículas.
//!
//! Familias canónicas ([`catalogo_acoplamientos`], [`grafo_canonico`],
//! [`plantilla`]):
//! - frecuencia → escala tipográfica y emisión de partículas;
//! - montaje (ritmo de corte y energía) → tempo e intensidad musical;
//! - fonemas (apertura y redondez) → pose labial y cierre bilabial;
//! - física 3D (energía/velocidad de impacto, rugosidad) → Foley
//!   (nivel, brillo, aspereza);
//! - color (saturación, luminancia, calidez) → textura acústica;
//! - tracking (posición, escala, confianza) → máscara, luz y
//!   espacialización (pan y distancia).
//!
//! Semántica exacta, sin IA y sin estado oculto: cada nodo declara
//! dominio, unidad, rango y valor base. Una arista normaliza el valor
//! de origen a 0..=1 según su rango (lineal o logarítmico, para Hz y
//! escalas), aplica su [`Curva`] y suma `desplazamiento + ganancia ·
//! curva` —en unidades del destino— sobre la base del destino; el
//! resultado se recorta al rango declarado y la saturación se nombra
//! en la evaluación, nunca se oculta. Evaluar el mismo grafo con las
//! mismas entradas da los mismos bits: el orden topológico desempata
//! por orden de inserción y las contribuciones se suman en orden de
//! inserción de aristas.
//!
//! Seguridad de editor: nodos y aristas acotados, identificadores y
//! rangos validados, valores no finitos rechazados con nombre, ciclos
//! detectados con el camino completo (también el auto-bucle) antes de
//! evaluar. La sensibilidad es la derivada analítica total
//! d(destino)/d(origen) propagada por el orden topológico —con las
//! derivadas de cada curva y el factor cero de un nodo saturado—, no
//! una diferencia finita disfrazada: sirve para que la superficie
//! muestre cuánto moverá un gesto antes de aplicarlo.
//!
//! Frontera declarada: este núcleo enruta señales ya medidas (la
//! frecuencia, el fonema, el impacto, el tracking los producen los
//! motores existentes; no se duplican aquí). La persistencia en el
//! proyecto y el muestreo sobre el reloj racional viven al final de
//! este módulo ([`GrafoPersistido`], [`PistaSenal`],
//! [`GrafoCreativo::evaluar_en`]); la clase del journal, los enlaces
//! a parámetros reales y la fila del catálogo viven en
//! `douno-studio::grafo_web3d`. El catálogo declara en qué espacio
//! Luma/DOUNO vive cada acoplamiento y el registro de superficie
//! (`douno-estabilidad::ux_abstraccion::registro_actual`) lo recoge
//! como asistente `grafo_creativo` en Luma y panel
//! `panel_grafo_creativo` en DOUNO.
//! La interfaz de Conexiones y la persistencia versionada
//! en el journal viven también en douno-studio (`conexiones`).

use std::collections::BTreeMap;
use std::fmt;

/// Límites duros: un grafo de editor, no un programa.
pub const MAX_NODOS: usize = 512;
pub const MAX_ARISTAS: usize = 4096;

// ------------------------------------------------------------------ dominios

/// Dominio creativo de una señal. El dominio es metadato de editor
/// (agrupa y nombra); la matemática solo usa rango, escala y curva.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[serde(deny_unknown_fields)]
pub enum Dominio {
    Frecuencia,
    Tipografia,
    Particulas,
    Montaje,
    Musica,
    Voz,
    Labial,
    Fisica3d,
    Foley,
    Color,
    TexturaAcustica,
    Tracking,
    Mascara,
    Luz,
    Espacializacion,
    Generico,
}

impl Dominio {
    pub fn etiqueta(self) -> &'static str {
        match self {
            Self::Frecuencia => "frecuencia",
            Self::Tipografia => "tipografía",
            Self::Particulas => "partículas",
            Self::Montaje => "montaje",
            Self::Musica => "música",
            Self::Voz => "voz",
            Self::Labial => "labial",
            Self::Fisica3d => "física 3D",
            Self::Foley => "Foley",
            Self::Color => "color",
            Self::TexturaAcustica => "textura acústica",
            Self::Tracking => "tracking",
            Self::Mascara => "máscara",
            Self::Luz => "luz",
            Self::Espacializacion => "espacialización",
            Self::Generico => "genérico",
        }
    }
}

/// En qué espacio del editor vive un acoplamiento del catálogo, con
/// los mismos nombres que el registro de superficie Luma/DOUNO: en
/// Luma como asistente que acopla en un clic, en DOUNO como panel
/// experto donde se editan curvas y ganancias.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EspacioDestino {
    Luma,
    Douno,
    Ambos,
}

impl EspacioDestino {
    pub fn etiqueta(self) -> &'static str {
        match self {
            Self::Luma => "Luma",
            Self::Douno => "DOUNO",
            Self::Ambos => "Luma y DOUNO",
        }
    }
}

/// Cómo se normaliza un valor a 0..=1 antes de la curva. Logarítmica
/// para magnitudes perceptuales (frecuencia en Hz, escala de
/// tracking): exige rango estrictamente positivo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[serde(deny_unknown_fields)]
pub enum Escala {
    Lineal,
    Logaritmica,
}

// -------------------------------------------------------------------- curvas

/// Curva de respuesta de una arista sobre la entrada normalizada
/// 0..=1. Todas son monótonas salvo `Inversa` (decreciente) y
/// `Umbral` (escalón), y todas declaran su derivada analítica para la
/// sensibilidad; la de `Umbral` es cero casi en todas partes (en el
/// propio umbral también se declara cero: un escalón no tiene
/// pendiente útil que mostrar).
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[serde(deny_unknown_fields)]
pub enum Curva {
    Lineal,
    /// Smoothstep 3x²−2x³: entra y sale sin tirón.
    Suave,
    /// x^p con p en (0, 8]: p<1 expande lo débil (energía→nivel),
    /// p>1 reserva el efecto para lo fuerte.
    Potencia(f64),
    /// 1−x: lo que sube en origen baja en destino.
    Inversa,
    /// 0 bajo el umbral, 1 desde el umbral (en 0..=1).
    Umbral(f64),
}

impl Curva {
    fn validar(&self) -> Result<(), ErrorGrafo> {
        match *self {
            Self::Potencia(p) if !(p.is_finite() && p > 0.0 && p <= 8.0) => Err(
                ErrorGrafo::ValorInvalido(format!("exponente de curva fuera de (0, 8]: {p}")),
            ),
            Self::Umbral(u) if !(u.is_finite() && (0.0..=1.0).contains(&u)) => Err(
                ErrorGrafo::ValorInvalido(format!("umbral de curva fuera de [0, 1]: {u}")),
            ),
            _ => Ok(()),
        }
    }

    /// Respuesta a una entrada ya normalizada (se recorta a 0..=1).
    pub fn aplicar(&self, x: f64) -> f64 {
        let x = x.clamp(0.0, 1.0);
        match *self {
            Self::Lineal => x,
            Self::Suave => x * x * (3.0 - 2.0 * x),
            Self::Potencia(p) => x.powf(p),
            Self::Inversa => 1.0 - x,
            Self::Umbral(u) => {
                if x >= u {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }

    /// Derivada d(respuesta)/d(x) en el punto normalizado `x`.
    pub fn derivada(&self, x: f64) -> f64 {
        if !(0.0..=1.0).contains(&x) {
            return 0.0;
        }
        match *self {
            Self::Lineal => 1.0,
            Self::Suave => 6.0 * x * (1.0 - x),
            Self::Potencia(p) => {
                if x == 0.0 {
                    // p<1: pendiente infinita en el origen; se declara
                    // el límite útil como 0 antes que mostrar un
                    // infinito en la superficie.
                    if p < 1.0 {
                        0.0
                    } else if p == 1.0 {
                        1.0
                    } else {
                        0.0
                    }
                } else {
                    p * x.powf(p - 1.0)
                }
            }
            Self::Inversa => -1.0,
            Self::Umbral(_) => 0.0,
        }
    }
}

// --------------------------------------------------------------------- error

#[derive(Clone, Debug, PartialEq)]
pub enum ErrorGrafo {
    NodoDuplicado(String),
    NodoDesconocido(String),
    AristaDuplicada {
        desde: String,
        hacia: String,
    },
    /// Camino completo del ciclo, con el nodo repetido al final.
    Ciclo(Vec<String>),
    EntradaDuplicada(String),
    ValorInvalido(String),
    Limite(String),
}

impl fmt::Display for ErrorGrafo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NodoDuplicado(id) => write!(f, "grafo creativo: nodo duplicado «{id}»"),
            Self::NodoDesconocido(id) => write!(f, "grafo creativo: nodo desconocido «{id}»"),
            Self::AristaDuplicada { desde, hacia } => {
                write!(f, "grafo creativo: arista duplicada {desde} → {hacia}")
            }
            Self::Ciclo(camino) => {
                write!(f, "grafo creativo: ciclo {}", camino.join(" → "))
            }
            Self::EntradaDuplicada(id) => {
                write!(f, "grafo creativo: entrada externa duplicada «{id}»")
            }
            Self::ValorInvalido(que) => write!(f, "grafo creativo: valor no válido: {que}"),
            Self::Limite(que) => write!(f, "grafo creativo: límite superado: {que}"),
        }
    }
}
impl std::error::Error for ErrorGrafo {}

pub type Resultado<T> = Result<T, ErrorGrafo>;

// ---------------------------------------------------------------------- nodo

/// Una señal del grafo: qué es, en qué unidades vive, entre qué
/// cotas y con qué valor base cuando nadie la dirige.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Nodo {
    pub id: String,
    pub nombre: String,
    pub dominio: Dominio,
    pub unidad: String,
    pub minimo: f64,
    pub maximo: f64,
    pub base: f64,
    pub escala: Escala,
}

impl Nodo {
    #[allow(clippy::too_many_arguments)]
    pub fn nuevo(
        id: &str,
        nombre: &str,
        dominio: Dominio,
        unidad: &str,
        minimo: f64,
        maximo: f64,
        base: f64,
        escala: Escala,
    ) -> Resultado<Self> {
        let nodo = Self {
            id: id.to_string(),
            nombre: nombre.to_string(),
            dominio,
            unidad: unidad.to_string(),
            minimo,
            maximo,
            base,
            escala,
        };
        nodo.validar()?;
        Ok(nodo)
    }

    fn validar(&self) -> Resultado<()> {
        if self.id.is_empty()
            || self.id.len() > 64
            || !self
                .id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            return Err(ErrorGrafo::ValorInvalido(format!(
                "identificador de nodo no válido: «{}»",
                self.id
            )));
        }
        if self.nombre.trim().is_empty() {
            return Err(ErrorGrafo::ValorInvalido(format!(
                "el nodo «{}» necesita un nombre de editor",
                self.id
            )));
        }
        for (valor, que) in [
            (self.minimo, "mínimo"),
            (self.maximo, "máximo"),
            (self.base, "base"),
        ] {
            if !valor.is_finite() {
                return Err(ErrorGrafo::ValorInvalido(format!(
                    "el {que} de «{}» no es finito: {valor}",
                    self.id
                )));
            }
        }
        if self.minimo >= self.maximo {
            return Err(ErrorGrafo::ValorInvalido(format!(
                "el rango de «{}» está vacío: [{}, {}]",
                self.id, self.minimo, self.maximo
            )));
        }
        if !(self.minimo..=self.maximo).contains(&self.base) {
            return Err(ErrorGrafo::ValorInvalido(format!(
                "la base de «{}» ({}) cae fuera de su rango [{}, {}]",
                self.id, self.base, self.minimo, self.maximo
            )));
        }
        if self.escala == Escala::Logaritmica && self.minimo <= 0.0 {
            return Err(ErrorGrafo::ValorInvalido(format!(
                "la escala logarítmica de «{}» exige mínimo positivo: {}",
                self.id, self.minimo
            )));
        }
        Ok(())
    }

    /// Valor recortado a 0..=1 según rango y escala.
    pub fn normalizar(&self, valor: f64) -> f64 {
        let v = valor.clamp(self.minimo, self.maximo);
        match self.escala {
            Escala::Lineal => (v - self.minimo) / (self.maximo - self.minimo),
            Escala::Logaritmica => {
                (v.ln() - self.minimo.ln()) / (self.maximo.ln() - self.minimo.ln())
            }
        }
    }

    /// d(normalizado)/d(valor); cero fuera del rango abierto, donde
    /// el recorte ya no deja pasar variación.
    fn derivada_normalizacion(&self, valor: f64) -> f64 {
        if valor <= self.minimo || valor >= self.maximo {
            return 0.0;
        }
        match self.escala {
            Escala::Lineal => 1.0 / (self.maximo - self.minimo),
            Escala::Logaritmica => 1.0 / (valor * (self.maximo.ln() - self.minimo.ln())),
        }
    }
}

/// Una arista dirigida: la señal `desde` dirige el parámetro
/// `hacia`. `ganancia` y `desplazamiento` están en unidades del
/// destino; ganancia negativa invierte el gesto sin curva inversa.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Arista {
    pub desde: String,
    pub hacia: String,
    pub curva: Curva,
    pub ganancia: f64,
    pub desplazamiento: f64,
}

/// Resultado de evaluar: orden topológico usado, valores en ese
/// orden y nodos cuyo valor crudo cayó fuera de rango (saturados,
/// nombrados para que la superficie lo muestre).
#[derive(Clone, Debug, PartialEq)]
pub struct Evaluacion {
    pub orden: Vec<String>,
    pub valores: Vec<(String, f64)>,
    pub saturados: Vec<String>,
}

impl Evaluacion {
    pub fn valor(&self, id: &str) -> Option<f64> {
        self.valores.iter().find(|(n, _)| n == id).map(|(_, v)| *v)
    }
}

// --------------------------------------------------------------------- grafo

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GrafoCreativo {
    nodos: Vec<Nodo>,
    aristas: Vec<Arista>,
}

impl GrafoCreativo {
    pub fn nuevo() -> Self {
        Self::default()
    }

    pub fn nodos(&self) -> &[Nodo] {
        &self.nodos
    }

    pub fn aristas(&self) -> &[Arista] {
        &self.aristas
    }

    pub fn nodo(&self, id: &str) -> Option<&Nodo> {
        self.nodos.iter().find(|n| n.id == id)
    }

    fn indice(&self, id: &str) -> Resultado<usize> {
        self.nodos
            .iter()
            .position(|n| n.id == id)
            .ok_or_else(|| ErrorGrafo::NodoDesconocido(id.to_string()))
    }

    pub fn agregar_nodo(&mut self, nodo: Nodo) -> Resultado<()> {
        nodo.validar()?;
        if self.nodos.len() >= MAX_NODOS {
            return Err(ErrorGrafo::Limite(format!("{MAX_NODOS} nodos")));
        }
        if self.nodo(&nodo.id).is_some() {
            return Err(ErrorGrafo::NodoDuplicado(nodo.id));
        }
        self.nodos.push(nodo);
        Ok(())
    }

    /// Conecta `desde → hacia`. Un ciclo no se rechaza aquí —el
    /// editor puede estar a mitad de un gesto—: se detecta y nombra
    /// en [`Self::detectar_ciclo`], [`Self::orden_topologico`] y
    /// cualquier evaluación, que se abstienen con el camino.
    pub fn conectar(
        &mut self,
        desde: &str,
        hacia: &str,
        curva: Curva,
        ganancia: f64,
    ) -> Resultado<()> {
        self.conectar_con_desplazamiento(desde, hacia, curva, ganancia, 0.0)
    }

    pub fn conectar_con_desplazamiento(
        &mut self,
        desde: &str,
        hacia: &str,
        curva: Curva,
        ganancia: f64,
        desplazamiento: f64,
    ) -> Resultado<()> {
        self.indice(desde)?;
        self.indice(hacia)?;
        curva.validar()?;
        for (valor, que) in [(ganancia, "ganancia"), (desplazamiento, "desplazamiento")] {
            if !valor.is_finite() {
                return Err(ErrorGrafo::ValorInvalido(format!(
                    "la {que} de {desde} → {hacia} no es finita: {valor}"
                )));
            }
        }
        if self.aristas.len() >= MAX_ARISTAS {
            return Err(ErrorGrafo::Limite(format!("{MAX_ARISTAS} aristas")));
        }
        if self
            .aristas
            .iter()
            .any(|a| a.desde == desde && a.hacia == hacia)
        {
            return Err(ErrorGrafo::AristaDuplicada {
                desde: desde.to_string(),
                hacia: hacia.to_string(),
            });
        }
        self.aristas.push(Arista {
            desde: desde.to_string(),
            hacia: hacia.to_string(),
            curva,
            ganancia,
            desplazamiento,
        });
        Ok(())
    }

    /// Quita la arista si existe; devuelve si había algo que quitar.
    /// Es la mitad reversible de `conectar` para el journal.
    pub fn desconectar(&mut self, desde: &str, hacia: &str) -> bool {
        let antes = self.aristas.len();
        self.aristas
            .retain(|a| !(a.desde == desde && a.hacia == hacia));
        self.aristas.len() != antes
    }

    /// Camino de un ciclo si lo hay, con el nodo repetido al final
    /// (`a → b → a`); `None` si el grafo es acíclico. Recorrido en
    /// orden de inserción: el mismo grafo nombra siempre el mismo
    /// ciclo.
    pub fn detectar_ciclo(&self) -> Option<Vec<String>> {
        #[derive(Clone, Copy, PartialEq)]
        enum Marca {
            SinVisitar,
            EnCamino,
            Cerrado,
        }
        let mut marcas = vec![Marca::SinVisitar; self.nodos.len()];
        let mut camino: Vec<usize> = Vec::new();
        // DFS iterativo con pila de (nodo, siguiente arista a mirar).
        for raiz in 0..self.nodos.len() {
            if marcas[raiz] != Marca::SinVisitar {
                continue;
            }
            let mut pila: Vec<(usize, usize)> = vec![(raiz, 0)];
            marcas[raiz] = Marca::EnCamino;
            camino.push(raiz);
            while let Some(&(actual, siguiente)) = pila.last() {
                let salientes: Vec<usize> = self
                    .aristas
                    .iter()
                    .filter(|a| a.desde == self.nodos[actual].id)
                    .filter_map(|a| self.nodos.iter().position(|n| n.id == a.hacia))
                    .collect();
                if siguiente >= salientes.len() {
                    marcas[actual] = Marca::Cerrado;
                    camino.pop();
                    pila.pop();
                    continue;
                }
                pila.last_mut().expect("pila no vacía").1 += 1;
                let destino = salientes[siguiente];
                match marcas[destino] {
                    Marca::EnCamino => {
                        let inicio = camino
                            .iter()
                            .position(|&n| n == destino)
                            .expect("en camino implica en la pila");
                        let mut ciclo: Vec<String> = camino[inicio..]
                            .iter()
                            .map(|&n| self.nodos[n].id.clone())
                            .collect();
                        ciclo.push(self.nodos[destino].id.clone());
                        return Some(ciclo);
                    }
                    Marca::SinVisitar => {
                        marcas[destino] = Marca::EnCamino;
                        camino.push(destino);
                        pila.push((destino, 0));
                    }
                    Marca::Cerrado => {}
                }
            }
        }
        None
    }

    /// Orden topológico (Kahn) desempatando por orden de inserción:
    /// determinista entre ejecuciones y máquinas. Con ciclo se
    /// abstiene nombrando el camino.
    pub fn orden_topologico(&self) -> Resultado<Vec<String>> {
        if let Some(ciclo) = self.detectar_ciclo() {
            return Err(ErrorGrafo::Ciclo(ciclo));
        }
        let mut grado = vec![0usize; self.nodos.len()];
        for arista in &self.aristas {
            grado[self.indice(&arista.hacia)?] += 1;
        }
        let mut listos: Vec<usize> = (0..self.nodos.len()).filter(|&i| grado[i] == 0).collect();
        let mut orden = Vec::with_capacity(self.nodos.len());
        while !listos.is_empty() {
            // El menor índice de inserción primero: estable.
            let pos = listos
                .iter()
                .enumerate()
                .min_by_key(|&(_, &i)| i)
                .map(|(p, _)| p)
                .expect("listos no vacío");
            let actual = listos.remove(pos);
            orden.push(self.nodos[actual].id.clone());
            for arista in self
                .aristas
                .iter()
                .filter(|a| a.desde == self.nodos[actual].id)
            {
                let destino = self.indice(&arista.hacia)?;
                grado[destino] -= 1;
                if grado[destino] == 0 {
                    listos.push(destino);
                }
            }
        }
        debug_assert_eq!(orden.len(), self.nodos.len());
        Ok(orden)
    }

    /// Nodos que dependen (directa o transitivamente) de `id`, en
    /// orden topológico y sin incluirlo: lo que hay que recalcular
    /// si esa señal cambia, y lo que la superficie resalta.
    pub fn afectados_por(&self, id: &str) -> Resultado<Vec<String>> {
        self.indice(id)?;
        let orden = self.orden_topologico()?;
        let mut afectados: Vec<String> = Vec::new();
        for candidato in &orden {
            if candidato == id {
                continue;
            }
            let depende = self
                .aristas
                .iter()
                .any(|a| &a.hacia == candidato && (a.desde == id || afectados.contains(&a.desde)));
            if depende {
                afectados.push(candidato.clone());
            }
        }
        Ok(afectados)
    }

    /// Evaluación interna: valores y crudos alineados con `nodos`,
    /// en el orden topológico devuelto.
    fn evaluar_interno(
        &self,
        entradas: &[(&str, f64)],
    ) -> Resultado<(Vec<String>, Vec<f64>, Vec<f64>)> {
        let mut externas: BTreeMap<&str, f64> = BTreeMap::new();
        for &(id, valor) in entradas {
            self.indice(id)?;
            if !valor.is_finite() {
                return Err(ErrorGrafo::ValorInvalido(format!(
                    "la entrada «{id}» no es finita: {valor}"
                )));
            }
            if externas.insert(id, valor).is_some() {
                return Err(ErrorGrafo::EntradaDuplicada(id.to_string()));
            }
        }
        let orden = self.orden_topologico()?;
        let mut valores = vec![0.0f64; self.nodos.len()];
        let mut crudos = vec![0.0f64; self.nodos.len()];
        for id in &orden {
            let i = self.indice(id)?;
            let nodo = &self.nodos[i];
            // La entrada externa sustituye la base (es la señal
            // medida); las contribuciones se suman encima en orden
            // de inserción de aristas.
            let mut crudo = externas.get(id.as_str()).copied().unwrap_or(nodo.base);
            for arista in self.aristas.iter().filter(|a| &a.hacia == id) {
                let origen = &self.nodos[self.indice(&arista.desde)?];
                let x = origen.normalizar(valores[self.indice(&arista.desde)?]);
                crudo += arista.desplazamiento + arista.ganancia * arista.curva.aplicar(x);
            }
            if !crudo.is_finite() {
                return Err(ErrorGrafo::ValorInvalido(format!(
                    "el valor crudo de «{id}» no es finito"
                )));
            }
            crudos[i] = crudo;
            valores[i] = crudo.clamp(nodo.minimo, nodo.maximo);
        }
        Ok((orden, valores, crudos))
    }

    /// Evalúa el grafo con señales externas medidas. Sin entradas,
    /// cada nodo parte de su base. Determinista bit a bit.
    pub fn evaluar(&self, entradas: &[(&str, f64)]) -> Resultado<Evaluacion> {
        let (orden, valores, crudos) = self.evaluar_interno(entradas)?;
        let mut salida = Vec::with_capacity(orden.len());
        let mut saturados = Vec::new();
        for id in &orden {
            let i = self.indice(id)?;
            salida.push((id.clone(), valores[i]));
            if crudos[i] < self.nodos[i].minimo || crudos[i] > self.nodos[i].maximo {
                saturados.push(id.clone());
            }
        }
        Ok(Evaluacion {
            orden,
            valores: salida,
            saturados,
        })
    }

    /// Derivada total d(nodo)/d(`desde`) para cada nodo, en orden
    /// topológico, en el punto de operación que fijan `entradas`.
    /// Un nodo saturado transmite cero; sin camino, cero exacto.
    pub fn sensibilidades(
        &self,
        desde: &str,
        entradas: &[(&str, f64)],
    ) -> Resultado<Vec<(String, f64)>> {
        let origen = self.indice(desde)?;
        let (orden, valores, crudos) = self.evaluar_interno(entradas)?;
        let factor = |i: usize| -> f64 {
            if crudos[i] < self.nodos[i].minimo || crudos[i] > self.nodos[i].maximo {
                0.0
            } else {
                1.0
            }
        };
        let mut derivadas = vec![0.0f64; self.nodos.len()];
        for id in &orden {
            let i = self.indice(id)?;
            if i == origen {
                // Perturbar la base/entrada del origen: sus propias
                // entradas no dependen de él (no hay ciclos).
                derivadas[i] = factor(i);
                continue;
            }
            let mut suma = 0.0f64;
            for arista in self.aristas.iter().filter(|a| &a.hacia == id) {
                let j = self.indice(&arista.desde)?;
                if derivadas[j] == 0.0 {
                    continue;
                }
                let nodo_origen = &self.nodos[j];
                let x = nodo_origen.normalizar(valores[j]);
                suma += arista.ganancia
                    * arista.curva.derivada(x)
                    * nodo_origen.derivada_normalizacion(valores[j])
                    * derivadas[j];
            }
            derivadas[i] = factor(i) * suma;
        }
        Ok(orden
            .iter()
            .map(|id| (id.clone(), derivadas[self.indice(id).expect("en el grafo")]))
            .collect())
    }

    /// Sensibilidad total de un destino concreto a un origen.
    pub fn sensibilidad(
        &self,
        desde: &str,
        hacia: &str,
        entradas: &[(&str, f64)],
    ) -> Resultado<f64> {
        self.indice(hacia)?;
        Ok(self
            .sensibilidades(desde, entradas)?
            .into_iter()
            .find(|(id, _)| id == hacia)
            .map(|(_, d)| d)
            .expect("hacia está en el grafo"))
    }
}

// ------------------------------------------------------------------ fonemas

/// Clase fonética que la pose labial distingue. No duplica el
/// grafema→fonema de EdiT Voice: quien ya tiene fonemas los clasifica
/// aquí; quien mide apertura/redondez de otra fuente entra directo
/// por los nodos `fonema_apertura`/`fonema_redondez`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClaseFonema {
    VocalAbierta,
    VocalMedia,
    VocalCerrada,
    VocalRedondeada,
    Bilabial,
    Labiodental,
    Sibilante,
    Nasal,
    Silencio,
}

impl ClaseFonema {
    /// (apertura, redondez) en 0..=1 de la clase: la bilabial cierra
    /// del todo, la vocal redondeada es la que más frunce.
    pub fn senales(self) -> (f64, f64) {
        match self {
            Self::VocalAbierta => (0.95, 0.10),
            Self::VocalMedia => (0.60, 0.25),
            Self::VocalCerrada => (0.30, 0.15),
            Self::VocalRedondeada => (0.45, 0.95),
            Self::Bilabial => (0.0, 0.10),
            Self::Labiodental => (0.12, 0.20),
            Self::Sibilante => (0.25, 0.30),
            Self::Nasal => (0.20, 0.20),
            Self::Silencio => (0.05, 0.0),
        }
    }
}

// ------------------------------------------------------------------ catálogo

/// Un acoplamiento del catálogo: la familia, de qué dominio a cuáles
/// y en qué espacio vive, para registrarlo en la superficie
/// Luma/DOUNO sin que cada sitio invente su nombre o su lugar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Acoplamiento {
    pub id: &'static str,
    pub nombre: &'static str,
    pub origen: Dominio,
    pub destinos: &'static [Dominio],
    pub espacio: EspacioDestino,
    pub descripcion: &'static str,
}

const CATALOGO: &[Acoplamiento] = &[
    Acoplamiento {
        id: "frecuencia_tipografia_particulas",
        nombre: "Frecuencia → tipografía y partículas",
        origen: Dominio::Frecuencia,
        destinos: &[Dominio::Tipografia, Dominio::Particulas],
        espacio: EspacioDestino::Ambos,
        descripcion: "El tono dominante escala el título y aviva la emisión de partículas",
    },
    Acoplamiento {
        id: "montaje_musica",
        nombre: "Montaje → música",
        origen: Dominio::Montaje,
        destinos: &[Dominio::Musica],
        espacio: EspacioDestino::Luma,
        descripcion: "El ritmo de corte y la energía del montaje fijan tempo e intensidad musical",
    },
    Acoplamiento {
        id: "fonemas_labial",
        nombre: "Fonemas → labial",
        origen: Dominio::Voz,
        destinos: &[Dominio::Labial],
        espacio: EspacioDestino::Douno,
        descripcion: "Apertura y redondez del fonema posan los labios, con cierre bilabial",
    },
    Acoplamiento {
        id: "fisica3d_foley",
        nombre: "Física 3D → Foley",
        origen: Dominio::Fisica3d,
        destinos: &[Dominio::Foley],
        espacio: EspacioDestino::Douno,
        descripcion: "Energía, velocidad y rugosidad del impacto suenan como Foley medido",
    },
    Acoplamiento {
        id: "color_textura_acustica",
        nombre: "Color → textura acústica",
        origen: Dominio::Color,
        destinos: &[Dominio::TexturaAcustica],
        espacio: EspacioDestino::Ambos,
        descripcion: "Saturación, luminancia y calidez tiñen aspereza, densidad y brillo del sonido",
    },
    Acoplamiento {
        id: "tracking_mascara_luz_espacial",
        nombre: "Tracking → máscara, luz y espacialización",
        origen: Dominio::Tracking,
        destinos: &[Dominio::Mascara, Dominio::Luz, Dominio::Espacializacion],
        espacio: EspacioDestino::Douno,
        descripcion: "La posición seguida arrastra máscara y luz, y coloca el sonido en el espacio",
    },
];

/// Las seis familias canónicas de acoplamiento.
pub fn catalogo_acoplamientos() -> &'static [Acoplamiento] {
    CATALOGO
}

// ----------------------------------------------------------------- plantillas

// Constructor interno de plantillas: un argumento por campo del nodo.
#[allow(clippy::too_many_arguments)]
fn nodo(
    grafo: &mut GrafoCreativo,
    id: &str,
    nombre: &str,
    dominio: Dominio,
    unidad: &str,
    minimo: f64,
    maximo: f64,
    base: f64,
    escala: Escala,
) {
    grafo
        .agregar_nodo(
            Nodo::nuevo(id, nombre, dominio, unidad, minimo, maximo, base, escala)
                .expect("nodo canónico válido"),
        )
        .expect("nodo canónico sin duplicar");
}

fn arista(grafo: &mut GrafoCreativo, desde: &str, hacia: &str, curva: Curva, ganancia: f64) {
    grafo
        .conectar(desde, hacia, curva, ganancia)
        .expect("arista canónica válida");
}

fn familia_frecuencia(g: &mut GrafoCreativo) {
    nodo(
        g,
        "frecuencia_hz",
        "Frecuencia dominante",
        Dominio::Frecuencia,
        "Hz",
        20.0,
        20_000.0,
        440.0,
        Escala::Logaritmica,
    );
    nodo(
        g,
        "tipografia_escala",
        "Escala tipográfica",
        Dominio::Tipografia,
        "×",
        0.5,
        2.5,
        0.8,
        Escala::Lineal,
    );
    nodo(
        g,
        "particulas_emision",
        "Emisión de partículas",
        Dominio::Particulas,
        "partículas/s",
        0.0,
        1_200.0,
        60.0,
        Escala::Lineal,
    );
    arista(g, "frecuencia_hz", "tipografia_escala", Curva::Suave, 1.2);
    arista(
        g,
        "frecuencia_hz",
        "particulas_emision",
        Curva::Potencia(1.5),
        700.0,
    );
}

fn familia_montaje(g: &mut GrafoCreativo) {
    nodo(
        g,
        "montaje_cortes_min",
        "Ritmo de corte",
        Dominio::Montaje,
        "cortes/min",
        0.0,
        60.0,
        12.0,
        Escala::Lineal,
    );
    nodo(
        g,
        "montaje_energia",
        "Energía del montaje",
        Dominio::Montaje,
        "0..1",
        0.0,
        1.0,
        0.5,
        Escala::Lineal,
    );
    nodo(
        g,
        "musica_tempo_bpm",
        "Tempo musical",
        Dominio::Musica,
        "BPM",
        50.0,
        180.0,
        72.0,
        Escala::Lineal,
    );
    nodo(
        g,
        "musica_intensidad",
        "Intensidad musical",
        Dominio::Musica,
        "0..1",
        0.0,
        1.0,
        0.15,
        Escala::Lineal,
    );
    arista(
        g,
        "montaje_cortes_min",
        "musica_tempo_bpm",
        Curva::Lineal,
        66.0,
    );
    arista(
        g,
        "montaje_energia",
        "musica_intensidad",
        Curva::Suave,
        0.65,
    );
    arista(
        g,
        "montaje_cortes_min",
        "musica_intensidad",
        Curva::Lineal,
        0.25,
    );
}

fn familia_fonemas(g: &mut GrafoCreativo) {
    nodo(
        g,
        "fonema_apertura",
        "Apertura del fonema",
        Dominio::Voz,
        "0..1",
        0.0,
        1.0,
        0.0,
        Escala::Lineal,
    );
    nodo(
        g,
        "fonema_redondez",
        "Redondez del fonema",
        Dominio::Voz,
        "0..1",
        0.0,
        1.0,
        0.0,
        Escala::Lineal,
    );
    nodo(
        g,
        "labial_apertura",
        "Apertura labial",
        Dominio::Labial,
        "0..1",
        0.0,
        1.0,
        0.02,
        Escala::Lineal,
    );
    nodo(
        g,
        "labial_redondez",
        "Redondez labial",
        Dominio::Labial,
        "0..1",
        0.0,
        1.0,
        0.0,
        Escala::Lineal,
    );
    nodo(
        g,
        "labial_cierre",
        "Cierre bilabial",
        Dominio::Labial,
        "0..1",
        0.0,
        1.0,
        0.0,
        Escala::Lineal,
    );
    arista(g, "fonema_apertura", "labial_apertura", Curva::Lineal, 0.93);
    arista(g, "fonema_redondez", "labial_redondez", Curva::Lineal, 0.95);
    arista(g, "fonema_apertura", "labial_cierre", Curva::Inversa, 1.0);
}

fn familia_fisica(g: &mut GrafoCreativo) {
    nodo(
        g,
        "impacto_energia_j",
        "Energía del impacto",
        Dominio::Fisica3d,
        "J",
        0.0,
        200.0,
        0.0,
        Escala::Lineal,
    );
    nodo(
        g,
        "impacto_velocidad_ms",
        "Velocidad del impacto",
        Dominio::Fisica3d,
        "m/s",
        0.0,
        30.0,
        0.0,
        Escala::Lineal,
    );
    nodo(
        g,
        "material_rugosidad",
        "Rugosidad del material",
        Dominio::Fisica3d,
        "0..1",
        0.0,
        1.0,
        0.5,
        Escala::Lineal,
    );
    nodo(
        g,
        "foley_nivel_db",
        "Nivel Foley",
        Dominio::Foley,
        "dB",
        -60.0,
        0.0,
        -48.0,
        Escala::Lineal,
    );
    nodo(
        g,
        "foley_brillo_hz",
        "Brillo Foley",
        Dominio::Foley,
        "Hz",
        200.0,
        12_000.0,
        800.0,
        Escala::Logaritmica,
    );
    nodo(
        g,
        "foley_aspereza",
        "Aspereza Foley",
        Dominio::Foley,
        "0..1",
        0.0,
        1.0,
        0.1,
        Escala::Lineal,
    );
    // Raíz cuadrada perceptual: el doble de energía no suena el doble.
    arista(
        g,
        "impacto_energia_j",
        "foley_nivel_db",
        Curva::Potencia(0.5),
        42.0,
    );
    arista(
        g,
        "impacto_velocidad_ms",
        "foley_nivel_db",
        Curva::Lineal,
        6.0,
    );
    arista(
        g,
        "impacto_velocidad_ms",
        "foley_brillo_hz",
        Curva::Suave,
        5_000.0,
    );
    arista(
        g,
        "material_rugosidad",
        "foley_aspereza",
        Curva::Lineal,
        0.8,
    );
}

fn familia_color(g: &mut GrafoCreativo) {
    nodo(
        g,
        "color_saturacion",
        "Saturación",
        Dominio::Color,
        "0..1",
        0.0,
        1.0,
        0.5,
        Escala::Lineal,
    );
    nodo(
        g,
        "color_luminancia",
        "Luminancia",
        Dominio::Color,
        "0..1",
        0.0,
        1.0,
        0.5,
        Escala::Lineal,
    );
    nodo(
        g,
        "color_calidez",
        "Calidez",
        Dominio::Color,
        "-1..1",
        -1.0,
        1.0,
        0.0,
        Escala::Lineal,
    );
    nodo(
        g,
        "textura_aspereza",
        "Aspereza de la textura",
        Dominio::TexturaAcustica,
        "0..1",
        0.0,
        1.0,
        0.1,
        Escala::Lineal,
    );
    nodo(
        g,
        "textura_densidad",
        "Densidad de la textura",
        Dominio::TexturaAcustica,
        "0..1",
        0.0,
        1.0,
        0.2,
        Escala::Lineal,
    );
    nodo(
        g,
        "textura_brillo",
        "Brillo de la textura",
        Dominio::TexturaAcustica,
        "0..1",
        0.0,
        1.0,
        0.15,
        Escala::Lineal,
    );
    arista(
        g,
        "color_saturacion",
        "textura_aspereza",
        Curva::Potencia(1.5),
        0.6,
    );
    // Lo oscuro densifica: luminancia inversa sobre la densidad.
    arista(
        g,
        "color_luminancia",
        "textura_densidad",
        Curva::Inversa,
        0.5,
    );
    arista(g, "color_calidez", "textura_brillo", Curva::Lineal, 0.55);
    arista(g, "color_luminancia", "textura_brillo", Curva::Lineal, 0.3);
}

fn familia_tracking(g: &mut GrafoCreativo) {
    nodo(
        g,
        "tracking_x",
        "Tracking X",
        Dominio::Tracking,
        "-1..1",
        -1.0,
        1.0,
        0.0,
        Escala::Lineal,
    );
    nodo(
        g,
        "tracking_y",
        "Tracking Y",
        Dominio::Tracking,
        "-1..1",
        -1.0,
        1.0,
        0.0,
        Escala::Lineal,
    );
    nodo(
        g,
        "tracking_escala",
        "Escala del tracking",
        Dominio::Tracking,
        "×",
        0.1,
        4.0,
        1.0,
        Escala::Logaritmica,
    );
    nodo(
        g,
        "tracking_confianza",
        "Confianza del tracking",
        Dominio::Tracking,
        "0..1",
        0.0,
        1.0,
        1.0,
        Escala::Lineal,
    );
    nodo(
        g,
        "mascara_x",
        "Máscara X",
        Dominio::Mascara,
        "-1..1",
        -1.0,
        1.0,
        -1.0,
        Escala::Lineal,
    );
    nodo(
        g,
        "mascara_y",
        "Máscara Y",
        Dominio::Mascara,
        "-1..1",
        -1.0,
        1.0,
        -1.0,
        Escala::Lineal,
    );
    nodo(
        g,
        "mascara_opacidad",
        "Opacidad de la máscara",
        Dominio::Mascara,
        "0..1",
        0.0,
        1.0,
        0.0,
        Escala::Lineal,
    );
    nodo(
        g,
        "luz_x",
        "Luz X",
        Dominio::Luz,
        "-1..1",
        -1.0,
        1.0,
        -1.0,
        Escala::Lineal,
    );
    nodo(
        g,
        "luz_y",
        "Luz Y",
        Dominio::Luz,
        "-1..1",
        -1.0,
        1.0,
        -1.0,
        Escala::Lineal,
    );
    nodo(
        g,
        "luz_intensidad",
        "Intensidad de luz",
        Dominio::Luz,
        "×",
        0.0,
        2.0,
        0.2,
        Escala::Lineal,
    );
    nodo(
        g,
        "espacializacion_pan",
        "Pan espacial",
        Dominio::Espacializacion,
        "-1..1",
        -1.0,
        1.0,
        -1.0,
        Escala::Lineal,
    );
    nodo(
        g,
        "espacializacion_distancia_m",
        "Distancia espacial",
        Dominio::Espacializacion,
        "m",
        0.5,
        30.0,
        12.0,
        Escala::Lineal,
    );
    // Base −1 y ganancia 2 sobre la entrada normalizada reproducen
    // la posición seguida tal cual en máscara, luz y pan.
    arista(g, "tracking_x", "mascara_x", Curva::Lineal, 2.0);
    arista(g, "tracking_y", "mascara_y", Curva::Lineal, 2.0);
    arista(
        g,
        "tracking_confianza",
        "mascara_opacidad",
        Curva::Suave,
        1.0,
    );
    arista(g, "tracking_x", "luz_x", Curva::Lineal, 2.0);
    arista(g, "tracking_y", "luz_y", Curva::Lineal, 2.0);
    arista(g, "tracking_escala", "luz_intensidad", Curva::Lineal, 1.2);
    arista(
        g,
        "tracking_confianza",
        "luz_intensidad",
        Curva::Lineal,
        0.4,
    );
    arista(g, "tracking_x", "espacializacion_pan", Curva::Lineal, 2.0);
    // Lo que se ve más grande está más cerca: escala inversa.
    arista(
        g,
        "tracking_escala",
        "espacializacion_distancia_m",
        Curva::Inversa,
        10.0,
    );
}

/// La plantilla de una familia del catálogo, lista para evaluar o
/// editar. `None` si el id no es del catálogo: nada se inventa.
pub fn plantilla(id: &str) -> Option<GrafoCreativo> {
    let mut g = GrafoCreativo::nuevo();
    match id {
        "frecuencia_tipografia_particulas" => familia_frecuencia(&mut g),
        "montaje_musica" => familia_montaje(&mut g),
        "fonemas_labial" => familia_fonemas(&mut g),
        "fisica3d_foley" => familia_fisica(&mut g),
        "color_textura_acustica" => familia_color(&mut g),
        "tracking_mascara_luz_espacial" => familia_tracking(&mut g),
        _ => return None,
    }
    Some(g)
}

/// El grafo multidimensional completo: las seis familias componiendo
/// en un solo grafo, con dos puentes entre dominios (la intensidad
/// musical aviva las partículas; la frecuencia calienta la luz) para
/// que las cadenas de segundo orden existan de verdad.
pub fn grafo_canonico() -> GrafoCreativo {
    let mut g = GrafoCreativo::nuevo();
    familia_frecuencia(&mut g);
    familia_montaje(&mut g);
    familia_fonemas(&mut g);
    familia_fisica(&mut g);
    familia_color(&mut g);
    familia_tracking(&mut g);
    arista(
        &mut g,
        "musica_intensidad",
        "particulas_emision",
        Curva::Lineal,
        250.0,
    );
    arista(&mut g, "frecuencia_hz", "luz_intensidad", Curva::Suave, 0.3);
    g
}

// ------------------------------------------------- persistencia y reloj
//
// Cierre de la frontera declarada arriba: el grafo ya se persiste en
// el proyecto (DTO versionado validado al reconstruir, digest
// SHA-256 canónico) y se evalúa sobre el reloj racional editorial
// (`douno_core::time::RationalTime`) con pistas de señal por claves.
// La conexión a parámetros reales y la clase del journal viven en
// `douno-studio::grafo_web3d`, que consume exactamente este DTO.

use douno_core::time::RationalTime;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Versión del formato persistido del grafo creativo.
pub const VERSION_PERSISTIDA: u32 = 1;
/// Claves máximas por pista de señal (un gesto de editor, no un volcado).
pub const MAX_CLAVES_PISTA: usize = 4096;
/// Fotogramas máximos de una serie evaluada de una vez.
pub const MAX_SERIE: usize = 4096;
/// Cota de ticks/tasas para la fracción exacta en i128 sin desbordar.
const MAX_TICKS: i64 = 1 << 42;
const MAX_TASA: u32 = 1 << 24;

/// Forma persistida del grafo: lo que viaja en el journal del
/// proyecto. Reconstruir valida cada nodo y arista con las mismas
/// reglas del editor (duplicados, rangos, curvas, límites): un
/// payload alterado se rechaza nombrando el problema, nunca se
/// reinterpreta. Un ciclo a mitad de gesto se conserva tal cual
/// (persistencia exacta del estado del editor); aprobarlo para
/// evaluar exige [`GrafoPersistido::validar_evaluable`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrafoPersistido {
    pub version: u32,
    pub nodos: Vec<Nodo>,
    pub aristas: Vec<Arista>,
}

impl GrafoCreativo {
    /// DTO persistido exacto: mismo orden de inserción, mismos bits.
    pub fn persistir(&self) -> GrafoPersistido {
        GrafoPersistido {
            version: VERSION_PERSISTIDA,
            nodos: self.nodos.clone(),
            aristas: self.aristas.clone(),
        }
    }

    /// Reconstruye validando; el resultado evalúa bit a bit igual
    /// que el grafo persistido.
    pub fn desde_persistido(p: &GrafoPersistido) -> Resultado<Self> {
        if p.version != VERSION_PERSISTIDA {
            return Err(ErrorGrafo::ValorInvalido(format!(
                "versión de grafo persistido no soportada: {} (esperada {VERSION_PERSISTIDA})",
                p.version
            )));
        }
        let mut g = Self::nuevo();
        for nodo in &p.nodos {
            g.agregar_nodo(nodo.clone())?;
        }
        for arista in &p.aristas {
            g.conectar_con_desplazamiento(
                &arista.desde,
                &arista.hacia,
                arista.curva,
                arista.ganancia,
                arista.desplazamiento,
            )?;
        }
        Ok(g)
    }
}

impl GrafoPersistido {
    /// Digest SHA-256 del JSON canónico (orden de campos fijo,
    /// f64 por ryu: ida y vuelta exacta). Es la identidad que el
    /// journal firma al aprobar.
    pub fn digest_sha256(&self) -> String {
        let bytes = serde_json::to_vec(self).expect("DTO serializable siempre");
        let mut h = Sha256::new();
        h.update(b"douno-grafo-creativo-v1\0");
        h.update(&bytes);
        format!("{:x}", h.finalize())
    }

    /// Reconstruye y exige grafo evaluable: sin ciclo (nombrado con
    /// su camino) y con al menos un nodo.
    pub fn validar_evaluable(&self) -> Resultado<GrafoCreativo> {
        let g = GrafoCreativo::desde_persistido(self)?;
        if g.nodos().is_empty() {
            return Err(ErrorGrafo::ValorInvalido(
                "el grafo persistido no tiene nodos".into(),
            ));
        }
        if let Some(ciclo) = g.detectar_ciclo() {
            return Err(ErrorGrafo::Ciclo(ciclo));
        }
        Ok(g)
    }
}

/// Cómo se interpola una pista entre claves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterpolacionSenal {
    /// Recta entre claves; fuera del tramo se retiene el extremo.
    Lineal,
    /// Valor de la última clave alcanzada (fonemas, impactos).
    Escalon,
}

/// Una clave de señal medida en ticks de la tasa de su pista.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClaveSenal {
    pub ticks: i64,
    pub valor: f64,
}

/// Pista de señal de entrada: la medición real (frecuencia, fonema,
/// tracking, impacto…) muestreada en claves sobre una tasa racional
/// propia (fotogramas 30000/1001, muestras 48000/1…). Evaluar en un
/// instante de otra tasa interpola con la fracción exacta en i128:
/// la posición la decide la aritmética entera, nunca un f64 de
/// segundos acumulado.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PistaSenal {
    pub nodo: String,
    pub tasa_num: u32,
    pub tasa_den: u32,
    pub interpolacion: InterpolacionSenal,
    pub claves: Vec<ClaveSenal>,
}

impl PistaSenal {
    fn validar(&self, grafo: &GrafoCreativo) -> Resultado<()> {
        grafo.indice(&self.nodo)?;
        if self.tasa_num == 0
            || self.tasa_den == 0
            || self.tasa_num > MAX_TASA
            || self.tasa_den > MAX_TASA
        {
            return Err(ErrorGrafo::ValorInvalido(format!(
                "tasa de la pista «{}» fuera de cotas: {}/{}",
                self.nodo, self.tasa_num, self.tasa_den
            )));
        }
        if self.claves.is_empty() || self.claves.len() > MAX_CLAVES_PISTA {
            return Err(ErrorGrafo::ValorInvalido(format!(
                "la pista «{}» exige 1..={MAX_CLAVES_PISTA} claves, trae {}",
                self.nodo,
                self.claves.len()
            )));
        }
        for (i, clave) in self.claves.iter().enumerate() {
            if !clave.valor.is_finite() || clave.ticks.abs() > MAX_TICKS {
                return Err(ErrorGrafo::ValorInvalido(format!(
                    "clave {i} de «{}» fuera de cotas: ticks {} valor {}",
                    self.nodo, clave.ticks, clave.valor
                )));
            }
            if i > 0 && clave.ticks <= self.claves[i - 1].ticks {
                return Err(ErrorGrafo::ValorInvalido(format!(
                    "claves de «{}» no estrictamente crecientes en {i}",
                    self.nodo
                )));
            }
        }
        Ok(())
    }

    /// Valor de la pista en `instante` (cualquier tasa racional).
    /// Antes de la primera clave y tras la última se retiene el
    /// extremo: declarado, nunca extrapolado en silencio.
    pub fn valor_en(&self, instante: RationalTime) -> Resultado<f64> {
        if instante.rate_num == 0
            || instante.rate_den == 0
            || instante.rate_num > MAX_TASA
            || instante.rate_den > MAX_TASA
            || instante.ticks.abs() > MAX_TICKS
        {
            return Err(ErrorGrafo::ValorInvalido(format!(
                "instante fuera de cotas para la pista «{}»: {} ticks a {}/{}",
                self.nodo, instante.ticks, instante.rate_num, instante.rate_den
            )));
        }
        // Comparación exacta instante ? clave: ti·di·na ? ta·da·ni
        // (segundos = ticks·den/num en ambos lados).
        let cmp_clave = |clave: &ClaveSenal| -> std::cmp::Ordering {
            let lhs = instante.ticks as i128 * instante.rate_den as i128 * self.tasa_num as i128;
            let rhs = clave.ticks as i128 * self.tasa_den as i128 * instante.rate_num as i128;
            lhs.cmp(&rhs)
        };
        use std::cmp::Ordering;
        if cmp_clave(&self.claves[0]) != Ordering::Greater {
            return Ok(self.claves[0].valor);
        }
        let ultima = self.claves[self.claves.len() - 1];
        if cmp_clave(&ultima) != Ordering::Less {
            return Ok(ultima.valor);
        }
        // Tramo [a, b) que contiene el instante.
        let i = self
            .claves
            .partition_point(|c| cmp_clave(c) != Ordering::Less);
        let (a, b) = (self.claves[i - 1], self.claves[i]);
        match self.interpolacion {
            InterpolacionSenal::Escalon => Ok(a.valor),
            InterpolacionSenal::Lineal => {
                // frac = (T−a)/(b−a) exacta:
                // (ti·di·na − ta·da·ni) / (ni·(tb−ta)·da)
                let num =
                    instante.ticks as i128 * instante.rate_den as i128 * self.tasa_num as i128
                        - a.ticks as i128 * self.tasa_den as i128 * instante.rate_num as i128;
                let den =
                    instante.rate_num as i128 * (b.ticks - a.ticks) as i128 * self.tasa_den as i128;
                let frac = num as f64 / den as f64;
                Ok(a.valor + (b.valor - a.valor) * frac)
            }
        }
    }
}

impl GrafoCreativo {
    /// Evalúa el grafo en un instante del reloj racional con las
    /// pistas de señal medidas. Sin pista, un nodo parte de su base.
    /// Determinista: el mismo instante en otra tasa que represente
    /// el mismo momento da los mismos bits.
    pub fn evaluar_en(
        &self,
        pistas: &[PistaSenal],
        instante: RationalTime,
    ) -> Resultado<Evaluacion> {
        if pistas.len() > MAX_NODOS {
            return Err(ErrorGrafo::Limite(format!("{MAX_NODOS} pistas")));
        }
        let mut entradas: Vec<(&str, f64)> = Vec::with_capacity(pistas.len());
        for pista in pistas {
            pista.validar(self)?;
            if entradas.iter().any(|(n, _)| *n == pista.nodo) {
                return Err(ErrorGrafo::EntradaDuplicada(pista.nodo.clone()));
            }
            entradas.push((&pista.nodo, pista.valor_en(instante)?));
        }
        self.evaluar(&entradas)
    }

    /// Serie de evaluaciones fotograma a fotograma sobre una tasa
    /// racional (p. ej. 30000/1001): lo que la superficie hornea en
    /// claves de parámetros reales sin deriva acumulativa, porque
    /// cada fotograma se evalúa desde su tick absoluto.
    pub fn evaluar_serie(
        &self,
        pistas: &[PistaSenal],
        primer_tick: i64,
        fotogramas: usize,
        tasa_num: u32,
        tasa_den: u32,
    ) -> Resultado<Vec<Evaluacion>> {
        if fotogramas == 0 || fotogramas > MAX_SERIE {
            return Err(ErrorGrafo::ValorInvalido(format!(
                "serie de {fotogramas} fotogramas fuera de 1..={MAX_SERIE}"
            )));
        }
        if tasa_num == 0 || tasa_den == 0 || tasa_num > MAX_TASA || tasa_den > MAX_TASA {
            return Err(ErrorGrafo::ValorInvalido(format!(
                "tasa de serie fuera de cotas: {tasa_num}/{tasa_den}"
            )));
        }
        let mut salida = Vec::with_capacity(fotogramas);
        for i in 0..fotogramas {
            let ticks = primer_tick
                .checked_add(i as i64)
                .ok_or_else(|| ErrorGrafo::ValorInvalido("tick de serie desbordado".into()))?;
            salida.push(self.evaluar_en(
                pistas,
                RationalTime {
                    ticks,
                    rate_num: tasa_num,
                    rate_den: tasa_den,
                },
            )?);
        }
        Ok(salida)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn cerca(a: f64, b: f64, tolerancia: f64) -> bool {
        (a - b).abs() <= tolerancia
    }

    #[test]
    fn catalogo_cubre_las_seis_familias_sin_duplicados() {
        let catalogo = catalogo_acoplamientos();
        assert_eq!(catalogo.len(), 6);
        let mut ids: Vec<&str> = catalogo.iter().map(|a| a.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 6);
        for acoplamiento in catalogo {
            assert!(!acoplamiento.destinos.is_empty(), "{}", acoplamiento.id);
            assert!(!acoplamiento.descripcion.is_empty());
            assert!(plantilla(acoplamiento.id).is_some(), "{}", acoplamiento.id);
        }
        assert!(plantilla("no_existe").is_none());
        // Cada destino prometido existe como dominio en su plantilla.
        for acoplamiento in catalogo {
            let g = plantilla(acoplamiento.id).unwrap();
            assert!(
                g.nodos().iter().any(|n| n.dominio == acoplamiento.origen),
                "{} sin origen",
                acoplamiento.id
            );
            for destino in acoplamiento.destinos {
                assert!(
                    g.nodos().iter().any(|n| n.dominio == *destino),
                    "{} sin destino {}",
                    acoplamiento.id,
                    destino.etiqueta()
                );
            }
        }
    }

    #[test]
    fn canonico_determinista_y_orden_respeta_aristas() {
        let g = grafo_canonico();
        let entradas = [("frecuencia_hz", 880.0), ("tracking_x", 0.4)];
        let a = g.evaluar(&entradas).unwrap();
        let b = g.evaluar(&entradas).unwrap();
        assert_eq!(a, b, "misma entrada, mismos bits");
        assert_eq!(a.orden.len(), g.nodos().len());
        let posicion = |id: &str| a.orden.iter().position(|n| n == id).unwrap();
        for arista in g.aristas() {
            assert!(
                posicion(&arista.desde) < posicion(&arista.hacia),
                "{} debe preceder a {}",
                arista.desde,
                arista.hacia
            );
        }
        // Sin entradas también evalúa: cada señal parte de su base.
        assert!(g.evaluar(&[]).unwrap().valor("musica_tempo_bpm").is_some());
    }

    #[test]
    fn ciclo_y_autobucle_se_nombran_con_camino() {
        let mut g = GrafoCreativo::nuevo();
        for id in ["a", "b", "c"] {
            nodo(
                &mut g,
                id,
                id,
                Dominio::Generico,
                "0..1",
                0.0,
                1.0,
                0.0,
                Escala::Lineal,
            );
        }
        arista(&mut g, "a", "b", Curva::Lineal, 1.0);
        arista(&mut g, "b", "c", Curva::Lineal, 1.0);
        assert_eq!(g.detectar_ciclo(), None);
        arista(&mut g, "c", "a", Curva::Lineal, 1.0);
        assert_eq!(
            g.detectar_ciclo(),
            Some(vec!["a".into(), "b".into(), "c".into(), "a".into()])
        );
        assert!(matches!(g.orden_topologico(), Err(ErrorGrafo::Ciclo(_))));
        assert!(matches!(g.evaluar(&[]), Err(ErrorGrafo::Ciclo(_))));
        // Quitar una arista rompe el ciclo: el gesto es reversible.
        assert!(g.desconectar("c", "a"));
        assert!(!g.desconectar("c", "a"));
        assert!(g.evaluar(&[]).is_ok());

        let mut h = GrafoCreativo::nuevo();
        nodo(
            &mut h,
            "x",
            "x",
            Dominio::Generico,
            "0..1",
            0.0,
            1.0,
            0.0,
            Escala::Lineal,
        );
        arista(&mut h, "x", "x", Curva::Lineal, 1.0);
        assert_eq!(h.detectar_ciclo(), Some(vec!["x".into(), "x".into()]));
    }

    #[test]
    fn orden_topologico_desempata_por_insercion() {
        let mut g = GrafoCreativo::nuevo();
        for id in ["z", "m", "a"] {
            nodo(
                &mut g,
                id,
                id,
                Dominio::Generico,
                "0..1",
                0.0,
                1.0,
                0.0,
                Escala::Lineal,
            );
        }
        arista(&mut g, "z", "a", Curva::Lineal, 1.0);
        assert_eq!(g.orden_topologico().unwrap(), vec!["z", "m", "a"]);
    }

    #[test]
    fn frecuencia_dirige_tipografia_y_particulas_en_log() {
        let g = plantilla("frecuencia_tipografia_particulas").unwrap();
        let grave = g.evaluar(&[("frecuencia_hz", 110.0)]).unwrap();
        let agudo = g.evaluar(&[("frecuencia_hz", 4_400.0)]).unwrap();
        assert!(
            agudo.valor("tipografia_escala").unwrap() > grave.valor("tipografia_escala").unwrap()
        );
        assert!(
            agudo.valor("particulas_emision").unwrap() > grave.valor("particulas_emision").unwrap()
        );
        // Logarítmico: cada octava suma lo mismo en normalizado.
        let nodo = g.nodo("frecuencia_hz").unwrap();
        let octava1 = nodo.normalizar(880.0) - nodo.normalizar(440.0);
        let octava2 = nodo.normalizar(1_760.0) - nodo.normalizar(880.0);
        assert!(cerca(octava1, octava2, 1e-12));
    }

    #[test]
    fn montaje_dirige_tempo_e_intensidad_musical() {
        let g = plantilla("montaje_musica").unwrap();
        let tranquilo = g
            .evaluar(&[("montaje_cortes_min", 6.0), ("montaje_energia", 0.2)])
            .unwrap();
        let frenetico = g
            .evaluar(&[("montaje_cortes_min", 48.0), ("montaje_energia", 0.95)])
            .unwrap();
        assert!(
            frenetico.valor("musica_tempo_bpm").unwrap()
                > tranquilo.valor("musica_tempo_bpm").unwrap()
        );
        assert!(
            frenetico.valor("musica_intensidad").unwrap()
                > tranquilo.valor("musica_intensidad").unwrap()
        );
        assert!(frenetico.valor("musica_tempo_bpm").unwrap() <= 180.0);
    }

    #[test]
    fn fonemas_posan_labios_y_cierran_bilabial() {
        let g = plantilla("fonemas_labial").unwrap();
        let (apertura, redondez) = ClaseFonema::Bilabial.senales();
        let bilabial = g
            .evaluar(&[("fonema_apertura", apertura), ("fonema_redondez", redondez)])
            .unwrap();
        assert!(bilabial.valor("labial_cierre").unwrap() > 0.99);
        assert!(bilabial.valor("labial_apertura").unwrap() < 0.05);
        let (apertura, redondez) = ClaseFonema::VocalAbierta.senales();
        let vocal = g
            .evaluar(&[("fonema_apertura", apertura), ("fonema_redondez", redondez)])
            .unwrap();
        assert!(vocal.valor("labial_apertura").unwrap() > 0.85);
        assert!(vocal.valor("labial_cierre").unwrap() < 0.1);
        let (apertura, redondez) = ClaseFonema::VocalRedondeada.senales();
        let redondeada = g
            .evaluar(&[("fonema_apertura", apertura), ("fonema_redondez", redondez)])
            .unwrap();
        assert!(redondeada.valor("labial_redondez").unwrap() > 0.85);
    }

    #[test]
    fn fisica3d_suena_como_foley() {
        let g = plantilla("fisica3d_foley").unwrap();
        let suave = g
            .evaluar(&[
                ("impacto_energia_j", 2.0),
                ("impacto_velocidad_ms", 1.0),
                ("material_rugosidad", 0.1),
            ])
            .unwrap();
        let fuerte = g
            .evaluar(&[
                ("impacto_energia_j", 150.0),
                ("impacto_velocidad_ms", 25.0),
                ("material_rugosidad", 0.9),
            ])
            .unwrap();
        assert!(fuerte.valor("foley_nivel_db").unwrap() > suave.valor("foley_nivel_db").unwrap());
        assert!(fuerte.valor("foley_brillo_hz").unwrap() > suave.valor("foley_brillo_hz").unwrap());
        assert!(fuerte.valor("foley_aspereza").unwrap() > suave.valor("foley_aspereza").unwrap());
        assert!(fuerte.valor("foley_nivel_db").unwrap() <= 0.0);
    }

    #[test]
    fn color_tine_la_textura_acustica() {
        let g = plantilla("color_textura_acustica").unwrap();
        let apagado = g
            .evaluar(&[
                ("color_saturacion", 0.05),
                ("color_luminancia", 0.9),
                ("color_calidez", -0.8),
            ])
            .unwrap();
        let vivo = g
            .evaluar(&[
                ("color_saturacion", 0.95),
                ("color_luminancia", 0.1),
                ("color_calidez", 0.8),
            ])
            .unwrap();
        assert!(
            vivo.valor("textura_aspereza").unwrap() > apagado.valor("textura_aspereza").unwrap()
        );
        // Oscuro = denso; cálido = brillante.
        assert!(
            vivo.valor("textura_densidad").unwrap() > apagado.valor("textura_densidad").unwrap()
        );
        assert!(vivo.valor("textura_brillo").unwrap() > apagado.valor("textura_brillo").unwrap());
    }

    #[test]
    fn tracking_arrastra_mascara_luz_y_espacio() {
        let g = plantilla("tracking_mascara_luz_espacial").unwrap();
        let e = g
            .evaluar(&[
                ("tracking_x", 0.6),
                ("tracking_y", -0.25),
                ("tracking_escala", 2.0),
                ("tracking_confianza", 0.9),
            ])
            .unwrap();
        assert!(cerca(e.valor("mascara_x").unwrap(), 0.6, 1e-12));
        assert!(cerca(e.valor("mascara_y").unwrap(), -0.25, 1e-12));
        assert!(cerca(e.valor("luz_x").unwrap(), 0.6, 1e-12));
        assert!(cerca(e.valor("espacializacion_pan").unwrap(), 0.6, 1e-12));
        assert!(e.valor("mascara_opacidad").unwrap() > 0.9);
        // Sin confianza la máscara se desvanece en vez de saltar.
        let perdido = g.evaluar(&[("tracking_confianza", 0.0)]).unwrap();
        assert!(cerca(
            perdido.valor("mascara_opacidad").unwrap(),
            0.0,
            1e-12
        ));
        // Más grande en cuadro = más cerca en el espacio.
        let lejos = g.evaluar(&[("tracking_escala", 0.2)]).unwrap();
        assert!(
            e.valor("espacializacion_distancia_m").unwrap()
                < lejos.valor("espacializacion_distancia_m").unwrap()
        );
    }

    #[test]
    fn sensibilidad_analitica_contra_diferencia_finita() {
        // Cadena de segundo orden del canónico:
        // montaje_energia → musica_intensidad → particulas_emision.
        let g = grafo_canonico();
        let base = [("montaje_energia", 0.5), ("frecuencia_hz", 440.0)];
        let analitica = g
            .sensibilidad("montaje_energia", "particulas_emision", &base)
            .unwrap();
        let paso = 1e-6;
        let mas = g
            .evaluar(&[("montaje_energia", 0.5 + paso), ("frecuencia_hz", 440.0)])
            .unwrap()
            .valor("particulas_emision")
            .unwrap();
        let menos = g
            .evaluar(&[("montaje_energia", 0.5 - paso), ("frecuencia_hz", 440.0)])
            .unwrap()
            .valor("particulas_emision")
            .unwrap();
        let finita = (mas - menos) / (2.0 * paso);
        assert!(analitica > 0.0);
        assert!(cerca(analitica, finita, 1e-3), "{analitica} vs {finita}");
        // Directa con curva potencia y normalización logarítmica.
        let directa = g
            .sensibilidad("frecuencia_hz", "tipografia_escala", &base)
            .unwrap();
        let mas = g
            .evaluar(&[("montaje_energia", 0.5), ("frecuencia_hz", 440.0 + 0.01)])
            .unwrap()
            .valor("tipografia_escala")
            .unwrap();
        let menos = g
            .evaluar(&[("montaje_energia", 0.5), ("frecuencia_hz", 440.0 - 0.01)])
            .unwrap()
            .valor("tipografia_escala")
            .unwrap();
        assert!(cerca(directa, (mas - menos) / 0.02, 1e-6));
    }

    #[test]
    fn sensibilidad_saturada_sin_camino_y_propia() {
        let g = grafo_canonico();
        // Intensidad musical saturada: ya no transmite a partículas.
        let saturada = g
            .sensibilidad(
                "montaje_energia",
                "particulas_emision",
                &[("montaje_energia", 1.0), ("montaje_cortes_min", 60.0)],
            )
            .unwrap();
        assert_eq!(saturada, 0.0);
        // Sin camino entre dominios: cero exacto, no ruido.
        assert_eq!(
            g.sensibilidad("color_saturacion", "musica_tempo_bpm", &[])
                .unwrap(),
            0.0
        );
        // La propia señal se mueve uno a uno si no satura.
        assert_eq!(
            g.sensibilidad("tracking_x", "tracking_x", &[]).unwrap(),
            1.0
        );
        // El pan sigue al tracking uno a uno.
        assert!(cerca(
            g.sensibilidad("tracking_x", "espacializacion_pan", &[])
                .unwrap(),
            1.0,
            1e-12
        ));
    }

    #[test]
    fn afectados_por_sigue_solo_dependencias() {
        let g = grafo_canonico();
        let afectados = g.afectados_por("tracking_x").unwrap();
        for esperado in ["mascara_x", "luz_x", "espacializacion_pan"] {
            assert!(afectados.iter().any(|a| a == esperado), "{esperado}");
        }
        assert!(!afectados.iter().any(|a| a == "musica_tempo_bpm"));
        assert!(!afectados.iter().any(|a| a == "tracking_x"));
        // La cadena montaje → música → partículas es transitiva.
        let cadena = g.afectados_por("montaje_energia").unwrap();
        assert!(cadena.iter().any(|a| a == "musica_intensidad"));
        assert!(cadena.iter().any(|a| a == "particulas_emision"));
        assert!(g.afectados_por("no_existe").is_err());
    }

    #[test]
    fn saturacion_se_nombra_y_recorta() {
        let g = plantilla("montaje_musica").unwrap();
        let e = g
            .evaluar(&[("montaje_cortes_min", 60.0), ("montaje_energia", 1.0)])
            .unwrap();
        assert!(e.saturados.iter().any(|s| s == "musica_intensidad"));
        assert_eq!(e.valor("musica_intensidad"), Some(1.0));
        // Entrada externa fuera de rango: se recorta y se nombra.
        let e = g.evaluar(&[("montaje_energia", 5.0)]).unwrap();
        assert_eq!(e.valor("montaje_energia"), Some(1.0));
        assert!(e.saturados.iter().any(|s| s == "montaje_energia"));
    }

    #[test]
    fn errores_nombrados_sin_panicos() {
        let mut g = plantilla("montaje_musica").unwrap();
        assert!(matches!(
            g.agregar_nodo(g.nodo("montaje_energia").unwrap().clone()),
            Err(ErrorGrafo::NodoDuplicado(_))
        ));
        assert!(matches!(
            g.conectar("no_existe", "musica_tempo_bpm", Curva::Lineal, 1.0),
            Err(ErrorGrafo::NodoDesconocido(_))
        ));
        assert!(matches!(
            g.conectar("montaje_cortes_min", "musica_tempo_bpm", Curva::Lineal, 1.0),
            Err(ErrorGrafo::AristaDuplicada { .. })
        ));
        assert!(
            g.conectar(
                "montaje_energia",
                "musica_tempo_bpm",
                Curva::Lineal,
                f64::NAN
            )
            .is_err()
        );
        assert!(
            g.conectar(
                "montaje_energia",
                "musica_tempo_bpm",
                Curva::Potencia(0.0),
                1.0
            )
            .is_err()
        );
        assert!(
            g.conectar(
                "montaje_energia",
                "musica_tempo_bpm",
                Curva::Umbral(2.0),
                1.0
            )
            .is_err()
        );
        assert!(matches!(
            g.evaluar(&[("no_existe", 1.0)]),
            Err(ErrorGrafo::NodoDesconocido(_))
        ));
        assert!(matches!(
            g.evaluar(&[("montaje_energia", 0.5), ("montaje_energia", 0.6)]),
            Err(ErrorGrafo::EntradaDuplicada(_))
        ));
        assert!(g.evaluar(&[("montaje_energia", f64::INFINITY)]).is_err());
        // Nodos imposibles: rango vacío, base fuera, log con mínimo ≤ 0.
        assert!(
            Nodo::nuevo(
                "x",
                "x",
                Dominio::Generico,
                "u",
                1.0,
                1.0,
                1.0,
                Escala::Lineal
            )
            .is_err()
        );
        assert!(
            Nodo::nuevo(
                "x",
                "x",
                Dominio::Generico,
                "u",
                0.0,
                1.0,
                2.0,
                Escala::Lineal
            )
            .is_err()
        );
        assert!(
            Nodo::nuevo(
                "x",
                "x",
                Dominio::Generico,
                "u",
                0.0,
                1.0,
                0.5,
                Escala::Logaritmica
            )
            .is_err()
        );
        assert!(
            Nodo::nuevo(
                "Mal Id",
                "x",
                Dominio::Generico,
                "u",
                0.0,
                1.0,
                0.5,
                Escala::Lineal
            )
            .is_err()
        );
    }

    #[test]
    fn limite_de_nodos_se_abstiene() {
        let mut g = GrafoCreativo::nuevo();
        for i in 0..MAX_NODOS {
            nodo(
                &mut g,
                &format!("n{i}"),
                "n",
                Dominio::Generico,
                "u",
                0.0,
                1.0,
                0.0,
                Escala::Lineal,
            );
        }
        let extra = Nodo::nuevo(
            "extra",
            "extra",
            Dominio::Generico,
            "u",
            0.0,
            1.0,
            0.0,
            Escala::Lineal,
        )
        .unwrap();
        assert!(matches!(g.agregar_nodo(extra), Err(ErrorGrafo::Limite(_))));
    }

    #[test]
    fn persistencia_ida_y_vuelta_exacta_con_digest() {
        let g = grafo_canonico();
        let p = g.persistir();
        let json = serde_json::to_string(&p).unwrap();
        let leido: GrafoPersistido = serde_json::from_str(&json).unwrap();
        assert_eq!(leido, p, "f64 ida y vuelta exacta");
        assert_eq!(leido.digest_sha256(), p.digest_sha256());
        assert_eq!(leido.digest_sha256().len(), 64);
        let g2 = GrafoCreativo::desde_persistido(&leido).unwrap();
        assert_eq!(g2, g);
        let entradas = [("frecuencia_hz", 880.0), ("tracking_x", -0.25)];
        assert_eq!(
            g2.evaluar(&entradas).unwrap(),
            g.evaluar(&entradas).unwrap()
        );
        assert!(p.validar_evaluable().is_ok());
        // Alterar una ganancia cambia el digest: la aprobación no casa.
        let mut alterado = p.clone();
        alterado.aristas[0].ganancia += 1.0;
        assert_ne!(alterado.digest_sha256(), p.digest_sha256());
    }

    #[test]
    fn persistencia_rechaza_alteraciones_nombradas() {
        let p = grafo_canonico().persistir();
        let mut version = p.clone();
        version.version = 99;
        assert!(GrafoCreativo::desde_persistido(&version).is_err());
        let mut duplicado = p.clone();
        duplicado.nodos.push(duplicado.nodos[0].clone());
        assert!(matches!(
            GrafoCreativo::desde_persistido(&duplicado),
            Err(ErrorGrafo::NodoDuplicado(_))
        ));
        let mut rango = p.clone();
        rango.nodos[0].base = 1e9;
        assert!(GrafoCreativo::desde_persistido(&rango).is_err());
        let mut desconocida = p.clone();
        desconocida.aristas[0].hacia = "no_existe".into();
        assert!(matches!(
            GrafoCreativo::desde_persistido(&desconocida),
            Err(ErrorGrafo::NodoDesconocido(_))
        ));
        let mut curva = p.clone();
        curva.aristas[0].curva = Curva::Potencia(99.0);
        assert!(GrafoCreativo::desde_persistido(&curva).is_err());
        // Campo desconocido en el JSON: deny_unknown_fields.
        let json = serde_json::to_string(&p).unwrap();
        let con_extra = json.replacen('{', "{\"extra\":1,", 1);
        assert!(serde_json::from_str::<GrafoPersistido>(&con_extra).is_err());
        // Ciclo a mitad de gesto: se persiste exacto, no se aprueba.
        let mut ciclico = GrafoCreativo::nuevo();
        for id in ["a", "b"] {
            nodo(
                &mut ciclico,
                id,
                id,
                Dominio::Generico,
                "0..1",
                0.0,
                1.0,
                0.0,
                Escala::Lineal,
            );
        }
        arista(&mut ciclico, "a", "b", Curva::Lineal, 1.0);
        arista(&mut ciclico, "b", "a", Curva::Lineal, 1.0);
        let pc = ciclico.persistir();
        assert_eq!(GrafoCreativo::desde_persistido(&pc).unwrap(), ciclico);
        assert!(matches!(pc.validar_evaluable(), Err(ErrorGrafo::Ciclo(_))));
    }

    fn pista_frecuencia() -> PistaSenal {
        // 110 Hz en el fotograma 0 y 440 Hz en el 30, a 30000/1001.
        PistaSenal {
            nodo: "frecuencia_hz".into(),
            tasa_num: 30_000,
            tasa_den: 1001,
            interpolacion: InterpolacionSenal::Lineal,
            claves: vec![
                ClaveSenal {
                    ticks: 0,
                    valor: 110.0,
                },
                ClaveSenal {
                    ticks: 30,
                    valor: 440.0,
                },
            ],
        }
    }

    #[test]
    fn reloj_racional_mismo_instante_mismos_bits_en_otra_tasa() {
        let g = plantilla("frecuencia_tipografia_particulas").unwrap();
        let pistas = [pista_frecuencia()];
        // Fotograma 15 a 29.97 = 15·1001/30000 s = muestra 24024 a 48 kHz
        // exactas (15·1001·48000/30000 = 24024): mismo instante, mismos bits.
        let en_fotograma = g
            .evaluar_en(
                &pistas,
                RationalTime {
                    ticks: 15,
                    rate_num: 30_000,
                    rate_den: 1001,
                },
            )
            .unwrap();
        let en_muestra = g
            .evaluar_en(
                &pistas,
                RationalTime {
                    ticks: 24_024,
                    rate_num: 48_000,
                    rate_den: 1,
                },
            )
            .unwrap();
        assert_eq!(en_fotograma, en_muestra);
        // Punto medio exacto de la pista: (110+440)/2 = 275 Hz.
        let directo = g.evaluar(&[("frecuencia_hz", 275.0)]).unwrap();
        assert_eq!(en_fotograma, directo);
        // Extremos retenidos, nunca extrapolados.
        let antes = pistas[0]
            .valor_en(RationalTime {
                ticks: -10,
                rate_num: 30_000,
                rate_den: 1001,
            })
            .unwrap();
        let despues = pistas[0]
            .valor_en(RationalTime {
                ticks: 9_999,
                rate_num: 30_000,
                rate_den: 1001,
            })
            .unwrap();
        assert_eq!((antes, despues), (110.0, 440.0));
    }

    #[test]
    fn reloj_racional_escalon_y_serie_sin_deriva() {
        let g = plantilla("fonemas_labial").unwrap();
        let pista = PistaSenal {
            nodo: "fonema_apertura".into(),
            tasa_num: 48_000,
            tasa_den: 1,
            interpolacion: InterpolacionSenal::Escalon,
            claves: vec![
                ClaveSenal {
                    ticks: 0,
                    valor: 0.0,
                },
                ClaveSenal {
                    ticks: 24_000,
                    valor: 0.95,
                },
            ],
        };
        let serie = g.evaluar_serie(&[pista], 0, 31, 30_000, 1001).unwrap();
        assert_eq!(serie.len(), 31);
        // 0.5 s = fotograma 14.985 a 29.97: el 14 aún cerrado, el 15 abierto.
        assert!(serie[14].valor("labial_cierre").unwrap() > 0.99);
        assert!(serie[15].valor("labial_apertura").unwrap() > 0.85);
        // Serie larga: el fotograma 3000 a 29.97 cae en la muestra
        // 3000·1001·48/30 = 4_804_800 exactas; evaluar ahí da lo mismo.
        let larga = g
            .evaluar_serie(
                &[PistaSenal {
                    nodo: "fonema_apertura".into(),
                    tasa_num: 48_000,
                    tasa_den: 1,
                    interpolacion: InterpolacionSenal::Lineal,
                    claves: vec![
                        ClaveSenal {
                            ticks: 0,
                            valor: 0.0,
                        },
                        ClaveSenal {
                            ticks: 9_609_600,
                            valor: 1.0,
                        },
                    ],
                }],
                3000,
                1,
                30_000,
                1001,
            )
            .unwrap();
        let en_muestra = g
            .evaluar_en(
                &[PistaSenal {
                    nodo: "fonema_apertura".into(),
                    tasa_num: 48_000,
                    tasa_den: 1,
                    interpolacion: InterpolacionSenal::Lineal,
                    claves: vec![
                        ClaveSenal {
                            ticks: 0,
                            valor: 0.0,
                        },
                        ClaveSenal {
                            ticks: 9_609_600,
                            valor: 1.0,
                        },
                    ],
                }],
                RationalTime {
                    ticks: 4_804_800,
                    rate_num: 48_000,
                    rate_den: 1,
                },
            )
            .unwrap();
        assert_eq!(larga[0], en_muestra);
        assert!(cerca(
            larga[0].valor("labial_apertura").unwrap(),
            0.02 + 0.93 * 0.5,
            1e-12
        ));
    }

    #[test]
    fn pistas_invalidas_se_nombran() {
        let g = plantilla("frecuencia_tipografia_particulas").unwrap();
        let instante = RationalTime {
            ticks: 0,
            rate_num: 30,
            rate_den: 1,
        };
        let mut desordenada = pista_frecuencia();
        desordenada.claves.reverse();
        assert!(g.evaluar_en(&[desordenada], instante).is_err());
        let mut desconocida = pista_frecuencia();
        desconocida.nodo = "no_existe".into();
        assert!(matches!(
            g.evaluar_en(&[desconocida], instante),
            Err(ErrorGrafo::NodoDesconocido(_))
        ));
        let duplicada = [pista_frecuencia(), pista_frecuencia()];
        assert!(matches!(
            g.evaluar_en(&duplicada, instante),
            Err(ErrorGrafo::EntradaDuplicada(_))
        ));
        let mut no_finita = pista_frecuencia();
        no_finita.claves[0].valor = f64::NAN;
        assert!(g.evaluar_en(&[no_finita], instante).is_err());
        assert!(g.evaluar_serie(&[pista_frecuencia()], 0, 0, 30, 1).is_err());
        assert!(
            g.evaluar_serie(&[pista_frecuencia()], 0, MAX_SERIE + 1, 30, 1)
                .is_err()
        );
    }
}

//! Métricas reproducibles: latencia, memoria, throughput, calidad y
//! cobertura en un informe con orden determinista (por nombre), para que
//! dos ejecuciones se puedan comparar línea a línea. Lo que no se midió
//! se declara `None`, nunca se rellena con un cero disfrazado.

use std::collections::BTreeMap;

/// Una medición completa de un núcleo o etapa.
#[derive(Clone, Debug, PartialEq)]
pub struct Medicion {
    pub nombre: String,
    /// Latencia por invocación, ms.
    pub latencia_ms: Option<f64>,
    /// Memoria pico, bytes.
    pub memoria_bytes: Option<u64>,
    /// Throughput en unidades del llamador por segundo (píxeles, muestras…).
    pub throughput: Option<f64>,
    /// Calidad 0..=1 según la métrica declarada por el llamador.
    pub calidad: Option<f64>,
    /// Cobertura 0..=1: fracción de casos/entradas que la ruta cubre.
    pub cobertura: Option<f64>,
}

impl Medicion {
    pub fn nueva(nombre: impl Into<String>) -> Self {
        Self {
            nombre: nombre.into(),
            latencia_ms: None,
            memoria_bytes: None,
            throughput: None,
            calidad: None,
            cobertura: None,
        }
    }
}

/// Informe de mediciones indexado por nombre (BTreeMap: orden estable).
#[derive(Clone, Debug, Default)]
pub struct Informe {
    mediciones: BTreeMap<String, Medicion>,
}

impl Informe {
    pub fn nuevo() -> Self {
        Self::default()
    }
    pub fn registrar(&mut self, medicion: Medicion) {
        self.mediciones.insert(medicion.nombre.clone(), medicion);
    }
    pub fn obtener(&self, nombre: &str) -> Option<&Medicion> {
        self.mediciones.get(nombre)
    }
    pub fn len(&self) -> usize {
        self.mediciones.len()
    }
    pub fn is_empty(&self) -> bool {
        self.mediciones.is_empty()
    }

    /// Tabla de texto determinista; `—` para lo no medido.
    pub fn tabla(&self) -> String {
        let mut out = String::from(
            "nombre | latencia_ms | memoria_bytes | throughput/s | calidad | cobertura\n",
        );
        let fmt = |v: Option<f64>| match v {
            Some(v) => format!("{v:.4}"),
            None => "—".to_string(),
        };
        for m in self.mediciones.values() {
            out.push_str(&format!(
                "{} | {} | {} | {} | {} | {}\n",
                m.nombre,
                fmt(m.latencia_ms),
                m.memoria_bytes
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "—".into()),
                fmt(m.throughput),
                fmt(m.calidad),
                fmt(m.cobertura),
            ));
        }
        out
    }

    /// Regresiones frente a otro informe: nombres cuya latencia empeoró
    /// más que `tolerancia` (fracción) o cuya calidad cayó más que ella.
    /// Solo compara lo medido en ambos.
    pub fn regresiones(&self, base: &Informe, tolerancia: f64) -> Vec<String> {
        let mut out = Vec::new();
        for (nombre, m) in &self.mediciones {
            let Some(b) = base.mediciones.get(nombre) else {
                continue;
            };
            let latencia_peor = match (m.latencia_ms, b.latencia_ms) {
                (Some(nueva), Some(vieja)) => nueva > vieja * (1.0 + tolerancia),
                _ => false,
            };
            let calidad_peor = match (m.calidad, b.calidad) {
                (Some(nueva), Some(vieja)) => nueva < vieja - tolerancia,
                _ => false,
            };
            if latencia_peor || calidad_peor {
                out.push(nombre.clone());
            }
        }
        out
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn tabla_determinista_y_regresiones() {
        let mut informe = Informe::nuevo();
        let mut fft = Medicion::nueva("fft-4096");
        fft.latencia_ms = Some(0.05);
        fft.cobertura = Some(1.0);
        informe.registrar(fft);
        informe.registrar(Medicion::nueva("lk-640x360"));
        let tabla = informe.tabla();
        // Orden por nombre, no por registro; lo no medido se declara.
        assert!(tabla.find("fft-4096").unwrap() < tabla.find("lk-640x360").unwrap());
        assert!(tabla.contains("—"));

        let mut despues = Informe::nuevo();
        let mut fft2 = Medicion::nueva("fft-4096");
        fft2.latencia_ms = Some(0.10); // doble: regresión
        despues.registrar(fft2);
        assert_eq!(
            despues.regresiones(&informe, 0.1),
            vec!["fft-4096".to_string()]
        );
        assert!(informe.regresiones(&informe, 0.1).is_empty());
    }
}

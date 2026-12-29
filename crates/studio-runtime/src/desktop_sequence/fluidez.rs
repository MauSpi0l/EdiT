//! Fluidez del timeline: índice espacial por pista y modelo puro de
//! manipulación directa.
//!
//! Antes, cada repintado recorría todos los clips de cada pista
//! (aunque solo se pintaran los visibles) y cada movimiento de
//! arrastre buscaba el borde imán escaneando todos los bordes del
//! montaje: O(N) por fotograma de interfaz con N clips. El índice
//! se construye una vez por revisión (clave: digest del documento)
//! y responde visibles e imán en O(log N + visibles). El resolutor
//! de arrastre es la misma aritmética que vivía en línea en el
//! pintado, extraída a función pura probada contra la referencia
//! de fuerza bruta.

use super::*;
use std::collections::HashMap;

/// Intervalos de una pista ordenados por inicio, con máximo de fin
/// por prefijo para detener el barrido hacia atrás en cuanto ningún
/// clip anterior puede alcanzar la ventana visible (solapes
/// incluidos: un clip largo que empieza antes sigue apareciendo).
#[derive(Default)]
struct IndicePista {
    /// Índices en `track.items`, ordenados por inicio.
    orden: Vec<usize>,
    inicios: Vec<i64>,
    fines: Vec<i64>,
    max_fin_prefijo: Vec<i64>,
}

impl IndicePista {
    fn construir(items: &[douno_core::project_v2::Item]) -> Self {
        let mut orden: Vec<usize> = (0..items.len()).collect();
        orden.sort_by_key(|&i| items[i].timeline.start.ticks);
        let inicios: Vec<i64> = orden
            .iter()
            .map(|&i| items[i].timeline.start.ticks)
            .collect();
        let fines: Vec<i64> = orden
            .iter()
            .map(|&i| items[i].timeline.end_exclusive.ticks)
            .collect();
        let mut max_fin_prefijo = Vec::with_capacity(fines.len());
        let mut maximo = i64::MIN;
        for &fin in &fines {
            maximo = maximo.max(fin);
            max_fin_prefijo.push(maximo);
        }
        Self {
            orden,
            inicios,
            fines,
            max_fin_prefijo,
        }
    }

    /// Clips que intersectan [inicio, fin), en orden de inicio.
    /// Devuelve también cuántos intervalos se examinaron
    /// (denominador de la medición antes/después).
    fn visibles(&self, inicio: i64, fin: i64) -> (Vec<usize>, usize) {
        if fin <= inicio || self.orden.is_empty() {
            return (Vec::new(), 0);
        }
        // Primer clip que empieza en o después de `fin`: fuera.
        let limite = self.inicios.partition_point(|&s| s < fin);
        let mut examinados = 0usize;
        let mut visibles = Vec::new();
        let mut i = limite;
        while i > 0 {
            // Si ni el fin máximo hasta aquí alcanza la ventana,
            // ningún clip anterior puede intersectarla.
            if self.max_fin_prefijo[i - 1] <= inicio {
                break;
            }
            i -= 1;
            examinados += 1;
            if self.fines[i] > inicio {
                visibles.push(self.orden[i]);
            }
        }
        visibles.reverse();
        (visibles, examinados)
    }
}

/// Borde candidato a imán con su orden original de iteración
/// (pista, clip, inicio antes que fin) para desempatar igual que
/// el escaneo lineal anterior.
struct Borde {
    cuadro: i64,
    id: String,
    orden: usize,
}

/// Caché del índice por revisión del documento.
#[derive(Default)]
pub(super) struct Indice {
    digest: String,
    pistas: HashMap<String, IndicePista>,
    bordes: Vec<Borde>,
    bordes_video: Vec<i64>,
    grupos: HashMap<String, Option<String>>,
    pub construcciones: u64,
}

impl Indice {
    pub(super) fn asegurar(&mut self, v: &View) {
        if self.digest == v.status.document_sha256 && !self.pistas.is_empty() {
            return;
        }
        self.digest = v.status.document_sha256.clone();
        self.pistas.clear();
        self.bordes.clear();
        self.bordes_video.clear();
        self.grupos.clear();
        let mut orden = 0usize;
        for track in &v.document.sequence.tracks {
            self.pistas
                .insert(track.id.clone(), IndicePista::construir(&track.items));
            for item in &track.items {
                self.grupos
                    .insert(item.id.clone(), item.linked_group.clone());
                for cuadro in [item.timeline.start.ticks, item.timeline.end_exclusive.ticks] {
                    self.bordes.push(Borde {
                        cuadro,
                        id: item.id.clone(),
                        orden,
                    });
                    if track.role == Role::Video {
                        self.bordes_video.push(cuadro);
                    }
                    orden += 1;
                }
            }
        }
        self.bordes.sort_by_key(|b| (b.cuadro, b.orden));
        self.bordes_video.sort_unstable();
        self.construcciones += 1;
    }

    pub(super) fn visibles(&self, pista: &str, inicio: i64, fin: i64) -> Vec<usize> {
        self.pistas
            .get(pista)
            .map(|p| p.visibles(inicio, fin).0)
            .unwrap_or_default()
    }

    pub(super) fn grupo(&self, id: &str) -> Option<String> {
        self.grupos.get(id).cloned().flatten()
    }

    /// Corte de video anterior/siguiente al cuadro (flechas ↑/↓).
    pub(super) fn corte_video(&self, cuadro: i64, siguiente: bool, limite: i64) -> Option<i64> {
        if siguiente {
            let i = self.bordes_video.partition_point(|&b| b <= cuadro);
            self.bordes_video.get(i).copied().filter(|&b| b < limite)
        } else {
            let i = self.bordes_video.partition_point(|&b| b < cuadro);
            i.checked_sub(1).map(|i| self.bordes_video[i])
        }
    }

    /// Borde más cercano a `cuadro` dentro de `radio`, excluyendo
    /// los del clip arrastrado. Mismo desempate que el escaneo
    /// lineal: menor distancia, luego orden original; el cuadro 0
    /// compite como borde extra al final del orden.
    pub(super) fn borde_cercano(
        &self,
        cuadro: i64,
        radio: i64,
        excluir: Option<&str>,
    ) -> Option<i64> {
        self.borde_cercano_contando(cuadro, radio, excluir).0
    }

    fn borde_cercano_contando(
        &self,
        cuadro: i64,
        radio: i64,
        excluir: Option<&str>,
    ) -> (Option<i64>, usize) {
        let mut examinados = 0usize;
        let mut mejor: Option<(i64, usize, i64)> = None; // (distancia, orden, cuadro)
        let considerar = |mejor: &mut Option<(i64, usize, i64)>, candidato: i64, orden: usize| {
            let distancia = (candidato - cuadro).abs();
            if distancia <= radio && mejor.is_none_or(|(d, o, _)| (distancia, orden) < (d, o)) {
                *mejor = Some((distancia, orden, candidato));
            }
        };
        let centro = self.bordes.partition_point(|b| b.cuadro < cuadro);
        let mut i = centro;
        while i < self.bordes.len() && self.bordes[i].cuadro - cuadro <= radio {
            examinados += 1;
            let b = &self.bordes[i];
            if excluir != Some(b.id.as_str()) {
                considerar(&mut mejor, b.cuadro, b.orden);
            }
            i += 1;
        }
        let mut i = centro;
        while i > 0 && cuadro - self.bordes[i - 1].cuadro <= radio {
            i -= 1;
            examinados += 1;
            let b = &self.bordes[i];
            if excluir != Some(b.id.as_str()) {
                considerar(&mut mejor, b.cuadro, b.orden);
            }
        }
        considerar(&mut mejor, 0, usize::MAX);
        (mejor.map(|(_, _, cuadro)| cuadro), examinados)
    }
}

/// Entrada del modelo de manipulación directa: todo lo que el
/// gesto necesita, sin egui. `borde` es -1 inicio, 0 mover, 1 fin.
#[derive(Clone, Copy)]
pub(super) struct Arrastre {
    pub borde: i8,
    pub inicio: i64,
    pub fin: i64,
    pub origen_x: f32,
    pub escala: f32,
    pub iman: bool,
    pub cuadros_secuencia: i64,
    pub inicio_nativo: bool,
}

/// Cuadro candidato del arrastre: desplazamiento absoluto desde el
/// origen de presión (incluida la suelta), imán a bordes y límites
/// de duración mínima. Idéntico al cálculo en línea anterior.
pub(super) fn resolver_candidato(
    a: &Arrastre,
    puntero_x: f32,
    borde_iman: impl Fn(i64, i64) -> Option<i64>,
) -> i64 {
    let base = if a.borde == 1 { a.fin } else { a.inicio };
    let limite = if a.inicio_nativo {
        a.cuadros_secuencia.saturating_add(54000)
    } else {
        a.cuadros_secuencia
    };
    let mut cuadro = (base + ((puntero_x - a.origen_x) / a.escala).round() as i64).clamp(0, limite);
    if a.iman {
        let radio = (7. / a.escala).ceil().clamp(1., 60.) as i64;
        if let Some(borde) = borde_iman(cuadro, radio) {
            cuadro = borde.min(a.cuadros_secuencia);
        }
    }
    match a.borde {
        -1 => cuadro.min(a.fin - 1),
        1 => cuadro.max(a.inicio + 1),
        _ => {
            if a.inicio_nativo {
                cuadro
            } else {
                cuadro.min(a.cuadros_secuencia - 1)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, inicio: i64, fin: i64) -> douno_core::project_v2::Item {
        let fps = douno_core::time::Rate::FPS_30;
        douno_core::project_v2::Item {
            id: id.into(),
            source: Source::Media("asset".into()),
            timeline: douno_core::time::TimeRange::new_timeline(
                douno_core::time::RationalTime::new(inicio, fps).unwrap(),
                douno_core::time::RationalTime::new(fin, fps).unwrap(),
            )
            .unwrap(),
            source_range: douno_core::time::TimeRange::new_timeline(
                douno_core::time::RationalTime::new(0, fps).unwrap(),
                douno_core::time::RationalTime::new(fin - inicio, fps).unwrap(),
            )
            .unwrap(),
            linked_group: None,
            locked: false,
            effects: vec![],
        }
    }

    /// Generador determinista (LCG) para la comparación con la
    /// referencia de fuerza bruta sin dependencias nuevas.
    fn serie(semilla: u64, n: usize) -> Vec<u64> {
        let mut estado = semilla;
        (0..n)
            .map(|_| {
                estado = estado
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                estado >> 33
            })
            .collect()
    }

    #[test]
    fn visibles_e_iman_iguales_a_fuerza_bruta_con_solapes() {
        let numeros = serie(42, 4000);
        let mut items = Vec::new();
        for (i, par) in numeros.chunks(2).enumerate() {
            let inicio = (par[0] % 5000) as i64;
            let duracion = 1 + (par[1] % 400) as i64;
            items.push(item(&format!("clip-{i}"), inicio, inicio + duracion));
        }
        let indice = IndicePista::construir(&items);
        for ventana in [(0, 100), (1234, 1400), (4990, 6000), (2500, 2501)] {
            let (visibles, _) = indice.visibles(ventana.0, ventana.1);
            let mut esperado: Vec<usize> = items
                .iter()
                .enumerate()
                .filter(|(_, i)| {
                    i.timeline.start.ticks < ventana.1 && i.timeline.end_exclusive.ticks > ventana.0
                })
                .map(|(i, _)| i)
                .collect();
            esperado.sort_by_key(|&i| items[i].timeline.start.ticks);
            assert_eq!(visibles, esperado, "ventana {ventana:?}");
        }
    }

    #[test]
    fn ventana_pequena_examina_ordenes_menos_que_el_escaneo() {
        // 20 000 clips secuenciales: antes cada repintado examinaba
        // los 20 000; la ventana de 10 clips examina ~10.
        let items: Vec<_> = (0..20_000)
            .map(|i| item(&format!("clip-{i}"), i * 30, i * 30 + 30))
            .collect();
        let indice = IndicePista::construir(&items);
        let (visibles, examinados) = indice.visibles(300_000, 300_300);
        assert_eq!(visibles.len(), 10);
        assert!(examinados <= 12, "examinados {examinados} de 20000");
        eprintln!(
            "fluidez visibles: examinados {examinados} de {} clips (antes {})",
            items.len(),
            items.len()
        );
    }

    #[test]
    fn iman_igual_a_escaneo_lineal_y_acotado() {
        let mut indice = Indice::default();
        indice.digest = "prueba".into();
        let mut orden = 0;
        for i in 0..20_000i64 {
            for cuadro in [i * 30, i * 30 + 30] {
                indice.bordes.push(Borde {
                    cuadro,
                    id: format!("clip-{i}"),
                    orden,
                });
                orden += 1;
            }
        }
        indice.bordes.sort_by_key(|b| (b.cuadro, b.orden));
        for cuadro in [0, 15, 300_007, 599_999] {
            let (borde, examinados) = indice.borde_cercano_contando(cuadro, 7, Some("clip-10000"));
            // Referencia lineal con el mismo desempate.
            let esperado = indice
                .bordes
                .iter()
                .filter(|b| b.id != "clip-10000")
                .map(|b| (b.cuadro, b.orden))
                .chain([(0, usize::MAX)])
                .filter(|(c, _)| (*c - cuadro).abs() <= 7)
                .min_by_key(|(c, o)| ((*c - cuadro).abs(), *o))
                .map(|(c, _)| c);
            assert_eq!(borde, esperado, "cuadro {cuadro}");
            assert!(examinados <= 8, "examinados {examinados} de 40000 bordes");
        }
        eprintln!("fluidez imán: examinados ≤8 de 40000 bordes (antes 40000)");
    }

    #[test]
    fn resolutor_arrastre_limites_e_iman() {
        let base = Arrastre {
            borde: 0,
            inicio: 100,
            fin: 160,
            origen_x: 200.,
            escala: 2.,
            iman: false,
            cuadros_secuencia: 1000,
            inicio_nativo: false,
        };
        let sin_iman = |_: i64, _: i64| None;
        // Desplazamiento absoluto: +40 px a 2 px/cuadro = +20.
        assert_eq!(resolver_candidato(&base, 240., sin_iman), 120);
        // Mover no pasa del último cuadro.
        assert_eq!(resolver_candidato(&base, 100_000., sin_iman), 999);
        // Recorte de inicio: duración mínima 1.
        let inicio = Arrastre { borde: -1, ..base };
        assert_eq!(resolver_candidato(&inicio, 100_000., sin_iman), 159);
        // Recorte de fin: duración mínima 1.
        let fin = Arrastre { borde: 1, ..base };
        assert_eq!(resolver_candidato(&fin, -100_000., sin_iman), 101);
        // Imán: el borde cercano manda y se acota a la secuencia.
        let con_iman = Arrastre { iman: true, ..base };
        assert_eq!(
            resolver_candidato(&con_iman, 240., |cuadro, radio| {
                assert_eq!(radio, 4);
                Some(cuadro + 3)
            }),
            123
        );
    }
}

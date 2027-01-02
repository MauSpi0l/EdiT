//! Resistencia: proyecto sintético de 8 h, 14 pistas, material heterogéneo
//! (fps/resoluciones/codecs mezclados). Solo modelo: sin videos.
use crate::modelo::{Clip, Fuente, Pista, Proyecto, TICKS_POR_SEGUNDO};
use crate::rng::Rng;

pub const DURACION_8H_TICKS: i64 = 8 * 3600 * TICKS_POR_SEGUNDO;

const FPS: [(u32, u32); 5] = [
    (24000, 1001),
    (25, 1),
    (30000, 1001),
    (50, 1),
    (60000, 1001),
];
const RESOLUCIONES: [(u32, u32); 6] = [
    (1280, 720),
    (1920, 1080),
    (2560, 1440),
    (3840, 2160),
    (7680, 4320),
    (720, 1280),
];
const CODECS_VIDEO: [&str; 6] = ["h264", "hevc", "prores", "ffv1", "dnxhr", "av1"];
const CODECS_AUDIO: [&str; 4] = ["aac", "opus", "pcm", "flac"];

pub fn generar_8h(semilla: u64) -> Proyecto {
    let mut rng = Rng::new(semilla);
    let mut proyecto = Proyecto::nuevo("resistencia-8h");
    // 8 pistas de video + 6 de audio.
    for t in 0..14u16 {
        proyecto.agregar_pista(Pista {
            id: t,
            nombre: if t < 8 {
                format!("V{}", t + 1)
            } else {
                format!("A{}", t - 7)
            },
            audio: t >= 8,
        });
    }
    let mut id = 1u64;
    for pista in 0..14u16 {
        let audio = pista >= 8;
        let mut cursor: i64 = 0;
        while cursor < DURACION_8H_TICKS {
            // Clips de 2 a 14 s: decenas de miles de clips en total.
            let duracion = rng.rango_i64(2 * TICKS_POR_SEGUNDO, 14 * TICKS_POR_SEGUNDO);
            let duracion = duracion.min(DURACION_8H_TICKS - cursor);
            if duracion <= 0 {
                break;
            }
            let (fps_num, fps_den) = FPS[rng.below(FPS.len())];
            let (ancho, alto) = RESOLUCIONES[rng.below(RESOLUCIONES.len())];
            let codec = if audio {
                CODECS_AUDIO[rng.below(CODECS_AUDIO.len())]
            } else {
                CODECS_VIDEO[rng.below(CODECS_VIDEO.len())]
            };
            proyecto.clips.push(Clip {
                id,
                pista,
                inicio: cursor,
                duracion,
                fuente_inicio: rng.rango_i64(0, 3600 * TICKS_POR_SEGUNDO),
                fuente: Fuente {
                    hash: format!("{:064x}", rng.next_u64()),
                    codec: codec.into(),
                    fps_num,
                    fps_den,
                    ancho,
                    alto,
                    audio,
                },
                nombre: format!("clip-{id}"),
            });
            id += 1;
            cursor += duracion;
            // Huecos ocasionales en pistas no principales.
            if pista > 0 && rng.below(10) == 0 {
                cursor += rng.rango_i64(TICKS_POR_SEGUNDO, 5 * TICKS_POR_SEGUNDO);
            }
        }
    }
    proyecto.reordenar();
    proyecto.reconstruir_ids();
    proyecto
}

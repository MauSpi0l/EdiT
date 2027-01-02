# edit-analysis: presupuesto de rendimiento y gates

Crate `douno-edit-analysis` (multicámara, escenas, proxy/LOD, propuestas):
determinista, offline, sin IA. Este documento fija su presupuesto medible.

## Cómo medir

```sh
cargo run --release --locked -p douno-edit-analysis --bin edit-bench
cargo run --release --locked -p douno-edit-analysis --bin edit-bench -- --gate
```

Banco propio, sin criterion: entradas sintéticas deterministas (semilla
fija), calentamiento, mediana y p95 por operación. Mide tiempo de CPU
del proceso (`/proc/self/stat` en Linux), no wall time: en máquina
compartida el wall time mide a los vecinos (medido: p95 wall variaba
5× entre corridas con load ~15; el tiempo CPU repitió estable). La
resolución del tick es 10 ms, así que las operaciones rápidas se
repiten dentro de cada muestra y se divide. `--gate` sale con
código 1 si algún p95 supera su gate. El banco también verifica
corrección en cada corrida: offset multicámara exacto en muestras y
cortes de escena contra verdad sintética; si eso falla, el banco falla
antes de medir.

## Gates (p95, release)

Los gates son techos de regresión para una máquina clase CI compartida,
no promesas de producto. Se fijaron con holgura sobre la medición de
referencia de abajo; bajarlos exige una medición nueva en máquina de
referencia dedicada, no optimismo.

| Operación | Unidad | Gate p95 |
|---|---|---|
| `multicam_direct_pcm` | par, 10k muestras, búsqueda ±4000 | 100 ms |
| `multicam_envelope_pcm` | par, 200k muestras, búsqueda ±96000 | 100 ms |
| `scenes_96x54` | 600 frames | 40 ms |
| `scenes_1920x1080` | 30 frames luma | 1000 ms |
| `proxy_plan` | 10000 planes | 30 ms |
| `downscale_4k_to_960x540` | 1 frame | 40 ms |
| `proposal_summarize` | 10000 propuestas | 10 ms |

## Complejidad declarada

- Multicámara directo: O(lags × solape), acotado por presupuesto de
  trabajo interno (96M multiplicaciones); por encima, envolvente
  O(lags/hop × frames/hop) + refinamiento PCM O(hop × 16k). Memoria
  O(n) por sumas prefijas.
- Escenas: O(frames × píxeles) una pasada; histogramas O(frames × bins).
  A resolución de análisis (96×54) es despreciable; a 1080p domina la
  lectura de luma, por eso el gate es por secuencia, no por frame.
- Proxy/LOD: O(escalera) = O(1). Downscale box: O(píxeles fuente).
- Propuestas: O(n) el resumen de lote.

## Medición de referencia

2026-12-28, VM compartida (1.5 CPU de cuota, otros paquetes compilando,
load 11–16 durante la medición), Rust 1.95.0 release, tiempo CPU.
Dos corridas consecutivas, valores estables entre ambas:

| Operación | Mediana | p95 | Corrección verificada en el banco |
|---|---|---|---|
| `multicam_direct_pcm` | 20 ms | 20 ms | offset 1733, error 0 muestras, score 1.0000 |
| `multicam_envelope_pcm` | 10 ms | 20 ms | offset 54321, error 0 muestras |
| `scenes_96x54` | 8 ms | 9–10 ms | cortes [150,300,450], precisión 1.000, recall 1.000 |
| `scenes_1920x1080` | 260 ms | 260–290 ms | corte [15] = verdad |
| `proxy_plan` | 7–8 ms | 9–11 ms | plan 960×540 |
| `downscale_4k_to_960x540` | 8 ms | 9–10 ms | — |
| `proposal_summarize` | <0.1 ms | 0.1 ms | review_items 1000/10000 |

Pendiente honesto: repetir en máquina de referencia dedicada con
material real (la precisión/recall y los offsets de arriba son sobre
sintético con semilla fija; no certifican material de cámara).

## Reglas

1. Ninguna operación nueva entra sin fila en esta tabla y medición en
   el banco.
2. Si un gate se supera, se optimiza o se justifica con medición nueva
   en este documento; nunca se sube el gate en silencio.
3. La confianza de las propuestas es heurística declarada, no
   probabilidad calibrada (ver `proposal.rs`).

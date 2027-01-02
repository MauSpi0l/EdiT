# Auditoría de módulos — regresión `fisico` e inventario (2026-12-30)

Paquete secuencial 1-2-6 sobre `consol/integracion-20261230`.
Método: objetos git locales + escaneo de alcanzabilidad de
declaraciones `mod` (el mismo que ahora corre como test) + grep de
referencias entre crates. Sin subir, sin videos.

## 1. Regresión y SHA

| Hecho | Evidencia |
|---|---|
| Head consol al empezar | `e2502dd6c7ac8cf8c910f9d885d9436baaaa24fc` |
| Commit con `fisico.rs` | `0e411ebdc26f58899fce278b3ed332278382c0a8` («Telemetría física y planificador transversal», worktree `EdiT-prof-telemetria`) |
| Ancestro de consol | No (`merge-base --is-ancestor` = falso) |
| Base común | `48118a294d453366155a52d6f7466fb672027513`, padre directo de `0e411eb`; consol avanzó 6 commits por el otro lado |
| Blob original | `0e411eb:crates/performance/src/fisico.rs` = `2c3d287f934aa1d6b607fe300729949c70eacb90`, 1470 líneas, 14 tests |
| Blob reincorporado | `73c51ae6f51583d08f0c9ff6c27647f998a24342`, 1635 líneas, 16 tests (14 originales + 2 de unificación) |
| PR #141 remoto `fe960b8` | **No verificable desde este worktree**: el objeto no existe localmente (`git cat-file` falla). Queda como dato del encargo, no como hecho comprobado aquí |

La regresión no fue un archivo huérfano: el archivo **no existía**
en consol y nada fallaba. Por eso el cierre es doble: reincorporar
y dejar un test que falle si un `.rs` queda sin declarar.

## 2. Reincorporación unificada (sin duplicar planificadores)

Consol ya había cerrado parte de las mismas brechas por otro lado
(`299fc3d`: presupuesto continuo, Pareto medido, matriz de
certificación, `total_mib`/`parse_vm_stat_mib`). Copiar `fisico`
tal cual habría duplicado tres planificadores. Unificación:

| Pieza | Antes (duplicado) | Ahora (única) |
|---|---|---|
| Magnitud de presupuesto | `fisico` escalaba `adaptativo::presupuesto` (RAM instalada) por factores de presión; consol interpolaba continuo sobre libre real | `adaptativo::presupuesto_desde_disponible` manda; `MuestreadorMemoria::presupuesto_dinamico` solo pone topes estables por presión con histéresis y expone la base en `continuo` |
| Dominancia Pareto medida | `fisico::pareto_fisico` y `adaptativo::pareto_medido`, dos dominancias | `pareto_medido` es la única; `pareto_fisico` convierte `CandidatoFisico`→`CandidatoMedido`, delega y declara `MEDIDO_RAPL`/`NOT_MEASURED`. Cambio de semántica declarado: la energía cuenta por pares medidos (antes solo si todos la tenían); el estado sigue exigiendo todos para decir `MEDIDO_RAPL` |
| Backpressure de capacidad | `ColaTransversal` con `Vec` propio; `adaptativo::ColaAcotada` aparte | `ColaTransversal` almacena en `ColaAcotada` (extendida con `iter`/`remover`/`is_empty`, `Clone`/`Debug`); dominio/clase/deadline/aging/reparto siguen en `fisico` |
| Memoria libre | `crate::available_mib` por comando del SO (PowerShell/`vm_stat`) y FFI en `fisico` | FFI de `fisico::leer_memoria_libre` preferente también en `adaptativo::detectar`; el comando queda solo como respaldo declarado (lo usa `linear-render`) |
| Banco/telemetría | Banco de kernels con entrada y resumen propios de otros módulos, sin volcado | Entrada `telemetria::GeneradorDeterminista`, resumen `ejecutor::resumir_banco`, nuevo `registrar_en_telemetria` (p95 como muestra; vatios solo si RAPL midió energía en un intervalo) y `muestra_fisica()` que junta `adaptativo::muestra_real` + memoria FFI + Apple/Metal + estado RAPL |

`pub mod fisico` en `crates/performance/src/lib.rs`. Invariante
intacto: `final_escala == 1.0` siempre.

## 3. Inventario de módulos huérfanos

Test nuevo `crates/performance/tests/modulos_huerfanos.rs`: todo
`.rs` de `crates/*` (+ `tools/*` y `providers/*` con Cargo.toml;
`third_party/` vendored fuera a propósito) debe ser alcanzable
desde una raíz (`src/lib.rs`, `src/main.rs`, `src/bin/*`,
`tests/*`, `examples/*`, `benches/*`, `build.rs`, `path=` de
Cargo.toml) siguiendo `mod nombre;` y `#[path = "..."]`. Falla
nombrando huérfanos y declaraciones sin archivo.

Resultado al cerrar: **568 archivos auditados, 0 huérfanos**
(563 de `crates/*` antes del paquete + `fisico.rs` + el propio
test + 2 de `tools/craft-media-bridge` + 1 de
`providers/audio-semantic`). Prueba negativa ejecutada: un
`huerfano_temporal.rs` sin declarar hizo fallar el test
nombrándolo; retirado, vuelve a verde.

Por crate (`.rs` totales = alcanzables): studio-runtime 195,
linear-render 108, media-io 50, color 24, estabilidad 24,
audio-analysis 23, export 23, nucleos 21, performance 17,
cli 11, corrientes 11, motion-graphics 9, edit-analysis 8,
style-reference 8, gen-audio 6, raw-frontera 5, rules 3,
session 3, core 12, timeline 2, motion-analysis 1, voice-detect 1.

## 4. Desconectadas (sin consumidor fuera de `performance`)

Referencias `douno_performance::<módulo>` desde otros crates:

| Módulo | Refs externas | Consumidor real |
|---|---|---|
| `planificador` | 6 | linear-render (gpu/residencia), studio-runtime (Precision/Predictor) |
| raíz (`Policy`/`Governor`/`detect`/`choose`/`available_mib`) | varias | studio-runtime, linear-render, export, cli |
| `adaptativo`, `telemetria`, `ejecutor`, `memoria`, `vram`, `ir`, `ir_optimizacion`, `ir_unificado`, `fisico` | 0 | solo tests/ejemplos internos (`certificacion_adaptativa`, `banco_4k60`, `banco_ir`, `vram`) e interconexión dentro del crate |

Es decir: la capacidad adaptativa/física está medida en crate,
**no cableada a superficie Luma/DOUNO ni al render**. La cola
transversal no gobierna aún color/VFX/audio/render reales y el
selector de kernel medido no alimenta ningún kernel de producción.
Ese cableado es el frente siguiente, no este paquete.

## 5. Redundantes que quedan (nombradas, no resueltas aquí)

- `ir_optimizacion` redefine `Telemetria`, `ResumenTelemetria`,
  `InformeBanco` (también en `telemetria`), `Kernel` (también en
  `ir`) y `planificar` (también en `ejecutor`). `ir_unificado`
  ya conecta `ir`↔`ir_optimizacion`; la telemetría duplicada no.
- `Presupuesto` ×2 con semántica distinta: `adaptativo` (RAM/
  caché/tile) vs `planificador` (tiempo de fotograma/VRAM).
  Nombre colisionante, conceptos distintos.
- Tres candidatos Pareto: `adaptativo::Candidato` (modelo
  determinista, `energia_rel`), `CandidatoMedido` (medido) y
  `fisico::CandidatoFisico` (kernel+RAPL). La dominancia ya es
  única para los medidos; el de modelo sigue aparte a propósito.
- `presupuesto` por escalones (anclas) y `presupuesto_desde_disponible`
  continuo: el continuo interpola las anclas del primero; no son
  dos verdades, pero conviven dos API.
- `Arena` en `adaptativo` y en `nucleos::planificacion`.
- `crate::available_mib`/`total_mib` por comando del SO frente a
  FFI de `fisico`: ahora respaldo declarado, no fuente principal.

## 6. Parciales / frontera honesta

- Solo target `x86_64-unknown-linux-gnu` instalado: el FFI de
  Windows (`GlobalMemoryStatusEx`) y macOS
  (`host_statistics64`, Metal) **no compila aquí**; queda tras
  `cfg` sin verificar en este paquete. En Linux sí mide:
  total 7997 MiB, disponible 819 MiB en la corrida de tests.
- RAPL: `/sys/class/powercap` vacío en esta VM → energía
  `NOT_MEASURED` nombrada; parser/delta/wraparound testeados con
  fixtures.
- Kernels: escalar/SSE4.2/AVX2/AVX-512 ejecutados bit-exactos en
  AMD EPYC 9D25; NEON detectado por `adaptativo` pero kernel no
  ejecutado aquí (`ganancia_ruta(Neon)` abstiene). p95 muy
  ruidoso bajo contención de la VM (la ruta elegida por p95 fue
  SSE4.2 pese a mejor p50 AVX2): la elección por medición es
  honesta, la medición en esta VM es débil.
- `NOT_MEASURED` declarados por módulo de `performance`:
  fisico 25, ir_optimizacion 15, adaptativo 14, telemetria 10,
  lib 6, vram 3, memoria 2, ir 1. Son abstenciones nombradas,
  no huecos silenciosos.
- Sin cablear a superficie (ver §4): nada de esto se siente aún
  en el escritorio de Mau.

## 7. Evidencia de tests

Rust 1.95.0 (`~/.rustup/toolchains/1.95.0-*/bin`), `-j2`,
`CARGO_TARGET_DIR=~/workspace/audits/.cargo-target`:

- `cargo test -p douno-performance`: lib 68/0/0 (16 de `fisico`),
  `certificacion_adaptativa` 1/0, `modulos_huerfanos` 1/0,
  `vram` 5/0. Total crate 75 pasados, 0 fallos, 0 ignorados.
- Prueba negativa del inventario ejecutada y revertida (§3).
- Suite completa del workspace no corrida en este paquete.

# BY MAUCHRYS — Consolidación total y auditoría PR-003

**Fecha:** 7 de diciembre de 2026. **Base:** 0.9.3 R2 + PR-002 (Time) + PR-003 (Project). **Estado:** snapshot acumulativo de desarrollo, no nuevo release certificado.

## 1. Qué se entrega

Este paquete reúne el workspace completo del último avance que entregaste, conserva sus 15 crates, 78 archivos Rust y Cargo.lock, recupera material omitido de R2, incluye los snapshots históricos y el ejecutable Windows de la base R2. La raíz del ZIP es el workspace activo: no se necesita ensamblar parches. `distribution/windows-r2/` es la aplicación compilada anterior, NO una compilación de PR-003. `history/` contiene archivos de referencia, no dependencias de ejecución. No se añadió código funcional ni se modificaron archivos Rust de PR-003 durante la consolidación.

Fuentes revisadas: tus cuatro adjuntos (PR002, PR003, portátil y documento maestro), el ZIP histórico Tiempo2 verificado y las ramas de GitHub. El documento maestro adjunto coincide byte por byte con el incluido en PR003. El PR002 embebido coincide byte por byte con el PR002 adjunto. No se recuperaron secretos ni modelos privados. No hay Rust/Cargo disponible en este entorno; no se ha recompilado el paquete consolidado. Se verificaron CRC, hashes, igualdad de fuentes, parseo de TOML/JSON y presencia del binario PE de referencia.

## 2. Git: qué hay realmente publicado

Repositorio: https://github.com/MauSpi0l/EdiT. Consulta de ramas y PRs en esta interacción: diez ramas, cero pull requests en la respuesta de GitHub. La rama `main` permanece en `155d5542803030d62936ad1d2b2d7dd20221fb14`; `development/0.9.3` en `06d7432339b814b7517cf518df8cd01329b4d2c0`; `closure/time-2` en `a0d2326d0ba8d60f954b373c8828f84d6d8ea1d2`. Los PR-002/003 son nombres de paquetes locales, no PR publicados en ese repositorio según la consulta. No se ha cambiado ninguna rama. La base de Git se reconstruye mediante cinco ZIP; las huellas de objetos Git de esos cinco archivos coinciden con las de los archivos locales. Los 90 archivos Rust, manifiestos Cargo y shaders reconstruidos coinciden exactamente con R2 verificada.

| Archivo Git de origen | Git blob SHA-1 |
|---|---|
| `090-ci-source.zip` | `a2d9b4dd6e93009903ca177642d6bfe5592053bf` |
| `091-overlay-final.zip` | `80d82865a89cc1fa5ad3411e3fc70f822343f11e` |
| `092-overlay.zip` | `78ff8c42330e47ac3e2387727ee61eb6e68821b5` |
| `093-overlay.zip` | `eebd9c5fddf05806f2f045ad84abbfe7d198c24a` |
| `093-r2-ci-transfer.md` | `0855642afaadcfedc8e33245973eb3769ab4ec7b` |

### Cambios acumulados frente a la base Git

Archivos de código modificados (6):
- `crates/core/Cargo.toml`
- `crates/core/src/lib.rs`
- `crates/rules/src/lib.rs`
- `crates/studio-runtime/src/lib.rs`
- `crates/studio-runtime/src/main.rs`
- `crates/timeline/src/lib.rs`

Archivos de código nuevos (6):
- `crates/core/src/clock.rs`
- `crates/core/src/project_v2.rs`
- `crates/core/src/time.rs`
- `crates/core/tests/clock.rs`
- `crates/studio-runtime/src/migration.rs`
- `crates/studio-runtime/tests/migration.rs`

Ningún archivo de código de la base Git falta en PR003. Se repusieron 13 archivos históricos, incluidos los cinco de la demo R2 en `demo/time2-r2/`. La demo activa PR003 se conserva intacta. Los documentos de validación restaurados describen sus revisiones originales, no la nueva. El script histórico de 0.9.1 queda como referencia, no como gate de PR003.

## 3. Estado real de los PR

| PR | Capacidad | Evidencia y alcance |
|---|---|---|
| PR-001 | Reproducibilidad | Parcial: existe Cargo.lock resuelto con Rust 1.85. Falta toolchain/CI oficial con lock y proveedor multimedia versionado. |
| PR-002 | Tiempo racional | Código `clock.rs`, `time.rs`, tests. Soporta tasas 24000/1001, 30000/1001 y 60000/1001 en el dominio ampliado. Conserva compatibilidad histórica. Fronteras absolutas de muestras evitan deriva. No habilita toda edición fraccional ni el render de Studio a fps racional. |
| PR-003 | Schema 2 | `project_v2.rs`: secuencia, assets por hash, pistas Video/Dialogue/Music/Graphics, IDs, vínculos A/V, rangos y validación. `migration.rs`: preservación original, huellas, remapeo de estilos y comandos migrate/check/restore. Distintas pistas admiten simultaneidad en el modelo. La proyección v1 exige equivalencia; rechaza ediciones v2 incompatibles. NO es todavía la timeline canónica de la UI/render. |
| PR-004 | Transacciones | No implementado por estos avances. Conectar core/timeline/session al documento v2 y a la interfaz. |
| PR-005/006 | Compositor global / interfaz | Pendientes. El renderer todavía prepara un proyecto por plano. |
| PR-007/008 | GPU / HDR | Pendientes; las pruebas operativas de R2 fallaron. |

### Evidencia contenida en PR002/003 (logs suministrados por el usuario)

- PR002: 127 pruebas aprobadas + 6 E2E explícitas (54.22 s); 21 pruebas de core en release; check cruzado MSVC. No ejecución Windows.
- PR003: **134 pruebas aprobadas + 6 E2E** explícitas (50.77 s). `cargo build --workspace --locked` en Linux, checks cruzados MSVC del workspace, desktop y desktop+native-audio. No enlace ni ejecución Windows del nuevo código. Tres advertencias del escritorio con audio nativo. Estos resultados se verifican leyendo los logs adjuntos, no ejecutando nuevamente las pruebas.
- Migración demo PR003: 360 frames, 576000 muestras por canal; el JSON restaurado tiene la misma huella que el original. Video decodificado igual entre proyecciones de la demo; audio final decodificado distinto entre repeticiones. PCM por plano coincide, dos premixes v1/v2 coinciden entre sí y otro v1 difiere: la causa no está demostrada. NO certificar paridad bit a bit de audio v1/v2.
- El último frame de la prueba de preview PR003 registra 221 ms (R2 en Windows: 107 ms). Entornos distintos, no es una regresión medida en igualdad de condiciones ni un p95. Todavía falta medir scrubbing caliente <50 ms.

### CI histórica independientemente confirmada

- R2: https://github.com/MauSpi0l/EdiT/actions/runs/47898446038 — 6/6 E2E y build Windows, −15.95 LUFS en producción sintética.
- Compilación opciones: https://github.com/MauSpi0l/EdiT/actions/runs/47898446422 — GPU/CPAL compilan.
- Prueba operativa: https://github.com/MauSpi0l/EdiT/actions/runs/47911442234 — GPU estricta falló (`Pipeline is invalid`), HDR conform rechazó etiquetas; los pasos permitían continuar, por lo que el workflow verde no implica éxito de ambas capacidades. No se ha reparado ese fallo en PR003.
- Ejecutable portátil: 7,022,592 bytes, SHA-256 `c53123c59747eac0b8fc959a26f588b66e8186fed2b26f49138cd3b2c22d45cd`. Coincide con artefacto R2 descargado de CI. No contiene PR002/003.

## 4. Inventario tecnológico y qué queda en piloto

El inventario exhaustivo de los quince motores sigue en el documento maestro incluido. En esta revisión se preservan los crates `core`, `timeline`, `session`, `media-io`, `audio-analysis`, `motion-analysis`, `voice-detect`, `rules`, `color`, `linear-render`, `motion-graphics`, `export`, `performance`, `cli`, `studio-runtime`. El avance nuevo cambia el dominio temporal y editorial, no todos los motores.

- Operativo en pruebas R2/PR003: montaje SDR secuencial, render H.264 mediante FFmpeg, composición lineal CPU, títulos vectoriales por plano, restauración espectral calibrada, mezcla de referencia, máster adaptativo, caché de audio/video, batch DAG, preview persistente y migración/restore.
- Integración parcial: multipista en dominio, trims históricos, journal, keyframes, VFX, PTS/VFR, proxies, rampas sin diálogo, transporte CPAL, música/beat map. No atribuir a UI lo que solo existe en kernel/CLI.
- Piloto o bloqueo: GPU strict, HDR timeline, separación vocal/neuronal y reverberación avanzada, óptico sin Python, composición global, captions ASR, codecs alternativos, interoperabilidad, rendimiento físico. Python permanece como investigación y ruta histórica, no requisito del binario Rust estable.

## 5. Comparación competitiva — estimación explícita, no benchmark

Se evalúan 12 dominios de un NLE de escritorio, con énfasis en trabajo local, no el universo entero de Adobe Creative Cloud. Escala 0–4: 0 ausente; 1 prototipo/kernel/modelo o ruta parcial no plenamente operativa; 2 función integrada pero restringida; 3 flujo profesional relativamente amplio documentado; 4 referencia de amplitud y madurez dentro del alcance elegido. El nivel de FilmCraft es una lectura de su documentación, no una prueba ejecutada. Premiere = 4 por definición de referencia por dominio, no una declaración de que sea perfecto. Pesos propuestos por criticidad editorial; no son los pesos oficiales de FilmCraft. Las notas de nuestro programa se asignan conservadoramente según el código y la evidencia. No se puntúan por número de líneas ni por cantidad de crates. Los decimales son aritméticos, no precisión estadística.

| Dominio | Peso | Nuestro PR003 (0–4) | FilmCraft (0–4) | Premiere (0–4) | Razón de nuestra nota |
|---|---:|---:|---:|---:|---|
| Edición multipista, trims y secuencias | 18% | 1 | 3 | 4 | El modelo v2 valida pistas; Studio proyecta a v1. No hay edición global ni export multipista. |
| Medios, códecs, PTS y proxies | 10% | 2 | 3 | 4 | FFmpeg, PTS/VFR, Y4M/PCM y caché; integración de proxies/relink y hardware incompleta. |
| Color y gestión cromática | 10% | 2 | 3 | 4 | SDR lineal, LUT y máster adaptativo probados; scopes/UI y HDR de timeline pendientes. |
| Audio, mezcla y restauración | 10% | 2 | 3 | 4 | DSP estéreo y mezcla compartida probados; buses, sync físico y modelos pendientes. |
| Motion Graphics, texto y captions | 10% | 2 | 3 | 4 | Títulos vectoriales y animación por plano; sin comps globales, shaping completo ni ASR. |
| VFX, máscaras, retime y tracking | 9% | 1 | 2 | 4 | Kernels y estilos integrados parcialmente; roto interactiva y flujo óptico nativo pendientes. |
| GPU, reproducción y rendimiento | 8% | 1 | 3 | 4 | Preview persistente; GPU estricta falló; no benchmark de 1080p sostenido. |
| Exportación y control de entrega | 7% | 2 | 3 | 4 | MP4 SDR y hash de revisión; no catálogo de entregas profesional ni HDR validado. |
| Persistencia, organización y recuperación | 6% | 1 | 3 | 4 | Journal histórico y migración reversible; UI todavía no usa sesión canónica. |
| Interoperabilidad y colaboración | 5% | 0 | 2 | 4 | Sin intercambio OTIO/AAF/XML operativo ni colaboración multiusuario. |
| Automatización e inteligencia editorial | 4% | 1 | 2 | 4 | Planificador y DAG de trabajos; análisis histórico no unificado, propuestas no canónicas. |
| Distribución, estabilidad y UX | 3% | 1 | 3 | 4 | Binario R2 compilado; PR003 sin binario, sin prueba física de escritorio. |

Fórmula: `S = Σ peso × nivel / 4`. Índice de nuestro proyecto = **35.5/100**; FilmCraft = **70.5/100** en esta rúbrica; referencia Premiere = 100/100. Por tanto, **≈ 36% respecto a Premiere y ≈ 50% respecto a FilmCraft**, en el alcance elegido. Rango orientativo de juicio: 30–40% frente a Premiere y 40–60% frente a FilmCraft. No es porcentaje de código completado, de rendimiento, de valor comercial ni de probabilidad de lanzamiento. Cambios de peso y de exigencia pueden modificarlo sustancialmente. No se ha probado FilmCraft y Premiere en el mismo hardware. Un benchmark comparativo requeriría mismos medios, tareas, máquina y parámetros.

FilmCraft declara por separado una amplitud de funciones de ~86% y una preparación para trabajo real de ~56% respecto a Premiere 26.5.2, en su medición del 10 de octubre, con revisión documental del 15 de noviembre de 2026. No multiplicar esas cifras por nuestro índice: son metodologías diferentes. FilmCraft documenta edición/trimming, multicam, color, gráficos/captions, audio, códecs y exportación, pero también brechas de estabilidad, formatos y aceleración. Premiere documenta edición basada en texto, máscaras, herramientas de color, gráficos adaptables, mezcla, separación asistida, reencuadre y colaboración. No todos los servicios o aceleradores están disponibles en todas las configuraciones. Fuentes externas verificadas al 7 de diciembre:

- FilmCraft: https://github.com/storytold/filmcraft/blob/main/docs/target-app-parity.md
- FilmCraft roadmap: https://github.com/storytold/filmcraft/blob/main/ROADMAP.md
- FilmCraft arquitectura: https://github.com/storytold/filmcraft/blob/main/docs/architecture.md
- Adobe Premiere funcionalidades: https://www.adobe.com/products/premiere/features.html
- Adobe notas del 6 de diciembre de 2026: https://helpx.adobe.com/premiere/desktop/whats-new/release-notes.html

### Qué nos acerca realmente a los competidores

El mayor salto no viene de añadir 100 efectos, sino de pasar de un modelo importable a una secuencia canónica editable y renderizable. Si solo edición multipista subiera de 1 a 3, sumaría 9 puntos al índice. Si además GPU/reproducción pasara de 1 a 3, serían otros 4 puntos. Son simulaciones bajo esta rúbrica, no compromisos de resultado. Nuestra ventaja potencial consiste en automatización local editable, respiración narrativa, restauración/mezcla compartida y variantes, no en afirmar superioridad general. Premiere tiene una ventaja significativa en la amplitud de autoría, media y ecosistema; FilmCraft ofrece una referencia modular Rust que conviene adoptar selectivamente.

## 6. Código prioritario: siguiente incremento, PR-004

No crear otro runtime. Aprovechar `core/project_v2.rs`, `timeline`, `session`, `migration.rs`, `desktop.rs`. El modelo V2 es actualmente una proyección verificable; si se cambia, Studio lo rechaza en vez de descartar ediciones. Eso es correcto para no perder datos, pero impide editar multipista. PR004 debe introducir comandos sobre V2 y persistirlos, sin convertir a V1 tras cada operación.

1. Separar `Document` canónico de `original_v1` (conservado como procedencia). Mantener una revisión persistente por documento, `schema` y migraciones explícitas. Añadir límites de cantidad/tamaño y validación referencial. No alterar IDs existentes ni romper el importador.
2. Crear contrato de transacción sobre V2 (`expected_revision`, `idempotency_key`, operaciones, impacto). Implementar Move/Split/Trim en primer orden, incluyendo grupos A/V, locks, intervalos, fronteras absolutas de muestras. Usar aritmética comprobada. Reutilizar primitivas de `timeline`; no forzar los tipos v2 a caber en v1 sin un adapter seguro. Rechazar transacción completa al fallar una operación. Guardar journal y snapshots con hash; recuperación tras crash. Pruebas de conflicto, undo/redo, roundtrip y persistencia. Aún no se ha escrito ese código.
3. Conectar una operación de escritorio y CLI al mismo servicio; si el render global aún no existe, marcar las operaciones incompatibles como no renderizables y no intentar proyectarlas silenciosamente. Mantener ruta Compatible para v1 y documentos v2 equivalentes.
4. PR005: `prepare_sequence`, índice de intervalos, fuentes activas, capas por pista, títulos que atraviesan cortes y mezcla por bloques. La UI no puede adelantarse al modelo. Caso de aceptación: dos videos superpuestos, música y diálogo, título transversal; editar, deshacer, cerrar/reabrir, exportar, verificar frames/muestras. Resolver paridad audio con repeticiones, capturar FFmpeg/versiones, condiciones, hashes PCM antes/después y normalización; no cambiar tolerancias para esconder diferencias.
5. PR006: timeline gráfica con operaciones manuales, snap, zoom, mute/solo/lock, waveform; proxy y seek p95. PR007/008: diagnóstico Naga/WGSL antes de reflect, scopes de error, CPU fallback reportado, HDR con JSON completo de ffprobe y override autorizado. No suprimir gates. PR009: contrato de provider y prueba acotada craft-libs contra FFmpeg. Luego motion independiente, audio graph, caption/ASR y automatización por artefactos. Mantener los seis E2E existentes y agregar gates por capacidad.

**Definición de listo:** código en workspace completo, compilación locked, unitarias y E2E, documentación de limitaciones, hashes y resultado verificable. No sumar puntos de madurez por una propuesta o por el mero hecho de compilar. Mantener R2 como fallback hasta que el nuevo ejecutable sea compilado y validado.

## 7. Ejecución y compilación

Descomprime el ZIP. Para usar el programa ya compilado: `distribution/windows-r2/INICIAR.cmd`; FFmpeg/ffprobe/ffplay compatibles deben estar disponibles según LEEME.md. `VALIDAR.cmd` verifica la ruta local. No requiere Python ni Rust para ejecutar ese binario. Para trabajar sobre PR003, instalar Rust MSVC, Visual Studio Build Tools y FFmpeg, después ejecutar `BUILD-STUDIO.cmd` desde la raíz y `START-STUDIO.cmd`. El lockfile existente se conserva. Pruebas desde raíz:

```powershell
cargo build --workspace --locked
cargo test --workspace --locked
cargo test --locked -p douno-studio --test production -- --ignored --nocapture
cargo build --release --locked -p douno-studio --features desktop,native-audio
```

Consultar `docs/PR-003/README.md` para migrar/restaurar la demo. El ejecutable nuevo debe compilarse, el antiguo no debe renombrarse como PR003. Los proveedores neurales/pesos y FFmpeg no se distribuyen automáticamente. La versión actual no es un instalador autónomo ni un sustituto completo de Premiere.

## 8. Integridad y provenance

`CONSOLIDATION-MANIFEST.json` registra hashes SHA-256 de cada archivo incluido antes de crear el manifiesto; el propio manifiesto queda excluido para evitar autorreferencia. Los ZIP históricos son archivos inactivos; los nombres de versión se conservan salvo el antiguo nombre de 0.1.0, renombrado únicamente para archivo histórico. No se han modificado sus contenidos. La fuente activa usa el nombre y versión de Cargo 0.9.3 como en PR003. El MD maestro original está intacto en `docs/`. Los recibos de validación anteriores son históricos, no certificación nueva. No se han publicado los nuevos PR en GitHub en esta interacción.

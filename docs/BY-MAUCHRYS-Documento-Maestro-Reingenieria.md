# BY MAUCHRYS — Documento maestro de reingeniería

> **Nota de obsolescencia (2026-12-28):** este documento describe la arquitectura dual Rust 1.85/1.95. Desde la migración a Rust 1.95.0 + edition 2024 hay un solo toolchain para todo el workspace; lo aquí descrito sobre convivencia/separación de toolchains ya no aplica. Se conserva como registro histórico. Ver docs/CORRIENTES.md.


> **Producto:** douno · BY MAUCHRYS  
> **Base técnica:** 0.9.3 R2, cierre operativo SDR del tiempo 2  
> **Fecha de auditoría:** 7 de diciembre de 2026  
> **Naturaleza:** actualización de arquitectura, especificación de desarrollo incremental y hoja de ruta competitiva.  
> **Estado:** documento de planificación técnica; no constituye una nueva versión del software.

## 0. Resumen ejecutivo

La prioridad ha cambiado. No necesitamos otro editor, ni otra colección de módulos experimentales: necesitamos convertir las capacidades ya desarrolladas en un sistema de producción único. La ventaja competitiva no está en acumular efectos, sino en reducir el trabajo repetitivo sin quitarle al editor el control sobre las decisiones creativas.

La versión 0.9.3 R2 constituye una base real: el núcleo Rust completo pasó las pruebas del workspace en Windows, seis pruebas de producción pasaron y se obtuvo un ejecutable x64. El montaje SDR, la composición vectorial, el DSP espectral, el caché y la entrega aprobada funcionan en escenarios de CI. Sin embargo, el programa todavía no ofrece la experiencia multipista completa de un NLE profesional. La ejecución estricta GPU y la comprobación de entrega HDR posterior fallaron. La restauración neuronal y la sincronización física audiovisual no están certificadas.

La decisión estructural es **convertir el modelo multipista histórico en la única fuente de verdad de Studio**, manteniendo el formato anterior como importador. Alrededor de ese modelo debemos integrar un grafo audiovisual, proveedores sustituibles, comandos transaccionales y un planificador editorial que respete intención, respiración, diálogo, composición y ritmo. Esto permitirá que edición, efectos, animación, audio, automatización y agentes actúen sobre los mismos datos y no sobre representaciones divergentes.

**Objetivo inmediato:** conseguir una secuencia multipista editable, reproducible y exportable con el mismo modelo y el mismo compositor. No iniciar otro ciclo de versiones que solo añada demostraciones. La versión estable queda congelada como referencia y cada incremento debe preservar sus seis pruebas integrales.

### Premisas no negociables

- Windows x64 primero; equipos con gráficos integrados y sin NVIDIA deben poder editar y exportar.
- Rust como runtime. Python es válido para investigación y pruebas, nunca obligatorio para abrir el producto o ejecutar las funciones ofrecidas como nativas.
- Local-first: el proyecto y sus medios se conservan bajo control del usuario. Los modelos neuronales se instalan bajo demanda, no se cargan al iniciar.
- Ruta tecnológica C: usar proveedores maduros donde aporten valor, reemplazarlos de forma progresiva cuando exista una ventaja medida. No reinventar un códec solo para eliminar una dependencia.
- Calidad final explícita. La previsualización puede ser aproximada; un fallback no debe degradar silenciosamente el máster.
- Entregas acumulativas compilables. Código, manifiestos, lockfile, documentación, pruebas y recibo de construcción deben corresponder a la misma revisión.
- No presentar una hipótesis estética, una métrica sintética o una compilación exitosa como validación de producción profesional.

---

## 1. Evidencia y alcance de la auditoría

### 1.1 Base reproducible

| Elemento | Evidencia |
|---|---|
| Archivo auditado | `BY-MAUCHRYS-Tiempo2-source-verificado.zip` |
| SHA-256 del ZIP | `daf95e99d30865d330ae0cebfdc98d53832f3357cb49d69298bea4a608f7e2b2` |
| Integridad ZIP | CRC correcto; 231 archivos, 15 crates del workspace |
| Commit del runtime validado | `06d7432339b814b7517cf518df8cd01329b4d2c0` |
| CI de producción | [47898446038](https://github.com/MauSpi0l/EdiT/actions/runs/47898446038) |
| CI de características opcionales | [47898446422](https://github.com/MauSpi0l/EdiT/actions/runs/47898446422) |
| Prueba posterior GPU/HDR | [47911442234](https://github.com/MauSpi0l/EdiT/actions/runs/47911442234) |
| Binario Windows distribuido | 7 022 592 bytes; escritorio y CPAL, sin feature GPU |
| SHA-256 del binario registrado | `c53123c59747eac0b8fc959a26f588b66e8186fed2b26f49138cd3b2c22d45cd` |

Fuentes internas primarias: `Cargo.toml`, `crates/studio-runtime/src/`, `crates/core/src/lib.rs`, `crates/timeline/src/lib.rs`, `crates/session/src/lib.rs`, `crates/linear-render/src/`, `docs/TIME2-VALIDATED.json`, `docs/CONSOLIDATION-093.md` y logs del repositorio `MauSpi0l/EdiT`. Se inspeccionaron los contratos y puntos de integración de la copia local. No se ejecutó nuevamente el binario Windows ni se realizó un benchmark comparativo de aplicaciones comerciales.

### 1.2 Niveles de madurez que utilizaremos

| Nivel | Significado |
|---|---|
| M0 | Propuesta sin implementación |
| M1 | Prototipo/algoritmo aislado o proveedor experimental |
| M2 | Código compilado y probado de manera unitaria |
| M3 | Función integrada con prueba de extremo a extremo |
| M4 | Validada con hardware real, corpus representativo y uso interactivo |
| M5 | Función distribuible, estable, documentada y mantenida |

La escala es por capacidad y configuración, no un porcentaje arbitrario del proyecto. Un compositor puede ser M3 en SDR/CPU y M1 en HDR/GPU. Una interfaz compilada no necesariamente es M4.

### 1.3 Resultados medidos

| Resultado de la R2 | Interpretación |
|---|---|
| 6/6 pruebas de producción | Integración sintética Windows, no certificación cinematográfica |
| 360 fotogramas; −15.95 LUFS | Caso de producción SDR a 30 fps; objetivo −16 LUFS |
| 2 planos de video y 3 de audio reutilizados al cambiar un título | Caché separado de imagen y audio verificado en ese caso |
| 144 000 muestras PCM por canal | Tres segundos a 48 kHz; el cambio de color no alteró el PCM |
| `proof_equal=true`, `decoder_reused=true` | Correspondencia de referencia y reutilización en la prueba definida |
| Último fotograma medido: 107 ms | No es p95, no es FPS sostenido y no cumple aún la meta de scrubbing de 50 ms |
| GPU y CPAL: compilación exitosa | No demuestra ejecución GPU ni latencia de un dispositivo real |

**Corrección de estado importante:** la prueba operativa posterior registra `strict_gpu=failure` y `hdr_single_source=failure`, aunque el workflow completo figura como exitoso por `continue-on-error`. La GPU provocó `Error reflecting bind group 0: Pipeline is invalid`; HDR rechazó los metadatos de origen. El origen exacto de esos fallos no está demostrado todavía. El próximo CI debe tener gates independientes y reportar los fallos como tales. `docs/VALIDATION-093.json` y `docs/TIME2-VALIDATED.json` contienen estados de momentos distintos; se necesita una fuente de verdad de validación asociada al commit.

---

## 2. Qué tenemos técnicamente: inventario de los motores

### 2.1 Workspace y responsabilidades reales

Todos los directorios siguientes son existentes, bajo `crates/`; no son nombres de módulos ya añadidos por este documento.

| Crate | Responsabilidad actual | Madurez y decisión |
|---|---|---|
| `core` | `Project`, `Asset`, `Clip`, `Track`, `Command`, `MusicMap`, `ClipMap`, perfiles y reloj | M2; promover a modelo canónico, extender schema |
| `timeline` | Validación, edición transaccional, split, move, trim, ripple, roll, slip, slide, bloqueo y schedule | M2; conectar directamente con UI y sesión |
| `session` | Journal de revisiones con hash padre, escritor exclusivo, replay, undo/redo | M2; sustituir snapshots de UI, optimizar checkpoints |
| `media-io` | Lectura nativa Y4M/WAV acotada, FFmpeg/ffprobe, PTS/VFR, caché y preview | M2–M3; contrato multimedia y pool persistente |
| `audio-analysis` | FFT, análisis rítmico, tempo adaptativo, restauración espectral y correlación/sync | M2; DSP integrado M3; análisis avanzado y sync fuera del flujo principal |
| `motion-analysis` | Diferencias de cuadros, movimiento y candidatos de escena | M2; convertir a evidencias reutilizables |
| `voice-detect` | Candidatos acústicos de voz | M2; no equivale a transcripción ni separación de hablantes |
| `rules` | Planificación editorial, SFX procedurales y reglas musicales | M2; usar como base del planificador único |
| `color` | LUT, transformaciones y operaciones de color | M2; explicitar dominios y gestión cromática |
| `linear-render` | Compositor, capas, grafos, grading, máscaras, tracking, óptica, retime, proxies, render por mosaicos | M3 SDR CPU; GPU/HDR experimental o fallido |
| `motion-graphics` | Geometría, interpolación, curvas de tiempo, shapes, gradientes y motion blur gráfico | M2–M3; compositor integrado, autoría aún limitada |
| `export` | Rutas de exportación nativas acotadas y proveedores multimedia | M2; unificar delivery con grafo audiovisual |
| `performance` | Recomendación de recursos, histéresis y adaptación de preview | M2; convertirlo en gobernador efectivo de toda la app |
| `cli` | Herramientas históricas: análisis, sincronización, render, pruebas, producción, HDR | M2–M3 según función; fachada sobre servicios compartidos |
| `studio-runtime` | Aplicación Rust, proyectos de planos, connector, preview, mezcla, automatización, UI | M3 en producción SDR; interfaz física pendiente |

### 2.2 Lo que ya está integrado a Studio

`studio-runtime/src/lib.rs` contiene `Shot` y `Project` del schema 1. La app valida proyectos, comprueba huellas de medios, planifica planos, renderiza segmentos, ensambla, genera recibos y publica por hash. Tiene perfiles de 16:9, 9:16, 1:1, 720p y un perfil de prueba. Conserva hasta 500 planos y 30 minutos por secuencia; trabaja a 30 fps en Studio. El core admite 24, 30 y 60 fps enteros, pero no toda tasa racional en la validación actual. El reloj de audio base es 48 kHz.

- `connector.rs`: genera un `douno_core::Project` temporal para cada plano, con pista y clip ID 1. Lee `Style`, valida LUT y aplica el look y la tipografía. Renderiza RGB48 y delega codificación H.264 SDR a FFmpeg.
- `typography.rs`: extrae contornos de fuentes locales mediante `ttf-parser` 0.25.1, crea animaciones vectoriales; no es todavía un motor completo de composición de texto OpenType.
- `preview.rs`: mantiene una solicitud pendiente y un fotograma resultado, descarta generaciones obsoletas y reutiliza un `Engine` si proyecto, plano y modo coinciden. Cambiar de plano o de instancia de proyecto puede reconstruirlo. Fast reduce resolución; Proof parte de las dimensiones de entrega.
- `audio_native.rs` y `audio_mix.rs`: restauración DSP estéreo con calibración de ruido, procesamiento por plano y master compartido. La dinámica/normalización sigue delegada a FFmpeg. Se materializa PCM de sesión en disco.
- `playback.rs`: CPAL 0.15.3, cola de 16 384 frames estéreo f32 (128 KiB de payload), estimación de posición acústica, vaciado al seek. Exige actualmente dispositivo compatible con estéreo f32 a 48 kHz. Los buffers físicos no se pueden retirar retroactivamente.
- `automation.rs`: DAG de trabajos completos con dependencias, límite de 1000, ejecución secuencial y recibos; no es todavía un grafo de ejecución interno por operador.
- `desktop.rs`: egui/eframe 0.31.1 con Glow, inspector, edición de planos, revisión, transporte y tareas; el modelo de edición manual aún no es el núcleo multipista.

### 2.3 Inventario de lo que quedó en piloto

| Capacidad | Código existente | Falta para convertirla en producto |
|---|---|---|
| Music Intelligence | `audio-analysis/{adaptive,recognition,fft}.rs`, `rules/editorial.rs`, `core::MusicMap` | Análisis único desde UI, tempos/compases y secciones con confianza, propuestas editables con locks |
| Voice Intelligence | `voice-detect`, `ClipMap.voice_candidates`, `audio-analysis/sync.rs`, `cli/audio_studio.rs` | Segmentos de voz persistentes, transcripción local opcional, multicámara y sincronización aplicada a pistas |
| DSP Native | `audio-analysis/dsp.rs`, `studio-runtime/audio_native.rs` | EQ paramétrico, compresor, medidores, buses, automatización y evaluación perceptual; mantener espectral calibrado |
| Reverb Intelligence | `scripts/audio_providers.py`, `scripts/dialogue_master.py` y cancelación de eco conocido | WPE/blind dereverb en Rust, control de artefactos, validación con respuestas impulsionales reales |
| Neural Enhancement | Adaptadores/scripts de RNNoise, DeepFilterNet y Demucs | Proveedores nativos opcionales, pesos reales, instalación con hash/licencia, evaluación de inferencia |
| Source Separation | HPSS experimental y adaptador de Demucs | Stems persistentes sincronizados, residual, separación semántica certificada; HPSS no aísla voz |
| Motion Graphics | `motion-graphics/{lib,geometry}.rs`, `studio-runtime/typography.rs`, `scripts/kinetic_type.py` | Composiciones globales, jerarquías, glyph shaping, grapheme clusters, editor de curvas, plantillas parametrizadas |
| VFX | `linear-render/vfx.rs`, `tracking.rs`, `framing.rs`, `scripts/flow_roto.py` | Máscaras editables en visor, tracking temporal, proveedor óptico nativo, manejo de oclusiones y correcciones manuales |
| Adaptive Master | `adaptive_master.rs`, `pro_color.rs`, `looks.rs`, `graph.rs` | Grading por grupo y secuencia, prevención de flicker, scopes e inspector nodal; no confundir heurísticas con comprensión semántica |
| GPU | `linear-render/gpu.rs`, `shaders/tile_blend.wgsl`, `tiles.rs` | Corregir pipeline; gestión de recursos, paridad por operación, textura residente y sincronización |
| HDR | `hdr.rs`, `hdr_delivery.rs`, `scripts/hdr_stack.py` | Ingest con metadata/override explícito, canvas no limitado a [0,1], tone mapping de display y export, composiciones mixtas |
| Proxies/PTS | `media-io/vfr.rs`, `linear-render/source.rs`, `proxy.rs`, `frame_cache.rs`, `scrub.rs` | Relink, GOP seek medido, proxy automático de fondo, LRU global y soporte directo desde Studio |
| Retime | `linear-render/retime.rs` y `framing.rs` | Velocidad con audio de diálogo, pitch, curvas de tiempo, síntesis/interpolación de frames y edición visual |
| Producciones largas | `cli/production.rs`, manifests de escena/toma/ensamblaje | Sequences persistentes, nesting, roll/reels, ensamblaje continuo, QC y timecode |
| Session | `session/src/lib.rs` | Persistencia efectiva de todos los cambios del escritorio, checkpoints, recuperación tras crash |

No debemos confundir los scripts que existen con funciones del ejecutable. Toda migración debe acompañarse de su caso de uso integrado.

---

## 3. Diagnóstico estructural: dos modelos editoriales

### 3.1 El problema principal

La ruta actual de Studio es aproximadamente:

```mermaid
flowchart LR
  A[Studio Project: Vec de Shot] --> B[connector: un core Project por plano]
  B --> C[Compositor lineal SDR]
  C --> D[Segmentos H264]
  A --> E[Audio por plano y premix]
  D --> F[Ensamblaje MP4]
  E --> F
```

Es una arquitectura útil para automatizar videos secuenciales y verificar entregas, pero introduce un límite: no existe una sola timeline global que represente con libertad las capas superpuestas, las transiciones, las pistas de gráficos, los clips de voz y los efectos que atraviesan cortes. Un `native_style` por plano se convierte en una pequeña composición temporal, no en una composición continua de proyecto.

El `core::Project` sí dispone de tracks, clips y comandos, pero `TrackKind` contiene únicamente `Video` y `Audio`. Los estilos y el modelo de sesión tampoco incluyen aún todos los objetos de Studio. No basta con dibujar una timeline multipista en egui: el modelo, sus operaciones y el render deben compartir las mismas invariantes.

### 3.2 Arquitectura objetivo

```mermaid
flowchart TB
  UI[Studio UI] --> BUS[Command Bus con revision esperada]
  CLI[CLI y automatizaciones] --> BUS
  MCP[Agentes locales opcionales] --> BUS
  BUS --> SESSION[Session: journal y snapshots]
  SESSION --> MODEL[Core: proyecto, secuencias, pistas, assets, comps y buses]
  MODEL --> PLAN[Editorial y analysis cache]
  MODEL --> GRAPH[Compilador de grafos AV]
  PLAN --> BUS
  GRAPH --> SCHED[Scheduler con presupuesto]
  SCHED --> MEDIA[Media providers]
  SCHED --> COMP[Color, Motion y VFX]
  SCHED --> AUDIO[DSP y audio graph]
  MEDIA --> COMP
  COMP --> VIEW[Monitor y entrega]
  AUDIO --> VIEW
  VIEW --> QC[Verificacion de entrega]
```

**Fuente de verdad única:** una revisión del proyecto produce una representación derivada del grafo. Ningún plugin, automatización o pantalla modifica directamente los archivos fuente ni la estructura persistida. La UI emite comandos, el dominio valida, la sesión publica y el render consume snapshots inmutables.

Mantener la ruta `Compatible` existente detrás de un adaptador durante la migración. No eliminar su capacidad de abrir proyectos 0.9.x; su eliminación o congelación dependerá de pruebas de paridad funcional.

---

## 4. Comparativa competitiva: FilmCraft, Adobe Premiere y CapCut

### 4.1 Qué debemos aprender de cada uno

**FilmCraft** es referencia de modularidad Rust, división entre modelos, códecs, edición y procesamiento. Su documentación describe códecs y contenedores Rust mediante `craft-media`, `craft-video` y `craft-audio` [S1–S3]. **EffectCraft** complementa la referencia en composición, capas y animación [S4]. Sus capacidades son las descritas por el proyecto; no se probaron aquí ni se garantiza que todas sean de producción.

**Adobe Premiere Pro** es la referencia de continuidad profesional: edición multicámara, proxies/relink, gestión de material, control cromático y herramientas de sonido. Las notas oficiales del 6 de diciembre de 2026 también describen asistencia de IA, mejoras de máscara, separación de voces superpuestas mediante un servicio y otras herramientas generativas [S5–S9]. No debe confundirse esa asistencia con una garantía de calidad o disponibilidad universal. Algunas funciones dependen de versión, hardware, región o servicio.

**CapCut Desktop** es la referencia de facilidad creativa: entrada rápida, subtítulos automáticos, reencuadre, máscaras, eliminación de fondo y animación por keyframes [S10–S11]. La ventaja no consiste necesariamente en implementar cada servicio en nube, sino en lograr un recorrido corto desde el material hasta una pieza terminada y editable.

### 4.2 Matriz de brechas y estrategia

Las columnas de competidores son referencias documentadas, no puntuaciones ni comparaciones de rendimiento. La última columna es la intervención propuesta.

| Eje | BY MAUCHRYS R2 | Referencia competitiva | Intervención |
|---|---|---|---|
| Edición manual | Secuencia de planos; core multipista no expuesto | Premiere: multicámara y gestión de secuencias; FilmCraft: NLE | Timeline canónica, trims, snapping, vinculados A/V, bins |
| Media pesada | PTS y proxies históricos; Studio usa proveedores externos | Premiere: ingest/proxy/relink | Decodificación persistente, proxies versionados y scheduler |
| Texto y captions | Títulos vectoriales básicos | CapCut: captions automáticos; Premiere: asistencia de texto y sonido | Tokens temporales editables, shaping y subtítulos como pistas |
| Velocidad creativa | Tres tratamientos de títulos; planificador de duración | CapCut: flujo rápido, reframe y efectos | Plantillas semánticas, generación de variantes, inspector sencillo |
| Color | SDR lineal, looks y corrección adaptativa | Premiere: gestión de color y espacio de gradación | Transformación de entrada, working space y display explícitos; scopes |
| HDR | Conformación restringida; última prueba fallida | Premiere: gestión y tone mapping de entregas | Pipeline float amplio gamut, validación de nits y tags |
| Voz | DSP calibrado y mix compartido | Premiere: Enhance Speech y separación asistida; CapCut: automatización creativa | Proveedores locales escalables y comparación antes/después |
| VFX | Chroma, máscara y tracking básicos | Premiere: object masks; CapCut: auto cutout | Roto asistida editable y opt-in semántico |
| Motion | Curvas y shapes dentro del compositor | EffectCraft: herramienta dedicada; CapCut: keyframes | Comps independientes, parenting, expresiones acotadas |
| Automatización | DAG secuencial de proyectos | Premiere: AI Assistant y flujos profesionales | Grafo por artefacto, planes auditables y operaciones reversibles |
| Interoperabilidad | JSON propio | Premiere: XML y flujos de intercambio; OTIO en NLEs | OTIO inicial con informe de pérdida |
| Rendimiento | 107 ms último frame del test | Referencia sin benchmark comparable | Medir p50/p95, memoria y latencia física en mismo equipo |

### 4.3 Cómo podríamos mejorar frente a ambos

1. **Control profesional sin fricción:** dos niveles de autoría (rápido y avanzado) sobre el mismo modelo. Un preset aplicado en modo rápido se abre como parámetros y nodos en modo avanzado. No crear dos programas.
2. **Montaje que respira:** automatización editable que prioriza inteligibilidad y continuidad antes del beat. Reservar espacio de lectura, evitar cortes en palabras y permitir pausas expresivas.
3. **Producción por familias:** una secuencia base genera variantes verticales, horizontales, teaser, subtítulos y adaptaciones de marca; cada variante deriva de una revisión y conserva overrides propios.
4. **Local y adaptativo:** análisis pesado separado del render interactivo, modelos opcionales y perfiles de recursos. Si el usuario no instala IA, siguen disponibles las herramientas matemáticas y manuales.
5. **Reproducibilidad y control:** todos los cambios se expresan como comandos, las decisiones automáticas son inspeccionables, los originales son inmutables y la entrega se valida. Esto es una hipótesis de diferenciación, no una afirmación de superioridad actual.

---

## 5. Código que necesitamos ahora mismo — P0

Esta sección es un backlog implementable. Los nombres de módulos nuevos y contratos a continuación son **propuestas**, no archivos que existan ya. No pegar todos los ejemplos sin adaptación; deben reconciliarse con las APIs, errores y dependencias reales. Mantener el número de crates salvo que el límite de responsabilidades justifique una extracción posterior.

### P0-01. Fijar la baseline y reparar la reproducibilidad de compilación

**Modificar:** `.github/workflows/core.yml` y los workflows de `MauSpi0l/EdiT`, manifiestos raíz y `docs/`.

- Congelar R2 y obtener `Cargo.lock` desde una compilación conocida; no está en el ZIP auditado. Declarar toolchain verificado mediante `rust-toolchain.toml` después de medir la versión mínima real. Los manifiestos declaran Rust 1.85, pero las pruebas emplean `stable`, no certifican el MSRV.
- Usar una única fuente de código para el build; actualmente GitHub recompone ZIP base + overlays. Materializar el workspace completo en una rama de trabajo para revisión normal de diffs, o conservar un manifiesto de composición con huellas y prueba de igualdad hasta que se complete esa migración.
- CI separado: workspace/CPU, producción, escritorio, GPU estricta, HDR, CPAL físico/manual, análisis de dependencias. Para GPU/HDR no usar `continue-on-error` como señal de éxito; guardar estado `not_available`, `failed`, `passed`, `not_run` con evidencia.
- Fijar versión y hash de FFmpeg probada. Registrar `ffmpeg -version`, configuración, filtros/encoders disponibles y rutas directas. No usar un shim de launcher como proceso de streaming.
- Mantener el artefacto 0.9.3 R2 operativo y los seis casos E2E como puertas de regresión. Actualizar una sola matriz de capacidades a partir de logs y recibos.

**Aceptación:** mismo código, lockfile y toolchain producen una build válida, `cargo test --workspace --locked` y los seis E2E pasan, informe con hash del ejecutable y dependencias. No prometer identidad bit a bit entre entornos no reproducibles.

### P0-02. Unificar dominio, tiempo y modelo de proyecto

**Modificar:** `crates/core/src/lib.rs`, extraer `project.rs`, `time.rs`, `command.rs` cuando haga falta; `timeline/src/lib.rs`, `session/src/lib.rs`. **Añadir:** `studio-runtime/src/migration.rs` y pruebas de roundtrip.

La migración no debe reemplazar los `Clip` históricos de golpe. Introducir un schema 2 validado que mantenga IDs estables y datos audiovisuales. Cada secuencia posee un perfil racional, assets referenciados, tracks ordenados, clips de medios y composiciones. Los efectos y parámetros tienen su propio dominio temporal (clip/sequence/source). Los archivos se identifican por contenido, no solo por ruta.

```rust
// CONTRATO PROPUESTO. Adaptar a los tipos existentes y derivaciones serde.
pub struct RationalTime {
    pub ticks: i64,
    pub rate_num: u32, // ticks por segundo = rate_num / rate_den
    pub rate_den: u32,
}

pub struct TimeRange {
    pub start: RationalTime,
    pub end_exclusive: RationalTime,
}

pub enum TrackRole { Video, Audio, Graphics, Captions, Adjustment }
pub enum ClipSource { Media(AssetId), Composition(CompositionId), Sequence(SequenceId) }

pub struct TimelineItem {
    pub id: ClipId,
    pub source: ClipSource,
    pub timeline: TimeRange,
    pub source_range: TimeRange,
    pub linked_group: Option<LinkId>,
    pub effects: Vec<EffectId>,
    pub locked: bool,
}
```

No usar `f32/f64` como verdad de posicionamiento editorial. Implementar conversiones comprobadas con aritmética i128/u128 y políticas de redondeo explícitas: inicio, fin y frame más cercano no son lo mismo. Evitar dividir por cero y overflow. Las fronteras de audio se derivan de la posición absoluta, no de redondear la duración de cada clip por separado. Ejemplo: a 30000/1001 fps, `floor(frame * 48000 * 1001 / 30000)` calcula fronteras de muestras sin deriva acumulativa. Separar tiempo editorial de PTS de origen y de reloj físico. Usar intervalos semiabiertos para no renderizar dos veces la frontera.

Migrador Studio 1 → core 2:

- Validar y resolver rutas; conservar hashes, parámetros, locks y títulos.
- Crear V1 y clips con posiciones acumuladas; crear pista musical y audio vinculado según las elecciones de diálogo. No alterar duración aprobada.
- Convertir `native_style` en efectos de clip con IDs reales, no fijar `clip_id=1` global. Los títulos que antes eran locales se importan como composiciones con rango equivalente.
- Conservar JSON original; generar copia migrada y reporte de campos que no tienen equivalencia. No convertir estilos que puedan cambiar la imagen sin advertencia.
- Abrir ambos schemas; guardar v2 mediante acción explícita; exportar la representación anterior solo cuando no haya pérdida.

**Aceptación:** al migrar demo y proyectos R2, duración en frames/muestras, orden, música, locks y contenido de referencia equivalentes; pruebas 24000/1001, 30000/1001, 24/30/60, VFR, negativos inválidos, límites y desbordamientos. Prueba de solapamientos en pistas distintas y rechazo de solapamientos inválidos dentro de una pista. Un error de migración deja originales intactos.

### P0-03. Command Bus y persistencia única

**Modificar:** `timeline`, `session`, `studio-runtime/desktop.rs`, `main.rs`, `automation.rs`. **Añadir:** `studio-runtime/src/commands.rs`.

Reutilizar `douno_timeline::apply_batch` y `douno_session::Session`. Studio debe dejar de guardar cambios como estructuras de planos paralelas cuando el proyecto está en v2. El flujo UI → dominio debe ser el mismo que CLI → dominio y agentes → dominio. Los comandos llevan revisión esperada, idempotencia, origen y descripción. La respuesta devuelve impacto temporal y recursos afectados.

```rust
// Contrato conceptual: los tipos DomainCommand/Revision/ChangeSet se definen en el dominio.
pub struct EditTransaction {
    pub expected_revision: Revision,
    pub idempotency_key: String,
    pub commands: Vec<DomainCommand>,
}
pub struct EditReceipt {
    pub revision: Revision,
    pub changed: ChangeSet,
}
pub trait ProjectEditor {
    fn preview(&self, edit: &EditTransaction) -> Result<ChangeSet, EditError>;
    fn commit(&mut self, edit: EditTransaction) -> Result<EditReceipt, EditError>;
}
```

El preflight comprueba referencias, locks, límites de medios, vínculos A/V, ciclos y tamaño del comando. El commit debe validar sobre un estado tentativo antes de persistir; una vez publicado el evento, actualizar la revisión visible. Rechazar revisiones obsoletas y devolver conflicto con IDs/rangos. Los agentes generan propuestas, no modifican archivos directamente. Una transacción automática puede deshacerse como unidad.

El journal actual reconstruye estado y copia historial en algunas operaciones. Añadir snapshots/checkpoints periódicos y compactación segura verificable, preservando historial necesario. Recuperación Windows: probar disco lleno, proceso terminado durante save y reapertura; no asumir que `rename` y `sync_all` garantizan todos los casos de durabilidad en NTFS. Bloqueo abandonado necesita comprobación del proceso y elección del usuario, nunca eliminación automática a ciegas.

**Aceptación:** `undo_redo_roundtrip`, `stale_revision_rejected`, `locked_track_atomic_failure`, `idempotent_replay`, `kill_during_commit_recover`. Todas las operaciones manuales y automáticas pasan por el mismo servicio. No perder el historial después de cerrar/reabrir.

### P0-04. Compositor de secuencia y timeline de escritorio

**Modificar:** `studio-runtime/connector.rs`, `preview.rs`, `desktop.rs`, `lib.rs`; `linear-render/{lib,tiles,compositor,transport,proof}.rs` y `timeline`.

Reutilizar el compositor existente para consumir una secuencia completa. Construir un índice de intervalos activos y un snapshot de estilo por secuencia; no reconstruir por cada plano. `connector::prepare` debe evolucionar a `prepare_sequence` sin eliminar la compatibilidad v1 hasta probarla. Las capas se ordenan por pista y efectos, y las transiciones obtienen material anterior/posterior cuando existan handles reales. El audio no pertenece al exportador de video sino al grafo audiovisual.

La interfaz debe incorporar un monitor fuente y uno de programa, pistas video/audio/gráficos/captions, zoom temporal, scroll, selección múltiple, drag/drop, trim handles, snapping a frames, marcadores y beats, visibilidad/mute/solo/lock, split, ripple/roll/slip/slide y JKL. Inicialmente mantener egui/Glow. Virtualizar filas y clips visibles; no crear widgets para miles de objetos fuera del viewport. Durante drag mostrar estado tentativo; confirmar en un comando al soltar. Las acciones deben ser reversibles y registrar errores visibles.

```text
Snapshot(rev) + TimeRange + OutputProfile + RenderPurpose
  → ActiveItems → DecodeRequests → ColorInput → Transform/Mask/Effects
  → Composite/Motion → DisplayOrDelivery → FrameHandle
```

**Aceptación prioritaria:** producción de 12 s con dos pistas de video superpuestas, música, diálogo y un título que atraviese dos cortes; mover y dividir un clip por UI y CLI, deshacer, reabrir, verificar frame a frame y audio; sin perder la ruta R2. Verificar alpha, orden, gaps, transiciones sin handles y clips bloqueados.

### P0-05. Media Connector, caché y rendimiento

**Modificar:** `media-io/{lib,vfr,preview,native}.rs`, `linear-render/{source,frame_cache,proxy,scrub}.rs`, `performance`, `studio-runtime/preview.rs`. Añadir una fachada `media-io/src/provider.rs`.

El compositor no debería saber si la fuente fue FFmpeg, un decodificador Rust o hardware. Negociar formato, precisión, rango, primarias, transferencia, orientación, PTS y memoria. No permitir que un proveedor entregue SDR cuando la solicitud pide HDR, salvo conversión explícita autorizada. Usar RAII para sesiones, cancelar jobs y controlar procesos hijos. Limitar buffers y memoria de trabajo, no solo el tamaño lógico del caché en disco.

```rust
// Especificación de interfaz, sin implementar aquí el backend.
pub trait VideoDecoder: Send {
    fn info(&self) -> &StreamInfo;
    fn seek(&mut self, pts: MediaPts) -> Result<(), MediaError>;
    fn next(&mut self, cancel: &CancelToken) -> Result<Option<DecodedFrame>, MediaError>;
}
pub trait MediaProvider: Send + Sync {
    fn capabilities(&self) -> ProviderCaps;
    fn probe(&self, asset: &AssetLocator) -> Result<MediaInfo, MediaError>;
    fn open_video(&self, req: &DecodeRequest) -> Result<Box<dyn VideoDecoder>, MediaError>;
}
```

`DecodedFrame` debe describir planos/strides, PTS/duración, formato de píxel, alfa, etiquetas de color y ownership. Separar buffers CPU de handles GPU asociados a un dispositivo y su fence. Prohibir referencias a memoria de un decodificador después de liberar el frame. Para audio definir canales/layout, formato, sample rate, primer sample y latencia declarada.

Primero implementar wrapper del proveedor FFmpeg existente. Después probar `craft-libs` con un codec/container acotado (por ejemplo MP4/H.264 de 8 bits), y comparar a mismo PTS y perfil. No activar un decoder experimental automáticamente por presencia; registrar las capacidades y motivos de selección. Native Y4M/PCM ya sirve de referencia sin códec comprimido. Considerar decode hardware Media Foundation/D3D11 o proveedores compatibles solo después de validar soporte efectivo y transferencias.

Cache keys por etapa: hash de contenido + rango/PTS + parámetros + versión de operador + proveedor/perfil de precisión + dependencias. Un cambio de texto invalida imagen afectada, no la pista musical. Un cambio de color afecta frames posteriores del operador pero no PCM. Una transición invalida los handles y el intervalo compartido. Con filtros temporales incluir ventana de influencia, no solo el frame editado.

Proxies asociados a la identidad de origen y a su mapa temporal, con resolución y color explícitos. Fast preview usa proxy; Proof y export usan originales. Introducir caché RAM con presupuesto y LRU; precargar próximos frames por dirección del playhead. Cancelar rápido las solicitudes obsoletas. Medir p50/p95 de seek frío/caliente, coste de decode, composición, upload UI, caché y memoria.

**Aceptación:** proyecto largo con PTS VFR y GOP irregular, relink de archivo movido sin alterar hash, proxy corrupto detectado, cancelación y cierre sin procesos huérfanos, memoria limitada y export sin proxy. Conservar pruebas de hashes y no sobrescritura.

### P0-06. Reparar GPU y HDR sin ocultar fallos

**GPU — `linear-render/gpu.rs`, `shaders/tile_blend.wgsl`, `tiles.rs`:**

- Separar creación/validación de shader, pipeline y bind group. Actualmente se llama `pipeline.get_bind_group_layout(0)` antes de consultar el error scope; si el pipeline es inválido puede producir panic y ocultar la causa original.
- Validar WGSL con Naga compatible con wgpu 0.19.4 y obtener el diagnóstico. Examinar tipos, acceso a arrays dinámicos, uniform layout y funciones de LUT. No adjudicar la causa al driver sin evidencia.
- Usar `push_error_scope`/`pop_error_scope` entre etapas y un layout explícito compatible con los recursos. Registrar límites, features, backend y si el adapter es software. Un panic no debe tumbar el editor; aislar inicialización fallida y mantener ruta CPU. En modo estricto devolver error, no fallback.
- Tests pequeños y luego mosaicos completos: normal/multiply/screen/overlay/add, transparencia, viñeta, exposición, LUT 17/33/65, bordes y alpha premultiplicado. Comparar f32 y salida cuantizada contra CPU. La LUT actual tiene dominio SDR; no promoverla a HDR sin transformación definida.
- Una vez estable, pasar de CPU-prepara/GPU-mezcla a operaciones residentes: fuentes/convertir color → transformaciones/máscaras → grafo cromático → Motion/VFX → textura de monitor. Evitar readback por operador; medir uploads/readbacks por frame. El render de escritorio Glow puede requerir una transferencia entre APIs; planificar puente explícito o unificar backend solo cuando el benchmark lo justifique.

**HDR — `hdr_delivery.rs`, `hdr.rs`, `compositor.rs`, `source.rs`, `proof.rs`:**

- Reproducir el fallo de conformación de CI capturando JSON completo de ffprobe (primaries, trc, matrix, range, pix_fmt) y el ejecutable realmente invocado. La prueba creó material supuestamente Rec.709, pero el conform lo rechazó. No asumir etiquetas por extensión ni relajar validación silenciosamente.
- Añadir override de interpretación por asset con procedencia visible, separado de etiquetas de exportación. Una etiqueta no convierte los píxeles. Rechazar ambigüedad sin override elegido.
- Definir color pipeline: decodificar rango/matriz → linealizar → espacio de trabajo de amplio gamut definido (evaluar Rec.2020 lineal y ACEScg) → composición float con altas luces preservadas → transformación de visualización SDR/HDR → codificación y metadatos correctos.
- Decidir explícitamente scene-referred vs display-referred para PQ/HLG y el blanco difuso de SDR. HLG requiere parámetros de visualización; no aplicar una OETF/EOTF inversa sin su contexto. No limitar RGB a [0,1] en operadores internos que requieran HDR. Operaciones como Screen, Add, gamut mapping y LUT necesitan una semántica de dominio y pruebas; no reutilizarlas a ciegas.
- Verificar PQ/HLG con parches de luminancia, rampas, mezcla SDR/HDR, alpha, 10 bits, tags y número de frames. La comprobación de etiquetas por ffprobe no sustituye medición digital de nits ni monitor físico calibrado. Mantener la rama SDR como referencia.

**Aceptación:** GPU no produce panic, strict mode ejecuta kernels sobre backend identificado con error acotado; Auto informa elección. HDR single-source pasa con media de metadata explícita, luego HDR timeline con dos fuentes y Motion compositado. Proof/export equivalentes en el espacio de referencia; prueba física separada. Si la GPU real no está disponible en CI, registrar no disponible; no contar software como aceleración física.

---
## 6. Potencialización incremental — P1

### P1-01. Audio Graph y Dialogue Intelligence

**Reutilizar:** `audio_mix.rs`, `audio_native.rs`, `playback.rs`, `audio-analysis/{dsp,sync,fft}.rs`, `linear-render/{mastering,native_transport,transport}.rs`. **Añadir progresivamente:** `audio_graph.rs`, `audio_device.rs`, `audio_provider.rs`, `speech_map.rs`.

El sistema de audio tiene que representar clips, pistas, buses, envíos, efectos, automatización y una salida de monitor. Desacoplar el cálculo pesado del callback de CPAL; este solo debería consumir un ring buffer preasignado, aplicar operaciones acotadas y publicar contadores. El código actual de playback requiere revisión para retirar locks, I/O o allocations de la ruta crítica. No construir el premix completo cada vez que el editor cambia un volumen: aprovechar bloques de mezcla afectados. Mantener una ruta offline determinista para calidad de máster.

```rust
// Contrato conceptual para DSP de bloques. Configurar y reservar fuera del callback.
pub struct AudioBlock<'a> {
    pub samples: &'a mut [f32],
    pub channels: usize,
    pub first_sample: i64,
    pub sample_rate: u32,
}
pub trait AudioEffect: Send {
    fn latency_samples(&self) -> u32;
    fn reset(&mut self);
    fn process(&mut self, block: AudioBlock<'_>) -> Result<(), DspError>;
}
```

Cada efecto debe declarar su retardo, tail y requisitos. La compensación de latencia alinea rutas paralelas antes de mezclarlas. Evitar resets arbitrarios en cortes si un efecto necesita estado continuo; un cambio de posición sí requiere reconstrucción/preroll coherente. Cuando el dispositivo no ofrece estéreo f32/48 kHz, negociar sample rate y formato, resamplear explícitamente fuera del callback y respetar layouts mono/multicanal. Un reloj de audio maestro dirige el playhead; el video puede saltar frames sin modificar el reloj. Medir underruns, desfase, jitter y latencia después de seek.

**Restauración en tres niveles:**

| Nivel | Operación | Política |
|---|---|---|
| A: nativo | FFT/STFT, perfil de ruido, filtros biquad, compresión, de-esser, medidores, puerta opcional | Disponible sin IA; límites conservadores |
| B: inteligente | RNNoise o DeepFilterNet, voz con ruido no estacionario | Modelo opcional, CPU primero, preview de A/B |
| C: especializado | WPE para reverberación, separación musical, aislamiento vocal y, más adelante, separación de hablantes | Trabajo offline, stem/asset derivado, sin cargar en reposo |

El restaurador espectral actual recibe calibración de ruido: no debe inventarla de una región con voz. Añadir detección de tramos de ruido candidatos con confirmación manual. Desarrollar WPE partiendo del prototipo existente: STFT multicanal cuando haya canales con información distinta, retardo de predicción, regularización, resolución numéricamente estable y solapamiento. Limitar memoria por segmento, mantener contexto en bordes, controlar ganancia y artefactos. Distinguir eco conocido, reverberación difusa y fuentes simultáneas: son problemas diferentes.

Los modelos neuronales deben tener manifiesto de capacidad: versión, hash de pesos y ejecutable, licencia, formatos y layout, frecuencia, tamaño mínimo de bloque, latencia, RAM estimada, procedencia y restricciones. El modelo de DeepFilterNet es restauración de voz, no separación universal. HTDemucs separa fuentes musicales, no necesariamente a dos interlocutores. No etiquetar un stem como aislamiento de interlocutor sin prueba de esa tarea. Evaluar proveedores en Rust/ONNX con pesos locales explícitos. Ninguna descarga implícita ni telemetría obligatoria.

**Sync:** recuperar `audio-analysis/sync.rs` y la herramienta de alineación del CLI. Integrar su correlación normalizada, detección de ambigüedad y estimación de drift; reforzar cobertura temporal para fuentes largas y evitar aceptar anclas concentradas. Incorporar timecode/metadatos y selección de pista, en vez de asumir que el primer stream de audio es el correcto. Confirmar un alineamiento con suficientes anclas distribuidas y estimar incertidumbre. Aplicar desfase al proyecto mediante comandos; corregir drift en el derivado y verificar con una segunda medición. Multicámara debe conservar originales y habilitar audio maestro seleccionable. Nunca resolver una discrepancia de reloj ocultando un corte o cambiando velocidad del diálogo sin consentimiento.

**Caption/SpeechMap:** primero VAD y pausa acústica; después ASR local opcional (investigar `whisper.cpp` y binding Rust con versiones fijadas). Estructura `WordSpan { start_sample, end_sample, text, confidence, speaker_id? }`, idioma y procedencia. No asumir que todos los motores proporcionan timestamps por palabra fiables; marcar incertidumbre. Generar captions editables, SRT/VTT, opciones de diseño y exportación incrustada. No borrar silencios de forma automática solo porque no hay voz.

**Pruebas:** corpus limpio/ruidoso con ruido estacionario y variable, reverberación, español, voces diversas, sibilantes, mezcla musical. Medir SNR/SI-SDR donde exista señal limpia, STOI o métrica adecuada de inteligibilidad, errores de transcripción, LUFS/true peak, latencia y evaluación humana A/B ciega. Rechazar mejora que produzca voz metálica, pierda fonemas o desincronice. Para stems, medir SDR/SI-SDR cuando exista ground truth; suma + residual debe reconstruir PCM alineado. Reconstrucción exacta no demuestra calidad de separación.

### P1-02. Motion Graphics y tipografía de nivel profesional

**Reutilizar:** `motion-graphics`, `typography.rs`, `linear-render/compositor.rs`. Separar las composiciones del plano individual y almacenarlas en el proyecto como recursos temporales con ID estable. Prioridad: composición 2D profesional antes de implementar un motor 3D completo.

| Incremento | Código / modelo a crear o ampliar | Resultado |
|---|---|---|
| MG-1 | `Composition`, `Layer`, `Transform`, `Property<T>`, `Keyframe<T>` | Comps independientes, anidamiento sin ciclos, parenting y transformaciones |
| MG-2 | `Path` con Move/Line/Quad/Cubic/Close, winding rule, stroke, joins, caps | Trazados editables y rasterización coherente, sin perder curvas originales |
| MG-3 | Shaping OpenType, bidi, clusters, line break, fallback de fuentes | Kerning, ligaduras, español/acentos, RTL cuando esté validado |
| MG-4 | Graph editor, tangentes y curvas de velocidad, overshoot controlado | Edición temporal avanzada, interpolación verificable |
| MG-5 | Plantilla parametrizada, constraints de layout y safe area | Lower thirds, títulos, bumper, CTA, captions y variantes |
| MG-6 | Expresiones acotadas, repeaters, trim path, morphing compatible | Animaciones procedurales y reactivas |
| MG-7 | Vector GPU opcional y después partículas/2.5D | Más densidad visual con presupuesto y fallback de CPU |

No utilizar directamente `chars()` para todos los animadores de texto: un carácter Unicode no equivale necesariamente a un glifo o a una unidad perceptual. Shaping devuelve IDs de glifos, posiciones, avances y clusters; las animaciones deben respetar palabras o grapheme clusters. Conservar la fuente como referencia hash, no distribuir archivos tipográficos de terceros sin permiso. Si se falta una fuente, ofrecer relink o sustitución explícita y advertir del cambio de layout.

Estudiar [RustyBuzz](https://github.com/harfbuzz/rustybuzz) o un sucesor compatible para shaping, y [Vello](https://github.com/linebender/vello) para rasterización acelerada. La API actual de Vello ha evolucionado; no integrar sobre wgpu 0.19.4 sin un spike de compatibilidad y benchmark. Mantener nuestro rasterizador como referencia CPU. Adoptar `ttf-parser` existente para obtener contornos y conservar curvas; aproximarlos con tolerancia adaptativa al tamaño final, no a un número fijo de subdivisiones. Presupuestar los vértices y no permitir recursión ilimitada.

**Plantilla como tecnología de producción:**

```json
{
  "schema": 1,
  "id": "editorial-lower-third",
  "inputs": {"headline": "Texto", "accent": "#B5A4D8", "intensity": 0.4},
  "layout": {"safe_area": 0.08, "anchor": "bottom_left", "max_lines": 2},
  "timing": {"entry_ms": 350, "exit_ms": 350, "min_hold_ms": 1800},
  "binding": {"intensity_source": "music.energy.smooth"}
}
```

Ejemplo de contrato futuro, no formato actualmente admitido. Debe compilarse a composición y keyframes, nunca a comandos de shell o scripts arbitrarios. El motor de expresiones puede ser un AST limitado con operaciones matemáticas, curvas, referencias a propiedades y señales; presupuesto de evaluación, determinismo, sin I/O, detección de ciclos y sin ejecución de código externo. Un valor incierto de análisis debe producir fallback explícito, no saltos de propiedad.

**Layout inteligente:** calcular cajas de texto, contraste, área segura, espacio negativo y zonas de interés de imagen. Incorporar máscara/ROI manual; el detector semántico es opt-in. Para vertical, recomponer la gráfica en vez de escalar el diseño horizontal. Separar lectura de entrada/salida: el tiempo mínimo depende de unidades lingüísticas, longitud, tamaño y velocidad visual; calibrar por usuarios reales, no convertir la heurística actual de 18 caracteres/s en una verdad universal.

**Aceptación:** título que atraviesa cortes, comp anidada, parenting, trayectorias cúbicas, tipografía con acentos/ligaduras, animación por clusters, export sin bordes erróneos, editor de curvas con undo/redo, plantillas vertical/horizontal coherentes. Tests de igualdad en CPU tiled/full y tolerancias de GPU cuando pase la prueba estricta.

### P1-03. VFX Intelligence y Adaptive Cinematography

**VFX:** recuperar `linear-render/vfx.rs`, `tracking.rs`, `framing.rs` y el proveedor de flujo óptico experimental. Construir `MaskAsset` con vértices y handles animados, feather en unidades de imagen definidas, invert y operaciones combinar/intersectar/sustraer. El editor debe permitir corrección manual de un frame y propagación controlada. Para chroma key: separar matte, despill y composición; afinar edges con un espacio cromático explícito, evitar halos y errores de alpha premultiplicado. Incorporar un visualizador de matte.

Tracking inicial por correlación y consenso existente. Para óptico, evaluar implementación Rust piramidal Lucas–Kanade o proveedor nativo de OpenCV opcional; no añadir Python. Estimar consistencia ida/vuelta, detectar oclusión, conservar estados de baja confianza y permitir reanclar. Separar tracking de puntos de segmentación semántica y de interpolación de video. La síntesis de frames para cámara lenta requiere tratamiento de oclusiones y fallbacks manuales; no confundir rastrear 4 puntos con flujo óptico denso de producción. Más adelante, evaluar modelos locales de segmentación con licencia de pesos y métricas de temporalidad.

**Color:** ampliar `adaptive_master.rs` desde análisis por plano a un pipeline de grupo/escena. Mantener decisiones editables: exposición, blancos, contraste, cromaticidad, luminancia, LUT y tratamiento óptico. Usar detección de cambios de plano para no suavizar una corrección a través de un corte incorrecto. Para continuidad dentro de un plano, filtrar temporalmente parámetros con límites de velocidad y conservar contrastes artísticos intencionales. No asumir que una escena nocturna debe aclararse. Permitir referencia visual, porcentaje de mezcla y protección de planos bloqueados.

El panel Color debe presentar wheels, curvas, scopes (waveform, parade, vectorscope e histograma), antes/después y grafo de nodos. Cada nodo declara input/output space, dominio de aplicación, máscaras y efecto temporal. Reutilizar `graph.rs` y `pro_color.rs`; solo computar nodos alcanzables. LUT debe tener espacio y rango declarados. Un estilo adaptativo y su LUT alternativa no se aplican dos veces. Incorporar glow/halation/grano sin esconder cambios de intensidad por exposición.

**Aceptación:** prueba de chroma con transparencia, bordes y cabello de referencia; tracking con oclusiones y máscaras corregibles; continuidad cromática con parches, reducción de flicker medida y aprobación artística. Cuando se use segmentación, medir IoU/borde y jitter temporal sobre ground truth. No considerar un test de color verde suficiente para certificar rotoscopia profesional.

### P1-04. Human Editorial Intelligence

Reutilizar `MusicMap`, `ClipMap`, `rules/editorial.rs`, `audio-analysis`, `motion-analysis` y `voice-detect`. El planificador actual del escritorio simplifica parte del análisis histórico; la prioridad es recuperar sus mapas de energía, tempo local, acentos, secciones, movimiento y voz, no empezar una IA generativa nueva.

**Capas de información:**

- Evidencia objetiva: PTS, beats, energía por bandas, silencio, cambios de escena, movimiento, luminancia, texto y segmentos de voz. Cada detector declara algoritmo, versión, confianza y cobertura.
- Intención del usuario: perfil (cine/balanced/hype/calm), duración objetivo, discurso prioritario, estilo, referencias, tomas favoritas, estructura de apertura/desarrollo/clímax/cierre, restricciones de marca.
- Decisión: puntos candidatos, puntuación por intención, restricciones duras, selección de planos y gráficos. Devolver motivos, no solo timestamps.
- Revisión: aprobar/rechazar propuestas, bloquear cortes, preservar overrides y recalcular solo ventanas afectadas. Permitir intervención manual.

Función objetivo inicial para un plan de cortes y composición:

$$
J = \sum_i (w_r R_i + w_c C_i + w_s S_i + w_b B_i + w_l L_i) - \sum_i P_i
$$

R: adecuación rítmica; C: continuidad de imagen y discurso; S: adecuación espacial; B: respiración/permanencia; L: legibilidad; P: penalizaciones por repetición, saltos bruscos, ruptura de frase y otras inconsistencias. Las métricas deben normalizarse y sus pesos son parámetros del perfil, no leyes estéticas. Las restricciones duras (locks, disponibilidad de fuente, ausencia de cortes dentro de palabra protegida, lectura mínima de títulos aprobados) deben satisfacerse antes de optimizar. Si no existe solución, informar por qué y pedir elección, no falsear duración ni cortar material protegido.

**Algoritmo incremental:**

1. Generar ventanas de candidatos alrededor de beats, finales de frase, cortes de escena y límites de medio. La malla musical no es obligatoria cuando contradice una pausa narrativa.
2. Asignar a cada plano una función editorial (contexto, información, reacción, transición o cierre) inicialmente declarada por usuario o heurística con incertidumbre; no atribuir comprensión semántica a simples diferencias de píxeles.
3. Calcular permanencia objetivo con suavizado de energía y reserva tipográfica. Incorporar pausas antes/después de énfasis, continuidad de mirada/movimiento cuando exista evidencia y variedad temporal.
4. Optimizar mediante programación dinámica o beam search acotado; mantener seed, límites y costo para conjuntos grandes. El ranking de clips debe penalizar reutilización excesiva; el relleno o slow motion se autoriza mediante política y no se disfraza como metraje original.
5. Compilar un `EditProposal` con comandos del dominio, explicación y revisión esperada. Validar y simular antes de publicar. UI muestra alternativas y diferencias con la edición anterior.
6. Guardar feedback de aceptación del usuario localmente para ajustar pesos opcionales; no almacenar conversaciones ni enviar contenido sin consentimiento. No cambiar decisiones aprobadas de forma retroactiva.

**Caso de referencia:** publicidad de 20 s con producto, demostración, voz y CTA. Un corte musical atractivo no gana frente a una palabra incompleta. Si CTA necesita 3.5 s, reservarlos; si faltan medios, ofrecer acortar música, repetir con justificación o pedir otro plano. La versión vertical hereda la historia, pero adapta encuadre y texto de manera independiente.

**Métricas:** cantidad de cortes en palabra, títulos que violan permanencia mínima, duración fuera de tolerancia, diversidad/repetición de planos, aceptación de propuestas y tiempo humano hasta aprobación. Evaluación ciega por editores sobre varias producciones. La función objetivo no debe autocalificarse como prueba de calidad estética.

### P1-05. Automation Intelligence: del DAG de trabajos al grafo de artefactos

`automation.rs` ya ordena dependencias entre proyectos completos. Extenderlo gradualmente a nodos de análisis, proxy, restauración, composición, audio, codificación y QC. No reemplazar el DAG funcional por una plataforma distribuida prematura.

```rust
// Contrato de planificación, todavía no implementado.
pub struct ResourceCost {
    pub ram_bytes: u64,
    pub scratch_bytes: u64,
    pub cpu_slots: u16,
    pub gpu_slots: u16,
}
pub enum JobState { Pending, Ready, Running, Succeeded, Failed, Blocked, Cancelled }
pub struct ArtifactKey {
    pub operator_version: String,
    pub input_hashes: Vec<[u8; 32]>,
    pub params_hash: [u8; 32],
    pub provider_profile: String,
}
```

Scheduler: topological readiness, prioridades de interacción > preview > export urgente > análisis, cuotas de CPU/RAM/disco/GPU, cancelación por generación, reintentos solo de errores transitorios, persistencia de recibos y límites de reintentos. No permitir nodos bloqueados por sus prerequisitos. Si hay varios trabajos, reservar presupuesto antes de iniciar; no ejecutar en paralelo dos grandes modelos por defecto. No dar por concluido un nodo solo porque existe un archivo; verificar hash, metadata y dependencia exacta. Inicialmente un worker por defecto, luego concurrencia acotada y medible.

Dividir caché en content-addressed artifacts y material de sesión. Un cambio de configuración no debe destruir medios ni outputs aprobados. Evicción solo de artefactos gestionados y no referenciados por jobs activos. Contabilizar scratch físico y hard links, no solo bytes nominales. Reportar `estimated_disk_peak` antes de ejecutar una producción larga. Una sesión de 30 minutos estéreo f32/48 kHz consume aproximadamente 691.2 MB decimales por archivo PCM sin comprimir; varios intermedios pueden multiplicarlo. Con ~40 GB libres, evitar duplicaciones y permitir limpiar caché con vista previa de espacio recuperable.

**Automatización comercial:** manifest `ProductionFamily` con revisión base, variantes, formatos, safe areas, idioma/caption, look, intro/outro, niveles de audio y perfiles de entrega. Las variantes conservan overrides, no sobrescriben la base. Exportar varios videos desde el mismo análisis y media cache. Para automatización externa, usar CLI/JSON local primero; después un conector MCP opcional con lista de acciones permitidas, límites de proyectos y confirmación de operaciones que publiquen o sobrescriban. Sin servidor requerido para la app.

**Aceptación:** en una familia de variantes, cambiar color del proyecto base recalcula solo frames afectados, no ASR ni PCM; reintentar un export fallido no repite análisis; cancelar una tarea pesada devuelve control al editor; una rama independiente termina aunque otra falle. Stress con 100 y luego 1000 nodos sintéticos, fallos de disco, ciclo, timeouts, crash y reinicio. Medir tiempo y recursos reales, no únicamente capacidad de parsear 1000 IDs.

---

## 7. Adquisición tecnológica en GitHub: qué integrar, qué estudiar, qué evitar

| Referencia | Uso propuesto | Condición de entrada |
|---|---|---|
| [craft-libs](https://github.com/storytold/craft-libs) | Spike de contenedores y códecs Rust; luego proveedor alternativo | API, revisión exacta, licencia por componente y conformidad PTS/bit depth. No introducir toda la suite |
| [FilmCraft](https://github.com/storytold/filmcraft) | Modelo editorial, capas, comandos, interoperabilidad | Estudiar arquitectura y pruebas; reutilizar componentes licenciados si son separables y compatibles |
| [EffectCraft](https://github.com/storytold/effectcraft) | Comps, animación, jerarquías y motor de expresiones | Seleccionar patrones o componentes aislados; mantener modelo de proyecto propio |
| [OpenTimelineIO](https://github.com/AcademySoftwareFoundation/OpenTimelineIO) | Adaptador de intercambio editorial | OTIO no almacena medios ni garantiza intercambio perfecto de efectos; reportar pérdidas y no inventar equivalencias |
| [OpenColorIO](https://github.com/AcademySoftwareFoundation/OpenColorIO) | Transformaciones de espacio/visualización y referencia de color | Evaluar C++/FFI y coste; conformance de CPU/GPU y configuraciones versionadas |
| [Vello](https://github.com/linebender/vello) | Rasterización vectorial CPU/GPU | Benchmark vs motor actual; negociar versiones de wgpu y MSRV |
| [RustyBuzz](https://github.com/harfbuzz/rustybuzz) | Shaping tipográfico | Pruebas de shaping y compatibilidad de fuentes; no confundir con layout completo |
| [DeepFilterNet](https://github.com/Rikorose/DeepFilterNet) | Denoise vocal de banda completa, ruta Rust | Validar modelo, formato, latencia y pesos. No confundir con aislamiento de voces superpuestas |
| [Charon Audio](https://github.com/Valkyra-Labs/charon-audio) | Separación musical HTDemucs en ONNX/Rust | Spike opcional; su documentación declara Rust 1.89 y ONNX Runtime. Medir RAM, runtime y licencia de pesos [S15] |
| [whisper.cpp](https://github.com/ggml-org/whisper.cpp) | ASR local candidato | Selección de binding, modelo pequeño y medición real de idioma/timestamps; no obligatorio |
| [GStreamer](https://github.com/GStreamer/gstreamer) | Referencia de negociación de caps y pipelines | Estudiar arquitectura; no incorporar un segundo framework multimedia completo sin ventaja demostrada |
| [Venturi](https://github.com/VenturiVideo/Venturi) | Referencia de rendimiento y flujos OTIO en Rust | Linux-first: evaluar portabilidad antes de adoptar [S16] |

Las referencias son fuentes técnicas, no nuevas dependencias instaladas. No incorporar código solo por estar disponible públicamente: comprobar licencia aplicable, avisos, patentes de códecs y distribución de binarios, dependencias transitivas y pesos. Si se distribuye FFmpeg, cumplir licencia de la build concreta y ofrecer documentación de sus fuentes y obligaciones. Diferenciar licencia del código de licencia de datos, fuentes y modelos. Registrar `THIRD_PARTY.md`, SBOM y hashes. Una actualización de egui/wgpu/CPAL o toolchain se hace en rama aislada con pruebas de regresión; no actualizar todos a la vez.

**Política de adopción:** prueba corta con una capacidad, adapter detrás del contrato existente, fixtures comunes, evaluación de velocidad/memoria/precisión, decisión documentada (adoptar/rechazar/mantener opcional). Si el proveedor no supera los criterios, la implementación estable sigue disponible. El propósito de la modularidad es reducir el costo de sustituir tecnología, no sumar tecnologías indiscriminadamente.

---

## 8. Orden de releases y criterios de salida

Se propone una serie incremental sobre la baseline 0.9.3 R2. Los números siguientes son candidatos a versionado, no releases existentes ni fechas comprometidas. No asignar fechas sin medir la capacidad real de implementación.

| Entrega | Alcance | Gate obligatorio |
|---|---|---|
| 0.9.4 — Project Core | P0-01 a P0-03: reproducibilidad, schema 2, migration y Command Bus | R2 E2E + migración y persistencia/replay |
| 0.9.5 — Sequence Studio | P0-04/P0-05: compositor global, timeline multipista, proxies y media caps | Caso completo de superposición, edición manual y exportación |
| 0.9.6 — Compute/Color | P0-06: reparación GPU, conform HDR y comienzo de canvas de amplio gamut | CPU/GPU strict con informe, prueba digital HDR y fallback explícito |
| 0.9.7 — Creative/Audio | P1-01 a P1-03: buses, sync, voz opcional, composición Motion y VFX | A/V física, edición de comps, DSP y benchmarks de calidad; modelos solo si pasan |
| 0.9.8 — Editorial/Automation | P1-04/P1-05: mapa de análisis único, propuestas, DAG de artefactos, variantes | Evaluación editorial y recuperación incremental con carga |
| 1.0 RC | Estabilización, UX, instalación, compatibilidad y documentación | Prueba en hardware Windows objetivo, criterios de rendimiento y distribución |

GPU/HDR, neural, 3D avanzado y códecs alternativos pueden tener gates de capacidad independientes. Una primera versión de producto SDR no debe depender de que todos estén terminados, pero debe etiquetar explícitamente cuáles están disponibles y cuáles no. No promocionar como operativo ningún módulo que solo compila. El objetivo de llegar al tiempo 3 es avanzar a experiencia profesional, no aplazar eternamente la distribución del producto básico.

### 8.1 Primer paquete de código: orden exacto de PRs

1. **PR-001 Baseline:** agregar lockfile y manifiesto de build, matriz de CI, actualizar reporte de capacidades con los dos fallos. Ejecutar los seis E2E sin cambiar funcionalidad.
2. **PR-002 Time:** tipos racionales y conversiones comprobadas, tests de VFR y 23.976/29.97. Adaptadores sin alterar el editor actual.
3. **PR-003 Project:** extender dominio con IDs, tracks, vínculos y composiciones; validar y escribir migrador v1→v2. Prueba de no pérdida.
4. **PR-004 Transactions:** insertar el Command Bus y conectar una operación real de escritorio (`Split` o `Move`) al journal. Undo/redo y reapertura.
5. **PR-005 Sequence render:** ejecutar el compositor sobre una secuencia de dos pistas; conectar monitor y export sin reconstruir por plano. Prueba de título que cruza cortes.
6. **PR-006 UI timeline:** zoom, selección, trims, snapping y visualización de audio; conectar los comandos restantes. Verificar ergonomía y latencia.
7. **PR-007 GPU repair** y **PR-008 HDR metadata:** aislar los fallos en ramas pequeñas; pueden avanzar en paralelo al dominio mientras no cambien sus APIs centrales. No subir a rama estable hasta pasar sus gates.
8. **PR-009 Media provider:** encapsular FFmpeg, después experimento de `craft-libs`. Medir si mejora el seek, la copia de frames o la autonomía de distribución.

**Lo que no conviene programar ahora:** un nuevo compositor desde cero, un segundo editor de UI, un runtime Python, un framework de plugins sin contratos, un LLM obligatorio, un codificador universal propio o una plataforma de render distribuido. Todos desviarían la consolidación del modelo central. Tampoco reescribir la FFT, el journal o los efectos que ya pasan las pruebas sin demostrar un problema.

---

## 9. Rendimiento, calidad y escalabilidad medibles

### 9.1 Presupuestos del producto

Los siguientes son objetivos de aceptación propuestos, no cifras medidas. Registrar especificaciones del equipo y build, fuente, modo, resolución, duración, temperatura y carga de sistema. La versión estable requiere FFmpeg; el tamaño del EXE por sí solo no representa el tamaño de instalación.

| Variable | Objetivo inicial | Medición |
|---|---|---|
| Arranque frío | < 2 s | Desde lanzamiento hasta UI interactiva, sin proyecto pesado; 10 ejecuciones definidas |
| RAM reposo | < 150 MB | Working set privado/commit de editor y procesos auxiliares; registrar ambos |
| Respuesta de controles | p95 < 16 ms para trabajo de UI simple | Telemetría local por evento; separar render/decodificación |
| Scrubbing caliente con proxy | p95 < 50 ms | Solicitud → textura presentada, no solo tiempo del kernel |
| Preview 1080p | 30 fps sostenidos en perfil acordado | 10 min de material de prueba, frames perdidos, p95 frame time |
| 4K | Flujo con proxies y export de originales | Latencia y RAM con material real H.264/HEVC; incluir VFR |
| Reproducción A/V | Objetivo inicial de error absoluto p95 ≤ 40 ms | Captura física con referencia flash/click; informar latencia y drift |
| Voz y entrega | LUFS según perfil y true peak bajo límite | Medir señal decodificada final; no asumir que un filtro garantiza conformidad |
| Almacenamiento | Cache inicial configurable 2 GiB; respetar disco libre | Contar archivos temporales y cachés, limitar pico, no borrar originales |
| Operación offline | Editor básico sin internet | Ejecutar con red deshabilitada y modelos ausentes |

El objetivo de 60 FPS de interfaz no significa que todo efecto de video pueda calcularse a 60 FPS. Distinguir latencia de UI, fluidez de reproducción, rendimiento offline y fidelidad. Si el equipo no puede sostener la resolución de trabajo, reducir calidad del proxy con aviso, no alterar calidad de entrega.

### 9.2 Comparación experimental con Premiere Pro y CapCut

No podemos afirmar que superamos sus productos sin medirlos en el mismo equipo. Diseñar un benchmark reproducible con tres cargas:

| Caso | Material y tareas | Qué se mide |
|---|---|---|
| A: creador rápido | 10–20 clips 1080p y música, 30–60 s final, subtítulos y CTA vertical | Tiempo desde importación hasta primera versión y aprobación, acciones manuales, errores de captions, legibilidad |
| B: documental | 10–30 min, dos cámaras, WAV externo, diálogo con ruido/reverb, cortes multicámara | Sync residual, velocidad de navegación, estabilidad, intelligibilidad, recuperación tras fallo |
| C: producción avanzada | 4K VFR/CFR, planos superpuestos, gráficos, LUT, masks y mezcla HDR/SDR cuando esté soportada | RAM/disco, decode y export, continuidad cromática, QC, calidad y recursos |

Usar fuentes idénticas o equivalentes, mismos cortes de referencia y condiciones de red. Fijar perfil de export, codec, resolución, frame rate, bitrate o calidad comparable; CRF de distintos encoders no es una unidad de igualdad visual. Si hay servicios cloud, separar latencia/red/costo de procesamiento local. Registrar versión de aplicación, hardware, configuración y estado de caché. Para calidad de video utilizar PSNR/SSIM/VMAF donde sean pertinentes, además de comparación perceptual de color y gráficos; para cambios artísticos no hay un original ideal automático. Para rendimiento, p50/p95 y p99, RAM, CPU/GPU, duración y fallos. Repetir pruebas frías/calientes varias veces con orden alternado y conservar datos brutos.

El éxito comercial no exige ganar todos los benchmarks. La hipótesis es mejorar el tiempo hasta una pieza aprobada y editable en un portátil modesto, manteniendo controles profesionales y calidad verificable. Medir correcciones posteriores y rechazos de sugerencias, no solo velocidad de primer render. Un resultado rápido que requiere volver a editar todo no es una mejora.

### 9.3 Calidad de software y seguridad de archivos

- Validar proyectos, manifests, LUTs, paths, fonts, assets y tamaño de entrada antes de reservar memoria. No seguir rutas fuera del proyecto en automatizaciones no confiables sin autorización. Proteger extracción ZIP de path traversal y archivos enormes.
- Proveedores externos: pasar argumentos como argv, no shell interpolado; restringir permisos cuando sea posible, timeout y cancelación, salida limitada, hashes y revisión de licencias. Aislar modelos y decoders que puedan bloquearse.
- No sobrescribir originales. Publicar nuevos resultados con operación atómica compatible con el filesystem; conservar recibo y verificar identidad. Prever crash entre vídeo y recibo; no declarar una operación de dos archivos atómica si no lo es.
- Proteger proyecto frente a pérdida de media: relink verificable, autosave, checkpoints y recuperación; exportar informe de fuentes faltantes.
- Añadir fuzzing/property tests de parsers, timeline, racionales, formatos de proyecto y archivos dañados. Ejecutar `cargo fmt`, `clippy` con presupuesto de deuda gradual, auditoría de dependencias y tests de fallos controlados. No ocultar warnings importantes.
- UI accesible y consistente: selección de teclado, textos legibles, foco, atajos configurables y colores de grading neutros. Las tareas de fondo deben tener cancelación y progreso real, no congelar la aplicación.

---

## 10. Interfaz, experiencia y distribución — tiempo 3

La identidad visual debe conservar la orientación de estudio profesional sin perder claridad. Paleta base propuesta: graphite `#101114`, carbon `#181A1F`, mineral `#20232A`, iris `#A6A0F4`, porcelain `#F1F0ED`; el visor y espacios de evaluación cromática deben permanecer neutros. El wordmark pequeño y BY MAUCHRYS destacado. El acento no debe competir con el material ni utilizarse como sustituto de estados operativos.

Diseñar estaciones de trabajo sobre el mismo modelo de proyecto:

- **Edit:** bins, source/program, timeline multipista y herramientas manuales; inspector contextual.
- **Rhythm:** música, beat map, waveform, diálogo protegido, propuestas y respiración; aplicar cambios por rangos.
- **Motion:** comps, layers, graph editor y plantillas; acceso directo a los rangos de secuencia.
- **Color/VFX:** scopes, grading, máscara, tracking, referencias y A/B.
- **Audio:** mixer, buses, stems, sincronización y restauración; control de latencia/sonoridad.
- **Deliver:** preset, variantes, QC, espacio estimado, revisión y publicación.

No abrir seis motores completos al mismo tiempo. Cargar estaciones y proveedores bajo demanda, reutilizar vistas de datos y liberar recursos no usados. Mantener estado y layout persistentes. Un cambio de estación no reconstruye el proyecto ni invalida arbitrariamente el caché. Ofrecer onboarding con demo, diagnóstico de proveedores, presets y atajos; modo rápido con tareas guiadas y modo avanzado con controles detallados.

Distribución Windows: mantener paquete portátil, luego instalador reproducible y desinstalación limpia. Resolver dependencias multimedia explícitamente; distribuir o permitir instalación guiada conforme a licencias y hashes. Registrar rutas de proyecto/caché, separar datos del binario, conservar proyectos al actualizar. Probar arranque sin Rust/Python, carpeta con espacios/acentos, usuario sin privilegios administrativos, disco lleno, DPI alto, suspensión/reanudación y equipo sin GPU dedicada. Firmar y verificar binarios cuando exista infraestructura de firma; no afirmar que el ejecutable actual está firmado. Canal estable separado de experimental.

---

## 11. Definition of Done: cuándo una capacidad está realmente terminada

Cada PR y release debe indicar: objetivo, archivos modificados, dependencias nuevas, compatibilidad, pruebas ejecutadas, métricas observadas, fallos, limitaciones y procedimiento de rollback.

- [ ] Se puede utilizar desde el flujo previsto de Studio o CLI y está documentada.
- [ ] El modelo y sus parámetros son persistentes, editables, versionados y reversibles cuando corresponda.
- [ ] Usa los motores existentes mediante un contrato único; no crea un producto paralelo.
- [ ] Compila en Windows con lockfile y toolchain verificados; pruebas unitarias y E2E relacionadas pasan.
- [ ] La ruta CPU funciona sin GPU dedicada; la ruta GPU opcional tiene prueba estricta y estado explícito.
- [ ] No altera el tiempo, los archivos originales ni la calidad de entrega de manera oculta.
- [ ] Respeta presupuesto de recursos, cancellation, integridad de caché y recuperación de errores.
- [ ] Está evaluada con material representativo y hardware cuando su capacidad lo exige.
- [ ] Licencias, modelos, fuentes y dependencias documentados.
- [ ] Se entrega workspace acumulativo y artefacto verificado cuando corresponda; no solo un patch aislado.

**Gate de release:** no convertir un test saltado, un `continue-on-error`, una compilación o un mockup en un resultado aprobado. Cada informe debe separar `compiled`, `unit_tested`, `integrated`, `hardware_validated` y `distributed`. El scope de una aprobación es la configuración realmente probada.

---

## 12. Referencias técnicas y fuentes verificadas

Consultadas el 7 de diciembre de 2026. Los repositorios públicos cambian; fijar commit y versión antes de adoptar una dependencia. La documentación de fabricantes describe funcionalidades, no demuestra ventajas comparativas ni disponibilidad en todos los planes o mercados.

- **[S1]** FilmCraft, repositorio: https://github.com/storytold/filmcraft
- **[S2]** FilmCraft, arquitectura: https://github.com/storytold/filmcraft/blob/main/docs/architecture.md
- **[S3]** craft-libs, bibliotecas y ejemplo de dependencia por revisión: https://github.com/storytold/craft-libs
- **[S4]** EffectCraft, arquitectura y roadmap: https://github.com/storytold/effectcraft/blob/main/docs/architecture.md y https://github.com/storytold/effectcraft/blob/main/ROADMAP.md
- **[S5]** Adobe Premiere Desktop, release notes (actualización del 6 de diciembre de 2026): https://helpx.adobe.com/premiere/desktop/whats-new/release-notes.html
- **[S6]** Adobe Premiere, novedades: https://helpx.adobe.com/premiere/desktop/whats-new/whats-new.html
- **[S7]** Adobe Premiere, multicámara: https://helpx.adobe.com/mx/premiere/desktop/edit-projects/set-up-multi-camera-sequences-for-editing/create-a-multi-camera-source-sequence.html
- **[S8]** Adobe Premiere, proxies: https://helpx.adobe.com/premiere/desktop/organize-media/ingest-proxy-workflow/create-proxies.html
- **[S9]** Adobe Premiere, export y tone mapping: https://helpx.adobe.com/premiere/desktop/render-and-export/export-files/overview-of-export-settings.html
- **[S10]** CapCut, flujo de edición en escritorio: https://www.capcut.com/resource/how-to-use-capcut-on-pc
- **[S11]** CapCut, generación y edición en timeline: https://www.capcut.com/resource/ai-generation-and-full-timeline-editing-in-capcut-desktop
- **[S12]** OpenTimelineIO: https://github.com/AcademySoftwareFoundation/OpenTimelineIO
- **[S13]** Vello, arquitectura CPU/GPU: https://github.com/linebender/vello/blob/main/ARCHITECTURE.md
- **[S14]** DeepFilterNet, código y releases Rust: https://github.com/Rikorose/DeepFilterNet y https://github.com/Rikorose/DeepFilterNet/releases
- **[S15]** Charon Audio, separación musical en Rust/ONNX: https://github.com/Valkyra-Labs/charon-audio
- **[S16]** Venturi: https://github.com/VenturiVideo/Venturi
- **[S17]** CPAL 0.15.3, timestamps de salida: https://docs.rs/cpal/0.15.3/cpal/struct.OutputStreamTimestamp.html (referencia de API de nuestro código existente).
- **[S18]** Evidencias internas: https://github.com/MauSpi0l/EdiT/tree/closure/time-2 y las ejecuciones CI de la sección 1.

OpenColorIO, RustyBuzz, whisper.cpp y GStreamer se incluyen como candidatos de investigación, no como dependencias verificadas en una compilación de nuestra app. No se han incorporado bibliotecas, pesos ni código externo durante la redacción de este documento.

---

## 13. Decisión final de ingeniería

**El primer trabajo de código es convertir `core::Project` y sus comandos en el modelo real de Studio, con migración de schema, persistencia y una prueba multipista de extremo a extremo.** En paralelo, reparar los fallos de GPU/HDR de forma aislada y reproducible. El resto de la potencialización se incorpora sobre ese modelo único.

El producto debe combinar la continuidad y precisión profesional esperadas de Premiere con el recorrido creativo corto de CapCut, conservando la arquitectura modular y local que estudiamos en FilmCraft. Nuestra diferenciación debe demostrarse en el tiempo hasta la pieza aprobada, la calidad perceptual, la posibilidad de editar cada decisión y la capacidad de escalar variantes con recursos limitados.

No se ha modificado el código fuente ni publicado una nueva release en esta actualización Markdown. Los contratos y nombres de archivos propuestos son especificaciones de implementación, no implementaciones certificadas. Las tareas no se consideran ejecutadas hasta superar sus criterios de aceptación. La 0.9.3 R2 permanece como baseline validada para producción SDR mientras se desarrolla el modelo unificado.

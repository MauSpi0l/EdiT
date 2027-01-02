# EdiT Voice y generación de audio — quinto dominio creativo

Fecha: 2026-12-30. Crate nuevo: `crates/gen-audio` (`douno-gen-audio`),
Rust nativo, sin dependencias nuevas (solo `serde` del workspace).
Reutiliza la ingeniería sonora existente: mezcla, buses, LUFS, true-peak
y exportación no se duplican.

## Cuatro motores

1. **Generación musical** (`musical.rs`): composición algorítmica con
   teoría musical (modos, progresiones por intensidad, motivo temático
   sembrado) y pistas editables Armonía/Bajo/Melodía/Pulso. La estructura
   se reorganiza por duración de escena en compases completos: alargar
   una escena añade compases con progresión válida, no estira el audio.
   Exportación MIDI estándar formato 1 con pista de tempo.
2. **Síntesis sonora** (`sintesis.rs`): aditiva, sustractiva con filtro
   resonante, FM de dos operadores, wavetable con barrido, cuerda por
   modelado físico Karplus-Strong, síntesis granular para partículas y
   texturas, FFT radix-2 y STFT propios.
3. **Generación vocal / EdiT Voice** (`voz.rs`): ver abajo.
4. **Foley procedural** (`foley.rs`): pasos por superficie (madera,
   concreto, grava con crujidos, tierra) a cadencia exacta, impactos
   cinematográficos por masa, viento de ruido rosa con ráfagas y lluvia
   con gotas individuales por intensidad.

## EdiT Voice: arquitectura propia compacta

Fundamentos, no copia de Kokoro/Piper:

- **StyleTTS 2**: estilo latente de 128 dimensiones para timbre,
  prosodia, ritmo y expresividad; interpolable entre interpretaciones.
- **VITS**: alineación monotónica fonema-audio, predictor de duración y
  síntesis no autorregresiva para bajos recursos.
- **iSTFTNet**: reconstrucción acústica por STFT inversa con el DSP en
  Rust del crate.

Presupuesto calculado por módulo (dimensión 320, objetivo 15–40 M):

| Módulo | Parámetros |
|---|---:|
| Codificador de fonemas | 7 393 280 |
| Estilo latente | 4 956 160 |
| Predictor de duración | 3 686 400 |
| Vocoder iSTFTNet | 1 475 072 |
| **Total** | **17 510 912** |

Cuantización selectiva (int8 en codificador y vocoder, fp16 en estilo y
duración): **26 153 472 bytes** de pesos. El tamaño es objetivo
experimental, no garantía de calidad.

### Lo que funciona hoy, medido

- Frontal G2P de español latinoamericano por reglas auditables: seseo,
  yeísmo, h muda, qu/gu/gü, r inicial múltiple, acentos como tónicas.
- Prosodia con controles de editor (velocidad, pausas, entonación,
  énfasis, emoción cinematográfica/publicitaria/íntima/enérgica, F0),
  alineada por muestra al reloj racional sin huecos ni solapes.
- Vista previa por formantes determinista para temporizar escenas y
  sincronización labial antes de cargar el modelo.
- Carga diferida con manifiesto: procedencia y licencia de los datos de
  entrenamiento son parte del contrato.

### Frontera honesta

Sin pesos entrenados con datos autorizados, la ruta neuronal se abstiene
con motivo nombrado (`SinModeloAutorizado`, `LicenciaNoVerificada`,
`MemoriaInsuficiente`); nunca sustituye en silencio por otra voz ni por
un servicio externo. Entrenar EdiT Voice exige corpus español autorizado
y medición de inteligibilidad, latencia y memoria antes de prometer
naturalidad cinematográfica.

## Integración y bidireccionalidad (`grafo.rs`)

- Nodos generativos nativos del grafo audiovisual, mismo reloj racional,
  pistas editables, semillas deterministas y parámetros versionados.
- Video → sonido: movimiento, intensidad cromática, ritmo narrativo y
  diálogo derivan intensidad musical (el diálogo baja la música en la
  composición) y tempo 72–132 BPM.
- Sonido → montaje/VFX: cortes sugeridos en beats fuertes y envolvente
  de energía para dirigir parámetros visuales.
- Presupuesto por RAM: 2–4 GB síntesis procedural segmentada (0,5–1 s
  por segmento, resultado idéntico a una pasada, probado); 16 GB modelos
  locales cuantizados de carga diferida.

## Evidencia

`cargo test -p douno-gen-audio --locked` con Rust 1.95.0:
**24 pasadas / 0 falladas / 0 ignoradas**. Incluye determinismo bit a bit
por semilla en los cuatro motores, notas dentro de escala, MIDI válido,
cadencia de pasos exacta, FFT ida y vuelta, STFT detectando 440 Hz,
G2P latinoamericano, prosodia alineada y arquitectura dentro de
15–40 M. Suite completa del workspace: ver parte de integración.

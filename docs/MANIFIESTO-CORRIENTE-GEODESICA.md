# Manifiesto Corriente Geodésica — EdiT

**Fecha:** 2026-12-28 · **Nombre elegido por Mau:** Corriente Geodésica,
entendida como **todas las corrientes componiendo como un sistema**, no
una sola: mejora sobre mejora, pasar el límite. **Concepto formal
central:** tiempo propio τ(t). **Código:** Rust, determinista, offline,
sin IA en lo esencial. Este manifiesto no promete humo: cada afirmación
lleva su número medido y su límite declarado.

## 1. Qué es

EdiT es un editor de vídeo independiente (douno · BY MAUCHRYS) que crea
su propia corriente de estilo y tecnología en vez de clonar la de otro
editor. La Corriente Geodésica es el sistema completo de corrientes
componibles que, juntas, hacen el trabajo pesado para que la persona
decida la intención y apruebe, en vez de ejecutar cientos de decisiones
mecánicas:

| Corriente | Aporta | Invariante que no rompe |
|---|---|---|
| Montaje que Respira | Ritmo objetivo desde la referencia (cuantiles de plano, pausa protegida, energía) | La frase manda sobre el beat; las pausas quedan protegidas |
| Corriente Geodésica | Camino de cortes de menor coste editorial, DP exacto, coste desglosado por corte | Ningún corte atraviesa diálogo protegido; óptimo exacto, desempate determinista |
| Tiempo Propio | Mapa τ(t) lineal a tramos, racional exacto, monótono, invertible | Nunca invierte causalidad; τ⁻¹∘τ = identidad en los nodos |
| Invariante Iris | Paleta de la referencia como grade + LUT derivada | Se transfiere estilo, nunca contenido; si la paleta ya coincide, identidad |
| Sonido | Loudness hacia el objetivo del destino + limpieza de diálogo | La ganancia nunca empuja el pico sobre el techo; sin medición no se adivina |
| Subtítulos | Cues legibles desde frases temporizadas (CPS, ancho, duración) | El texto nunca se reescribe; lo que no cabe se declara excepción |
| Entrega por destino | Preset que fija geometría, fps racional, loudness y ancho de texto | Dimensiones pares; nadie adivina objetivos |

Detalle de contrato, puertos tipados y composición: `docs/CORRIENTES.md`.

Honestidad formal: «geodésica» es optimización exacta en un grafo de
candidatos y «tiempo propio» es contabilidad exacta del tiempo de fuente
recorrido. No hay relatividad física ni modelos aprendidos en ninguna
capa esencial. La inspiración (relatividad como modelo formal, leyes de
escala, ingeniería moderna) ordena el diseño; la evidencia la ponen las
pruebas.

## 2. El contrato con la persona

1. **Proponer con motivos, nunca imponer.** Toda propuesta automática
   lleva evidencia medible y motivos legibles con números. Si no
   califica, **se abstiene** y dice por qué; no publica nada parcial.
2. **Aprobar es firmar un digest.** La vista previa produce un
   `approval_sha256` exacto de lo revisado (patrón EXP-P2). Si el plan o
   el journal cambiaron, el commit rechaza en vez de aplicar otra cosa.
3. **Todo es reversible.** Cada aplicación es una transacción del journal;
   deshacer restaura el hash exacto del documento anterior.
4. **La persona decide la intención** (referencia, destino, aprobación);
   el sistema compone el resto. Las excepciones salen ordenadas por
   impacto, no escondidas.
5. **Sin IA esencial, sin red.** Voz, color, cortes, subtítulos, efectos
   y entrega funcionan con señal determinista y aritmética, offline.

## 3. El flujo de producto

```text
importar ─> propuesta de corrientes ─> vista previa con motivos
        ─> commit por digest (paso explícito) ─> exportar con QC
```

- Importar: `edit-new`, `edit-import`, `media-ingest` (comandos existentes).
- Propuesta + preview en una llamada: **`corrientes-flujo`** (ayuda en
  español con `corrientes-flujo --help`). No publica nada; si el plan no
  califica sobre el montaje, abstención con motivos y sin digest.
- Commit: `primitivas-aplicar-commit JOURNAL OP_JSON DIGEST`, firmado por
  la persona. Una transacción ejecuta cortes, grade/LUT y ganancia.
- Exportar con QC: comando `corrientes-exportar` (ayuda en español,
  `--presets` lista el catálogo) sobre `exportar_con_preset`
  (`douno-export`) con preset de destino versionado: abstención previa
  sin crear archivo, render en staging, QC sobre el archivo producido y
  publicación solo si pasa chequeo a chequeo. Nunca un éxito fingido.

## 4. Mediciones (olas 1–2, 2026-12-28, Rust 1.95.0)

Todo lo de esta tabla es **material sintético determinista** salvo que se
diga otra cosa. Es evidencia de que la maquinaria hace lo que declara,
no de calidad editorial con material real, que sigue pendiente.

| Qué | Número medido | Límite |
|---|---|---|
| Suite completa | **973 pasadas / 0 falladas / 64 ignoradas**; `cargo check` workspace y desktop/gpu/native-audio en verde | Las 64 ignoradas son E2E/FFmpeg y producción; Windows/GPU físico sin certificar |
| DPM del flujo de un clic | **1,00** decisiones/min a 1× y 10×, **0,84** a 100×; propuesta en 0,9 / 11,7 / 195 ms (1/10/100 min) | Contraste manual ~51 es un **modelo declarado**, no medición con personas |
| Estilo por referencia | Similitud 0,0001 → **0,4882**; W1 de ritmo 2,167 s → **0**; ΔE paleta 97,7 → **17,9**; ΔLUFS 20 → **~0** | Sintético; transfiere técnica (ritmo, paleta, loudness, formato), no contenido ni música ni semántica de planos |
| Limpieza de diálogo | SNR 8,12 → **17,77 dB** (+9,65); de-hum >35 dB/armónico; de-esser >6 dB; tono LUFS −20,00 exacto | Daño sintético conocido (hiss, hum, clicks); voz humana real pendiente |
| Limpieza por streaming | 120 s: SNR 8,14 → **18,07 dB**, LUFS −13,39 → **−16,000**, TP −0,81 → **−4,55**, estado 5,72 MB, diferencia contra `clean()` **0,0** | Memoria O(bloque) verificada en sintético |
| Entrega con preset + QC | 1280×720, 30/1, 8,000 s, LUFS **−13,96**, TP −10,20, QC **6/6**; paridad preview/export MAE 2,059/255, PSNR 28,32 dB | Preset derivado 720p para la prueba; exige audio limpio medible y subtítulos; letterbox, no cover |
| Abstención de entrega | 720p → preset 4K (upscale 3,00×): abstención, **sin archivo**; QC fallido tampoco publica | No se inventan píxeles ni éxitos |
| Banco 10× | Limpieza **10,12×**, referencia **10,00×**, corrientes **7,50×** (DPM 1,000), tracking **8,00×** de coste al pasar a 10× material | VM compartida, release; e234 4K no reproducido en esta máquina |
| Multicámara / escenas | Sincronía por audio con error **0 muestras** en los casos propuestos; escenas precisión/recall **1,000/1,000** | Sintético; deriva entre cámaras y disoluciones pendientes; se abstiene en silencio/periódico/no relacionado |
| Efectos deterministas | Keying MAE 0,0119 → **0,0055**, spill 0,067 → **0**; tracking RMS 1,201 → **0,106 px**; estabilización jitter 7,140 → **0,060 px/f²** | Sintético; material real y rotación/escala de cámara pendientes |
| Máscara trackeada (CLI) | Clip sintético FFmpeg: **150/150** frames aceptados, error final **0,041 px**; clip plano se abstiene | Semilla propuesta por señal, sin inferencia semántica |

## 5. Lo que no se promete (todavía)

- **Material real**: voz humana, cámara y proyectos largos no están
  certificados; todo lo medido arriba es sintético.
- **Windows físico y GPU**: pendientes de CI y máquina real; nada de
  esto se ha subido aún a GitHub.
- **Línea base DPM con personas**: el ~51 manual es modelo, no estudio.
- **Aplicación total del plan**: transiciones graduales, compresión
  sugerida, τ no identidad y cues de corrientes se abstienen con motivos
  al aplicar, en vez de fingirse.
- **TTML**: entrada/salida con ida y vuelta exacta de lo soportado; lo no
  soportado se rechaza explícito, y el mux TTML directo no existe en el
  proveedor de esta máquina (se convierte a SRT/VTT).
- **Gate duro clippy/fmt**: hoy hay ratchet medido (722 warnings únicos,
  317/360 archivos fuera de fmt) con ruta declarada a gate duro; no se
  afirma un árbol limpio de lints que no existe.

## 6. Cómo crece

Una corriente nueva entra si declara invariantes, métrica, puertos
tipados, complejidad e inversa, y compone con las existentes sin romper
sus invariantes. Cada mejora de una capa compone con todas las demás:
esa es la exponencial que busca el proyecto, y se verifica con el banco
10× y el DPM, no con adjetivos. Mejora sobre mejora, con número y límite.

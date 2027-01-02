# Demo de punta a punta — corrientes componibles

Demo reproducible con material sintético: generar material → crear
journal → propuesta de corrientes → vista previa con motivos y DPM →
commit por digest → exportar con preset y QC. Incluye tres
abstenciones provocadas y una corrida exigente de limpieza de diálogo
(ruido rosa + hum + clicks). Todo determinista, sin IA y sin red: el
único requisito externo es `ffmpeg`/`ffprobe` en el PATH.

> **Salidas medidas**: los bloques marcados «corrida real» son salidas
> literales de una corrida ejecutada el 2026-12-28 en Linux con el
> binario compilado desde `582a7cd` (perfil debug) y ffmpeg 9.1. En tu
> máquina los digest y el sha256 del material pueden diferir si tu
> ffmpeg codifica distinto; los números de QC/DPM deben salir iguales
> o casi. Nada de lo marcado como medido está inventado.

## 0. Compilar y preparar la carpeta

```bash
cargo build --locked -p douno-studio --bin douno-studio
BIN=target/debug/douno-studio        # en Windows: target\debug\douno-studio.exe
mkdir demo-corrientes && cd demo-corrientes
$BIN corrientes-flujo --help         # ayuda en español del flujo guiado
$BIN corrientes-exportar --help      # ayuda en español de la entrega
$BIN corrientes-exportar --presets   # catálogo: 5 presets con digest
$BIN corrientes-medir --help         # ayuda del productor referencia/material
```

Presets del catálogo (corrida real): `horizontal-1080p30`
(1920×1080, −14 LUFS, techo −1 dBTP), `horizontal-4k30` (3840×2160,
−14 LUFS), `vertical-1080x1920-30` (−14 LUFS), `vertical-720x1280-30`
(720×1280, −14 LUFS, para material que no cubre 1080×1920 sin upscale)
y `cuadrado-1080-30`
(1080×1080, −16 LUFS); todos 30/1 fps, tolerancia ±1 LUFS,
`upscale_max` 1.0 (no se inventan píxeles).

## 1. Generar el material sintético (ffmpeg)

12 s a 1920×1080@30 (360 fotogramas), música de relleno, «audio
limpio» (ráfagas de seno con pausas, medible en loudness) y subtítulos:

```bash
ffmpeg -v error -nostdin -y -f lavfi -i testsrc2=size=1920x1080:rate=30:duration=12 \
  -f lavfi -i sine=frequency=330:sample_rate=48000:duration=12 \
  -map 0:v -map 1:a -c:v libx264 -preset ultrafast -crf 20 -c:a aac -b:a 128k material.mp4
ffmpeg -v error -nostdin -y -f lavfi -i sine=frequency=220:sample_rate=48000:duration=12 \
  -ac 2 -c:a pcm_s16le music.wav
ffmpeg -v error -nostdin -y -f lavfi -i sine=frequency=440:sample_rate=48000:duration=12 \
  -af "volume=0.25:enable='lt(mod(t\,1.5)\,1)',volume=0:enable='gte(mod(t\,1.5)\,1)',aformat=channel_layouts=stereo" \
  -c:a pcm_s16le audio-limpio.wav
cat > subtitulos.srt <<'EOF'
1
00:00:00,100 --> 00:00:00,900
Primera frase sintética.

2
00:00:01,600 --> 00:00:02,400
Segunda frase sintética.

3
00:00:03,100 --> 00:00:03,900
Tercera frase sintética.
EOF
```

## 2. Crear el proyecto y el journal

El proyecto v1 declara el plano con su sha256 real (se calcula, no se
copia a mano); `migrate` lo pasa a v2 y `edit-init` crea el journal.
De paso se escriben `referencia.json` y `material.json`: la medición
declarada que consumen las corrientes (ritmo/paleta de la referencia;
candidatos de corte, paleta y medición de audio del material propio).
Desde la quinta ola el productor existe:
`corrientes-medir VIDEO referencia|material SALIDA_JSON` decodifica con
FFmpeg (vídeo 5 fps 64×36, audio estéreo 48 kHz en streaming), mide
planos/pausas/energía/paleta mediana lineal o candidatos/medición
LUFS-pico-DC de verdad, escribe el mismo JSON más un bloque
`evidencia` (fuente, sha256, método, abstenciones) y nunca sobrescribe.
Esta demo conserva los JSON declarados para que la corrida siga siendo
reproducible byte a byte; con material real, el paso es
`$BIN corrientes-medir referencia.mp4 referencia referencia.json` y
`$BIN corrientes-medir material.mp4 material material.json`.

```bash
python3 - <<'EOF'
import json, hashlib
sha = hashlib.sha256(open('material.mp4','rb').read()).hexdigest()
proy = {"schema":1,"profile":"16:9","tone":"cine","music":"music.wav","font":"",
 "look":"neutral","fit":"contain","music_gain":0.22,"normalize":True,
 "clean_dialogue":True,"shots":[{"path":"material.mp4","available":360,
 "has_audio":True,"sha256":sha,"id":"plano-demo","start":0,"frames":360,
 "locked":False,"dialogue":False,"title":"","template":"none",
 "reason":"material sintético demo corrientes"}]}
open('production.studio.json','w').write(json.dumps(proy,indent=2))
dur = 360*1600
ref = {"ritmo":{"duraciones_plano":[96000]*6,"pausas":[12000],"energia":[0.5]*6},
 "paleta":{"mediana_lineal":[0.30,0.22,0.16]},"duracion":dur}
mat = {"candidatos":[{"muestra":k*24000,"distancia_beat":0,
 "discontinuidad_audio":0.1,"salto_movimiento":0.1,"repeticion":0.0,
 "confianza":0.95,"dialogo_protegido":False} for k in range(1,dur//24000)],
 "duracion":dur,"paleta":{"mediana_lineal":[0.18,0.20,0.24]},
 "medicion":{"integrado_lufs":-21.0,"pico_dbfs":-9.0,"dc":[0.0,0.0]},"frases":[]}
open('referencia.json','w').write(json.dumps(ref,indent=2))
open('material.json','w').write(json.dumps(mat,indent=2))
open('opciones.json','w').write('{"draft": true}\n')
print(sha)
EOF
$BIN migrate production.studio.json v2.json
$BIN edit-init v2.json journal
$BIN edit-status journal
```

Corrida real:

```text
360 frames, 576000 samples. ["Compatible projection only. Global mix, fit, look and backend remain Studio settings."]
{ "revision": 0, "document_sha256": "4eb245d2…", "undo_depth": 0, … }
```

Cómo leerlo: `revision 0` es el montaje recién importado; el
`document_sha256` es la identidad exacta del documento (servirá para
comprobar el undo en §5).

## 3. Propuesta de corrientes (sin tocar el journal)

```bash
$BIN primitivas-corrientes referencia.json material.json horizontal > propuesta.json
```

Devuelve la operación `set_primitive` con el registro
`corrientes:un-clic`: las 7 corrientes (Respira, Geodésica, Tiempo
Propio, Iris, Sonido, Subtítulos, Entrega) con explicación, métrica e
inversa por corriente, más el DPM. Corrida real (extracto):
Geodésica propone 5 cortes (muestras 96 000…480 000, coste editorial
total 2.500, óptimo DP exacto con 90 transiciones); Iris balance RGB
[1.667, 1.1, 0.667] con distancia de paleta 0.1456 → ~0; DPM del flujo
5.0 (1 decisión / 0.20 min) frente a 35.0 del modelo manual (7
decisiones). Esto es solo la propuesta: no califica contra el montaje
ni publica nada.

## 4. Vista previa con motivos y DPM (`corrientes-flujo`)

```bash
$BIN corrientes-flujo journal referencia.json material.json horizontal op.json > flujo.json
```

Encadena propuesta + calificación sobre el montaje actual, guarda la
op en `op.json` (archivo nuevo; si ya existe, error: no sobrescribe) y
**no publica**: la revisión sigue en 0. Los motivos van a stderr, el
JSON completo a stdout. Corrida real (stderr literal):

```text
motivo: Respira: ritmo de 6 planos: mediana 2.00 s, planos entre 2.00 y 2.00 s, pausa protegida ≥ 0.25 s
motivo: Geodésica: 5 cortes, coste editorial total 2.500 (óptimo DP exacto, 90 transiciones)
motivo: Tiempo Propio: τ con 2 nodos: 12.00 s de secuencia recorren 12.00 s de fuente; error de ida y vuelta 0 muestras
motivo: Iris: balance RGB [1.6666666, 1.1, 0.6666667] hacia la paleta de referencia; distancia 0.1456 → 0.0000
motivo: Sonido: ganancia 7.00 dB hacia -14.0 LUFS (techo -1.0 dBFS), DC [0.0, 0.0] a retirar
motivo: Subtítulos: 0 cues, CPS máximo 0.0 (límite 20), ancho 42×2
motivo: Entrega: destino Horizontal: 1920×1080 a 30/1 fps, -14 LUFS, techo -1.0 dBFS, subtítulos de 42 caracteres
motivo: DPM flujo 5.00 (1 decisiones / 0.20 min) frente a modelo manual 35.00
siguiente paso: revisa los motivos y, si apruebas, firma el digest exacto: douno-studio primitivas-aplicar-commit journal op.json e8209cc6…
```

Cómo leer el JSON (`flujo.json`): `califica: true`;
`aplicacion.cortes_frame: [60,120,180,240,300]`;
`aplicacion.ganancia_db: 7.0`, `lufs_resultante: -14.0`;
`approval_sha256` (64 hex) es lo único que hay que firmar, y solo si
los motivos convencen; `pasos` nombra los 5 pasos del flujo y
`exportar.comando` el comando exacto del paso 5 con el preset
sugerido (`horizontal-1080p30`). Si no califica, `approval_sha256` es
`null` y `motivos_abstencion` explica por qué (§7): no hay digest que
firmar a ciegas.

Nota honesta: «Subtítulos: 0 cues» porque `frases` va vacío en el
material declarado; la pista de subtítulos del journal queda a `null`
y el SRT de la entrega es el archivo externo del §1.

## 5. Commit por digest (paso explícito, tuyo)

```bash
DIG=$(python3 -c "import json;print(json.load(open('flujo.json'))['approval_sha256'])")
$BIN primitivas-aplicar-commit journal op.json 0000000000000000000000000000000000000000000000000000000000000000
# → error, exit 1: "La propuesta cambió desde la vista previa; revisa los motivos y aprueba el digest nuevo"
$BIN primitivas-aplicar-commit journal op.json $DIG
$BIN edit-status journal     # revision 1, undo_depth 1
$BIN primitivas-list journal # registro corrientes:un-clic con motivos y DPM
```

Corrida real: un digest alterado se rechaza sin tocar el journal; con
el digest exacto, una sola transacción (revisión 0 → 1) aplica cortes
en los fotogramas 60…300 y la capa Iris. Deshacer es exacto:

```bash
cp -r journal journal-undo
printf '{"expected_revision":1,"request_id":"undo-demo","change":{"action":"undo"}}' > undo.json
$BIN edit-commit journal-undo undo.json   # document_sha256 vuelve al inicial 4eb245d2…
```

## 6. Exportar con preset y QC

```bash
$BIN corrientes-exportar journal horizontal-1080p30 audio-limpio.wav subtitulos.srt entrega.mp4 opciones.json
```

`opciones.json` trae `{"draft": true}` (encoder ultrafast/crf 23; el
QC sigue siendo el del preset). Sin opciones, render completo. La
salida nunca sobrescribe: si `entrega.mp4` existe, error. Corrida
real (27 s en la máquina de la corrida, binario debug; stderr
literal):

```text
nota: el audio limpio sustituye a la mezcla del journal (diálogo y música no entran en esta ruta); la ganancia la decide la normalización del preset sobre el audio medido
nota: mezcla journalada del plan (ganancia +7.00 dB, origen corrientes:un-clic) no se suma: manda la normalización del preset sobre el audio limpio medido
nota: capa Iris journalada aplicada como grade diagonal en lineal (balance [1.666667, 1.1, 0.666667], cubo 33³)
nota: draft: encoder ultrafast/crf 23; el QC sigue siendo el del preset
QC horizontal-1080p30: OK
  [ok] resolucion: esperado 1920x1080, medido 1920x1080
  [ok] fps: esperado 30/1, medido 30/1
  [ok] duracion: esperado 12.000s ±0.033s, medido 12.000s
  [ok] lufs: esperado -14.0 ±1.0 LUFS, medido -13.97 LUFS
  [ok] true_peak: esperado <= -1.0 dBTP, medido -11.23 dBTP
  [ok] subtitulos: esperado presentes, medido presentes
```

Cómo leer el JSON: `estado: "publicado"`, `publicado: true`,
`plan.ganancia_db: 20.96` (normalización sobre el audio limpio
medido, no la ganancia +7 dB del plan de corrientes: las notas lo
declaran), `plan.escala: 1.0`, `salida_medida` con
`lufs_integrado: -13.97`, `true_peak_dbtp: -11.23`, duración 12.0 s y
subtítulos presentes; `qc.chequeos` pasa chequeo a chequeo. El archivo
resultante (19 970 573 bytes en la corrida) lleva h264 1920×1080@30,
aac y pista `mov_text`, verificable con `ffprobe entrega.mp4`. Si el
QC fallara, no se publicaría nada y el comando saldría con error
además del JSON (`estado: "qc_fallido"`).

## 7. Abstenciones provocadas (así se leen)

Toda abstención: JSON con `estado: "abstencion"`, `publicado: false`,
`motivos_abstencion` con la razón precisa, exit ≠ 0 y **sin archivo
creado**. Corrida real, tres casos:

```bash
# a) Sin audio limpio ni subtítulos («-» = no hay):
$BIN corrientes-exportar journal horizontal-1080p30 - - entrega2.mp4
# abstención: sin audio limpio medible (limpieza aprobada): el objetivo LUFS del preset
#   no se puede garantizar sobre la mezcla sin medir, no se adivina ganancia
# abstención: sin subtítulos: el QC del preset exige subtítulos presentes en la entrega

# b) Upscale a 4K desde 1080p:
$BIN corrientes-exportar journal horizontal-4k30 audio-limpio.wav subtitulos.srt entrega-4k.mp4 opciones.json
# abstención: fuente 1920x1080 exige upscale 2.00x para 3840x2160 (máximo declarado 1.00x):
#   no se inventan píxeles

# c) Propuesta sobre otro material (referencia/material de 60 s contra secuencia de 12 s;
#    genera referencia-60s.json/material-60s.json igual que en §2 con dur=60*48000):
$BIN corrientes-flujo journal referencia-60s.json material-60s.json horizontal
# califica: false, approval_sha256: null, revisión intacta
# abstención: el plan de cortes cubre muestras [0, 2880000) y la secuencia tiene 576000:
#   plan sobre otro material (+ un motivo por corte fuera de la secuencia)
```

La lectura es siempre la misma: el motivo nombra la condición que
falta y qué haría falta; se corrige eso y se repite el comando. Nunca
hay publicación parcial ni ganancia/píxeles adivinados.

## 8. Corrida exigente: limpieza de diálogo con ruido + hum + clicks

Material sucio con verdad conocida: ráfagas «diálogo» de 440 Hz +
ruido rosa + hum de 60 Hz + clicks cada 0,37 s, y una referencia de
solo ruido+hum para el perfil espectral. Formato que pide la
superficie: PCM f32le estéreo 48 kHz sin cabecera.

```bash
mkdir exigente && cd exigente
ffmpeg -v error -nostdin -y -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=12" \
  -f lavfi -i "anoisesrc=color=pink:sample_rate=48000:duration=12:amplitude=0.08:seed=7" \
  -f lavfi -i "sine=frequency=60:sample_rate=48000:duration=12" \
  -filter_complex "[0:a]volume=0.30:enable='lt(mod(t\,1.5)\,1)',volume=0:enable='gte(mod(t\,1.5)\,1)'[voz];[2:a]volume=0.05[hum];[voz][1:a][hum]amix=inputs=3:normalize=0,aeval='val(0)+if(lt(mod(t\,0.37)\,0.001)\,0.6\,0)':c=same,pan=stereo|c0=c0|c1=c0,alimiter=limit=0.95[out]" \
  -map "[out]" -c:a pcm_f32le -f f32le sucio.f32le
ffmpeg -v error -nostdin -y -f lavfi -i "anoisesrc=color=pink:sample_rate=48000:duration=2:amplitude=0.08:seed=7" \
  -f lavfi -i "sine=frequency=60:sample_rate=48000:duration=2" \
  -filter_complex "[1:a]volume=0.05[hum];[0:a][hum]amix=inputs=2:normalize=0,pan=stereo|c0=c0|c1=c0[out]" \
  -map "[out]" -c:a pcm_f32le -f f32le ruido.f32le
$BIN primitivas-limpieza-preview sucio.f32le ruido.f32le
```

Corrida real, antes/después del `report` (cadena: de-click → de-hum →
reducción espectral 12 dB con perfil → de-esser → gate/EQ/compresor/
limitador → normalización LUFS/true-peak):

| medición | antes | después |
|---|---|---|
| LUFS integrado | −25.00 | −25.67 |
| true-peak | −2.32 dBTP | −1.50 dBTP (techo de la cadena) |
| pico de muestra | −2.90 dBFS | −1.50 dBFS |
| RMS izquierdo | −27.18 dBFS | −28.39 dBFS |
| DC izquierdo | 0.00263 | 0.00006 |
| de-click | — | 132 rachas reparadas, 264 muestras, corrección máx. 0.188 |
| de-esser | — | 0 fotogramas reducidos (sin sibilancia que tratar) |

Lectura honesta de esta corrida:

- El de-click repara 132 rachas de impulsos y el DC cae ~40×; el RMS
  baja 1,2 dB por la reducción
  espectral con perfil de ruido.
- **El hum de 60 Hz no era el objetivo del de-hum** en esta corrida:
  la cadena declaraba «notches en 50 Hz × 4 armónicos», así que un hum
  de 60 Hz solo lo atenuaba la reducción espectral. **Actualización
  quinta ola**: el preset de diálogo lleva de-hum `auto` (detección
  medida 50/60 por energía espectral y armónicos, abstención neutra
  sin hum claro; payloads aprobados antes conservan su semántica fija).
  Medido con la variante sin clicks de este mismo material:
  `dehum_auto_60hz_x4`, fundamental 60 Hz a −49,9 dBFS con prominencia
  12,7 dB sobre laterales, LUFS −28,53 → −16,00. En material de 50 Hz
  la detección sigue eligiendo 50 (verificado en pruebas).
- La normalización a −16 LUFS **no se alcanzó**: quedó limitada por
  true-peak (`limited_by_true_peak: true`, ganancia −0.25 dB) y el
  resultado es −25.67 LUFS. Con diálogo real de nivel normal esto no
  debería morder; con este material sintético de ráfagas cortas, sí.
- `primitivas-limpieza-preview` **solo informa**: no escribe el audio
  limpio a un archivo. Por eso en §6 el `audio-limpio.wav` se genera
  con ffmpeg; producirlo desde material sucio con un comando CLI es
  hoy un hueco de la superficie (la limpieza journalable existe como
  `primitivas-limpieza-dialogo`, pero no renderiza el WAV).

## 9. Límites de la superficie encontrados en esta demo

1. ~~**Medición de referencia/material sin comando**~~: resuelto en la
   quinta ola con `corrientes-medir` (ver §2). Límites declarados del
   productor: resolución de corte 0,2 s (muestreo 5 fps), tope 1800 s,
   HDR se abstiene, frases vacías sin transcripción y protección de
   diálogo por actividad acústica modulada (proxy, no ASR).
2. **Audio limpio sin productor CLI** *(cerrado en la quinta ola)*:
   `primitivas-limpieza-escribir PCM_F32LE RUIDO_O_- SALIDA_WAV` corre
   la misma cadena del preview y escribe el WAV limpio que
   `corrientes-exportar` exige, con digest y mediciones antes/después;
   entrada no medible es abstención con motivos y sin archivo. La cota
   acotada del preview (≤30 s) sigue aplicando.
3. **Subtítulos de la entrega externos** *(cerrado en la quinta ola)*:
   con `SUBTITULOS` en «-», `corrientes-exportar` muxea la pista del
   documento (`_edit_subtitulos_v1`) como `mov_text` desde un SRT
   temporal en staging, declarado con origen y digest; un archivo
   externo explícito manda sobre la pista, también declarado.
4. **τ identidad en la demo**: el plan no retemporiza (12 s → 12 s);
   τ no identidad compone en el journal, pero esta demo no lo ejercita.
5. ~~**De-hum a 50 Hz**~~: resuelto en la quinta ola (auto 50/60 con
   abstención, ver §8). Queda la normalización de limpieza limitada por
   true-peak en material de ráfagas (§8).
6. Lo que la ruta con preset no representa del journal (títulos,
   efectos por clip, transiciones, capas de color no diagonales,
   varias pistas de vídeo) se abstiene con motivo: para eso,
   `sequence-render`.

## 10. Resumen de la corrida real

| paso | resultado medido |
|---|---|
| importar | 360 fotogramas, 576 000 muestras, revisión 0 |
| propuesta | 5 cortes, coste 2.500, paleta 0.1456 → ~0, DPM 5.00 vs 35.00 manual |
| preview | califica, sin publicar; digest `e8209cc6…` |
| commit | digest malo rechazado; exacto → revisión 1; undo exacto al sha inicial |
| exportar | publicado, QC 6/6 ok, −13.97 LUFS (objetivo −14 ±1), TP −11.23 dBTP (techo −1), ganancia +20.96 dB, 12.000 s |
| abstenciones | sin audio/subtítulos, upscale 2.00× y plan de otro material: motivo preciso, exit ≠ 0, sin archivo |
| exigente | de-click 132 rachas, DC 0.00263 → 0.00006, RMS −1.2 dB; hum 60 Hz fuera del de-hum 50 Hz; −16 LUFS no alcanzado (límite TP) |

## 11. Quinta ola: corrida real con los comandos nuevos

Corrida ejecutada el 2026-12-28 (07:52 CST) con el binario integrado
de la quinta ola, material sintético nuevo: referencia de 6 planos de
color de 2 s con ráfagas de diálogo, material `testsrc2` 12 s.

```bash
$BIN corrientes-medir referencia.mp4 referencia referencia.json
$BIN corrientes-medir material.mp4 material material.json
$BIN corrientes-flujo journal referencia.json material.json horizontal op.json
$BIN primitivas-aplicar-commit journal op.json <digest del flujo>
$BIN primitivas-limpieza-escribir dialogo.f32le ruido.f32le audio-dialogo.wav
$BIN corrientes-exportar journal horizontal-1080p30 audio-dialogo.wav subtitulos.srt entrega.mp4 opciones.json
```

Resultados medidos, sin maquillar:

- `corrientes-medir` referencia: planos `[96000, 96000, 96000,
  192000, 96000]` muestras — detectó 4 de 5 cortes; dos planos se
  fusionaron a la resolución de 0,2 s declarada. Pausas medidas
  ~0,48–0,52 s; paleta lineal no nula; abstención parcial declarada
  (color sin metadatos, asume sRGB).
- Material: 23 candidatos, LUFS −21,83, pico −20,94 dBFS; abstenciones
  declaradas: sin onsets (distancia_beat neutra), frases vacías sin
  transcripción, vídeo plano sin cortes.
- Flujo: califica, digest firmado, commit revisión 1 con 2 cortes
  (frames 120/240), distancia de paleta 0,146 → 0,020, DPM 15,00
  frente a 20,00 manual (material medido real, no declarado: el DPM
  es peor que en la demo declarada y así se reporta).
- Limpieza exigente (ruido rosa + hum 60 Hz + clicks, §8):
  `primitivas-limpieza-escribir` escribió el WAV con digest;
  LUFS −25,00 → −25,78, DC 0,00263 → 0,00008, y el de-hum automático
  **se abstuvo** en este material (prominencia bajo el umbral con
  clicks presentes; la variante sin clicks sí detecta 60 Hz, ver
  pruebas). Exportar ese WAV se abstuvo con motivo preciso: el techo
  −1 dBTP limita la ganancia y el LUFS predicho −25,30 queda fuera
  de −14±1; sin archivo publicado.
- Diálogo a nivel normal: limpieza −23,77 → −16,00 LUFS, TP −13,54;
  export publicado QC 6/6, 1920×1080@30, 12,000 s, −13,97 LUFS,
  TP −11,52 dBTP, pista `mov_text` presente (ffprobe).
- El mux de la pista del documento con «-» queda verificado en la
  prueba E2E de `entrega_cli` (cues extraídos coinciden ±1 ms); en
  esta corrida el plan generó 0 cues (sin frases), así que la
  entrega usó SRT externo, declarado en el JSON.

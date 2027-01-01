# Ciclo autónomo ECAP (barrera 4)

Harness reproducible que ejecuta el ciclo completo de un agente
externo sobre un proyecto real con material sintético registrado
(nunca material de Mau), contra el puente Rust local:

```bash
python3 scripts/ciclo_autonomo.py            # construye el puente y corre
python3 scripts/ciclo_autonomo.py --force    # repite limpiando su workdir
python3 scripts/test_ciclo_autonomo.py       # tests sin puente
```

Fases, cada una verificada contra la respuesta real del puente:

1. **Registrar**: genera Y4M 160×90@30 (90 cuadros, cambio de escena
   a mitad) + WAV estéreo 48 kHz (acorde + clicks 120 BPM) en el
   workdir, crea proyecto real vacío (`/api/project/open`) y registra
   ambos medios con probe+SHA-256 (`/api/media/register`, vídeo
   insertado en V1).
2. **Investigar**: `research.note` + `ref.set` (paleta/ritmo) y
   `research.query` debe encontrar lo registrado.
3. **Interpretar**: `intent.set` con meta y una variable protegida
   (`color|clip:<id>|exposure`), `perception.get` lv2.
4. **Presupuesto**: `budget.set` antes de construir.
5. **Planificar**: `plan.set` + plan `dry_run` (la revisión no se mueve).
6. **Construir**: lote atómico en exactamente 1 revisión
   (`ed.split` en el beat, `ed.ins` audio, `co.adj`, `au.adj`,
   `mo.layer` título, `sub.cue`, preset/resolución de entrega).
7. **Observar**: percepción lv3 + frame PNG real del visor
   (`/api/viewer?frame=50`), guardado con su sha256.
8. **Corregir**: `eval.q` (dim22, `store=1`); si Q < `--q-min`,
   `rev.delta` solo con variables libres y reevaluación, hasta
   Q suficiente, `--max-iter` o presupuesto superado. La parada
   queda nombrada en la evidencia.
9. **Protegida** (control negativo): `rev.delta` sobre la variable
   protegida debe abstenerse sin mover la revisión.
10. **Exportar**: `ex.out` dry (recibo de consumo) y real
    (`ciclo.y4m` + WAV + `ciclo.y4m.recibo.json` en
    `<proyecto>/entregas/`); sha256 y bytes de cada artefacto se
    verifican en disco y el QC debe dar 90 cuadros 256×144.
11. **Registro**: `mem.set` operativa, `exec.log` con todas las ops
    del ciclo y `budget.get` final.

El workdir por defecto es `~/workspace/ciclo-autonomo-evidencia`,
fuera del repo: proyecto, medios, frame, entregas y
`evidencia.json` son evidencia local y no entran en git. El harness
rechaza un workdir dentro del repo y `--force` solo limpia
workdirs marcados por él mismo. El puente se para con «salir» por
PTY para liberar el `writer.lock`.

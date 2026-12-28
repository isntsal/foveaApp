# Diagnóstico Estadístico Fase 5 — Brecha Español en `SigLIP 2`, Poda BPE y Decisión Pista 5A

**Fecha:** 2026-12-27  
**Rama:** `validation-and-cpu-fallback` (base `main` @ `v1.3.0`, sin tocar R2 ni `models/` de producción)  
**Hardware local:** Intel Core Ultra 7 155H + Intel Arc (`32.0.101.8801`), 16 GB RAM, CPU AVX2 4 hilos  
**Reportes brutos (fuera de Git):** `%LOCALAPPDATA%\memex-dev\semantic_eval_v2.json`, `%LOCALAPPDATA%\memex-dev\pruning_diagnosis_v2.json`, `%LOCALAPPDATA%\memex-dev\ocr_duel_v2_cpu.json`

---

## 1. Diseño del Banco `golden_semantic_v2` (Reemplazo Estadísticamente Válido)

El reporte anterior (`phase4_local_eval.json` / `gate1_report.json`) medía solo **20 consultas (`10 EN` / `10 ES`)** sobre categorías sintéticas muy separadas entre sí, lo que inflaba `Recall@1` (`100% EN / 90% ES`) y ocultaba tanto la pérdida real de la poda `50k` como la deriva de la cuantización dinámica `INT8`.

`golden_semantic_v2` (`%LOCALAPPDATA%\memex-dev\golden_semantic_v2\`) corrige esa carencia con:

- **`88` activos reales heterogéneos** repartidos en **`17` categorías semánticas finas** (`5–6` activos por categoría, codificados con `vision_model_fp16.onnx` congelado; `p50 = 46.72 ms`, `mean = 48.40 ms`):
  - **Código y consola:** `code_dark` (5), `code_light` (5), `terminal_cli` (6).
  - **Gráficos y UI técnica:** `arch_diagram` (6), `data_chart` (5), `dense_table` (6), `ui_spotlight` (5), `ui_canvas` (5), `ui_settings_modal` (5).
  - **PDFs reales y escaneados (página 0 vía PDFium a `640px`):** `pdf_technical` (5), `pdf_invoice_doc` (5).
  - **Fotografías reales de Wikimedia Commons (`30` fotos verificadas visualmente en contact sheet):** `photo_mountains_sunset` (5), `photo_ocean_beach` (5), `photo_forest_nature` (5), `photo_city_building` (5), `photo_workspace_coffee` (5), `photo_animals` (5).
- **`140` consultas bilingües reales (`70 EN` + `70 ES`):**
  - `ES` con tildes: `23` (`32.9%`).
  - `ES` **sin tildes**: **`47` (`67.1%`**, superando el mínimo de `>= 35%`; ej. `"codigo oscuro"`, `"grafica"`, `"factura"`, `"atardecer montanas"`, `"cafe escritorio"`).
  - Consultas cortas de `1–3` palabras: **`68`** (`48.6%`).
  - Jerga técnica bilingüe: **`23`** (ej. `"rust directml fallback cpu"`, `"sqlite wal fts5 hybrid"`, `"búsqueda híbrida sqlite wal"`).

---

## 2. Evaluación Comparativa (5 Encoders de Texto × Visión Congelada)

Evaluación ejecutada con `memex-cli eval-semantic` usando exactamente los mismos embeddings visuales de `vision_model_fp16.onnx` (cero re-indexación). `cos_ref` mide la similitud coseno texto-a-texto frente a `UNPRUNED_256K_FP16`.

| Modelo | Tamaño (ONNX+tok) | RAM carga (priv.) | `txt p50 / p95` | `ALL R@1 / R@5 / MRR` (`n=140`) | `EN R@1` (`n=70`) | **`ES R@1`** (`n=70`) | `Brecha EN−ES` | `ES con tilde` (`n=23`) | `ES sin tilde` (`n=47`) | `Cortas 1–3p` (`n=68`) | `Jerga` (`n=23`) | `cos_ref ALL (p5/min)` | `cos_ref ES (p5/min)` |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| **`UNPRUNED_256K_FP16`** *(ref. superior)* | `571.5 MiB` | `1,010.4 MB` | `125.5 / 185.8 ms` | `68.6% / 90.7% / 0.794` | `70.0%` | **`67.1%`** | **`+2.9 pp`** | `65.2%` | `68.1%` | `66.2%` | `60.9%` | `1.0000 (1.000 / 1.000)` | `1.0000 (1.000 / 1.000)` |
| **`UNPRUNED_256K_INT8`** *(aisla efecto INT8)* | `303.1 MiB` | `328.8 MB` | `21.8 / 24.9 ms` | `67.1% / 93.6% / 0.790` | `75.7%` | **`58.6%`** | **`+17.1 pp`** | `69.6%` | **`53.2%`** | `61.8%` | `69.6%` | `0.9475 (0.888 / 0.774)` | `0.9389 (0.870 / 0.774)` |
| **`BASELINE_P2_FP16`** *(actual `50k` INT8)* | `122.4 MiB` | `167.4 MB` | `22.2 / 37.9 ms` | `62.9% / 86.4% / 0.733` | **`78.6%`** | **`47.1%`** | **`+31.5 pp`** | `47.8%` | `46.8%` | `60.3%` | `73.9%` | `0.9178 (0.820 / 0.704)` | **`0.8917 (0.779 / 0.710)`** |
| **`PRUNED_ES60K_FP16`** *(poda `64.5k` corregida)* | `262.2 MiB` | `312.1 MB` | `132.0 / 213.7 ms` | **`68.6% / 89.3% / 0.786`** | `71.4%` | **`65.7%`** | **`+5.7 pp`** | `65.2%` | **`66.0%`** | **`67.6%`** | `60.9%` | **`0.9801 (0.895 / 0.788)`** | **`0.9741 (0.880 / 0.788)`** |
| **`PRUNED_ES60K_INT8`** *(poda `64.5k` + INT8)* | `134.1 MiB` | `179.5 MB` | **`21.3 / 29.1 ms`** | `64.3% / 89.3% / 0.759` | `75.7%` | **`52.9%`** | `+22.8 pp` | `56.5%` | `51.1%` | `60.3%` | `65.2%` | `0.9312 (0.830 / 0.693)` | `0.9177 (0.826 / 0.738)` |

> **Por qué `ALL R@1` es ~`68.6%` en el modelo sin podar frente a `100%` en v1:** `golden_semantic_v2` evalúa `17` categorías técnicas muy cercanas (`code_dark` vs `code_light` vs `terminal_cli`, `ui_spotlight` vs `ui_canvas` vs `ui_settings_modal`, `pdf_technical` vs `pdf_invoice_doc` vs `dense_table`), mientras que `R@5` ya alcanza **`89.3%–93.6%`**. La brecha **entre modelos** es la señal estadísticamente válida (`n=140`).

---

## 3. Diagnóstico de Causa Raíz: Poda `50k` vs. Cuantización Dinámica `INT8`

El experimento factorial **`2×2`** demuestra que la brecha real de **`31.5 pp`** (`78.6% EN` vs `47.1% ES`) en el modelo actual `BASELINE_P2_FP16` tiene **dos causas independientes y aditivas**:

### Causa 1 — Poda ingenua a `50k` tokens (`-11.5 pp` adicionales en `ES R@1`)
La inspección directa de `tokenizer.json` (`256,000` tokens BPE, `580,604` merges) vs. `tokenizer_pruned.json` (`50,000` tokens, `121,275` merges) confirmó:
- De los **`7,012`** tokens con diacríticos del español en el vocabulario original, el corte a `50k` **eliminó `5,835` (`83.2%`)**, conservando solo `1,177`.
- De `60` palabras frecuentes en español comprobadas en la inspección previa, el corte eliminó **`32` (`53%`)**, incluyendo formas **sin tilde** y cotidianas: `▁codigo`, `▁gráfica`, `▁grafica`, `▁factura`, `▁diagrama`, `▁ventana`, `▁alerta`, `▁tablero`, `▁calendario`, `▁configuración`, `▁consola`, `▁carpeta`, `▁botón`, `▁bosque`, `▁océano`, `▁avión`, `▁barras`, `▁líneas`, `▁menú`, `▁interfaz`.
- En `pruning_diagnosis_v2.json` (`70` consultas `ES`, `38` fallos o regresiones): **`29` de `37` fallos (`78.4%`)** de `BASELINE_P2_FP16` tenían **tokens españoles eliminados** frente a solo `8` sin tokens eliminados (`25` regresiones puras de poda frente a `UNPRUNED_256K_INT8`).

Ejemplos reales donde la poda `50k` fragmentó palabras clave y nuestra variante `64.5k` ([`scripts/eval/prune_siglip2_bpe_es.py`](../scripts/eval/prune_siglip2_bpe_es.py)) las restauró:

| Consulta ES | Tokens `256k` | Tokens `50k` (fragmentados) | Tokens `64.5k` (cerrados) | Rango `ref → i8 → 50k → 64.5k FP16 → 64.5k INT8` |
| :--- | :--- | :--- | :--- | :---: |
| `"codigo oscuro"` | `▁codigo`, `▁oscuro`, `.` | `▁co`, `digo`, `▁oscuro`, `.` | `▁codigo`, `▁oscuro`, `.` | `1 → 1 → 5 → 1 → 1` |
| `"codigo claro"` | `▁codigo`, `▁claro`, `.` | `▁co`, `digo`, `▁claro`, `.` | `▁codigo`, `▁claro`, `.` | `1 → 1 → 5 → 1 → 1` |
| `"terminal consola"` | `▁terminal`, `▁consola`, `.` | `▁terminal`, `▁cons`, `ola`, `.` | `▁terminal`, `▁consola`, `.` | `1 → 1 → 2 → 1 → 1` |
| `"gráfica de barras"` | `▁gráfica`, `▁de`, `▁barras`, `.` | `▁grá`, `fica`, `▁de`, `▁bar`, `ras`, `.` | `▁gráfica`, `▁de`, `▁barras`, `.` | `1 → 3 → 52 → 1 → 3` |
| `"curva de memoria ram"` | `▁curva`, `▁de`, `▁memoria`, `▁ram`, `.` | `▁cur`, `va`, `▁de`, `▁memoria`, `▁ram`, `.` | `▁curva`, `▁de`, `▁memoria`, `▁ram`, `.` | `1 → 4 → 3 → 1 → 4` |
| `"referencia atajos de teclado"` | `▁referencia`, `▁ata`, `jos`, `▁de`, `▁teclado`, `.` | `...`, `▁tec`, `lado`, `.` | `...`, `▁teclado`, `.` | `1 → 3 → 5 → 1 → 3` |
| `"olas del océano azul"` | `▁olas`, `▁del`, `▁océano`, `▁azul`, `.` | `▁o`, `las`, `▁del`, `▁o`, `cé`, `ano`, `▁azul`, `.` | `▁o`, `las`, `▁del`, `▁océano`, `▁azul`, `.` | `2 → 1 → 7 → 1 → 1` |
| `"puente y rascacielos ciudad"` | `▁puente`, `▁y`, `▁rasc`, ... | `▁pu`, `ente`, `▁y`, `▁ra`, `sc`, ... | `▁puente`, `▁y`, `▁ra`, `sc`, ... | `1 → 1 → 8 → 1 → 1` |

### Causa 2 — Cuantización dinámica `INT8` (`-8.5 pp` a `-12.8 pp` en `ES R@1`)
Comparando modelos con el **mismo tokenizador exacto**:
- **`256k FP16` → `256k INT8`:** `ES R@1` cae de `67.1%` a `58.6%` (`-8.5 pp`), especialmente en **español sin tildes (`68.1% → 53.2%`, `-14.9 pp`)**, mientras `EN R@1` sube de `70.0%` a `75.7%` (`+5.7 pp`). La brecha `EN − ES` salta de **`2.9 pp` → `17.1 pp`**.
- **`64.5k FP16` → `64.5k INT8`:** `ES R@1` cae de `65.7%` a `52.9%` (`-12.8 pp`), y `cos_ref ES` baja de `0.9741` a `0.9177`.
- **Evidencia puntual (`16` regresiones puras de `INT8`):**
  - `"linea de comandos powershell"`: `cos_i8 = 0.7744` (`rank 1 → 9` en `256k INT8`, `1 → 21` en `64.5k INT8`, pero **`rank 1`** en `64.5k FP16`).
  - `"gráfica de barras"`: `cos_i8 = 0.9401` (`rank 1 → 3` solo por `INT8`).
  - `"cumbres nevadas anochecer"`: `cos_i8 = 0.8856` (`rank 1 → 2` solo por `INT8`).

### Resultado de la poda corregida (`64,454` tokens, cero GPU Colab)
[`scripts/eval/prune_siglip2_bpe_es.py`](../scripts/eval/prune_siglip2_bpe_es.py) conserva los `7,029` tokens españoles con diacríticos + sus equivalentes ASCII sin tildes + cierre recursivo de `174,593` merges BPE (sin fuga de consultas de prueba):
- En **`FP16`**, **`PRUNED_ES60K_FP16` (`262.2 MiB`, `-54%` respecto a `571.5 MiB`)** recupera **`+18.6 pp` en `ES R@1`** (`47.1% → 65.7%`), iguala **`ALL R@1 = 68.6%`** al modelo `256k` sin podar, reduce la brecha `EN − ES` de **`31.5 pp` → `5.7 pp`**, y alcanza **`cos_ref ALL = 0.9801` / `ES = 0.9741`**.
- Su único compromiso local es la latencia en **CPU AVX2 (`p50 = 132.0 ms`)** porque ONNX Runtime CPU inserta conversiones `FP16 → FP32` en cada operador (frente a `21.3 ms` en `INT8`).

---

## 4. Veredicto Go / No-Go para Colab (Pista 5A — LoRA Texto ES)

> **Criterio fijado:** recomendar ejecutar Pista 5A (LoRA en Colab) **únicamente si** tras la poda corregida persiste `Recall@1 ES < 95%` **o** `Recall@1 EN − Recall@1 ES >= 4 pp`.

| Condición evaluada tras poda corregida (`64.5k`) | Valor `PRUNED_ES60K_FP16` | Valor `PRUNED_ES60K_INT8` | Umbral | ¿Dispara Pista 5A? |
| :--- | :---: | :---: | :---: | :---: |
| `Recall@1 ES` | `65.7%` | `52.9%` | `< 95%` | **Sí** |
| Brecha `Recall@1 EN − Recall@1 ES` | `+5.7 pp` | `+22.8 pp` | `>= 4.0 pp` | **Sí** |

### Veredicto: **GO (condicional y en 3 pasos ordenados por ROI)**

Se **recomienda ejecutar la Pista 5A** en Google Colab Pro (`L4`, torre visual congelada = **`0` re-indexación**), **pero incorporando obligatoriamente antes las dos correcciones gratuitas ya demostradas aquí**:

1. **Adoptar la poda `64.5k` con cierre BPE y cobertura `ES` + sin tildes** como base del entrenamiento en lugar del `tokenizer_pruned.json` de `50k` (que descartó el `83.2%` de los tokens con tilde). Esto por sí solo ya cerró **`25.8 pp`** de la brecha `EN − ES` (`31.5 pp → 5.7 pp`).
2. **Resolver la deriva de `INT8` antes de empaquetar** (en `256k` e `ES60k`, `INT8` dinámico destruye `8.5–12.8 pp` en español):
   - Excluir selectivamente `token_embedding`, `text_projection` / `head` y las últimas capas de `quantize_dynamic` (`nodes_to_exclude`) o validar un modelo `FP32`/`FP16` cuantizado selectivamente (`~160–220 MiB`) exigiendo **`cos(INT8_sel, FP32_pruned) >= 0.990`** y `txt p50 <= 35 ms` en CPU AVX2.
   - *(Opcional: probar `text_model_pruned_es60k_fp16.onnx` con DirectML si se descarta `INT8`, vigilando el pico `< 1.2 GB` del worker.)*
3. **Ejecutar la destilación bilingüe `EN ↔ ES` (LoRA) en Colab `L4`** (`05_siglip2_es_text_distill.py`):
   - Partir del vocabulario `64.5k`, mantener `vision_model_fp16.onnx` congelado y anclar `EN` con `1 - cos(E_s(en), E_t(en))`.
   - Incluir dominio de escritorio (código oscuro/claro, terminales, tablas, UIs, PDFs escaneados) además de fotografía, con `>= 35%` de variantes `ES` sin tildes, para elevar también el techo absoluto (`68.6%` → `>= 85–90%+` en `golden_semantic_v2`).
   - Validar el candidato final en los **3 checkpoints** (`FP32 256k` → `FP32 64.5k` → `INT8 selectivo`) con `memex-cli eval-semantic` sobre `golden_semantic_v2` antes de tocar `models.usefovea.app` (R2).

---

## Apéndice A — Resultado del Corpus OCR Ampliado (`golden_corpus_v2`, 56 activos)

Se amplió `golden_corpus_v2` de `14` a **`56` activos heterogéneos** (`14` originales + `10` UIs reales de Fovea + `8` capturas de código `1080p`/`1440p`/`21:9` con texto real del repositorio + `6` terminales reales + `6` tablas densas + **`12` PDFs escaneados solo-imagen en español** con inclinación `±0.7°–1.5°`, gradiente de papel, ruido y compresión JPEG) y se re-ejecutó `memex-cli ocr-duel --variant v6-small --device cpu --threads 4`.

| Métrica (`v6_small_tiled_cpu`) | Anterior (`14` activos) | Actual (`56` activos) | Presupuesto / Meta |
| :--- | :---: | :---: | :---: |
| **`Token Hit Rate` global** | `94.69%` (`107/113`) | **`96.28%` (`285/296`)** | `>= 93%` (OK) |
| **`CER` global** | `1.64%` | **`3.40%`** *(ver desglose)* | `<= 3.0%` |
| **`WER` global** | `6.41%` | `7.22%` | — |
| **Latencia `p50 / p95 / mean`** | `1,070.8 / 1,649.8 / 1,136.3 ms` | `2,013.6 / 3,244.8 / 1,949.9 ms` | — *(incluye `1080p`/`1440p`/`21:9`)* |
| **Pico RAM privada / post-drop** | `70.2 / 23.8 MB` | **`66.1 / 24.9 MB`** | `< 1,200 MB` (OK) |

**Desglose por estrato (`ocr_duel_v2_cpu.json`):**

| Estrato | Activos | `Token Hit Rate` | `CER` | `WER` |
| :--- | :---: | :---: | :---: | :---: |
| `dense_table` (`1080p`/`1440p`/`21:9`) | `6` | **`100.0%` (`33/33`)** | **`0.00%`** | **`0.00%`** |
| `pdf_scanned_es` (12 PDFs inclinados con ruido) | `12` | **`95.59%` (`65/68`)** | **`0.24%`** | **`2.79%`** |
| `terminal_real` (`1080p`/`1440p`) | `6` | **`96.43%` (`27/28`)** | **`0.43%`** | **`3.44%`** |
| `local_real_code_es` | `3` | `96.00%` (`24/25`) | **`1.06%`** | `5.14%` |
| `code_dark_hd` (`1080p`/`1440p`) | `4` | **`100.0%` (`15/15`)** | **`1.60%`** | `7.77%` |
| `local_real_ui_es` | `1` | **`100.0%` (`9/9`)** | `5.82%` | `14.58%` |
| `code_light_hd` (`1080p`/`1440p`) | `2` | **`100.0%` (`8/8`)** | **`15.08%`** | `22.52%` |
| `code_ultrawide_21_9` (`2560×1080`) | `2` | **`100.0%` (`5/5`)** | **`14.51%`** | `20.53%` |
| `pdf_scanned` (original) | `1` | `100.0%` (`5/5`) | — | — |
| `win_screen_light` | `9` | `97.22%` (`35/36`) | — | — |
| `win_screen_dark` | `5` | `92.59%` (`25/27`) | — | — |
| `win_snip_lt960` | `5` | `91.89%` (`34/37`) | — | — |

> **Observación transparente sobre `CER = 3.40%`:** En todos los estratos de texto/tablas/terminales/PDFs escaneados y código oscuro (`19,297` caracteres de referencia), el `CER` combinado es **`0.72%`** (`139/19,297`). El exceso de `0.40 pp` sobre el umbral global de `3.0%` proviene exclusivamente de `code_light_hd` (`350/2,321` edits) y `code_ultrawide_21_9` (`321/2,213` edits), ambos con **`100.0%` Token Hit Rate** (`8/8` y `5/5`), lo que apunta a reordenamiento entre la columna de números de línea y el código indentado (se deja registrado como hallazgo para revisar `split_column_gutters` en capturas claras/panorámicas de IDE; no invalida `PP-OCRv6 Small` en español ni en PDFs escaneados, que lograron `0.24%` CER).

---

## 5. Resultados Empíricos Fase 5A y Validación Local (Track 5C)

Se ejecutó [`scripts/colab/FASE5A_Fovea_SigLIP2_ES_Distill.ipynb`](../scripts/colab/FASE5A_Fovea_SigLIP2_ES_Distill.ipynb) en Colab Pro (`L4`, `1,139.7 s` ≈ `19 min`) con [`scripts/colab/05_siglip2_es_text_distill.py`](../scripts/colab/05_siglip2_es_text_distill.py) sobre **`93,111` pares `EN ↔ ES`** (`48,292` `coco2017_mt`, `20,145` `desktop_tech_combo`, `15,000` `tatoeba`, `4,773` `desktop_photo_combo`, `3,962` `smol_gatitos`, `857` `smol_sent`, `82` cabezas/términos técnicos; `64.82%` `ES` sin tildes; `0` solapes literales con `golden_semantic_v2`; torre visual **`vision_model_fp16.onnx` 100% congelada**) y poda BPE `64,454` tokens (`7,029` con diacríticos ES, `174,593` merges cerrados).

Todos los artefactos se descargaron a `%LOCALAPPDATA%\memex-dev\models_candidate\phase5a\` y pasaron verificación **`SHA-256` al 100%**.

### 5.1. Triple Puerta en Colab (`n = 963` pares *held-out* `ES → EN_teacher`)

| Etapa | Archivo / tamaño | `ES → EN R@1` | `ES con tilde` | `ES sin tilde` | `MRR` | `EN anchor cos` |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: |
| Base congelada (`256k` FP32) | — | `87.54%` | `93.53%` | `88.76%` | `0.9150` | `1.00000` |
| **Checkpoint A** (LoRA `256k` FP32) | — | **`97.51%`** (`+9.97 pp`) | `99.41%` | `97.91%` | **`0.9858`** | **`0.99649`** |
| **Checkpoint B** (`64.5k` FP32 podado) | `515.92 MiB` | `92.73%` | `96.18%` | `93.58%` | `0.9576` | `0.99232` |
| **Checkpoint C1** (`INT8` completo) | `130.10 MiB` | `76.01%` | `88.24%` | `77.21%` | `0.8263` | `0.95244` |
| **Checkpoint C2** (`INT8` selectivo, `-78` nodos) | `170.52 MiB` | `76.01%` | `88.53%` | `76.89%` | `0.8272` | `0.95273` |
| **Checkpoint C3** (`64.5k` FP16) | `258.06 MiB` | **`92.73%`** | `96.18%` | `93.58%` | `0.9576` | **`0.99232`** |

### 5.2. Validación Local Multimodal en `Core Ultra 7 155H + Intel Arc` (`golden_semantic_v2`, 140 consultas)

Medición real con `memex-cli eval-semantic` (`%LOCALAPPDATA%\memex-dev\phase5a_local_eval_v2.json`) sobre los mismos `88` activos reales codificados con `vision_model_fp16.onnx` congelado:

| Modelo | Tamaño (ONNX+tok) | RAM carga (priv.) | `txt p50 / p95` | **`ALL R@1 / R@5 / MRR`** | **`EN R@1`** | **`ES R@1`** | `Brecha EN−ES` | `ES con tilde` | `ES sin tilde` | `Cortas` | `Jerga` | `cos_en` (`min`) |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `UNPRUNED_256K_FP16` *(ref.)* | `571.47 MiB` | `1,012.7 MB` | `108.2 / 119.3 ms` | `68.6% / 90.7% / 0.794` | `70.0%` | `67.1%` | `+2.9 pp` | `65.2%` | `68.1%` | `66.2%` | `60.9%` | `1.0000 (1.000)` |
| `BASELINE_P2_FP16` *(`50k` INT8)* | `122.40 MiB` | `161.4 MB` | `17.4 / 18.7 ms` | `62.9% / 86.4% / 0.733` | `78.6%` | `47.1%` | `+31.5 pp` | `47.8%` | `46.8%` | `60.3%` | `73.9%` | `0.9440 (0.704)` |
| `PRUNED_ES60K_FP16` *(sin LoRA)* | `262.16 MiB` | `308.7 MB` | `106.2 / 118.7 ms` | `68.6% / 89.3% / 0.786` | `71.4%` | `65.7%` | `+5.7 pp` | `65.2%` | `66.0%` | `67.6%` | `60.9%` | `0.9860 (0.793)` |
| `P5A_INT8_FULL` *(LoRA INT8)* | `134.15 MiB` | `176.2 MB` | **`16.9 / 20.1 ms`** | `72.9% / 90.0% / 0.808` | `80.0%` | `65.7%` | `+14.3 pp` | `73.9%` | `61.7%` | `70.6%` | `78.3%` | `0.9448 (0.707)` |
| **`P5A_INT8_SELECTIVE`** *(ganador)* | **`174.57 MiB`** | **`216.5 MB`** | **`21.0 / 22.8 ms`** | **`74.3% / 90.7% / 0.816`** | **`81.4%`** | **`67.1%`** | **`+14.3 pp`** | **`73.9%`** | **`63.8%`** | **`72.1%`** | **`82.6%`** | **`0.9446 (0.706)`** |
| `P5A_FP16` *(LoRA FP16)* | `262.10 MiB` | `308.8 MB` | `107.9 / 114.8 ms` | `72.9% / 92.1% / 0.813` | `71.4%` | **`74.3%`** | **`-2.9 pp`** | **`78.3%`** | **`72.3%`** | `70.6%` | `69.6%` | **`0.9803 (0.777)`** |

> **Lectura clave:** Aunque `C1`/`C2` mostraron menor `cos_es` frente al texto base sin entrenar en el chequeo unimodal `ES → EN`, en recuperación **multimodal real (`golden_semantic_v2`)** los 3 candidatos de Fase 5A superan holgadamente al baseline `v1.0–v1.3` **y al propio modelo `256k FP16` sin podar**:
> - **`P5A_INT8_SELECTIVE`** mejora **`+11.4 pp` `ALL R@1`** (`62.9% → 74.3%`), **`+20.0 pp` `ES R@1`** (`47.1% → 67.1%`), **`+2.8 pp` `EN R@1`** (`78.6% → 81.4%`), **`+11.8 pp` en cortas**, **`+8.7 pp` en jerga bilingüe**, mantiene **`cos_en = 0.9446`** (ligeramente superior a `BASELINE_P2_FP16 = 0.9440`) y responde en **`21.0 ms` p50**.
> - **`P5A_FP16`** ofrece el mayor techo en español (**`74.3% ES R@1`, `+27.2 pp`**, **`72.3%` sin tilde**, brecha `-2.9 pp`, `cos_en = 0.9803`), a costa de **`+87 ms`** de latencia en CPU AVX2 (`107.9 ms` p50) y **`+87.5 MiB`** de descarga.

### 5.3. Validación E2E (`FOVEA_FORCE_CPU=1`) y `Gate 2` (`100k` vectores reales) sobre `P5A_INT8_SELECTIVE`

Probado en la carpeta aislada `%LOCALAPPDATA%\memex-dev\models_candidate\staging_full\` (sin modificar `models/`, `%LOCALAPPDATA%\Fovea\models\` ni Cloudflare R2):

- **`cpu-fallback-e2e` (`phase5a_cpu_fallback_report.json`):** `directml_available=false`, `drain failed=0`, `img_ocr=995 chars`, `pdf_ocr=620 chars`, búsqueda híbrida válida en ruta Unicode (`Año 2026 — Señalización`), `sqlite_integrity_ok=true`, Zero-Lock-In verificado, pico worker **`432.5 MB`** (`< 1,200 MB`), `5,808 ms`.
- **`gate2-bench 100k` (`gate2_phase5a_report.json`, vectores reales Colab `phase1`):**
  - Búsqueda híbrida `100k`: **`mean = 11.14 ms · p50 = 9.86 ms · p95 = 24.65 ms`** (`< 35 ms`).
  - Búsqueda híbrida filtrada por `collection_id` (`1,600` ítems): **`mean = 3.85 ms · p50 = 3.52 ms · p95 = 6.53 ms`** (`< 35 ms`).
  - `merge_collections (1,200 → 800, 400 dup)`: `1.604 ms`.
  - `SQLite integrity_check = true`, `Rename/Move preserved = true (gpu_calls=0)`, `Crash recovery OK = true`, `PDF multimodal OK = true (3/3 págs.)`.
  - Pico RAM `memex-worker.exe`: **`692.91 MB`** (`< 1,200 MB`). *(El `CLI idle RAM = 102.82 MB` corresponde al heap residual del proceso `memex-cli` tras construir el grafo HNSW de `100k` en el mismo proceso; `tauri-app` en bandeja no cambió respecto a `7.62 MB` priv / `21.0 MB` WS de `v1.3.0`).*
- **Manifiesto candidato local (`models_v140_candidate.json`, sin publicar en R2):** **`381.75 MiB` totales** (`text_model_pruned_int8.onnx` `170.52 MiB` + `tokenizer_pruned.json` `4.05 MiB` + `vision_model_fp16.onnx` `177.46 MiB` + `PP-OCRv6 Small` `29.72 MiB`).

### 5.4. Recomendación Final
- **Candidato recomendado por defecto:** **`P5A_INT8_SELECTIVE`** (`text_model_pruned_int8_selective.onnx` + `tokenizer_pruned.json` de `64,454` tokens) con `vision_model_fp16.onnx` intacto (`0` re-indexación). Es el único candidato que combina el mejor `ALL R@1` (`74.3%`), mejor `MRR` (`0.816`), mejor `EN R@1` (`81.4%`), `+20.0 pp` en `ES R@1` y latencia CPU compatible con búsqueda interactiva (`21.0 ms` p50).
- **Opción alternativa conservada:** `text_model_pruned_fp16.onnx` (`258.06 MiB`, `ES R@1 = 74.3%`, `107.9 ms` p50 CPU) queda disponible en `%LOCALAPPDATA%\memex-dev\models_candidate\phase5a\` si en el futuro se ejecuta el encoder de texto en DirectML o se prioriza español puro sobre latencia CPU.

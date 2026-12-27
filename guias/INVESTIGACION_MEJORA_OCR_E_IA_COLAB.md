# Investigación Reajustada: Salto a `PP-OCRv6`, Optimización DirectML/Rust y Uso Quirúrgico de Google Colab Pro (`L4`)

**Rama base auditada:** `main` (`v1.0.1`, commit `0bf54b9`)  
**Revisión incorporada:** Auditoría técnica crítica validada contra el código fuente real de `oar-ocr 0.12.0` y `oar-ocr-core 0.12.0` ya instalados en el `Cargo.lock` de Fovea.  
**Principio rector:** **Máximo retorno de precisión con mínimo desperdicio de unidades de cómputo en Colab Pro** — resolver primero en Rust + `PP-OCRv6` (`0` unidades de GPU) todo lo que hoy es cuello de botella de resolución, arquitectura base y formas dinámicas en DirectML, y reservar **Colab Pro (`L4 24 GB`)** exclusivamente donde aporta valor insustituible.

---

## 1. Correcciones Críticas Incorporadas y Verificación en el Código de `oar-ocr 0.12.0`

Al contrastar la revisión externa directamente contra los módulos internos del crate **`oar-ocr 0.12.0`** compilado actualmente en Fovea (`oar-ocr-core-0.12.0/src/core/download/registry.rs`, `oar-ocr-0.12.0/src/oarocr/ocr.rs` y `models/detection/db.rs`), confirmamos cinco hechos decisivos que redefinen el plan:

1. **Descartada por completo la destilación desde `PP-OCRv5_server_rec`:**
   `PP-OCRv5_server_rec` usa `ppocrv5_dict.txt` (`74 KB`, CJK + inglés + japonés) y carece de cobertura completa para diacríticos latinos (`áéíóúüñ¿¡`), haciéndolo incompatible a nivel de logits CTC con `ppocrv5_latin_dict.txt` (`836` clases).
2. **`PP-OCRv6` (`Apache-2.0`, 50 idiomas unificados incluyendo Español) YA está soportado nativamente en la versión `oar-ocr 0.12.0` instalada en Fovea:**
   Inspeccionando `oar-ocr-core-0.12.0/src/core/download/registry.rs` y `OAROCRBuilder::pp_ocrv6(PpOcrV6Size)`, verificamos que `oar-ocr 0.12.0` ya soporta de fábrica las tres variantes (`PPLCNetV4` + bloques MetaFormer, `Apache-2.0`), donde **`Small` y `Medium` comparten exactamente el mismo diccionario unificado de 50 idiomas (`ppocrv6_dict.txt`, `18,708` entradas con español completo y 46 lenguas latinas)**:

   | Variante en `oar-ocr 0.12.0` | Detector (`.onnx`) | Reconocedor (`.onnx`) | Diccionario | Peso Total OCR | Comparación vs. Actual (`12.30 MiB`) |
   | :--- | :---: | :---: | :---: | :---: | :--- |
   | **`PP-OCRv5 Mobile` (actual)** | `4.60 MiB` | `7.70 MiB` (`latin`) | `2.5 KiB` (`836`) | **`12.30 MiB`** | Baseline (`64.71%` hit rate en Gate 1) |
   | **`PP-OCRv6 Tiny`** | `1.70 MiB` | `4.26 MiB` | `26.5 KiB` (`6,904`) | **`5.98 MiB`** | `-51%` peso, ultra-rápido en CPU |
   | **`PP-OCRv6 Small` (Candidato #1)** | `9.42 MiB` | `20.18 MiB` | `73.2 KiB` (`18,708`) | **`29.67 MiB`** | `+17.4 MiB` en CDN; supera a `PP-OCRv5 Server` en precisión multilingüe |
   | **`PP-OCRv6 Medium` (Candidato #2)** | `59.16 MiB` | `73.01 MiB` | `73.2 KiB` (`18,708`) | **`132.24 MiB`** | Nivel servidor (`34.5M` params); RAM acotada a `< 700 MB` con `DetectionTiling` |

3. **`oar-ocr 0.12.0` YA trae implementados en Rust el *Tiling*, el orden de lectura multi-columna y el *Width-Bucketing* que hoy Fovea no estaba activando:**
   En [`crates/core-inference/src/ocr.rs`](../crates/core-inference/src/ocr.rs#L39-L41), Fovea invoca `OAROCRBuilder::new(det, rec, dict)` sin configuración adicional, cayendo en el fallback legado `LimitType::Max(960)` (`ocr.rs` L783 de `oar-ocr`), que aplasta capturas `1440p` y `3440×1440` a `960px`. En cambio, `oar-ocr 0.12.0` ya incluye listos para usar:
   - **`pp_ocrv6_detection_config()`:** Usa `LimitType::Min(64)` + `max_side_len: Some(4000)` + `max_candidates: 3000`, **manteniendo las capturas `1080p`, `1440p` y `3440×1440` a su resolución nativa `1:1` sin aplastarlas**.
   - **`.detection_tiling(DetectionTiling::default().with_window(960).with_overlap(192))`:** Ventana deslizante nativa con fusión de mapa de probabilidad. *(Dato clave del propio código de `oar-ocr` `db.rs` L131: un solapamiento de `192px` iguala la precisión de página completa en OmniDocBench, mientras que `96px` pierde líneas en páginas densas).*
   - **`.db_geometry(DbGeometry::DenseLines)`**, **`.split_column_gutters(true)`**, **`.split_line_gaps(true)`** y **`.reading_order(ReadingOrder::TextColumns)`** con `OAROCRResult::text_by_rows(&rows)`.
   - **`.with_recognition_width_bucketing(true)`** y **`.text_recognition_config(TextRecognitionConfig { score_threshold: 0.50 })`**.
4. **Cierre del punto ciego de formas dinámicas en DirectML (tanto en Detector como en Reconocedor):**
   Al revisar `db.rs` L169 y L649 de `oar-ocr`, comprobamos que cuando una captura (ej. recorte `712×438` de `Win+Shift+S` o franja `1600×500`) tiene uno o ambos lados `<= 960px`, `oar-ocr` envía dimensiones variables `[1, 3, H, W]` a ONNX Runtime, provocando recompilación de shaders D3D12 en DirectML. La solución debe fijar formas estáticas **en ambas etapas** (ver Sección 2.2).
5. **Economía estricta de Colab Pro (`L4` sobre disco local `/content/` + `LMDB`, prohibido escribir miles de archivos en FUSE Drive) y prohibición de datos sintéticos en el Benchmark:**
   - Todo el **Golden Benchmark v2** se compondrá **100% de activos reales** (cero imágenes generadas por nuestros propios scripts).
   - Colab Pro (`L4`, `~2–4` unidades de cómputo/hora frente a `~10–13` de `A100`) se usará primero donde su ROI es inmediato y seguro: **Destilación Bilingüe `EN ↔ ES` de la Torre de Texto `SigLIP 2`** (`80k–100k` pares), dejando cualquier *fine-tuning* supervisado de OCR como **Paso 3 condicional** solo si `PP-OCRv6` + *Tiling* deja algún estrato real por debajo de la meta.

---

## 2. Paso 1 (`0` Unidades de GPU): Benchmark Real, Pipeline Nativo `oar-ocr 0.12` y Salto a `PP-OCRv6`

### 2.1. Construcción del *Golden Benchmark v2* 100% Real (Cero Evaluación Circular)
Antes de cambiar pesos o parámetros, ampliamos el arnés `memex-cli` (añadiendo cálculo exacto de **`CER` — Character Error Rate** y **`WER` — Word Error Rate** por distancia de Levenshtein, además de `Token Hit Rate`, latencia `p50/p95` y pico de RAM privada) sobre un corpus local en `%LOCALAPPDATA%\memex-dev\golden_corpus_v2\` formado **exclusivamente por archivos reales**:
1. **Capturas reales de Windows 10/11 (`120` imágenes):** Recortes reales de `Win+Shift+S` de tamaños arbitrarios, pantallas `1080p`, `1440p` y `21:9` de VS Code / terminal / navegador (temas oscuros y claros con *ClearType* real), dashboards, tablas y diagramas reales.
2. **PDFs reales escaneados e híbridos (`60` páginas):** Facturas/recibos reales, apuntes escaneados, diapositivas exportadas sin capa de texto y muestras públicas reales de evaluación documental (*OmniDocBench* / *ScreenQA* bajo licencias abiertas).
3. **Fotografías y activos cotidianos (`60` imágenes) + `120` consultas bilingües reales (`60 ES` con y sin tildes + `60 EN`, priorizando consultas cortas de `1–3` palabras):** Para medir recuperación semántica sin sesgo sintético.

---

### 2.2. Ingeniería Local en Rust (`core-inference` + `core-indexer` + `memex-worker`)

```mermaid
flowchart LR
    IN["Imagen o Página PDF\n(712x438, 2560x1440, 3440x1440\no PDF escaneado 1440px)"] --> PAD["1. Pad Estático Derecha/Abajo\nsi w < 960 o h < 960 -> >= 960x960\n(Garantiza tiles fijos [1,3,960,960]\nen DirectML: 0 recompilación D3D12)"]
    PAD --> DET["2. PP-OCRv6 Det + DetectionTiling\nwindow=960, overlap=192\nLimitType::Min(64), max_side=4000\nDbGeometry::DenseLines"]
    DET --> REC["3. PP-OCRv6 Rec + Width Bucketing\nBuckets fijos + region_batch_size=16\nscore_threshold=0.50"]
    REC --> ORD["4. ReadingOrder::TextColumns\ntext_by_rows() + recorte de cajas\nfuera de (orig_w, orig_h)"]
```

1. **Activación del pipeline de alta resolución de `PP-OCRv6` en [`crates/core-inference/src/ocr.rs`](../crates/core-inference/src/ocr.rs):**
   - Configurar `OAROCRBuilder::new(det_path, rec_path, dict_path)` con:
     - `TextDetectionConfig`: `limit_side_len: Some(64)`, `limit_type: Some(LimitType::Min)`, `max_side_len: Some(4000)`, `score_threshold: 0.25`, `box_threshold: 0.50`, `unclip_ratio: 1.65`, `max_candidates: 3000`.
     - `.detection_tiling(DetectionTiling::default().with_window(960).with_overlap(192))`
     - `.db_geometry(DbGeometry::DenseLines)`
     - `.split_column_gutters(true)` y `.split_line_gaps(true)`
     - `.reading_order(ReadingOrder::TextColumns)` (usando `predict_with_rows` + `text_by_rows` para preservar párrafos, columnas y líneas de código reales en vez de volcar cajas desordenadas)
     - `.text_recognition_config(TextRecognitionConfig { score_threshold: 0.50 })`
     - `.with_recognition_width_bucketing(true)` y `.region_batch_size(16)`.
2. **Formas Estáticas Garantizadas para DirectML (`Intel Arc`) en Detector y Reconocedor:**
   - **En el Detector:** Como verificamos en `db.rs` de `oar-ocr`, `DetectionTiling { window: 960, overlap: 192 }` produce tensores exactos `[1, 3, 960, 960]` **solo** cuando ambos ejes de la imagen redimensionada son `>= 960`. Por tanto, en `ocr.rs`, si `img.width() < 960 || img.height() < 960`, rellenamos la imagen en memoria hacia abajo y a la derecha con color de fondo neutro hasta `max(w, 960) × max(h, 960)` antes de llamar al detector (filtrando luego cualquier caja cuyo centro caiga fuera de `(orig_w, orig_h)`). Así **el 100% de las inferencias del detector en DirectML tienen exactamente la forma estática `[1, 3, 960, 960]`**, eliminando por completo las recompilaciones de shaders ante recortes arbitrarios de `Win+Shift+S`.
   - **En el Reconocedor:** Evaluar empíricamente con `memex-cli ocr-probe` el `.with_recognition_width_bucketing(true)` nativo (múltiplos de `64px`) en `DirectML` frente a `CPU AVX2 (4 hilos)` para elegir por datos reales la ruta más veloz y ligera en RAM.
3. **OCR Streaming a `1440px` (`~170 DPI`) en PDFs Escaneados + `load_pdf_from_reader`:**
   - En [`crates/core-indexer/src/pdf.rs`](../crates/core-indexer/src/pdf.rs), abrir los PDFs en streaming con `pdfium.load_pdf_from_reader(open_shared_readonly(path)?, None)` para no cargar archivos de cientos de MB completos en `Vec<u8>`.
   - En [`crates/memex-worker/src/main.rs`](../crates/memex-worker/src/main.rs) (`IndexPdf`), cuando `page.text.trim().len() < 40`, rasterizar esa página a `1440px` de ancho, extraer su texto con `PP-OCRv6`, y generar del mismo bitmap en memoria las miniaturas `640px`/`256px` y el embedding `SigLIP 2`.

### 2.3. Duelo Empírico Local en `memex-cli`: `PP-OCRv6 Tiny` vs. `Small` vs. `Medium`
Con el *Golden Benchmark v2* real y el nuevo pipeline Rust listos, descargamos una sola vez los pesos oficiales `Apache-2.0` de `PP-OCRv6` a `%LOCALAPPDATA%\memex-dev\models_v6\` y medimos en este `Core Ultra 7 155H + Intel Arc`:
* **`PP-OCRv6 Small` (`29.67 MiB`)** es el candidato principal para producción: unifica 50 idiomas (español nativo completo), mantiene el bundle total casi igual (`~329 MiB`) y holgadamente dentro del techo `< 1.2 GB` de RAM pico del worker.
* **`PP-OCRv6 Medium` (`132.24 MiB`)** se evalúa con `DetectionTiling(960, 192)` para cuantificar si la ganancia extra de `CER` justifica `+102 MiB` de descarga inicial o si `Small` ya supera `>= 94%` Token Hit Rate.

---

## 3. Paso 2 (Uso Principal de Colab Pro `L4`): Destilación Bilingüe `EN ↔ ES` de `SigLIP 2 Text`

Aquí es donde **Google Colab Pro (`NVIDIA L4 24 GB`)** entrega un retorno altísimo, rápido y de bajo consumo de créditos (`~20–30 minutos` en `L4`, **`< 2` unidades de cómputo**):

### 3.1. Diseño Técnico sin Re-Indexación (`scripts/colab/05_siglip2_es_text_distill.py`)
* **Torre Visual 100% Congelada (`vision_model_fp16.onnx` intacto):**
  - Mantiene el `100%` Recall@1 ya verificado en inglés.
  - Conserva intacto el espacio vectorial `siglip2-b-p16-256-fp16-v1`: **ningún usuario tiene que re-indexar sus imágenes o PDFs existentes**.
* **Dataset Limpio y Compacto (`80,000–100,000` pares `EN ↔ ES` en disco local `/content/`):**
  - Combinación de corpus paralelos reales (`EN ↔ ES` de descripciones visuales cotidianas, fotografía, documentos y escenas) + `25,000` pares curados de **consultas cortas reales de escritorio de 1 a 4 palabras** (`"sunset"` ↔ `"atardecer"` / `"puesta de sol"`, `"chart"` ↔ `"gráfica"` / `"grafico"`, `"dark code"` ↔ `"código oscuro"` / `"codigo modo oscuro"`, `"receipt"` ↔ `"factura"` / `"recibo"`, `"flowchart"` ↔ `"diagrama de flujo"` / `"esquema"`).
  - **Regla estricta de formato:** Todas las entradas pasan por el template exacto de runtime de [`siglip.rs`](../crates/core-inference/src/siglip.rs#L154): `"this is a photo of {query}."`, incluyendo un `35%` de variantes en español **sin tildes** (como escribe habitualmente el usuario rápido en Spotlight).
* **Función de Pérdida y Entrenamiento en `L4` (`BF16`):**
  - **Maestro (*Teacher*):** `SigLIP 2 Text Encoder` original congelado codificando `en_prompt`.
  - **Estudiante (*Student*):** `SigLIP 2 Text Encoder` con adaptadores LoRA (`r = 16, alpha = 32` en proyecciones de atención/MLP, luego fusionados exactamente a `nn.Linear` con `+0 MB` de peso).
  - **Pérdida combinada:** Alineación coseno directa `1 - cos(E_student(es), E_teacher(en))` + pérdida contrastiva `InfoNCE` con *hard negatives* dentro del batch (`batch_size = 512`) + término de anclaje `1 - cos(E_student(en), E_teacher(en))` para que las consultas en inglés conserven `cos >= 0.999` respecto al modelo original.

### 3.2. Triple Puerta de Verificación (Pre-Poda FP32 → Post-Poda 50k FP32 → Post-Cuantización INT8)
La cuantización dinámica `INT8` *post-hoc* puede desviar sutilmente la geometría coseno si alguna capa de proyección final tiene *outliers*. Por eso el script validará automáticamente `Recall@1`, `Recall@5`, `MRR` y similitud coseno en **3 puntos de control separados**:
1. **Checkpoint A (`FP32` fusionado, vocabulario `256k`):** Verifica ganancia pura del entrenamiento bilingüe.
2. **Checkpoint B (`FP32` podado a `50k` tokens `EN+ES+Code`):** Verifica pérdida `0.0000` por poda de tokenizador (asegurando que todos los sub-tokens frecuentes en español queden incluidos en `kept_ids`).
3. **Checkpoint C (`INT8` dinámico ONNX `text_model_pruned_int8.onnx`):** Exige `cos(FP32_pruned, INT8) >= 0.995` y caída de `Recall@1 <= 0.5%`. Si la capa final `head` / `text_projection` introduce deriva al cuantizarse a `INT8`, se excluye selectivamente ese único nodo (`nodes_to_exclude`) manteniéndolo en `FP32` con impacto despreciable (`< 2 MB`).

---

## 4. Paso 3 (Estricto Plan de Contingencia en Colab Pro `L4`): Fine-Tuning Supervisado Ligero de OCR

> [!NOTE]
> **Condición de activación (Gate-Driven):** Este paso **NO se ejecuta** si en el Paso 1 `PP-OCRv6 Small` (o `Medium`) + `DetectionTiling(960, 192)` ya alcanza la meta `Token Hit Rate >= 94%` y `CER <= 3.0%` en el *Golden Benchmark v2* real. Solo se activa si persiste una brecha localizada (por ejemplo, específicamente en código oscuro con subpíxeles *ClearType* o subrayados de error de IDE).

Si el Paso 1 dejara una brecha puntual demostrada por el benchmark real:
1. **Alcance quirúrgico (sin sobre-ingeniería):**
   - **Cero** oráculos VLM de 7B, **cero** destilación CML del detector y **cero** escritura de archivos sueltos en Google Drive.
   - Únicamente ***fine-tuning* supervisado ligero (`CTCLoss`, `lr = 5e-5`, 10–15 épocas)** del reconocedor `pp-ocrv6_small_rec` (manteniendo intacto su diccionario oficial `ppocrv6_dict.txt` y congelando las primeras etapas del backbone `PPLCNetV4`).
2. **Empaquetado `LMDB` sobre NVMe local `/content/`:**
   - Generar **`40,000–50,000` recortes de línea** enfocados exclusivamente en los modos de fallo reales detectados en el Paso 1 (`60%` casos difíciles enfocados + `40%` texto general `ES/EN` de replay para evitar olvido catastrófico).
   - Escribir todo directamente en un único dataset binario **`LMDB`** en el disco SSD local `/content/ocr_lmdb/` de Colab (subiendo a Google Drive solo un archivo `.tar.zst` comprimido y los checkpoints cada 2 épocas).
   - **Costo real en Colab Pro (`L4`):** `~35–50 minutos` totales (`~1.5–2.5` unidades de cómputo), exportación directa con `paddle2onnx --opset_version 17` + `onnxslim` y re-evaluación inmediata contra el *Golden Benchmark v2* real (donde jamás entra una sola imagen del dataset sintético).

---

## 5. Resumen Ejecutivo de la Hoja de Ruta Reajustada

| Orden | Fase | Cómputo GPU Colab Pro | Tiempo Real Estimado | Criterio de Éxito / Puerta (`memex-cli`) |
| :---: | :--- | :---: | :---: | :--- |
| **1º** | **Golden Benchmark v2 (100% activos reales)** + métricas `CER`/`WER` en `memex-cli` | **`0 CU`** (Local) | `~30 min` curación/código | Línea base real v1.0.1 medida sin sesgo sintético en capturas Windows, PDFs escaneados y consultas cortas `ES/EN`. |
| **2º** | **Salto a `PP-OCRv6` (`Small` / `Medium` / `Tiny`) + Pipeline Nativo `oar-ocr 0.12`** (`DetectionTiling 960/192`, pad fijo `>= 960×960` para DirectML, `ReadingOrder::TextColumns`, OCR `1440px` en PDFs escaneados con `load_pdf_from_reader`) | **`0 CU`** (Local) | `~1–2 h` desarrollo Rust + bench | Desbloquear DirectML sin recompilación de shaders, activar OCR en PDFs escaneados (`0% → >= 90%`) y evaluar si `PP-OCRv6 Small` ya alcanza **`>= 94%` Token Hit Rate** con RAM pico `< 1.2 GB`. |
| **3º** | **Destilación Bilingüe `SigLIP 2 Text` (`EN ↔ ES`, Visión Congelada)** con `80k–100k` pares y triple validación (`FP32` → `Pruned 50k` → `INT8`) | **`L4` (`~1.5–2.5 CU`)** | `~25–35 min` en `L4` | Subir `Recall@1 ES` de `90%` a `>= 96–98%` en consultas cortas con/sin tildes, `Recall@1 EN` intacto y **`0` re-indexación** para el usuario. |
| **4º** | *(Condicional)* **Fine-Tuning Supervisado Ligero `pp-ocrv6_small_rec` en `LMDB`** | **`L4` (`~2–3 CU`, solo si Paso 2 < 94%)** | `~45 min` en `L4` (si aplica) | Cerrar brechas residuales en código oscuro/*ClearType* verificado sobre el benchmark real. |

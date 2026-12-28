# Diagnóstico de Solo Lectura — Cero Resultados Visuales en Biblioteca Mixta (`Semestre III` + Capturas)

**Fecha:** 2026-12-27  
**Entorno auditado:** `%LOCALAPPDATA%\memex-dev\models\` y `%LOCALAPPDATA%\memex-dev\app_data\memex.db` (lectura estricta `mode=ro`, `0` archivos modificados)  
**Candidato comparado:** `%LOCALAPPDATA%\memex-dev\models_candidate\staging_full\` (`P5A_INT8_SELECTIVE` + `tokenizer_pruned.json` `64.5k`)

---

## 1. Estado Real de Modelos Activos y Base de Datos Local

### 1.1. Qué modelos está cargando hoy `tauri-app.exe` (`%LOCALAPPDATA%\memex-dev\models\`)

| Componente | Archivo cargado hoy | Tamaño | SHA-256 (prefijo) | Estado real |
| :--- | :--- | :---: | :--- | :--- |
| **Texto SigLIP 2** | `text_model_pruned_int8.onnx` | `119.52 MiB` (`125,324,007 B`) | `1921946a58d1f78d` | **`BASELINE_P2_FP16` (`50k` antiguo)** *(NO es `P5A_INT8_SELECTIVE`)* |
| **Tokenizador** | `tokenizer_pruned.json` | `2.88 MiB` (`3,021,884 B`) | `28e20d5530f9828e` | **Poda antigua `50,000` tokens (`121,275` merges)** |
| **Visión SigLIP 2** | `vision_model_fp16.onnx` | `177.51 MiB` (`186,131,676 B`) | `fe9ad8020a6d3d98` | Congelado (idéntico en `staging_full` → **`0` re-indexación**) |
| **OCR (`PP-OCR`)** | `pp-ocrv6_small_{det,rec}.onnx` + `ppocrv6_dict.txt` | `29.67 MiB` | `d73e0058` / `5435fd74` / `b5f2bfe2` | **`PP-OCRv6 Small` ya está activo** (`models.json`: `fovea-v1.1-local`) |

En `%LOCALAPPDATA%\memex-dev\models_candidate\staging_full\` viven los artefactos aprobados de Fase 5A aún sin promover a `models\`:
- `text_model_pruned_int8.onnx`: `170.52 MiB` (`178,806,343 B`), SHA-256 `9c1e608ad62a0908...` (**`P5A_INT8_SELECTIVE`**).
- `tokenizer_pruned.json`: `4.05 MiB` (`4,244,562 B`), SHA-256 `25e8dc9c183adbe8...` (`64,454` tokens, `174,593` merges).

### 1.2. Composición real de `%LOCALAPPDATA%\memex-dev\app_data\memex.db`

- **Raíces registradas:** `sample_watched` (`enabled=1`, `12` activos), `C:\Users\99sal\Pictures\Screenshots` (`enabled=0`, `12` activos) y `C:\Users\99sal\OneDrive\Documentos\Semestre III` (`enabled=1`, `63` activos).
- **Cola `ingest_jobs`:** **`0` pendientes**, `0` activos faltantes (`missing_since_ms IS NULL`).

| Tipo (`kind`) | Activos (`assets`) | Unidades (`units`) | Con embedding visual (`unit_embeddings`) | Sin embedding | Con texto / OCR | % del espacio vectorial |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: |
| `image` | `29` | `29` | `29` | `0` | `28` | **`1.16%`** |
| `pdf` | `51` | `2,492` | `2,467` | `25`* | `2,361` | **`98.84%`** |
| `text` | `7` | `7` | `0` | `7` | `7` | `0.00%` |
| **Total** | **`87`** | **`2,528`** | **`2,496`** (`siglip2-b-p16-256-fp16-v1`) | **`32`** | **`2,396`** | **`100%`** |

*\*Las `25` páginas PDF sin embedding son páginas de solo texto denso sin imágenes/vectores (sin renderizado visual por diseño en `core-indexer/src/pdf.rs`).*

- **Imagen objetivo localizada y verificada:**
  - `unit_id = 26` (`asset_id = 24`), `C:\Users\99sal\Pictures\Screenshots\Captura de pantalla 2026-12-26 001715.png` (`1915×1069`), **sí tiene embedding visual `768 B`**.
  - **Texto OCR (`154` caracteres):** `They Come Back and to Ponti METEOR SOO O 600&800 Jadillac Dollar for Dolla V Think small. adillac Lincolong cold e r W They Come Back and Back to Pontiac!` *(no contiene las palabras "car", "cars", "vintage", "advertisement", "carros" ni "publicidad", por lo que depende 100% de la rama visual).*

---

## 2. Traza Completa del Pipeline (7 Consultas): Modelo Activo (`50k`) vs. Candidato Fase 5A (`64.5k`)

Todos los embeddings de texto se generaron bit a bit con `memex-worker.exe` (plantilla `"this is a photo of {q}."`) y se contrastaron contra los `2,496` vectores reales de `memex.db`, tanto por **coseno exacto (`cosine_i8`)** como por **`usearch` HNSW real** (`memex-cli mcp-serve` sobre `main.usearch`).

Parámetros vigentes en [`crates/core-db/src/store.rs`](../crates/core-db/src/store.rs):
`BRANCH_LIMIT = 100`, `STRONG_TEXT_VEC_COS = 0.110`, `MODERATE_TEXT_VEC_COS = 0.080`, `MIN_TEXT_VEC_TAIL_RATIO = 1.35`, `TEXT_VEC_REL_RATIO = 0.80`, `tail_idx = (n / 2).min(49)`.

### 2.1. Resumen comparativo (Modelo Activo `BASELINE_P2_FP16 50k` vs. `P5A_INT8_SELECTIVE 64.5k`)

| Consulta | Modelo | Tokens (consulta) | Rank / Cos exacto `u=26` | Top-1 crudo (exacto) | `best` | `tail[49]` (`p98`*) | `ratio` (`best/tail`) | `med_all` (`p50`) | `z_all` | PDFs en Top-100 | Veredicto filtro (exacto) | **HNSW real (`kind=all` / `image`)** |
| :--- | :--- | :--- | :---: | :--- | :---: | :---: | :---: | :---: | :---: | :---: | :--- | :--- |
| **`cars`** | `50k` | `['▁cars', '.']` | **#1** (`0.1079`) | `u=26` (img) | `0.1079` | `0.0636` | `1.697` | `0.0394` | `6.92` | `95/100` | **PASS moderado** (`2` hits) | **OK (`2` / `1`, `#1 u=26`)** |
| **`cars`** | **P5A** | `['▁cars', '.']` | **#1** (`0.1279`) | `u=26` (img) | `0.1279` | `0.0645` | `1.982` | `0.0341` | `7.40` | `97/100` | **PASS fuerte** (`1` hit) | **OK (`1` / `1`, `#1 u=26`)** |
| **`vintage car`** | `50k` | `['▁vintage', '▁car', '.']` | **#1** (`0.0959`) | `u=26` (img) | `0.0959` | `0.0349` | `2.749` | `0.0062` | `7.01` | `99/100` | **PASS moderado** (`2` hits) | **0 visuales (`0` / `0`) — HNSW omitió `u=26`!** |
| **`vintage car`** | **P5A** | `['▁vintage', '▁car', '.']` | **#1** (`0.1225`) | `u=26` (img) | `0.1225` | `0.0306` | `4.003` | `-0.0008` | `8.83` | `99/100` | **PASS fuerte** (`1` hit) | **HNSW omitió `u=26` (`1` PDF / `0` img)!** |
| **`advertisement`** | `50k` | `['▁advertisement', '.']` | #18 (`0.0930`) | `u=1193` (PDF) | `0.1010` | `0.0826` | `1.223` | `0.0604` | `4.34` | `88/100` | REJECT `ratio < 1.35` (`0`) | `0` / `0` |
| **`advertisement`** | **P5A** | `['▁advertisement', '.']` | **#2** (`0.0985`) | `u=1185` (PDF) / `u=26` | `0.0985` | `0.0812` | `1.214` | `0.0602` | `4.30` | `87/100` | REJECT `ratio < 1.35` (`0`) | `0` / `0` |
| **`carros`** | `50k` | `['▁car', 'ros', '.']` | #623 (`0.0626`) | `u=15` (img) | `0.0848` | `0.0751` | `1.129` | `0.0560` | `2.89` | `92/100` | REJECT `ratio < 1.35` (`0`) | `0` visuales (`5` FTS5 PDF) / `0` img |
| **`carros`** | **P5A** | `['▁car', 'ros', '.']` | #24 (`0.0715`) | `u=24` (img) | `0.0817` | `0.0682` | `1.198` | `0.0437` | `2.91` | `90/100` | REJECT `ratio < 1.35` (`0`) | `0` visuales (`5` FTS5 PDF) / `0` img |
| **`publicidad`** | `50k` | `['▁public', 'idad', '.']` | #2401 (`0.0525`) | `u=624` (PDF) | `0.1086` | `0.1017` | `1.068` | `0.0730` | `2.62` | `98/100` | REJECT `ratio < 1.35` (`0`) | `0` / `0` |
| **`publicidad`** | **P5A** | `['▁publicidad', '.']` | **#1** (`0.1213`) | `u=26` (img) | `0.1213` | `0.0735` | `1.650` | `0.0279` | `5.16` | `92/100` | **PASS fuerte** (`7` hits) | **OK (`7` / `1`, `#1 u=26`)** |
| **`mujer`** | `50k` | `['▁mujer', '.']` | #2467 (`0.0494`) | `u=54` (PDF) | `0.1022` | `0.0939` | `1.089` | `0.0732` | `2.87` | `98/100` | REJECT `ratio < 1.35` (`0`) | `0` visuales (`9` FTS5 PDF) / `0` img |
| **`mujer`** | **P5A** | `['▁mujer', '.']` | #525 (`-0.0056`) | `u=1165` (PDF) | `0.0644` | `0.0215` | `3.002` | `-0.0162` | `5.37` | `98/100` | REJECT `best < 0.080` (`0`) | `0` visuales (`9` FTS5 PDF) / `0` img |
| **`zxqwkjplm`** *(control)* | `50k` | `['▁z','x','q','wk','j','pl','m','.']` | #592 (`0.0583`) | `u=25` (img) | `0.0919` | `0.0738` | `1.246` | `0.0528` | `4.88` | `84/100` | REJECT `ratio < 1.35` (`0`) | `0` / `0` |
| **`zxqwkjplm`** *(control)* | **P5A** | `['▁z','x','q','wk','j','pl','m','.']` | #433 (`0.0648`) | `u=1090` (PDF) | `0.0980` | `0.0804` | `1.219` | `0.0563` | `4.48` | `86/100` | REJECT `ratio < 1.35` (`0`) | `0` / `0` |

*\*En `N = 2,496` vectores, `tail[49]` (`#50` del Top-100) equivale al **percentil `p98`** de la biblioteca, no a la mediana (`p50`).*

### 2.2. Top-5 crudo antes del filtro de contraste (coseno exacto)

#### Con modelo activo (`BASELINE_P2_FP16`, `50k`)
- **`cars`**: `#1 [img] u=26 (0.1079) Captura…001715.png`, `#2 [pdf p.187] u=1992 (0.0870) Serway-7Ed.pdf`, `#3 [pdf p.141] u=1946 (0.0816) Serway-7Ed.pdf`, `#4 [pdf p.170] u=1358 (0.0801) Introducción a la Mecánica.pdf`, `#5 [pdf p.47] u=1852 (0.0786) Serway-7Ed.pdf`.
- **`vintage car`**: `#1 [img] u=26 (0.0959) Captura…001715.png`, `#2 [pdf p.187] u=1992 (0.0768) Serway-7Ed.pdf`, `#3 [pdf p.66] u=175 (0.0686) Arboles-II.pdf`, `#4 [pdf p.2] u=1807 (0.0686) Serway-7Ed.pdf`, `#5 [pdf p.6] u=1811 (0.0686) Serway-7Ed.pdf`.
- **`advertisement`**: `#1 [pdf p.5] u=1193 (0.1010) Introducción a la Mecánica.pdf`, `#2 [pdf p.7] u=1185 (0.0986) Optimización de Bases de Datos.pdf`, `#3 [pdf p.6] u=1165 (0.0970) Avances Proyecto.pdf`, `#4 [pdf p.4] u=1809 (0.0959) Serway-7Ed.pdf`, `#5 [img] u=25 (0.0955) Captura…183326.png` *(objetivo `u=26` en `#18`, `0.0930`)*.
- **`carros`**: `#1 [img] u=15 (0.0848) Captura…155326.png`, `#2 [pdf p.2] u=1008 (0.0828) Contaminacion Agua.pdf`, `#3 [pdf p.243] u=1431 (0.0823) Introducción a la Mecánica.pdf`, `#4 [img] u=42 (0.0819) Simulacro (1).jpg`, `#5 [pdf p.79] u=1267 (0.0817) Introducción a la Mecánica.pdf` *(objetivo `u=26` en `#623`, `0.0626`)*.
- **`publicidad`**: `#1 [pdf p.99] u=624 (0.1086) 02-ListasDoblesII.pdf`, `#2 [pdf p.13] u=280 (0.1078) 01_DiseñoPOO.pdf`, `#3 [img] u=14 (0.1065) ultrawide_01_pipeline.png`, `#4 [pdf p.18] u=543 (0.1061) 02-ListasDoblesII.pdf`, `#5 [pdf p.2] u=1008 (0.1059) Contaminacion Agua.pdf` *(objetivo `u=26` en `#2401`, `0.0525`)*.
- **`mujer`**: `#1 [pdf p.4] u=54 (0.1022) Arboles-I.pdf`, `#2 [pdf p.63] u=172 (0.1018) Arboles-II.pdf`, `#3 [pdf p.62] u=171 (0.1016) Arboles-II.pdf`, `#4 [pdf p.39] u=89 (0.1003) Arboles-I.pdf`, `#5 [pdf p.65] u=703 (0.1003) ListasSimples-1.pdf`.
- **`zxqwkjplm`**: `#1 [img] u=25 (0.0919) Captura…183326.png`, `#2 [pdf p.10] u=1090 (0.0875) Metereología y Climatología.pdf`, `#3 [img] u=24 (0.0869) Captura…180847.png`, `#4 [img] u=7 (0.0844) code_05_terminal_err32.png`, `#5 [pdf p.5] u=1193 (0.0821) Introducción a la Mecánica.pdf`.

#### Con candidato Fase 5A (`P5A_INT8_SELECTIVE`, `64.5k`)
- **`cars`**: `#1 [img] u=26 (0.1279) Captura…001715.png`, `#2 [pdf p.187] u=1992 (0.1015) Serway-7Ed.pdf`, `#3 [pdf p.141] u=1946 (0.0948) Serway-7Ed.pdf`, `#4 [pdf p.29] u=1834 (0.0919) Serway-7Ed.pdf`, `#5 [pdf p.170] u=1358 (0.0904) Introducción a la Mecánica.pdf`.
- **`vintage car`**: `#1 [img] u=26 (0.1225) Captura…001715.png`, `#2 [pdf p.187] u=1992 (0.0855) Serway-7Ed.pdf`, `#3 [pdf p.66] u=175 (0.0629) Arboles-II.pdf`, `#4 [pdf p.2] u=1807 (0.0629) Serway-7Ed.pdf`, `#5 [pdf p.6] u=1811 (0.0629) Serway-7Ed.pdf`.
- **`advertisement`**: `#1 [pdf p.7] u=1185 (0.0985) Optimización de Bases de Datos.pdf`, **`#2 [img] u=26 (0.0985) Captura…001715.png`**, `#3 [pdf p.10] u=1090 (0.0952) Metereología y Climatología.pdf`, `#4 [img] u=25 (0.0950) Captura…183326.png`, `#5 [pdf p.3] u=1796 (0.0942) ejercicios colisiones centro de masa.pdf`. *(Dentro de solo imágenes `kind=image`, `u=26` es **#1**.)*
- **`carros`**: `#1 [img] u=24 (0.0817) Captura…180847.png`, `#2 [pdf p.3] u=1796 (0.0769) ejercicios colisiones centro de masa.pdf`, `#3 [pdf p.79] u=1267 (0.0768) Introducción a la Mecánica.pdf`, `#4 [img] u=1166 (0.0756) 01_object_explorer.png`, `#5 [pdf p.38] u=1843 (0.0755) Serway-7Ed.pdf` *(objetivo `u=26` sube de `#623` a `#24`, `0.0715`)*.
- **`publicidad`**: **`#1 [img] u=26 (0.1213) Captura…001715.png`**, `#2 [pdf p.55] u=322 (0.1124) 01_DiseñoPOO.pdf`, `#3 [pdf p.14] u=337 (0.1124) 02_POO-ConstructorEncapsulamiento.pdf`, `#4 [pdf p.56] u=323 (0.1076) 01_DiseñoPOO.pdf`, `#5 [pdf p.15] u=338 (0.1076) 02_POO-ConstructorEncapsulamiento.pdf`.
- **`mujer`**: `#1 [pdf p.6] u=1165 (0.0644) Avances Proyecto.pdf`, `#2 [pdf p.66] u=175 (0.0628) Arboles-II.pdf`, `#3 [pdf p.2] u=1807 (0.0628) Serway-7Ed.pdf`, `#4 [pdf p.6] u=1811 (0.0628) Serway-7Ed.pdf`, `#5 [pdf p.8] u=1813 (0.0628) Serway-7Ed.pdf`.
- **`zxqwkjplm`**: `#1 [pdf p.10] u=1090 (0.0980) Metereología y Climatología.pdf`, `#2 [img] u=25 (0.0958) Captura…183326.png`, `#3 [img] u=24 (0.0898) Captura…180847.png`, `#4 [img] u=7 (0.0884) code_05_terminal_err32.png`, `#5 [pdf p.66] u=175 (0.0884) Arboles-II.pdf`.

### 2.3. Consultas relacionadas adicionales con `P5A_INT8_SELECTIVE` (coseno exacto)

| Consulta ES/EN | `50k` (`u=26` / `u=11`) | **`P5A_INT8_SELECTIVE`** | Veredicto con `P5A` |
| :--- | :--- | :--- | :---: |
| `"carro"` | `u=26` `#707` (`0.0731`) → REJECT | **`u=26` `#1` (`0.1315`, `ratio=2.571`)** | **PASS fuerte** |
| `"autos"` | `u=26` `#1` (`0.1041`, `ratio=1.331`) → REJECT | **`u=26` `#1` (`0.1333`, `ratio=1.839`)** | **PASS fuerte** |
| `"carros antiguos"` | `u=26` `#2135` (`0.0478`) → REJECT | **`u=26` `#1` (`0.1105`, `ratio=2.235`)** | **PASS fuerte** |
| `"autos antiguos"` | `u=26` `#1` (`0.1150`) → PASS | **`u=26` `#1` (`0.1950`, `ratio=7.667`)** | **PASS fuerte** |
| `"anuncios"` | `u=26` `#2484` (`0.0485`) → REJECT | **`u=26` `#2` (`0.1389`, `best=0.1523`)** | **PASS fuerte** |
| `"atardecer"` | `u=11` fuera de top-1 → REJECT | **`u=11` `#1` (`0.1673`, `ratio=7.438`)** | **PASS fuerte** |

---

## 3. Diagnóstico Exacto de Causa Raíz (4 Mecanismos Independientes)

### Causa 1 (Hallazgo crítico) — Aislamiento en el grafo HNSW (`usearch`) en bibliotecas dominadas por PDFs (`"vintage car"`)
- Aunque por coseno exacto `u=26` es **#1 indiscutible** para `"vintage car"` (`0.0959` en `50k`, `0.1225` y `z = 8.83` en `P5A`), **`usearch` HNSW (`connectivity=16`, `expansion_search=64`) no devolvió a `u=26` ni siquiera dentro del Top-100** (ni con `main.usearch` existente ni reconstruido desde cero en RAM).
- **Prueba matemática del aislamiento (*hubness*):**
  - El `98.84%` del grafo (`2,467 / 2,496`) son páginas de libros/diapositivas de `Semestre III` con altísima densidad interna (`cos = 0.85–0.90`).
  - `u=26` tiene **grado de entrada reverse-kNN = `0` en top-16 y `0` en top-32** en toda la base de `2,496` vectores. Incluso desde su vecino visual más próximo (`u=1992`, `Serway-7Ed.pdf p.187`, `cos = 0.5828`), el vecino `#16` de `u=1992` está a `0.8765` y el `#64` a `0.8490` — `u=26` queda en el puesto **`#2,218`** desde `u=1992`.
  - Al consultar `"vintage car"` (cuya similitud con los PDFs tiene mediana `-0.0008`), HNSW navega en el clúster denso de `Serway-7Ed.pdf`, llega al óptimo local `u=1992` (`0.0768` / `0.0855`) y nunca alcanza a `u=26`.
  - Con `ACTIVE_50K`, `u=1992` quedó bajo el piso (`0.0768 < 0.080`) → **`0` resultados visuales**.
- **Bug acoplado en `store.rs` con filtro `Imágenes` (`filter.kind = Some(Image)`):** `store.rs` ejecuta `vector_store.search(qvec, 100, None)` **sin filtrar por `kind`**, de modo que los PDFs consumen `95–99` de los `100` huecos y el post-filtrado deja `n < 4`, activando el rechazo `n >= 4` en la banda moderada.

### Causa 2 — Modelo antiguo `BASELINE_P2_FP16` (`50k`) aún activo en `memex-dev\models\` (`"publicidad"`, `"carro"`, `"autos"`, `"anuncios"`)
- En `50k`, `publicidad` se fragmentó a `['▁public', 'idad', '.']`, hundiendo `u=26` al puesto **`#2,401` (`0.0525`)**.
- Con `P5A_INT8_SELECTIVE` (`64.5k`), `publicidad` se tokeniza entera (`['▁publicidad', '.']`) y `u=26` salta **+2,400 posiciones al `#1` (`0.1213 >= 0.110`)**, pasando el filtro sin tocar ningún umbral.

### Causa 3 — Distorsión del denominador `tail[49]` (`p98`) + colisión escalar entre `"advertisement"` y basura aleatoria
- `tail_idx = (n / 2).min(49)` sobre `BRANCH_LIMIT = 100` equivale a la mediana solo cuando `N <= 100`. Con `N = 2,496`, **`eligible_vec_hits[49]` es el percentil `p98`** (`0.0812` vs mediana global `0.0602` en `"advertisement"`), inflado por `87` diapositivas PDF tipo cartel en el Top-100.
- Por eso `"advertisement"` —pese a subir a **`u=26` `#2` (`0.0985`)** en `P5A_INT8_SELECTIVE` (y `#1` en `Imágenes`)— obtuvo `ratio = 0.0985 / 0.0812 = 1.214 < 1.35` y fue descartada *(en `P5A_FP16` sí alcanza `0.1102` y pasa)*.
- **Hallazgo crítico de control de ruido:** Bajo `P5A_INT8_SELECTIVE`, `"zxqwkjplm"` produce una distribución escalar prácticamente idéntica (`best = 0.0980`, `tail[49] = 0.0804`, `ratio = 1.219`, `z_all = 4.48`) y otros 3 controles de teclado aleatorio (`qwrtypsdf` `0.1092 / 1.556`, `blargflorb` `0.0810 / 1.439`, `mnbvcxzkj` `0.0924 / 1.373`) **sí se filtran con el filtro actual**. Por tanto, bajar `1.35` a `1.20` sin controles adicionales inundaría la pantalla de falsos positivos.
- Lo que **sí** separa limpiamente consultas reales (`advertisement`: `1` token, `13.0` chars/token) de basura aleatoria (`zxqwkjplm`, `asdfghjkl`, `qwrtypsdf`, `mnbvcxzkj`, `trqwpzxcv`: `5–7` subtokens por palabra, `1.29–1.80` chars/token) y de conceptos ausentes (`mujer`, `perro jugando en la playa`, `elefante rojo`: `best <= 0.0666`) es la combinación de **escaneo exacto / mediana real + margen aditivo `gap` + guardia contra hiper-fragmentación BPE**.

### Causa 4 — Brecha léxica BPE en `"carros"` (plural) y ausencia real de `"mujer"`
- **`"carros"`:** el token `▁carros` (igual que `▁coches`) existe en `256k` pero quedó fuera de la poda `64.5k` (que priorizó términos con diacríticos y sus pares sin tilde, conservando `▁carro`, `▁coche`, `▁autos`, `▁publicidad`, `▁anuncios`). Al dividirse en `['▁car', 'ros', '.']`, `u=26` mejora de `#623` a `#24` (`0.0715`), pero la señal sigue débil como consulta aislada (`"carro"` y `"carros antiguos"` sí aciertan `#1`). No debe forzarse bajando pisos del filtro (solo introduciría falsos positivos).
- **`"mujer"`:** en las `29` imágenes y `2,467` páginas de ingeniería no existe una foto de una mujer (`u=26` marca `-0.0056`; máximo entre las 29 imágenes `0.0299`). Devolver **`0` resultados visuales es el comportamiento correcto** (en modo híbrido `Todo`, FTS5 ya devuelve las `9` páginas PDF que mencionan `"mujer"`).

---

## 4. Propuesta Concreta y Acotada (Pendiente de Aprobación)

### Propuesta A — Correcciones mínimas en `crates/core-db` (sin cambios de esquema ni re-indexación)
1. **Eliminar el aislamiento HNSW y el secuestro por PDFs en subconjuntos pequeños/medianos (`store.rs`):**
   - Extender el escaneo exacto *zero-copy* `int8` ya validado en Fase 4 (`EXACT_VECTOR_SCAN_LIMIT = 4_096`, `~0.1 ms` para `29` imágenes y `~3–5 ms` para `2,496` unidades) a **cualquier consulta** cuyo conjunto candidato elegible (biblioteca completa si `total_embeddings <= 4_096`, o subconjunto filtrado por `kind` / `root_id` / `collection_id` con `<= 4_096` embeddings) quepa en ese límite.
   - Garantiza **100% de recall exacto** en bibliotecas `<= 4,096` y en la pestaña **Imágenes** incluso dentro de bibliotecas de `100k` PDFs (soluciona de raíz `"vintage car"` y el bug `n < 4` al filtrar por `Imágenes`).
   - Cuando la consulta sí use `usearch` HNSW (`> 4,096` candidatos), subir `expansion_search` de `64 → 128` en `crates/core-db/src/vector.rs` (sigue muy por debajo del presupuesto `< 35 ms` en `100k`: baseline actual `11.14 ms`) y pasar el filtro `kind`/`root_id` antes de truncar al Top-100.
2. **Calibración del filtro de contraste (`store.rs`) sin falsos positivos ante basura:**
   - **Piso fuerte invariante:** `STRONG_TEXT_VEC_COS = 0.110` (mantiene 15/16 consultas válidas en `P5A`, y rechaza 6/6 basura y 3/3 ausentes).
   - **Banda moderada `[0.085, 0.110)` más robusta:** sustituir la referencia sesgada `tail[49]` (`p98`) por la **mediana de la muestra (`p50` en escaneo exacto o `tail[n-1]` en Top-100 HNSW)** exigiendo simultáneamente contraste relativo **y margen aditivo** (`best_cos - ref_cos >= 0.042` y `ratio >= 1.40`), eliminando las fugas de `qwrtypsdf`, `blargflorb` y `mnbvcxzkj`.
   - *(Opcional si deseas rescatar también `"advertisement"` `0.0985` bajo `P5A_INT8_SELECTIVE`)*: reportar en `EmbedText` el recuento de tokens de consulta (`query_tokens`) o aplicar un detector simple de hiper-fragmentación/teclado aleatorio (`>= 4` subtokens en una sola palabra con `< 2.0` chars/token → exigir `STRONG = 0.110`), permitiendo un umbral moderado más amable (`best >= 0.095` y `best - p50 >= 0.035`) únicamente para palabras enteras del vocabulario.

### Propuesta B — Activación local segura de `P5A_INT8_SELECTIVE` en `%LOCALAPPDATA%\memex-dev\models\`
*(Sin tocar R2 `models.usefovea.app` ni `%LOCALAPPDATA%\Fovea\models\`, y con `0` re-indexación porque `vision_model_fp16.onnx` y `PP-OCRv6 Small` ya coinciden byte a byte):*
1. Respaldar los 3 archivos actuales (`text_model_pruned_int8.onnx`, `tokenizer_pruned.json`, `models.json`) en `%LOCALAPPDATA%\memex-dev\models_v130_backup\`.
2. Copiar desde `%LOCALAPPDATA%\memex-dev\models_candidate\`:
   - `staging_full\text_model_pruned_int8.onnx` (`170.52 MiB`, `9c1e608a...`) → `models\text_model_pruned_int8.onnx`
   - `staging_full\tokenizer_pruned.json` (`4.05 MiB`, `25e8dc9c...`) → `models\tokenizer_pruned.json`
   - `models_v140_candidate.json` → `models\models.json`
3. Verificar SHA-256 de los 6 artefactos en `models\` y probar directamente en `tauri-app.exe` (`check_local_models` lee el `models.json` local, así que arranca listo sin volver a descargar ni re-indexar).

### Propuesta C (Diferida / opcional post-v1.4.0) — Plurales españoles frecuentes (`carros`, `coches`)
- Mantener el vocabulario `64.5k` para `v1.4.0` (ya validado en Track 5C) y registrar como mejora futura incluir plurales regulares ES frecuentes del vocabulario `256k` (`carros`, `coches`, etc.) en la siguiente corrida de poda/destilación.

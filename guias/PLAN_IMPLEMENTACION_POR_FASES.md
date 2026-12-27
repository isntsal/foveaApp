# Plan de Implementación por Fases — Fovea (`v1.0.1` → `v1.4.0`)

**Rama base:** `main` (etiqueta `v1.0.1`, commit `0bf54b9` + merge de informes `c9af4e6`)  
**Estado:** Aprobado (incluyendo los 4 ajustes de frontera).  
**Documentos fuente:**
- [ARQUITECTURA_MAESTRA_MEMEX_LOCAL_FIRST.md](../ARQUITECTURA_MAESTRA_MEMEX_LOCAL_FIRST.md)
- [ROADMAP_Y_PRUEBAS.md](../ROADMAP_Y_PRUEBAS.md)
- [GUIA_CONTINUIDAD_Y_GIT.md](./GUIA_CONTINUIDAD_Y_GIT.md)
- [CASO_DE_USO_Y_PRUEBAS.md](./CASO_DE_USO_Y_PRUEBAS.md)
- [AUDITORIA_BUGS_DESBORDES_Y_CODIGO_MUERTO.md](./AUDITORIA_BUGS_DESBORDES_Y_CODIGO_MUERTO.md)
- [INVESTIGACION_MEJORAMIENTO_UI_UX.md](./INVESTIGACION_MEJORAMIENTO_UI_UX.md)
- [INVESTIGACION_MEJORA_OCR_E_IA_COLAB.md](./INVESTIGACION_MEJORA_OCR_E_IA_COLAB.md)

---

## 1. Reglas Duras Innegociables y Línea Base (`v1.0.1`)

### 1.1. Reglas duras (aplican a las 5 fases)

| # | Regla dura | Verificación obligatoria |
| :- | :--- | :--- |
| 1 | `0` dependencias de `tauri` en `memex-types`, `core-db`, `core-inference` y `core-indexer`. | `cargo tree -p memex-types -p core-db -p core-inference -p core-indexer` sin menciones a `tauri`. |
| 2 | `0` dependencias directas de `ort` o `PDFium` en `tauri-app` (solo `memex-worker.exe` los carga). | `cargo tree -p tauri-app` sin `ort` ni `pdfium-render`. |
| 3 | Nunca editar `ui/src/bindings.ts` a mano. | Regenerar siempre con `cargo test -p tauri-app export_bindings_to_disk`. |
| 4 | Artefactos de build y datos de prueba fuera de OneDrive, en `%LOCALAPPDATA%\memex-dev\`. | Verificar rutas de `target-dir`, corpus de pruebas y modelos descargados. |
| 5 | *Zero-Lock-In*: nunca mover, duplicar ni alterar archivos originales del usuario. | Apertura compartida `FILE_SHARE_READ \| FILE_SHARE_WRITE \| FILE_SHARE_DELETE`; cualquier exportación física a disco solo bajo consentimiento explícito del usuario. |
| 6 | Presupuestos de rendimiento: `< 80 MB` RAM en bandeja, búsqueda híbrida `< 35 ms` (meta `< 15 ms`), pico de `memex-worker.exe` `< 1.2 GB`, VRAM Lienzo `<= 128 MB` a `60 FPS`, máximo `1` nodo HTML superpuesto en el lienzo. | Medición con `memex-cli` y pruebas de escritorio al cierre de cada fase. |
| 7 | No publicar nada en `usefovea.app` ni en Cloudflare R2 (`models.usefovea.app`) sin aprobación explícita. | Inspección manual de comandos; los candidatos de modelos viven solo en local. |
| 8 | Fidelidad RGB de las imágenes del usuario. | La estética Mid-Century enmarca la UI y las láminas (*passe-partout*, tipografía serif editorial, filetes de imprenta, paleta de lacas), **sin aplicar filtros ni alterar colores RGB** de las imágenes del usuario. |
| 9 | Solo licencias permisivas (`Apache-2.0`, `MIT`, `BSD-3-Clause`, `Zlib`, `SIL OFL` para fuente local). | Prohibidos `CC-BY-NC`, `apple-amlr`, `AGPL` y `GPL` tanto en dependencias como en datasets/pesos de Colab Pro. |

### 1.2. Línea base medida (`v1.0.1`) frente a presupuestos

| Métrica | Valor en `v1.0.1` | Presupuesto / Meta |
| :--- | :--- | :--- |
| RAM en bandeja (`tauri-app.exe`) | `7.35–7.57 MB` privada / `31.9 MB` working set | `< 80 MB` |
| Latencia de búsqueda híbrida (`100k` vectores) | `4.35–12.02 ms` | `< 35 ms` (meta `< 15 ms`) |
| Pico de RAM de `memex-worker.exe` | `680.4 MB` (`gate2_report.json`) | `< 1.2 GB` |
| VRAM Lienzo Espacial (`LOD 2 640px`) | `<= 128 MB` (`~109` texturas simultáneas, `gate4_report.json`), `60 FPS` en `1,000` tarjetas | `<= 128 MB` VRAM · `60 FPS` |
| OCR actual (`PP-OCRv5 Mobile`, `12.30 MiB`) | `64.71%` Token Hit Rate (Gate 1) · `0%` en PDFs escaneados | Meta `>= 94%` · PDFs escaneados `>= 90%` |
| Semántico actual (`SigLIP 2`, `BASELINE_P2_FP16`, `312.21 MiB`) | `100%` Recall@1 EN · `90%` Recall@1 ES | EN `100%` · ES `>= 96–98%` |

---

## 2. Resumen de Fases y Ajustes de Frontera Propuestos

### 2.1. Orden de fases

Se recomienda **mantener exactamente el orden `1 → 2 → 3 → 4 → 5`** porque respeta las dependencias naturales:
1. Primero se garantiza la **integridad del índice, la memoria y el IPC** (Fase 1) para no medir ni construir UI sobre bugs de fondo.
2. Luego se **mide con activos reales y se mejora el motor OCR en Rust con `0` unidades de GPU** (Fase 2), lo que decide con datos reales si el fine-tuning de OCR en Colab Pro será necesario o no.
3. Después se aplica la **estética Mid-Century automotriz** en Spotlight y Tablero (Fase 3), fijando la gramática visual base.
4. Sobre esa gramática se construyen las **carpetas propias, transferencia in-place y fusión** (Fase 4).
5. Finalmente se ejecuta la **fundición GPU en Colab Pro (`L4` / `A100`)** guiada por los resultados del Golden Benchmark v2 de Fase 2 (Fase 5).

| Fase | Rama | Etiqueta objetivo | Alcance resumido | Uso Colab Pro |
| :-: | :--- | :---: | :--- | :---: |
| **1** | `fix/core-audit-v1.0.2` | `v1.0.2` | 21/22 hallazgos de auditoría (bugs, desbordes, IPC, Windows, código muerto). | `0 CU` |
| **2** | `feat/ocr-v6-pipeline` | `v1.1.0` | Golden Benchmark v2 real, `oar-ocr 0.12` (teselado, pad estático DirectML, orden de líneas), `BUG-04` (OCR PDFs escaneados) y duelo `PP-OCRv6`. | `0 CU` |
| **3** | `feat/ui-midcentury-editorial` | `v1.2.0` | Estética pósters automotrices Mid-Century (*passe-partout*, serif offline, colofón, lacas), ergonomía Spotlight/Tablero y `Alt+Space` en monitor activo. | `0 CU` |
| **4** | `feat/fovea-folders-merge` | `v1.3.0` | Carpetas propias (`collections`), transferencia *Zero-Lock-In* desde equipo, exportación opcional, fusión de carpetas/tableros y selección por lotes. | `0 CU` |
| **5** | `exp/colab-foundry-siglip-es` | `v1.4.0` | Destilación bilingüe `EN ↔ ES` de `SigLIP 2 Text` (visión congelada, `0` re-indexación) + Track 5B OCR condicional + candidato local de `models.json`. | `L4` (`~1.5–2.5 CU`; +`1.5–2.5 CU` si aplica 5B) |

### 2.2. Cuatro ajustes quirúrgicos de frontera recomendados

1. **`OVERFLOW-02` en Fase 1 y `BUG-04` en Fase 2:**
   `load_pdf_from_reader` (`OVERFLOW-02`) se corrige en Fase 1 porque cierra un riesgo inmediato de desborde de RAM (`> 1.2 GB`) al abrir PDFs grandes. En cambio, `BUG-04` (OCR a `1440px` en PDFs escaneados) se implementa en Fase 2 directamente sobre el nuevo pipeline `DetectionTiling(960, 192)` + `PP-OCRv6` + `ReadingOrder::TextColumns`, evitando escribirlo dos veces.
2. **`OVERFLOW-04` dividido entre Fase 1 y Fase 3:**
   En Fase 1 se corrigen los fallos estructurales (`ActiveCardOverlay` con `bind:clientHeight` reactivo y salvaguardas mínimas anti-recorte en `680×460` / `800×560`). La rejerarquización completa del Masthead en 2 filas y el rediseño estético quedan en Fase 3 para no reescribir CSS dos veces.
3. **Slot reservado en Fase 3 para la barra lateral de Fase 4:**
   Al refactorizar el layout de `SpotlightApp.svelte` en Fase 3, dejar previsto el contenedor izquierdo colapsable (`208px`, `Ctrl+Shift+E`) para que Fase 4 conecte *Mis Carpetas*, *Búsquedas Fijadas* y *Fuentes en Disco* sin rehacer estilos.
4. **Compatibilidad dual `PP-OCRv5` / `PP-OCRv6` en Fase 2 y frontera R2 en Fase 5:**
   En Fase 2 los pesos `PP-OCRv6` se descargan únicamente a `%LOCALAPPDATA%\memex-dev\models_v6\` para el duelo empírico local, manteniendo compatibilidad con `PP-OCRv5` servido hoy por R2 (`models.usefovea.app`). El manifiesto candidato `models.json` (combinando el `PP-OCRv6` ganador + `SigLIP 2 Text ES` destilado) se ensambla en local al cierre de Fase 5 y **no se publica en R2 sin aprobación explícita**.

---

## 3. Detalle por Fase

### Fase 1: Corrección de la Auditoría de Bugs, Desbordes y Código Muerto

- **Nombre de rama y etiqueta:** `fix/core-audit-v1.0.2` → etiqueta objetivo `v1.0.2`.

- **Objetivo y alcance:** Cerrar **21 de los 22 hallazgos** de [AUDITORIA_BUGS_DESBORDES_Y_CODIGO_MUERTO.md](./AUDITORIA_BUGS_DESBORDES_Y_CODIGO_MUERTO.md) (todos excepto `BUG-04`, reasignado a Fase 2):
  1. **Integridad de índice y memoria:**
     - `BUG-01`: consumir `seen_rel` diferencial en `reconcile_directory_diff` y al cerrar el escaneo inicial de `attach_watcher_and_scan_root` mediante `db.list_active_rel_paths_for_root(root_id)` (solo para raíces `enabled = true`; en raíces de archivos sueltos `enabled = false`, verificar `!full_path.exists()`).
     - `BUG-02`: dentro de la transacción de `commit_indexed_units`, podar `units` sobrantes de PDFs reducidos en páginas (borrando también `units_fts`, `unit_embeddings`/`board_nodes` por cascada y `vector_store.mark_deleted`).
     - `BUG-03`: en `hydrate_missing_vectors()`, detectar huérfanos en `main.usearch` (`base_len > active_rows.len()`) y reconstruir con `rebuild_vector_index()`.
     - `BUG-08`: convertir `QueryVecCache` en LRU real, limpiarlo en `refresh_model_config()` y añadir barrido ligero de `.webp` huérfanos en `cache/thumbs/{256,640}/`.
     - `OVERFLOW-01`: limitar lectura de `AssetKind::Text` a `256 KB` (`262_144` bytes) en frontera UTF-8 segura (`floor_char_boundary`), omitir archivos con bytes `NUL` en los primeros `8 KB`, acotar el extracto devuelto en `get_unit_detail` a `~16,384` chars y acotar `copy_unit_text` a `<= 2 MB`.
     - `OVERFLOW-02`: reemplazar `read_to_end` + `load_pdf_from_byte_slice` por `pdfium.load_pdf_from_reader(open_shared_readonly(path)?, None)` en streaming.
     - `OVERFLOW-07`: fijar límites explícitos en `ImageReader` (`max_image_width/height = 16384`, `max_alloc = 256 MiB`) y reintento ante `os error 32`.
  2. **Robustez IPC/Worker y Windows:**
     - `BUG-05`: enmarcar cada línea de respuesta de `memex-worker` con prefijo `\x1eFOVEA_JSON:` + `req_id: u64`; en `WorkerClient::send`, descartar líneas sin prefijo, validar `resp.req_id == req.req_id` y llamar `self.shutdown()` ante cualquier error de I/O o protocolo.
     - `BUG-06`: resolver la ruta real de `msedge.exe` (instalación estándar o registro `App Paths\msedge.exe`) e invocarla sin `cmd /C start`; caer al fallback `app.opener().open_path(...)` si no existe o falla.
     - `BUG-07`: usar `ILCreateFromPathW` + `SHOpenFolderAndSelectItems` + `ILFree` en `#[cfg(windows)]` para rutas con comas (`,`), manteniendo `explorer.exe` solo como respaldo.
     - `OVERFLOW-06`: añadir manifiesto Win32 `activeCodePage = UTF-8` en `crates/tauri-app/build.rs` (y salvaguarda de ruta en `core-db/src/vector.rs` para `memex-cli`/tests con rutas acentuadas).
     - `DEAD-05`: eliminar `vec_f32` de `WorkerResponse::TextEmbedding` (conservando `encode()` `f32` en `core-inference` para benchmarks CLI).
  3. **Motor espacial, layout seguro y funcionalidades desconectadas:**
     - `OVERFLOW-03`: en `TextureCache.pump()`, ordenar descendente (`b.priority - a.priority`) para que `.pop()` extraiga la menor distancia al centro, y cambiar `Math.max` por `Math.min`.
     - `OVERFLOW-05`: ampliar el atlas `BitmapFont` con `U+2010..U+2027` y `U+20AC`, y ajustar el divisor de truncado a `8.1`.
     - `OVERFLOW-04` (parte estructural): `bind:clientHeight` reactivo en `ActiveCardOverlay.svelte` y salvaguardas mínimas anti-recorte en `680×460` (Spotlight) y `800×560` (Tablero).
     - `DEAD-01`: conectar `rename_board` y `delete_board` en `CanvasApp.svelte`.
     - `DEAD-02`: conectar `set_global_shortcut` desde el hint `Alt+Space` en el pie de Spotlight.
     - `DEAD-03`: conectar `SearchFilter.root_id` dentro del cajón `Fuentes (N)`.
     - `DEAD-04`: mostrar aviso discreto de `IndexingProgress.last_error`.
     - `DEAD-06`: limpiar `extract_pdf_pages` si carece de consumidores y auditar campos de `AppStatus` / `add_watched_folder`.
     - `DEAD-07`: actualizar `applyPreviewDemo()` en `SetupView.svelte` a `vision_model_fp16.onnx` (`186 MB`) y localizar `currentStage` y `f.role` en `EN | ES`.

- **Archivos y crates que toca:**
  - Rust: `crates/memex-types/src/lib.rs`, `crates/core-db/src/store.rs`, `crates/core-db/src/vector.rs`, `crates/core-indexer/src/watcher.rs`, `crates/core-indexer/src/pipeline.rs`, `crates/core-indexer/src/pdf.rs`, `crates/core-indexer/src/worker_client.rs`, `crates/memex-worker/src/main.rs`, `crates/tauri-app/build.rs`, `crates/tauri-app/src/state.rs`, `crates/tauri-app/src/commands.rs`, `crates/tauri-app/src/clipboard.rs`.
  - UI: `ui/src/bindings.ts` *(regenerado vía `export_bindings_to_disk`)*, `ui/src/canvas/textureCache.ts`, `ui/src/canvas/canvasEngine.ts`, `ui/src/canvas/ActiveCardOverlay.svelte`, `ui/src/canvas/CanvasApp.svelte`, `ui/src/canvas/styles.css`, `ui/src/spotlight/SpotlightApp.svelte`, `ui/src/spotlight/styles.css`, `ui/src/onboarding/SetupView.svelte`.

- **Riesgos y reglas duras que podrían afectarse:**
  - Cambiar el protocolo IPC del worker (`BUG-05`, `DEAD-05`) exige recompilar juntos `tauri-app` y `memex-worker` y validar round-trip completo.
  - `BUG-01` y `OVERFLOW-01` deben mantener apertura compartida (`FILE_SHARE_*`) y nunca purgar archivos válidos en raíces `enabled = false` salvo que `!full_path.exists()`.
  - `OVERFLOW-06` (manifiesto UTF-8) podría colisionar con el manifiesto embebido por defecto de Tauri v2 en Windows; si ocurre, usar `GetShortPathNameW` en `core-db/src/vector.rs` como respaldo limpio.
  - Todo cambio en DTOs `specta::Type` obliga a regenerar `ui/src/bindings.ts` sin editarlo a mano.

- **Criterios de "terminado" medibles:**
  - 21/21 hallazgos de Fase 1 cerrados con tests automatizados dedicados:
    - Borrado offline en carpeta vigilada detectado tras re-escaneo / arranque.
    - PDF reducido de `10 → 4` páginas deja exactamente `4` `units` en SQLite, FTS5 y `usearch`.
    - `remove_root` + reapertura mantiene `0` vectores huérfanos en `main.usearch`.
    - Archivo `.txt`/`.sql` de `50 MB` indexa `<= 256 KB` manteniendo `tauri-app` `< 80 MB`.
    - PDF de `>= 100 MB` se lee en streaming sin duplicar su tamaño en heap.
    - Rutas con acentos (`Andrés`) y coma (`Factura, 2026.pdf`) abren/revelan sin error.
    - Test unitario de `TextureCache` confirma despacho de menor `priority` primero.
  - `cargo fmt --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`, `pnpm check` y `pnpm build` en verde (`0` warnings nuevos).
  - Comparativa `memex-cli` vs. `v1.0.1`: bandeja `< 80 MB`, búsqueda híbrida `< 35 ms` (`<= 15 ms` en `100k`), pico worker `< 1.2 GB` (`<= 700 MB`), `0` violaciones de dependencias.

- **Pruebas y comandos de verificación:**
  ```powershell
  cargo fmt --check
  cargo clippy --workspace --all-targets
  cargo test --workspace
  cargo test -p tauri-app export_bindings_to_disk
  pnpm check
  pnpm build
  cargo tree -p memex-types -p core-db -p core-inference -p core-indexer
  cargo tree -p tauri-app
  # Benchmarks y Gate 2 con memex-cli (datos en %LOCALAPPDATA%\memex-dev\)
  ```

---

### Fase 2: Motor OCR Local en Rust (`oar-ocr 0.12` + Teselado + DirectML Estático + PDFs Escaneados + Duelo `PP-OCRv6`)

- **Nombre de rama y etiqueta:** `feat/ocr-v6-pipeline` → etiqueta objetivo `v1.1.0`.

- **Objetivo y alcance (`0` unidades GPU en Colab Pro):**
  1. **Golden Benchmark v2 100% real (cero sintéticos):** Ampliar `memex-cli` con cálculo exacto de **`CER`** y **`WER`** (distancia de Levenshtein), `Token Hit Rate`, latencia `p50/p95` y pico de RAM privada sobre `%LOCALAPPDATA%\memex-dev\golden_corpus_v2\`:
     - `120` capturas reales de Windows 10/11 (temas oscuro/claro, *ClearType*, recortes `Win+Shift+S`, `1080p`, `1440p`, `21:9`).
     - `60` páginas de PDF reales escaneadas e híbridas (facturas, apuntes, slides sin capa de texto, muestras abiertas tipo *OmniDocBench* / *ScreenQA*).
     - `60` fotos/activos cotidianos + `120` consultas bilingües reales (`60 ES` con/sin tildes + `60 EN`, priorizando 1–3 palabras).
  2. **Pipeline nativo de alta resolución en `oar-ocr 0.12.0` (`crates/core-inference/src/ocr.rs`):**
     - `TextDetectionConfig`: `limit_side_len: Some(64)`, `limit_type: Some(LimitType::Min)`, `max_side_len: Some(4000)`, `score_threshold: 0.25`, `box_threshold: 0.50`, `unclip_ratio: 1.65`, `max_candidates: 3000`.
     - `.detection_tiling(DetectionTiling::default().with_window(960).with_overlap(192))`
     - `.db_geometry(DbGeometry::DenseLines)`, `.split_column_gutters(true)`, `.split_line_gaps(true)`.
     - `.reading_order(ReadingOrder::TextColumns)` usando `predict_with_rows` + `text_by_rows`.
     - `.text_recognition_config(TextRecognitionConfig { score_threshold: 0.50 })`, `.with_recognition_width_bucketing(true)` y `.region_batch_size(16)`.
  3. **Formas estáticas garantizadas en DirectML (`Intel Arc`):**
     - En detector: rellenar derecha/abajo con color neutro hasta `max(w, 960) × max(h, 960)` cuando `w < 960 || h < 960`, asegurando tensores exactos `[1, 3, 960, 960]` en el 100% de las pasadas (y descartar cajas cuyo centro caiga fuera de `(orig_w, orig_h)`).
     - En reconocedor: añadir `memex-cli ocr-probe` para comparar `width_bucketing` en `DirectML` vs. `CPU AVX2 (4 hilos)` y elegir la ruta más veloz/ligera por datos reales.
  4. **Cierre de `BUG-04` (OCR en PDFs escaneados):**
     - En `memex-worker/src/main.rs` (`IndexPdf`) + `core-indexer/src/pdf.rs`: cuando `page.text.trim().len() < 40`, rasterizar a `1440px` (`~170 DPI`), ejecutar OCR y reutilizar el mismo bitmap en memoria para miniaturas `640px`/`256px` y `SigLIP 2`.
  5. **Compatibilidad dual y duelo empírico `PP-OCRv6` (`Apache-2.0`, 50 idiomas / `ppocrv6_dict.txt`):**
     - Mantener compatibilidad con `PP-OCRv5 Mobile` (`12.30 MiB`, activo hoy en R2).
     - Descargar `PP-OCRv6 Tiny` (`5.98 MiB`), `Small` (`29.67 MiB`) y `Medium` (`132.24 MiB`) **solo en `%LOCALAPPDATA%\memex-dev\models_v6\`**.
     - Comparar `v5 Mobile` vs. `v6 Tiny` vs. `v6 Small` vs. `v6 Medium` en el Golden Benchmark v2 real para elegir la variante ganadora y decidir con datos si el Track 5B (fine-tuning OCR en Colab) se activa o se omite.

- **Archivos y crates que toca:**
  - `crates/core-inference/src/ocr.rs`, `crates/core-inference/src/models.rs` (o loader de perfiles OCR v5/v6).
  - `crates/core-indexer/src/pdf.rs`.
  - `crates/memex-worker/src/main.rs`.
  - `crates/memex-cli/src/*` (métricas `CER`/`WER`, runner Golden Benchmark v2, `ocr-probe`).
  - *(No toca `tauri-app` ni `ui/` salvo diagnóstico menor; si se tocara IPC, regenerar `ui/src/bindings.ts`.)*

- **Riesgos y reglas duras que podrían afectarse:**
  - `PP-OCRv6 Medium` (`132.24 MiB`) o páginas `1440px` densas pueden acercar el pico de `memex-worker.exe` a `1.2 GB`; vigilar `< 1.2 GB` (meta `< 950 MB`) y descarga efectiva tras `60s Idle TTL`.
  - Preservar flags obligatorios DirectML (`.with_memory_pattern(false)`, `.with_parallel_execution(false)`, sin `.error_on_failure()`, caída silenciosa a `CPU AVX2`) y `.commit_from_file(path)` (nunca `commit_from_memory`).
  - Cero `ort`/`PDFium` en `tauri-app`, cero `tauri` en `core-*`, cero cambios en R2/CDN, cero sintéticos en el Golden Benchmark v2.

- **Criterios de "terminado" medibles:**
  - Reporte JSON y tabla comparativa Golden Benchmark v2 real (`v5 Mobile` vs. `v6 Tiny` / `Small` / `Medium`).
  - OCR en PDFs escaneados sube de **`0%` → `>= 90%`** Token Hit Rate.
  - Capturas Windows (`1080p`/`1440p`/`21:9` + `Win+Shift+S`): meta **`>= 94%` Token Hit Rate** y **`CER <= 3.0%`** (o activación documentada de Track 5B en Fase 5 si algún estrato real queda debajo).
  - `0` recompilaciones de shaders DirectML en detector sobre recortes `< 960px` (latencia `p95` estable tras warm-up).
  - Pico de `memex-worker.exe` `< 1.2 GB`; bandeja `< 80 MB`; búsqueda híbrida `< 35 ms`.

- **Pruebas y comandos de verificación:**
  ```powershell
  cargo fmt --check
  cargo clippy --workspace --all-targets
  cargo test --workspace
  cargo tree -p memex-types -p core-db -p core-inference -p core-indexer
  cargo tree -p tauri-app
  # Ejecución de memex-cli: ocr-probe (DirectML vs CPU AVX2), Golden Benchmark v2 (CER/WER/Hit Rate) y Gate 2
  # sobre %LOCALAPPDATA%\memex-dev\golden_corpus_v2\ y %LOCALAPPDATA%\memex-dev\models_v6\
  ```

---

### Fase 3: Interfaz y Estética Mid-Century Automotriz en Spotlight y Tablero

- **Nombre de rama y etiqueta:** `feat/ui-midcentury-editorial` → etiqueta objetivo `v1.2.0`.

- **Objetivo y alcance:** Trasladar la gramática editorial de la lámina de referencia de pósters automotrices Mid-Century (1950–1962: *Pontiac, Cadillac, Volkswagen "Think small.", Lincoln, Hudson, Mercury Meteor, Oldsmobile*) y la ergonomía desktop (Fase UI-1 + UI-3 de [INVESTIGACION_MEJORAMIENTO_UI_UX.md](./INVESTIGACION_MEJORAMIENTO_UI_UX.md)):
  1. **Paleta *Coachwork Lacquer & Cotton Rag* / *Night Cockpit* (`ui/src/styles/tokens.css`):**
     - Tema Claro: papel algodón `#EFEAE0`, lámina `#FAF8F3`, tinta carbón `#171816`, esmalte primario **Verde Lincoln `#1B5E49`**.
     - Tema Oscuro (*Night Cockpit*): obsidiana pizarra `#121514`, superficie `#191D1B`, crema dial `#EDE8DD`, esmeralda `#4CA98A`.
     - Lacas semánticas: **Ámbar Bronce Cadillac** (`rgba(184, 134, 45, 0.24)`) para resaltado `<mark>` OCR, **Azul Cobalto Hudson** (`#234E68`) para etiquetas/coincidencia visual y **Carmín Pontiac** (`#9E3329`) para alertas/acciones destructivas. Contraste WCAG AA `>= 4.8:1`.
  2. **Tipografía editorial 100% offline:** Subset local `WOFF2` (`< 32 KB`, licencia `SIL OFL`, p. ej. `Newsreader` o `Fraunces`) en `ui/src/assets/fonts/` solo para marca `Fovea`, títulos de carpetas/tableros, encabezados vacíos y título de ficha derecha; `Segoe UI Variable Text` en controles densos; `Cascadia Mono` en extractos OCR y rutas.
  3. **Láminas en *Passe-Partout* (RGB intacto):** Margen interior de papel (`6px` + filete `1px` + `--radius: 2px`) en `.plate` de Spotlight y en `CardSlot` de `canvasEngine.ts` (`0` draw calls extra, `0` bytes extra de VRAM). **`filter: none` / colores RGB 100% originales en toda imagen del usuario.**
  4. **Colofón de doble filete y explicabilidad:** Panel derecho `preview-pane` y `ActiveCardOverlay` con filete doble (`2px` + `1px`) y grilla de 3 columnas (`FORMATO / PÁG.` | `RESOLUCIÓN` | `SEÑAL: OCR · VIS`) en numerales tabulares, resaltado `<mark>` ámbar con auto-scroll a la primera coincidencia OCR e indicador `OCR` / `Visual` / `OCR+Vis` por lámina.
  5. **Composición *"Think small."* y Masthead en 2 filas:** Estados vacíos y `SetupView.svelte` con espacio negativo generoso, titular serif y banda inferior de 3 columnas con filetes de `1px`. Masthead de Spotlight en 2 filas limpias sin truncados en `680×460` (`EN`/`ES`), **dejando reservado el slot izquierdo colapsable (`208px`, `Ctrl+Shift+E`) para la barra lateral de Fase 4**.
  6. **Ergonomía desktop (Spotlight + Tablero):**
     - Spotlight: vista **Lista Editorial (`Ctrl+L`)** alternable con Mosaico *Passe-Partout*, ***Quick Look* interno (`Espacio` / clic en lámina de vista previa)**, y apertura `Alt+Space` en el monitor activo del cursor (`cursor_position` + `monitor_from_point`) con auto-selección de la consulta previa.
     - Tablero: retícula de puntos editorial WebGL2 (`TilingSprite 32×32`, `< 4 KB` VRAM), cámara persistente por tablero (`cameraX, cameraY, zoom`), inserción de archivos en el centro de la cámara activa, indicador visual de Nota en `CardSlot`, multi-selección por recuadro (`Shift+Arrastrar`) + auto-alineación en rejilla (`G`), y telemetría VRAM/LOD oculta tras `Ctrl+Shift+D`.

- **Archivos y crates que toca:**
  - UI: `ui/src/assets/fonts/*` (`WOFF2 < 32 KB`, `SIL OFL`), `ui/src/styles/tokens.css`, `ui/src/spotlight/SpotlightApp.svelte`, `ui/src/spotlight/styles.css`, `ui/src/canvas/CanvasApp.svelte`, `ui/src/canvas/canvasEngine.ts`, `ui/src/canvas/ActiveCardOverlay.svelte`, `ui/src/canvas/styles.css`, `ui/src/onboarding/SetupView.svelte`.
  - Rust: `crates/tauri-app/src/lib.rs` (monitor activo del cursor en `Alt+Space`). *(Decidir en el mini-plan de Fase 3 si la cámara por tablero se guarda en `localStorage` por `board_id` — preferido por mínima superficie — o en SQLite.)*

- **Riesgos y reglas duras que podrían afectarse:**
  - Prohibido añadir filtros sepia, grano o desaturación sobre imágenes del usuario; prohibido cargar imágenes originales sin `thumb://`.
  - Prohibido usar CDN externos (Google Fonts): toda fuente debe estar empaquetada localmente.
  - En Lienzo Espacial: máximo `1` nodo HTML superpuesto (`ActiveCardOverlay`), VRAM `<= 128 MB`, `60 FPS` en `1,000` tarjetas y destrucción completa WebGL2 al cerrar a bandeja (`< 80 MB` RAM).
  - Verificar ausencia de recortes/solapes en `680×460`, `800×560` y `1280×800`, en temas Claro/Oscuro y en `EN`/`ES`.

- **Criterios de "terminado" medibles:**
  - Peso de fuente local `WOFF2 < 32 KB`; `0` peticiones de red externas.
  - Contraste WCAG AA `>= 4.8:1` en ambos temas; `0` filtros sobre imágenes del usuario.
  - `0` recortes o desbordes horizontales en `680×460` (Spotlight) y `800×560` (Tablero) en `EN` y `ES`.
  - `1,000` tarjetas a `60 FPS`, VRAM `<= 128 MB`, retícula WebGL2 `< 4 KB` VRAM, `<= 1` overlay DOM activo.
  - Bandeja `< 80 MB` RAM (vs. `7.35–7.57 MB` privada / `31.9 MB` working set de `v1.0.1`); búsqueda híbrida `< 35 ms`.

- **Pruebas y comandos de verificación:**
  ```powershell
  pnpm check
  pnpm build
  cargo fmt --check
  cargo clippy --workspace --all-targets
  cargo test --workspace
  # Si se tocó IPC: cargo test -p tauri-app export_bindings_to_disk
  # Recorrido visual/manual de CASO_DE_USO_Y_PRUEBAS.md (Claro/Oscuro, EN/ES, 680x460, 800x560, 1280x800)
  # Medición de RAM en bandeja y FPS/VRAM en tablero de 1,000 tarjetas
  ```

---

### Fase 4: Carpetas Propias de Fovea, Transferencia desde el Equipo y Fusión de Carpetas y Tableros

- **Nombre de rama y etiqueta:** `feat/fovea-folders-merge` → etiqueta objetivo `v1.3.0`.

- **Objetivo y alcance:** Convertir Fovea en un organizador personal duradero **100% compatible con *Zero-Lock-In*** (Fase UI-2 de [INVESTIGACION_MEJORAMIENTO_UI_UX.md](./INVESTIGACION_MEJORAMIENTO_UI_UX.md)):
  1. **Esquema relacional no destructivo (`core-db`):** Migración automática retrocompatible sobre `memex.db`:
     - `collections (id, name, color_tag, created_ms, updated_ms)` (`color_tag`: `'emerald' | 'cobalt' | 'ochre' | 'carmine'`).
     - `collection_assets (collection_id, asset_id, added_ms)` con `PRIMARY KEY (collection_id, asset_id)` e índice `idx_collection_assets_asset(asset_id)`.
     - `saved_searches` para consultas fijadas en la barra lateral.
     - Ampliación de `SearchFilter` con `collection_id: Option<i64>`.
  2. **Gestión de Carpetas de Fovea y transferencia desde el equipo:**
     - Crear, renombrar inline, cambiar laca de color y eliminar Carpetas de Fovea (**nunca** borra archivos del disco ni del catálogo general).
     - Transferir archivos desde Windows hacia una Carpeta de Fovea (*Drag & Drop* sobre la carpeta, `Ctrl+V` o `+ Transferir archivos a esta carpeta`): indexa *in-place* (`register_file_root`, `0` bytes duplicados en disco) y vincula en `collection_assets`.
     - Consolidación física **opcional** bajo consentimiento explícito: `Exportar / Consolidar copia en carpeta de Windows…` copiando a una carpeta elegida por el usuario sin mover ni alterar originales.
  3. **Fusión atómica de carpetas y tableros:**
     - `merge_collections(source_id, target_id, keep_source)`: transacción SQLite ACID con `INSERT OR IGNORE` (deduplicación exacta, `< 1 ms`), accesible por arrastrar carpeta sobre carpeta o botón `Fusionar…`, con confirmación clara de conteos.
     - `merge_boards(source_board_id, target_board_id, keep_source)`: desplaza las tarjetas del tablero origen a `offset_x = max_x_target + 120px` evitando cualquier solape.
     - `open_collection_in_board(collection_id)`: crea o abre un Tablero Visual poblado con los activos de esa carpeta.
  4. **Barra lateral plegable y selección por lotes:**
     - Slot izquierdo (`208px`, plegable `Ctrl+Shift+E`) con *Todo el Catálogo*, *Búsquedas Fijadas*, *Carpetas de Fovea* y *Fuentes en Disco*.
     - Selección múltiple (`Ctrl+Clic` / `Shift+Clic`) en resultados para arrastrar/asignar en bloque a una carpeta o fijar al Tablero.

- **Archivos y crates que toca:**
  - Rust: `crates/memex-types/src/lib.rs`, `crates/core-db/src/store.rs` (y `schema.rs` si aplica), `crates/tauri-app/src/commands.rs`, `crates/tauri-app/src/lib.rs`.
  - UI: `ui/src/bindings.ts` *(regenerado con `export_bindings_to_disk`)*, `ui/src/spotlight/SpotlightApp.svelte`, `ui/src/spotlight/styles.css`, `ui/src/canvas/CanvasApp.svelte`, `ui/src/canvas/styles.css`.

- **Riesgos y reglas duras que podrían afectarse:**
  - **Zero-Lock-In:** Prohibido mover, renombrar, escribir sidecars o eliminar archivos originales en cualquier operación de carpetas, transferencia, fusión o borrado. La exportación solo copia cuando el usuario la solicita explícitamente y elige carpeta destino.
  - **IPC tipado:** Todo comando nuevo y el cambio en `SearchFilter` exigen regenerar `ui/src/bindings.ts` con `cargo test -p tauri-app export_bindings_to_disk`.
  - **Migración retrocompatible:** Bases `memex.db` de `v1.0.1–v1.2.0` deben abrir sin perder activos, embeddings ni tableros.
  - **Rendimiento:** `collection_id` debe usar `PRIMARY KEY (collection_id, asset_id)` (`< 0.2 ms` de overhead dentro de `< 35 ms`).

- **Criterios de "terminado" medibles:**
  - Test de migración automática sobre DB previa: `0` activos/embeddings/tableros perdidos.
  - Transferir `N` archivos desde Windows genera `0` copias adicionales en disco (verificado por rutas/hashes) y los vincula correctamente.
  - `merge_collections` deduplica `1,000+` vínculos compartidos en **`< 1 ms`** con `0` huérfanos.
  - `merge_boards` produce `0` tarjetas solapadas (`min_x_moved >= max_x_target + 120.0`).
  - Búsqueda híbrida filtrada por `collection_id` sobre `100k` vectores mantiene **`< 35 ms`** (meta `< 15 ms`, overhead filtro `< 0.2 ms`).
  - RAM bandeja `< 80 MB`, pico worker `< 1.2 GB`, barra lateral colapsa limpio en `680×460`.

- **Pruebas y comandos de verificación:**
  ```powershell
  cargo fmt --check
  cargo clippy --workspace --all-targets
  cargo test --workspace
  cargo test -p tauri-app export_bindings_to_disk
  pnpm check
  pnpm build
  cargo tree -p memex-types -p core-db -p core-inference -p core-indexer
  cargo tree -p tauri-app
  # Benchmark híbrido con memex-cli (sin filtro y con collection_id sobre 100k vectores)
  # Pruebas manuales de transferencia in-place, exportación opcional, fusión de carpetas y fusión de tableros
  ```

---

### Fase 5: Fundición GPU en Google Colab Pro (`L4` / `A100`)

- **Nombre de rama y etiqueta:** `exp/colab-foundry-siglip-es` (integración a `main` solo si pasa la Triple Puerta de Verificación → etiqueta objetivo `v1.4.0`).

- **Objetivo y alcance:** Usar Colab Pro (`NVIDIA L4 24 GB` como opción principal por eficiencia de unidades de cómputo; `A100` disponible como respaldo) con **cero dependencia de Colab en runtime del cliente** y **cero publicación automática en R2**:
  1. **Track 5A — Destilación bilingüe `EN ↔ ES` de `SigLIP 2 Text` (`~1.5–2.5 CU` en `L4`, `~25–35 min`):**
     - Script `scripts/colab/05_siglip2_es_text_distill.py`.
     - Torre visual `vision_model_fp16.onnx` **100% congelada** (`0` re-indexación para el usuario; conserva `space_id = siglip2-b-p16-256-fp16-v1`).
     - Dataset limpio en NVMe local `/content/` (prohibido escribir miles de archivos en FUSE Drive): `80,000–100,000` pares `EN ↔ ES` incluyendo `25,000` consultas cortas reales de 1–4 palabras y `35%` de variantes en español sin tildes, respetando el template exacto de `siglip.rs`: `"this is a photo of {query}."`.
     - LoRA (`r = 16, alpha = 32`) en `BF16` fusionado a `nn.Linear` (`+0 MB`); pérdida combinada `1 - cos(E_student(es), E_teacher(en))` + `InfoNCE` (`batch_size = 512`) + anclaje `1 - cos(E_student(en), E_teacher(en))` para preservar `cos >= 0.999` en inglés.
     - **Triple Puerta de Verificación automática:**
       - *Checkpoint A (`FP32`, `256k`):* ganancia pura bilingüe.
       - *Checkpoint B (`FP32`, podado `50k` `EN+ES+Code`):* pérdida `0.0000` asegurando sub-tokens españoles.
       - *Checkpoint C (`INT8` dinámico `text_model_pruned_int8.onnx`):* `cos(FP32_pruned, INT8) >= 0.995` y caída `Recall@1 <= 0.5%` (excluyendo `head`/`text_projection` a `FP32` si deriva, `< 2 MB`).
  2. **Track 5B (Condicional / *Gate-Driven* — `~1.5–2.5 CU` en `L4`):**
     - Solo se ejecuta si en Fase 2 `PP-OCRv6 Small/Medium` + `DetectionTiling(960, 192)` quedó `< 94%` Token Hit Rate o `CER > 3.0%` en algún estrato real.
     - Script `scripts/colab/06_ppocrv6_small_rec_finetune.py`: `CTCLoss` (`lr = 5e-5`, `10–15` épocas), primeras etapas de `PPLCNetV4` congeladas, `ppocrv6_dict.txt` intacto (`0` VLM 7B, `0` CML detector).
     - `40,000–50,000` recortes (`60%` modos de fallo reales + `40%` replay `ES/EN`) en un único **`LMDB`** en `/content/ocr_lmdb/` (solo `.tar.zst` y checkpoints cada 2 épocas a Drive).
     - Exportación `paddle2onnx --opset_version 17` + `onnxslim` y evaluación **100% contra el Golden Benchmark v2 real**.
  3. **Track 5C — Validación local y manifiesto candidato (SIN publicar):**
     - Descargar artefactos a `%LOCALAPPDATA%\memex-dev\models_candidate\`, verificar `SHA-256`, correr `memex-cli` local en `Core Ultra 7 155H + Intel Arc` y ensamblar manifiesto candidato `models.json` **sin subir a R2 ni tocar `usefovea.app`** hasta aprobación explícita.

- **Archivos y crates que toca:**
  - `scripts/colab/05_siglip2_es_text_distill.py` y (solo si aplica 5B) `scripts/colab/06_ppocrv6_small_rec_finetune.py`.
  - Artefactos y reportes solo fuera del repo: `%LOCALAPPDATA%\memex-dev\models_candidate\`.
  - Eventualmente `crates/core-inference/` + `crates/memex-cli/` si cambia algún nombre/hash por defecto en validación local.
  - **Prohibido commitear `.onnx`, `.db`, `.lmdb` o `.tar.zst` al repositorio Git.**

- **Riesgos y reglas duras que podrían afectarse:**
  - **Cero dependencia de Colab en runtime del cliente** y **cero publicación en R2 / `usefovea.app` sin aprobación**.
  - **Licencias:** solo datasets/pesos permisivos (`Apache-2.0`, `MIT`, `CC-BY`); prohibidos `CC-BY-NC` y `AGPL`.
  - **Compatibilidad del espacio vectorial:** no tocar `vision_model_fp16.onnx` ni dejar caer el anclaje `EN` debajo de `cos 0.999` (rompería la promesa de `0` re-indexación).
  - **Presupuestos locales:** el candidato `text_model_pruned_int8.onnx` debe mantener búsqueda `< 35 ms`, pico worker `< 1.2 GB` y bandeja `< 80 MB`.

- **Criterios de "terminado" medibles:**
  - `Recall@1 ES` en consultas cortas (con/sin tildes) del Golden Benchmark v2 real sube de **`90%` → `>= 96–98%`**.
  - `Recall@1 EN` permanece en **`100%`** (`cos >= 0.999` vs. encoder original).
  - Triple Puerta pasada: `cos(FP32_pruned, INT8) >= 0.995` y caída `Recall@1 <= 0.5%`.
  - `0` re-indexación requerida (mismo `space_id` `siglip2-b-p16-256-fp16-v1`).
  - Si se activó 5B: `Token Hit Rate >= 94%` y `CER <= 3.0%` en Golden Benchmark v2 real sin degradación en ningún estrato.
  - Validación local PC: búsqueda `< 35 ms`, pico worker `< 1.2 GB`, bandeja `< 80 MB`, `SHA-256` verificados, R2 y `usefovea.app` intactos.

- **Pruebas y comandos de verificación:**
  ```powershell
  # En Colab Pro L4: ejecutar 05_siglip2_es_text_distill.py (y 06_* solo si aplica 5B)
  # Descargar artefactos + reporte JSON de Checkpoints A/B/C a %LOCALAPPDATA%\memex-dev\models_candidate\
  # Local:
  cargo test --workspace
  # memex-cli Golden Benchmark v2 real + Gate 2 comparando v1.0.1 vs models_candidate
  git status  # Verificar 0 binarios pesados en el repositorio
  ```

---

## 4. Checklist Estándar de Ejecución y Cierre por Fase

Repetir este ciclo completo para cada una de las 5 fases:

- [ ] **Inicio:** Crear rama local desde `main` actualizada con el nombre exacto de este plan.
- [ ] **Mini-plan:** Presentar un plan corto de la fase (y esperar visto bueno si cambia algo del alcance).
- [ ] **Implementación:** Cambios quirúrgicos con commits pequeños (`fix:`, `feat:`, `test:`).
- [ ] **Validación Rust:** `cargo fmt --check`, `cargo clippy --workspace --all-targets` y `cargo test --workspace`. Si se tocó IPC, ejecutar `cargo test -p tauri-app export_bindings_to_disk`.
- [ ] **Validación UI:** Si se tocó `ui/`, ejecutar `pnpm check` y `pnpm build`.
- [ ] **Medición `memex-cli`:** Reportar RAM en bandeja, latencia de búsqueda híbrida, pico del worker y OCR/Gate 2 comparando contra `v1.0.1`.
- [ ] **Auditoría de reglas duras:** Verificar `0` `tauri` en crates core, `0` `ort`/PDFium en `tauri-app`, archivos originales del usuario intactos y `0` cambios publicados en `usefovea.app`/R2.
- [ ] **Documentación:** Actualizar [ROADMAP_Y_PRUEBAS.md](../ROADMAP_Y_PRUEBAS.md) con resumen de lo resuelto y métricas.
- [ ] **Galería visual en `.md` (cuando corresponda):** en fases con cambios de interfaz o estilo visual (especialmente Fases 3 y 4), generar una galería en Markdown con capturas reales mostrando las mejoras implementadas.
- [ ] **Cierre con aprobación:** Entregar informe corto (qué cambió, pruebas/resultados, qué quedó pendiente) y **esperar aprobación explícita** antes de `git merge --no-ff`, etiquetar versión (`v1.0.2`, `v1.1.0`, `v1.2.0`, `v1.3.0`, `v1.4.0`) y borrar la rama de la fase.

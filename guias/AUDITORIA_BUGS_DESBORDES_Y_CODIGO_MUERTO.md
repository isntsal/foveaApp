# Auditoría Profunda de Bugs, Desbordes y Funcionalidades Incompletas o Muertas — Fovea (`v1.0.1`)

**Rama base auditada:** `main` (`v1.0.1`, commit `0bf54b9`)  
**Alcance de inspección:** Auditoría estática línea por línea del 100% de los crates en Rust (`memex-types`, `core-db`, `core-inference`, `core-indexer`, `memex-worker`, `memex-cli`, `tauri-app`) y del frontend completo en Svelte 5 / TypeScript / PixiJS v8 (`ui/src/*`).

> [!IMPORTANT]
> Todos los hallazgos listados a continuación son **verificables directamente en el código actual** (se incluye ruta exacta, rango de líneas, mecanismo de fallo y corrección quirúrgica recomendada respetando las restricciones duras de arquitectura).

---

## Resumen Ejecutivo de Hallazgos

| Categoría | Críticos / Alta | Media | Baja / Limpieza | Total |
| :--- | :---: | :---: | :---: | :---: |
| **1. Bugs Funcionales y de Integridad de Datos** | 4 | 3 | 1 | **8** |
| **2. Desbordes (RAM, IPC, Cola VRAM, Layout UI, Rutas OS)** | 2 | 4 | 1 | **7** |
| **3. Código Muerto o Funcionalidades Desconectadas** | — | 4 | 3 | **7** |
| **Total Auditado** | **6** | **11** | **5** | **22** |

---

## 1. Bugs Funcionales, Condiciones de Carrera e Integridad de Datos

### [BUG-01] Crítico — Archivos eliminados con Fovea cerrado (o tras `need_rescan`) quedan como "fantasmas" permanentes en el índice
* **Ubicación:**
  - [`crates/core-indexer/src/watcher.rs`](../crates/core-indexer/src/watcher.rs#L89-L137) (`reconcile_directory_diff`)
  - [`crates/tauri-app/src/commands.rs`](../crates/tauri-app/src/commands.rs#L290-L337) (`attach_watcher_and_scan_root`)
* **Evidencia en código:**
  En `reconcile_directory_diff` (`watcher.rs` L99 y L111), el código declara y puebla un `HashSet`:
  ```rust
  let mut seen_rel = HashSet::with_capacity(files.len());
  // ...
  seen_rel.insert(rel_path.clone());
  ```
  **`seen_rel` jamás vuelve a leerse en toda la función.** Falta el paso diferencial que consulta en SQLite los `rel_path` activos de ese `root_id` (`WHERE root_id = ?1 AND missing_since_ms IS NULL`) y llama `db.mark_missing(root_id, &db_rel, now_ms)` sobre todo archivo que ya no esté en `seen_rel`.
  Además, al arrancar la app (`lib.rs` L306 → `attach_watcher_and_scan_root` en `commands.rs` L290–L337), se ejecuta un bucle propio sobre `collect_supported_files_in_dir(&dir)` que **tampoco marca como ausentes** los archivos borrados en disco mientras Fovea estuvo cerrado.
* **Impacto real:** Cualquier imagen, PDF o nota borrada o movida fuera de la carpeta vigilada mientras Fovea no estaba corriendo permanece **eternamente** en los resultados de búsqueda y conteos. Al hacer clic en *Abrir* o *Mostrar en carpeta*, falla sobre una ruta inexistente.
* **Corrección quirúrgica:** Añadir un método `db.list_active_rel_paths_for_root(root_id)` en `core-db`, cruzarlo contra `seen_rel` tanto en `reconcile_directory_diff` como al finalizar el escaneo inicial de `attach_watcher_and_scan_root` (solo para raíces con `enabled = true`, y verificando `!full_path.exists()` para raíces de archivos sueltos `enabled = false`), marcando `mark_missing` y purgando tras la ventana tombstone.

---

### [BUG-02] Alta — Páginas huérfanas (`"Página 9 de 4"`) al re-indexar un PDF que redujo su cantidad de páginas
* **Ubicación:** [`crates/core-db/src/store.rs`](../crates/core-db/src/store.rs#L801-L884) (`commit_indexed_units`)
* **Evidencia en código:**
  `commit_indexed_units` actualiza `assets.page_count` al nuevo total y recorre `for u in units` haciendo `UPDATE` o `INSERT` por `(asset_id, unit_index)`. Sin embargo, **nunca elimina** las filas existentes de `units` cuyo `unit_index` ya no forma parte del nuevo slice `units` (ej. un PDF de 10 páginas editado a 4 páginas deja vivas las unidades `unit_index = 4..9` en `units`, `units_fts`, `unit_embeddings` y `usearch`).
* **Impacto real:** Las páginas eliminadas siguen apareciendo en búsquedas y, al seleccionarlas en Spotlight, `SpotlightApp.svelte` renderiza `"Page 9 of 4"` / `"Página 9 de 4"`.
* **Corrección quirúrgica:** Dentro de la misma transacción `tx` de `commit_indexed_units`, seleccionar cualquier `unit` previo de `asset_id` cuyo `unit_index` no esté presente en `units`, borrar su fila en `units_fts` (`fts_delete_row`), borrar la fila en `units` (`ON DELETE CASCADE` limpia `unit_embeddings` y `board_nodes`) y marcar sus `uid` en `self.vector_store.mark_deleted(uid)`.

---

### [BUG-03] Alta — Pérdida del bitset `deleted_keys` de `usearch` al reiniciar Fovea (vectores zombis ahogan el Top-100 semántico)
* **Ubicación:**
  - [`crates/core-db/src/store.rs`](../crates/core-db/src/store.rs#L194-L246) (`hydrate_missing_vectors`)
  - [`crates/core-db/src/vector.rs`](../crates/core-db/src/vector.rs#L49-L74) (`VectorStore::open`)
* **Evidencia en código:**
  Cuando se borran activos o se quita una carpeta con `remove_root` (`store.rs` L333), `vector_store.mark_deleted(uid)` solo inserta el ID en un `RoaringTreemap` en RAM (`deleted_keys`), sin modificar `main.usearch` en disco. Al cerrar y volver a abrir Fovea, `VectorStore::open` inicializa `deleted_keys` vacío, y `hydrate_missing_vectors` solo revisa si faltan vectores de SQLite en `base_view` (`if !self.vector_store.contains_in_base(uid_u64)`), **ignorando el caso inverso**: claves presentes en `main.usearch` que ya fueron borradas de SQLite (`base_len > active_sqlite_embeddings`).
* **Impacto real:** Si el usuario indexa una carpeta grande (ej. 500 imágenes), luego la quita desde *Fuentes* y deja solo 20 imágenes propias, tras reiniciar Fovea `main.usearch` sigue conteniendo 520 vectores. En cada búsqueda semántica, `vector_store.search(qvec, 100, None)` llena casi la totalidad del `BRANCH_LIMIT = 100` con IDs borrados que luego SQLite descarta en `check_stmt`, dejando fuera del Top-100 a las 20 imágenes válidas y arruinando el *recall* hasta que se acumulen 2,000 inserciones nuevas.
* **Corrección quirúrgica:** En `hydrate_missing_vectors()`, si `base_len > active_rows.len()` (por ejemplo, si hay `> 0` huérfanos o si los huérfanos superan el `5%` de `base_len`), disparar `self.rebuild_vector_index()?` (tarda pocos milisegundos para miles de vectores desde SQLite sin usar GPU) o poblar `deleted_keys`.

---

### [BUG-04] Alta — PDFs escaneados (o diapositivas sin capa de texto) reciben 0% de OCR
* **Ubicación:**
  - [`crates/memex-worker/src/main.rs`](../crates/memex-worker/src/main.rs#L165-L213) (`WorkerRequest::IndexPdf`)
  - [`crates/core-indexer/src/pdf.rs`](../crates/core-indexer/src/pdf.rs#L31-L67) (`for_each_pdf_page`)
* **Evidencia en código:**
  En `IndexPdf`, `for_each_pdf_page` extrae únicamente la capa de texto digital con `page.text()`. Cuando un PDF es un documento escaneado, un libro fotografiado o slides exportados como imagen (`page.text.trim().is_empty()`), `needs_visual_index` es `true` y PDFium rasteriza la página, pero `memex-worker` **solo ejecuta `generate_thumbnails` y `vision.encode_image`**, guardando `extracted_text: page.text` (vacío `""`) sin invocar jamás `self.ensure_ocr()?.recognize_image(...)`.
* **Impacto real:** Incumple el flujo descrito en `guias/CASO_DE_USO_Y_PRUEBAS.md` (*"Lee el texto dentro de tus capturas y PDFs (OCR local PP-OCRv5)"*): ningún PDF escaneado puede encontrarse por sus palabras ni permite copiar texto.
* **Corrección quirúrgica:** Cuando `page.text.trim().len() < 32` en `IndexPdf`, rasterizar esa página a ancho `~1440px` (`~170 DPI`, suficiente para tipografía de `9–10pt`), ejecutar `ensure_ocr()?.recognize_image(&rgb)` para poblar `extracted_text`, y generar de ese mismo bitmap las miniaturas `640px`/`256px` y el embedding `SigLIP 2`.

---

### [BUG-05] Alta — Desincronización del pipe IPC `stdin/stdout` ante cualquier error JSON o salida estándar de librerías C++
* **Ubicación:** [`crates/core-indexer/src/worker_client.rs`](../crates/core-indexer/src/worker_client.rs#L171-L205) (`WorkerClient::send`)
* **Evidencia en código:**
  1. Si `writeln!`, `flush`, `read_line` (con error distinto de EOF `n == 0`) o `serde_json::from_str` devuelven `Err`, `self.running` **no se limpia ni se mata el subproceso**.
  2. Si `onnxruntime.dll`, `DirectML.dll` o `pdfium.dll` escriben una sola línea de aviso en `stdout` nativo (`fd 1`), `read_line` consume esa línea de texto, falla con `"invalid worker JSON"`, y deja la verdadera línea JSON de respuesta en el buffer de `stdout`. La siguiente llamada a `worker.send(...)` leerá la respuesta atrasada de la petición anterior (*off-by-one framing corruption*).
* **Corrección quirúrgica:**
  1. En `memex-worker/src/main.rs`, prefijar toda línea de protocolo con una marca inconfundible (ej. `\x1eFOVEA_JSON:` + `req_id: u64`), haciendo que `WorkerClient::send` ignore cualquier línea espuria sin ese prefijo y verifique `resp.req_id == req.req_id`.
  2. Si ocurre cualquier error de I/O o desajuste de protocolo en `send()`, llamar obligatoriamente `self.shutdown()` (`self.running = None`) para garantizar un worker limpio en la siguiente petición.

---

### [BUG-06] Media — `open_unit` en PDFs falla con cuadro de error de Windows si Microsoft Edge no está disponible, anulando el fallback
* **Ubicación:** [`crates/tauri-app/src/commands.rs`](../crates/tauri-app/src/commands.rs#L832-L849) (`open_unit`)
* **Evidencia en código:**
  ```rust
  let mut cmd = Command::new("cmd");
  cmd.args(["/C", "start", "", "msedge", &url]);
  // ...
  if cmd.spawn().is_ok() {
      return Ok(());
  }
  ```
  `cmd.spawn()` solo verifica que `cmd.exe` pudo crearse, lo cual **siempre devuelve `Ok`** en Windows aunque `msedge` no exista en el `PATH` o haya sido removido (por ejemplo en Windows 10/11 EEE/EEA donde la UE permite desinstalar Edge). El resultado es que `cmd.exe` lanza un popup de error del sistema (`"Windows no puede encontrar el archivo 'msedge'"`) y `open_unit` retorna `Ok(())` sin llegar nunca al fallback `app.opener().open_path(&detail.abs_path, None)` de la línea 846.
* **Corrección quirúrgica:** Resolver primero la ruta real de `msedge.exe` en disco (`Program Files (x86)\Microsoft\Edge\Application\msedge.exe` o registro `App Paths\msedge.exe`) e invocar `Command::new(edge_exe).arg(&url)` directamente sin `cmd.exe`; si no existe o `spawn()` falla, caer limpiamente en `app.opener().open_path(...)`.

---

### [BUG-07] Media — `reveal_unit` falla en el Explorador de Windows cuando la ruta del archivo contiene comas (`,`)
* **Ubicación:** [`crates/tauri-app/src/commands.rs`](../crates/tauri-app/src/commands.rs#L852-L865) (`reveal_unit`)
* **Evidencia en código:**
  `Command::new("explorer.exe").arg(format!("/select,{}", detail.abs_path))` pasa un argumento citado a `explorer.exe`. El parser clásico de línea de comandos de `explorer.exe` trata cualquier coma `,` dentro del nombre de archivo (ej. `Factura, Enero 2026.pdf`) como delimitador de argumentos, ignorando la ruta y abriendo la carpeta *Documentos* por defecto.
* **Corrección quirúrgica:** Usar en `#[cfg(windows)]` la API nativa de Shell `ILCreateFromPathW` + `SHOpenFolderAndSelectItems` + `ILFree` de `windows-sys` (`Win32_UI_Shell` ya está habilitado en `Cargo.toml` raíz!), que selecciona el archivo exacto por PIDL binario sin pasar por `cmd` ni parseo de strings, manteniendo `explorer.exe` solo como fallback.

---

### [BUG-08] Baja — `QueryVecCache` usa desalojo FIFO en lugar de LRU y no se limpia al cambiar modelos, más basura huérfana en `cache/thumbs`
* **Ubicación:** [`crates/tauri-app/src/state.rs`](../crates/tauri-app/src/state.rs#L30-L60, L274-L286) y [`crates/core-db/src/store.rs`](../crates/core-db/src/store.rs#L309-L336)
* **Detalle:**
  1. `QueryVecCache::get` no mueve la clave consultada al final de `order`, y `refresh_model_config()` no vacía `query_cache` si cambian los pesos en `models_dir`.
  2. `remove_root` y `purge_expired_tombstones` borran filas en SQLite pero dejan los archivos `.webp` en `%LOCALAPPDATA%\Fovea\data\cache\thumbs\{256,640}\` indefinidamente. Conviene un barrido ligero al arrancar o al quitar una fuente que elimine `.webp` cuyos `thumb_key` ya no existan en `SELECT DISTINCT thumb_key FROM units`.

---

## 2. Auditoría de Desbordes (Memoria, Cola VRAM, IPC, FFI y Layout UI)

### [OVERFLOW-01] Crítico — Desborde de RAM e IPC por ingesta sin límite de tamaño en archivos `AssetKind::Text` dentro de `tauri-app.exe`
* **Ubicación:**
  - [`crates/core-indexer/src/pipeline.rs`](../crates/core-indexer/src/pipeline.rs#L62-L68) (`execute_job`)
  - [`crates/core-indexer/src/ntfs.rs`](../crates/core-indexer/src/ntfs.rs#L20-L29) (`classify_kind`: incluye `.json`, `.sql`, `.txt`, `.js`, `.html`, `.xml`/código)
  - [`ui/src/spotlight/SpotlightApp.svelte`](../ui/src/spotlight/SpotlightApp.svelte#L1178-L1180) (`<pre class="preview-excerpt">{detail.extracted_text}</pre>`)
* **Mecanismo de desborde:**
  1. Si el usuario vigila una carpeta que contiene un dump `backup.sql` de `400 MB`, un dataset `data.json` de `250 MB` o un `server.txt` grande, `execute_job` se ejecuta **en el propio proceso `tauri-app.exe`** (no en `memex-worker.exe`) y hace `f.read_to_end(&mut bytes)` + `String::from_utf8_lossy(&bytes).into_owned()`.
  2. Inserta esos cientos de megabytes completos en `units.extracted_text` y en el índice invertido `units_fts`, inflando `memex.db` y el heap de SQLite/proceso principal muy por encima del límite de `< 80 MB`.
  3. Cuando el usuario navega con las flechas sobre ese resultado en Spotlight, `get_unit_detail` serializa el string completo de `400 MB` por IPC JSON hacia WebView2 y Svelte intenta montar un nodo DOM `<pre>` de `400 MB`, congelando toda la interfaz.
* **Corrección quirúrgica:**
  - En `pipeline.rs`, leer como máximo los primeros **`256 KB` (`262_144` bytes)** con `f.take(MAX_TEXT_INDEX_BYTES)` respetando fronteras de carácter UTF-8 (`floor_char_boundary`), y omitir archivos binarios camuflados (con bytes `NUL` en los primeros `8 KB`).
  - En `get_unit_detail` (o un parámetro `max_excerpt_chars`), limitar el extracto devuelto a la UI a `~16,384` caracteres con nota final `[… truncado en vista previa]`, mientras `copy_unit_text` puede leer el texto completo si es razonable (`<= 2 MB`).

---

### [OVERFLOW-02] Alta — Lectura íntegra de PDFs gigantes a `Vec<u8>` en heap antes de pasarlos a PDFium
* **Ubicación:** [`crates/core-indexer/src/pdf.rs`](../crates/core-indexer/src/pdf.rs#L23-L29) (`for_each_pdf_page`)
* **Mecanismo de desborde:**
  `file.read_to_end(&mut bytes)?; pdfium.load_pdf_from_byte_slice(&bytes, None)` aloja el PDF entero en memoria contigua durante todo el indexado de sus páginas. Dado que `memex-worker.exe` con `SigLIP 2 FP16` + `PP-OCRv5` ya alcanza un pico medido de **`680.4 MB`** (`gate2_report.json`), abrir un libro técnico escaneado o PDF CAD de **`600–800 MB`** eleva el proceso a **`1.28–1.48 GB`**, violando la restricción dura §2.1.2 (`< 1.2 GB` RAM pico).
* **Corrección quirúrgica:** Usar `pdfium.load_pdf_from_reader(open_shared_readonly(path)?, None)` de `pdfium-render`, que lee páginas bajo demanda vía `Read + Seek` manteniendo `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE` (*Zero-Lock-In*) y reduciendo esos `600 MB` de heap a pocos kilobytes.

---

### [OVERFLOW-03] Media — Prioridad invertida en la cola de carga de texturas del Lienzo Espacial (`TextureCache.pump` carga primero la periferia lejana)
* **Ubicación:**
  - [`ui/src/canvas/canvasEngine.ts`](../ui/src/canvas/canvasEngine.ts#L697-L700)
  - [`ui/src/canvas/textureCache.ts`](../ui/src/canvas/textureCache.ts#L119-L123, L265-L273)
* **Mecanismo exacto:**
  En `canvasEngine.ts` L699 se solicita la textura pasando como `priority` la distancia cuadrática al centro del viewport:
  ```ts
  const dx = card.x + card.w * 0.5 - vCenterX;
  const dy = card.y + card.h * 0.5 - vCenterY;
  this.textureCache.request(card.thumbKey, lod.size, dx * dx + dy * dy);
  ```
  Aquí **`priority = 0` es la tarjeta en el centro exacto de la mirada del usuario**, y **`priority = 2_000_000` es una tarjeta en el borde exterior**.
  Sin embargo, en `textureCache.ts`:
  - L121: `existing.priority = Math.max(existing.priority, priority);` (degrada la prioridad al valor más lejano).
  - L268–L271:
    ```ts
    this.queue.sort((a, b) => a.priority - b.priority);
    while (this.active.size < this.maxConcurrent && this.queue.length > 0) {
      const task = this.queue.pop()!; // ¡Saca el ÚLTIMO elemento = MAYOR distancia!
    ```
* **Impacto real:** En tableros densos en `LOD 2 (640px)`, donde el presupuesto de `128 MB` aloja `~109` texturas simultáneas (`gate4_report.json`), si hay `160` tarjetas visibles, la caché carga primero los bordes externos, luego carga el centro desalojando los bordes, generando **evicciones LRU innecesarias (*VRAM thrashing*)** y retrasando la nitidez en el centro de la pantalla.
* **Corrección quirúrgica:** Ordenar descendente `this.queue.sort((a, b) => b.priority - a.priority)` para que `.pop()` extraiga `O(1)` la **menor** distancia al centro, y usar `Math.min(existing.priority, priority)` en L121.

---

### [OVERFLOW-04] Media — Colisión y truncado severo de barras en UI (`680×460` / `800×560` y modo Español) + estimación fija en `ActiveCardOverlay`
* **Ubicación:**
  - [`ui/src/spotlight/styles.css`](../ui/src/spotlight/styles.css#L15-L106, L695-L735)
  - [`ui/src/canvas/styles.css`](../ui/src/canvas/styles.css#L9-L76, L369-L410)
  - [`ui/src/canvas/ActiveCardOverlay.svelte`](../ui/src/canvas/ActiveCardOverlay.svelte#L38-L55)
* **Detalle verificable:**
  1. **Input de Spotlight aplastado en tamaño mínimo (`680px`) + idioma `ES`:** Los 3 botones de `.header-actions` (`Añadir archivos`, `Vigilar carpeta`, `Tablero visual`) + `.brand-lockup` suman `~520px` sin encogimiento, dejando apenas `~160px` para `.search-input`.
  2. **Barra superior y pie del Canvas (`800px`):** `.canvas-bar` contiene logo + `<select>` (`min-width: 168px`) + `+ Tablero` (o formulario inline de `150px` + botón `Crear`) + `Añadir archivos` + `Traer indexados` + `[- | 100% | + | Ajustar]` + `Buscar`. Al abrir `+ Tablero` en una ventana de `800–960px`, la suma supera los `920px` y **desborda horizontalmente fuera del viewport** (`overflow: hidden` en `#app` recorta el botón `Buscar` y los controles de zoom).
  3. **`ActiveCardOverlay.svelte` (`PANEL_EST_H = 290`):** El cálculo vertical `maxTop = viewportH - PANEL_EST_H - MARGIN` asume una altura fija de `290px`, pero con título de 2 líneas + ruta de 2 líneas + extracto OCR (`120px`) + input de nota + acciones, el panel mide `~350–380px`, quedando parcialmente cortado en el borde inferior si se selecciona una tarjeta en la franja baja del lienzo. Conviene medir `bind:clientHeight` reactivo en el contenedor del overlay.

---

### [OVERFLOW-05] Media — Atlas `BitmapFont` del Lienzo Espacial omite caracteres tipográficos frecuentes y desborda ancho de tarjeta con mayúsculas
* **Ubicación:** [`ui/src/canvas/canvasEngine.ts`](../ui/src/canvas/canvasEngine.ts#L45-L48, L226-L238, L673-L680)
* **Detalle:**
  1. `BitmapFont.install` solo incluye `U+0020..U+007E`, `U+00A0..U+00FF` y `U+2026`. Guiones comunes en nombres de documentos (`–` `U+2013`, `—` `U+2014`), comillas curvas (`‘’“”`) o `€` (`U+20AC`) no existen en el atlas.
  2. El truncado calcula `maxChars = Math.floor((card.w - 16) / 7.8)`, pero `Cascadia Mono` a `13px` tiene avance real `~7.8px` solo si todos los glifos existen; además no aplica `maxWidth` ni máscara de recorte al `BitmapText`, pudiendo rozar el borde derecho con sufijos ` p.124`. Incluir el bloque de puntuación general (`U+2010..U+2027`, `U+20AC`) cuesta `< 32 KB` en el atlas y ajustar el divisor a `8.1` evita cualquier roce con el borde.

---

### [OVERFLOW-06] Media — Rutas Windows con caracteres no-ASCII (tildes/`ñ` en nombre de usuario) en FFI C++ de `usearch`
* **Ubicación:** [`crates/core-db/src/vector.rs`](../crates/core-db/src/vector.rs#L53-L58, L230-L246)
* **Detalle:** `usearch` en C++ recibe `const char*` (`idx.view(path_str)` y `idx.save(next_str)`). En Windows sin `activeCodePage = UTF-8` en el Application Manifest del `.exe`, las APIs estrechas de C/C++ (`fopen` / `CreateFileA`) interpretan `const char*` bajo la página de códigos ANSI local (`Windows-1252`), mientras Rust pasa bytes UTF-8. Si `%LOCALAPPDATA%` contiene caracteres acentuados (ej. `C:\Users\Andrés\AppData\Local\Fovea\data\main.usearch`), `CreateFileA` busca `C:\Users\AndrÃ©s\...` y falla con *Path not found*.
* **Corrección quirúrgica:** Incluir un manifiesto Win32 `<activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>` en `crates/tauri-app/build.rs` (soportado nativamente en Windows 10 1903+ y Windows 11), o convertir a ruta corta 8.3 / `SetCurrentDirectoryW` relativo al abrir/guardar `main.usearch`.

---

### [OVERFLOW-07] Baja — Límite de decodificación en imágenes gigantes corruptas o *decompression bombs*
* **Ubicación:** [`crates/memex-worker/src/main.rs`](../crates/memex-worker/src/main.rs#L45-L48) (`open_image_any_format`) y [`crates/tauri-app/src/clipboard.rs`](../crates/tauri-app/src/clipboard.rs#L112-L120)
* **Detalle:** `ImageReader::open(path)?.with_guessed_format()?.decode()` usa `Limits::default()` (`512 MB` por imagen en `image 0.25`). Si hay un panorama TIFF/PNG de `16000×16000` (`~1 GB` con copias RGB/RGBA simultáneas en `memex-worker`), conviene fijar `reader.limits(...)` explícito (`max_image_width/height = 16384`, `max_alloc = 256 * 1024 * 1024`) y abrir con reintento ante `os error 32` igual que `read_file_identity_with_retry`.

---

## 3. Funcionalidades Muertas, Incompletas o Desconectadas (`Dead / Unwired Code`)

| ID | Elemento en Código | Ubicación Exacta | Estado Actual y Recomendación |
| :- | :--- | :--- | :--- |
| **DEAD-01** | Comandos `rename_board` y `delete_board` | `crates/tauri-app/src/commands.rs` (L1068–L1104) y `ui/src/bindings.ts` (L38–L39) | **100% desconectados en UI:** El usuario puede crear tableros (`+ Tablero`), pero es imposible renombrarlos o borrarlos desde `CanvasApp.svelte`. **Acción:** Conectarlos en la barra superior del tablero. |
| **DEAD-02** | Comando `set_global_shortcut` y persistencia `settings.json` | `crates/tauri-app/src/commands.rs` (L1009–L1038), `state.rs` (L18–L28) y `bindings.ts` (L35) | **100% desconectado en UI:** La infraestructura completa para cambiar `Alt+Space` existe y persiste en disco, pero ningún botón permite invocarla. **Acción:** Exponer selector ligero al hacer clic en el hint `Alt+Space` del pie de Spotlight. |
| **DEAD-03** | Filtro por fuente `SearchFilter.root_id` | `crates/core-db/src/store.rs` (L355, L978, L1068) vs. `SpotlightApp.svelte` (L83: `root_id: null`) | **Implementado en SQLite + RRF pero fijo a `null` en UI:** Conectarlo al cajón `Fuentes (N)` activa filtrado instantáneo por carpeta con 10 líneas de Svelte. |
| **DEAD-04** | Campo `IndexingProgress.last_error` | `crates/memex-types/src/lib.rs` (L234) y `commands.rs` (L221, L256) | **Emitido pero ignorado:** Ni `SpotlightApp.svelte` ni `CanvasApp.svelte` muestran `progress.last_error` cuando un archivo falla tras reintentos. **Acción:** Mostrar aviso discreto con nombre del archivo fallido cuando `last_error` cambie. |
| **DEAD-05** | Vector `vec_f32: Vec<f32>` en `WorkerResponse::TextEmbedding` | `crates/memex-types/src/lib.rs` (L182), `memex-worker/src/main.rs` (L128), `commands.rs` (L677) | **Serialización muerta en camino crítico:** En cada consulta nueva, el worker serializa 768 `f32` en JSON (`~7 KB` de texto) además de `vec_int8`, y `tauri-app` lo ignora con `..`. **Acción:** Eliminar `vec_f32` del IPC de `WorkerResponse::TextEmbedding` (dejando `encode()` `f32` en `core-inference` para benchmarks CLI). |
| **DEAD-06** | Campos de `AppStatus` (`total_assets`, `pending_jobs`, `worker_active`, `using_pruned_text`) y funciones `extract_pdf_pages` / `add_watched_folder` | `SpotlightApp.svelte` (L352–L363), `crates/core-indexer/src/pdf.rs` (L75), `commands.rs` (L984) | `add_watched_folder` en IPC fue reemplazado por `pick_folder_and_add` / `import_paths`; `extract_pdf_pages` fue reemplazado por `for_each_pdf_page` en streaming (solo queda sin consumidores reales). **Acción:** Limpiar `extract_pdf_pages` si no lo usan tests, o documentar `add_watched_folder` como API programática interna. |
| **DEAD-07** | Inconsistencia de `SetupView.svelte` en modo demo e internacionalización parcial | `ui/src/onboarding/SetupView.svelte` (L76–L134, L196–L203) | `applyPreviewDemo()` lista `vision_model_calibrated_int8.onnx` (`94 MB`) en vez del bundle real activo `vision_model_fp16.onnx` (`186 MB`), y las cadenas `currentStage` (`"Fetching manifest"`, `"Downloading"`, `"Verifying SHA-256"`) y `f.role` quedan en inglés aunque el usuario pulse `ES`. |

---

## 4. Orden Recomendado de Remediación (Rama `fix/core-audit-v1.0.2`)

1. **Integridad de índice y memoria primero (`core-db` + `core-indexer` + `memex-worker`):**
   - Cerrar **[BUG-01]** (`seen_rel` diferencial), **[BUG-02]** (poda de páginas sobrantes en PDFs editados), **[BUG-03]** (sincronización de huérfanos en `main.usearch` al abrir), **[OVERFLOW-01]** (cota `256 KB` en `AssetKind::Text` + extracto acotado en `get_unit_detail`) y **[OVERFLOW-02]** (`load_pdf_from_reader` en streaming).
2. **Robustez de procesos e integración Windows (`worker_client` + `tauri-app`):**
   - Cerrar **[BUG-05]** (`req_id` + prefijo de frame + `shutdown()` ante error de protocolo), **[BUG-06]** (detección real de `msedge.exe`), **[BUG-07]** (`SHOpenFolderAndSelectItems` para comas en rutas), **[OVERFLOW-06]** (manifest UTF-8 en `build.rs`) y eliminar `vec_f32` redundante (**[DEAD-05]**).
3. **Corrección del motor espacial y layout UI (`ui/`):**
   - Invertir el orden de `TextureCache.pump()` (**[OVERFLOW-03]**), ampliar glifos `BitmapFont` (**[OVERFLOW-05]**), medir altura dinámica en `ActiveCardOverlay` + ajustar flex-wrap/anchos en `680px`/`800px` (**[OVERFLOW-04]**), y conectar **[DEAD-01]**, **[DEAD-02]**, **[DEAD-03]**, **[DEAD-04]** y **[DEAD-07]**.

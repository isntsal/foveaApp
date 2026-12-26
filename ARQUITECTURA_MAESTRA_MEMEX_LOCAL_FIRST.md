# Arquitectura Maestra Definitiva: Memex Multimodal Local-First
**Protocolo Aplicado:** `/plan-profundo` (Diseño Minimalista de Superficie Mínima de Error)  
**Target Primario:** Windows 11 (`x86_64-pc-windows-msvc`) — Baseline validado: `Intel Core Ultra 7 155H` + `Intel Arc` + `16 GB` RAM unificada  
**Identidad Comercial Oficial:** **Fovea** (`usefovea.app` · CDN de modelos `models.usefovea.app` · Tauri identifier `app.usefovea.desktop`). Los nombres internos de crates (`memex-*`) y la ruta local de desarrollo (`%LOCALAPPDATA%\memex-dev\`) se mantienen intactos por estabilidad.

---

## 1. Necesidad del Usuario, Contexto Auditado y Dominios del Sistema

* **Para quién es y qué resuelve:** Profesionales técnicos y creativos (desarrolladores, investigadores, arquitectos de software, diseñadores) que necesitan encontrar en **menos de 30 milisegundos** cualquier captura de pantalla, diagrama, página de PDF o nota técnica guardada en sus carpetas locales —buscando por concepto visual, texto dentro de imágenes o similitud— y agrupar hallazgos en una mesa visual, **100% offline, sin mover ni secuestrar sus archivos y sin pagar suscripciones en la nube**.
* **Idioma y Distribución Objetivo:** Interfaz de usuario en **inglés desde el Día 1** (mercado global *Indie Prosumer* de licencia perpetua), con recuperación semántica y OCR **bilingües (`EN`/`ES`)**; dominios gratuitos por 1 año disponibles en GitHub Student Pack (`Name.com` `.app`/`.dev`).
* **Entorno Host Auditado:** Windows 11 Home Single Language (`10.0.26300`), `Intel Core Ultra 7 155H` (16C/22T), `Intel Arc Graphics` (`32.0.101.8801`), NPU `Intel AI Boost`, `15.68 GB` RAM unificada (`~5.4 GB` libres típicos en escritorio), `766.8 GB` SSD libres. Ya instalados: `Git 2.52.0`, `Node.js v24.12.0`, `npm 11.6.2`, `Python 3.14.2`. Pendientes para Fase 0: `rustup`/`cargo` (`x86_64-pc-windows-msvc`), `Visual Studio 2022 C++ Build Tools` (MSVC + Win11 SDK) y `pnpm`.
* **Los 4 Dominios que toca el sistema:**
  1. **Ingeniería de Sistemas y Concurrencia Nativa (Rust / Windows NTFS):** Vigilancia de archivos resiliente, colas de trabajo no bloqueantes y control estricto de memoria física compartida.
  2. **Extracción de Señal e Inferencia Multimodal Local (`ort` / `PDFium`):** Embeddings visión-texto bilingües (`EN`/`ES`), OCR de código/interfaces y rasterizado rápido de páginas/diagramas vectoriales en PDF.
  3. **Estructuras de Datos y Recuperación de Información (`SQLite` + `usearch`):** Persistencia transaccional ACID combinada con búsqueda híbrida léxica (`BM25`) + vectorial (`HNSW`) fusionada sin latencia perceptible.
  4. **Interfaz Ultraligera y Gráficos GPU (`Tauri v2` / `Svelte 5` / `PixiJS v8`):** Barra rápida tipo Spotlight y lienzo infinito a `60 FPS` con presupuesto acotado de texturas en GPU.

---

## 2. Restricciones y Prohibiciones Duras (`Hard Constraints`)

> [!IMPORTANT]
> Estas reglas son **límites y prohibiciones innegociables** para el agente principal y cualquier subagente. Ningún PR o módulo es válido si viola una sola de ellas.

### 2.1. Memoria y Ciclo de Vida de Procesos
1. **Presupuesto en reposo (`< 80 MB` RAM total):** Cuando la app descansa en la bandeja del sistema esperando el atajo global, la suma de procesos residentes jamás debe superar `80 MB` de RAM privada (meta operativa: `40–65 MB`).
2. **Presupuesto pico en indexación (`< 1.2 GB` RAM compartida):** Prohibido instanciar o ejecutar múltiples sesiones pesadas en paralelo sin cota; la cola de ingesta procesa con canal acotado (`capacidad <= 4`).
3. **Descarga obligatoria por inactividad (`60s Idle TTL`):** El encoder visual (`SigLIP 2 Vision`), los modelos OCR (`PP-OCRv5`) y la librería `pdfium.dll` (`FreeLibrary`) **deben destruirse de memoria tras 60 segundos sin trabajos en cola**.
4. **Prohibido cargar modelos desde buffers en memoria (`commit_from_memory`):** Todo `.onnx` se carga exclusivamente con `.commit_from_file(path)` y con `CPU memory arena` desactivada para evitar duplicación y retención de páginas en el heap.
5. **Hibernación gráfica en bandeja:** Al cerrar la ventana principal hacia la bandeja del sistema, es obligatorio destruir la instancia WebGL2 (`PixiJS app.destroy(true, { children: true, texture: true, textureSource: true })`) o cerrar la ventana principal de WebView2 para liberar los buffers GPU de Chromium.

### 2.2. Inferencia, Licencias y Distribución
6. **Prohibición absoluta de licencias contaminantes o no comerciales:** Solo se admiten componentes bajo `Apache-2.0`, `MIT`, `BSD-3-Clause` o `Zlib`. Quedan **estrictamente prohibidos** `CC-BY-NC` (`Jina CLIP v2`), `apple-amlr` (`MobileCLIP`), `AGPL` (`MuPDF`) y `GPL` (`Poppler`).
7. **Flags obligatorios de `DirectML` en `ort` v2:** Toda sesión `DirectML` debe inicializarse con `.with_memory_pattern(false)` y `.with_parallel_execution(false)`, y **nunca** invocar `.error_on_failure()`, garantizando caída silenciosa a `CPU (AVX2)`.
8. **Prohibido empaquetar `OpenVINO` o pesos `.onnx` dentro del `.exe`:** El instalador base solo incluye el binario Rust/Tauri, `onnxruntime.dll`, `DirectML.dll` y `pdfium.dll` (no-V8). Los pesos `.onnx` fabricados en Colab Pro se descargan en el primer arranque desde Cloudflare R2 verificados por `SHA-256`.
9. **Frontera exacta de Google Colab Pro (Uso Asiduo en Desarrollo / Cero Dependencia en Cliente Final):**
   * **Prohibido en runtime del usuario final:** La app instalada en la PC del cliente jamás llama a Colab ni requiere que Colab esté encendido para funcionar.
   * **Uso intensivo alentado en Ingeniería e I+D (*Fundición GPU*):** Durante el desarrollo, el autor puede encender sesiones de GPU (`L4` / `A100`) en **Colab Pro** de manera constante y asidua (manualmente o vía `colab-mcp` + sincronización con `gdrive`) para ejecutar fine-tuning contrastivo de dominio, calibración estática `INT8` de alta precisión, fusión/poda de grafos ONNX y generación masiva de bancos de prueba de `50k–100k` vectores.

### 2.3. Archivos del Usuario, Base de Datos y WebView2
10. **Inmutabilidad de archivos del usuario (*Zero-Lock-In*):** Prohibido escribir metadatos, mover, renombrar o bloquear archivos dentro de las carpetas vigiladas del usuario. Los archivos se abren siempre con permisos compartidos `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`.
11. **Única fuente de verdad ACID (`SQLite WAL`):** El archivo `.usearch` y la carpeta de miniaturas `WebP` son **cachés derivadas desechables**. Si se borran, el sistema debe poder reconstruir `.usearch` en segundos desde los BLOBs vectoriales de SQLite sin recalcular inferencia GPU.
12. **Prohibido inyectar imágenes originales del usuario en el WebView:** Ni el DOM ni WebGL2 pueden leer archivos crudos de 5–30 MB. Toda visualización de listas y tarjetas del lienzo consume exclusivamente miniaturas `WebP` (`256px` o `640px`) servidas por el protocolo asíncrono `thumb://` (`http://thumb.localhost/...`) con `Access-Control-Allow-Origin: *` y máximo `16` descargas concurrentes.
13. **Aislamiento de crates `core-*`:** Los crates `memex-types`, `core-db`, `core-inference` y `core-indexer` **no pueden depender de `tauri`**, permitiendo testear y medir rendimiento desde CLI puro en segundos.

---

## 3. Contratos de Entrada y Prevención de Artefactos

Para evitar puntos ciegos silenciosos al conectar APIs y modelos fuera de su contrato nativo, el código debe respetar estos 5 invariantes:

| Subsistema / Entrada | Contrato Real de la Señal | Artefacto si se Viola | Regla Exacta de Implementación |
| :--- | :--- | :--- | :--- |
| **`SigLIP 2 Base 256×256`** | Espera tensores RGB `[1, 3, 256, 256]` normalizados a `[-1, 1]` (`mean=0.5, std=0.5`) y devuelve floats `768d` **sin normalizar**. | Usar media ImageNet arruina el recall; deformar capturas ultrawide `21:9` a cuadrado aplasta diagramas; guardar sin normalizar rompe similitud coseno. | Redimensionar preservando relación de aspecto con *letterbox* gris neutro para relaciones extremas (`> 2.2:1`), normalizar `[-1, 1]`, aplicar **normalización L2** al vector `768d` y cuantizar a `int8[768]` (`round(v * 127)`). |
| **Límite espacial `256px` vs. Texto fino** | `16×16` parches capturan semántica visual, color y estructura, pero **no** leen identificadores de `10pt`. | Confiar solo en embeddings visuales falla al buscar un código de error exacto o nombre de función en una captura. | Pipeline dual obligatorio en imágenes: `SigLIP 2` indexa concepto visual + `PP-OCRv5` inyecta texto exacto en `SQLite FTS5`; ambos convergen en `RRF`. |
| **Eventos NTFS (`ReadDirectoryChangesW`)** | Dispara `Create`/`Modify` antes de que la app externa cierre el archivo, y los editores guardan mediante `tmp -> delete -> rename`. | Errores `os error 32` abortan la ingesta; un guardado en VS Code/Obsidian borraría las tarjetas del usuario en el Lienzo Espacial. | Debounce `500 ms` + backoff (`250/750/2000 ms`) ante `os error 32` + ventana *tombstone* de `4 s` reconciliando primero por `(volume_serial, file_id_128)` y segundo por `(size_bytes, blake3_hash)` + barrido diferencial si `event.need_rescan()`. |
| **Páginas y Diagramas en `PDFium`** | `> 70%` de figuras técnicas en PDFs son vectores (`PdfPageObject::Path`), no JPEGs incrustados; origen PDF es abajo-izquierda en puntos (`1/72"`). | Extraer solo objetos `/Image` deja invisibles casi todos los diagramas de arquitectura y gráficas Matplotlib/TikZ. | Indexar PDFs **por página como unidad multimodal**: extraer texto UTF-8 de la página a `FTS5` y rasterizar la vista de página completa a `640px` de ancho (`WebP` + `SigLIP 2`) cuando la página contenga trazados vectoriales, imágenes o baja densidad textual. |
| **`usearch::Index::view` en Windows** | `MapViewOfFile` es estrictamente de solo lectura y mantiene un bloqueo de archivo a nivel kernel en NTFS. | Llamar `.add()` sobre `view()` falla; intentar sobrescribir `main.usearch` sin soltar la vista lanza `Access Denied`. | Arquitectura **Base Inmutable (`mmap`) + Delta en RAM (`<= 2,000` ítems) + Bitset de Borrados**; al compactar en reposo, construir `main.usearch.next`, soltar brevemente el `RwLock` cerrando el `mmap`, hacer `fs::rename` atómico y reabrir `view()`. |

---

## 4. Superficie Mínima de Error: Omisiones Intencionales

Para mantener el código limpio, auditable y libre de estados contradictorios, **dejamos intencionalmente fuera**:

1. **Cero paneles de hiperparámetros técnicos expuestos al usuario:** No existirán sliders para ajustar pesos de `RRF`, `efSearch` de HNSW, umbrales de confianza OCR ni selectores manuales de GPU/CPU. El sistema usa un único perfil calibrado (`RRF k = 60`, `DirectML -> CPU fallback`).
2. **Cero LLMs generativos, resúmenes automáticos ni chat RAG:** No hay prompts en runtime, ni alucinaciones, ni esperas de generación de texto. La respuesta a una consulta es una lista determinista e instantánea (`< 15 ms`) de activos reales del usuario.
3. **Cero motor JavaScript V8 dentro de PDFium:** Se usa exclusivamente `pdfium-win-x64` estándar (sin V8/XFA), eliminando `~20 MB` de peso y una superficie entera de vulnerabilidades de seguridad.
4. **Cero duplicación de nodos DOM en el Lienzo Espacial:** No se renderizan cientos de `<div>` con CSS `transform`. Todas las tarjetas se dibujan en un único batch WebGL2 (`PixiJS v8`), montando **máximo 1 nodo HTML superpuesto** exclusivamente sobre la tarjeta activa seleccionada para permitir copiar texto OCR o saltar a la página del PDF.
5. **Cero sistema de plugins, temas complejos o cuentas en la nube en v1.0:** Una sola estética sobria de alta precisión con modo oscuro/claro nativo, un solo formato de base de datos local y cero telemetría invasiva.

---

## 5. Selección de Herramientas y Arquitectura del Sistema

### 5.1. Mapa de Componentes y Flujo de Datos

```mermaid
flowchart TB
    subgraph OS["Sistema de Archivos Windows NTFS (Solo Lectura / Zero-Lock-In)"]
        FS["Carpetas Vigiladas del Usuario\n(PNG, JPG, WEBP, PDF, MD, TXT, Código)"]
    end

    subgraph CoreRust["Backend Nativo Rust (Cargo Workspace)"]
        W["core-indexer: notify-debouncer-full\n+ Reconciliador NTFS FileID / BLAKE3"]
        Q["Cola Persistente Acotada (SQLite jobs)"]
        INF["core-inference (Lazy Load + 60s Idle Unload)\n• Texto: SigLIP2 INT8 Podado (CPU AVX2 ~6ms)\n• Visión: SigLIP2 256px + PP-OCRv5 (DirectML GPU)\n• PDF: pdfium-render dinámico (FreeLibrary en idle)"]
        DB["core-db\n• SQLite WAL (Verdad ACID + FTS5 BM25)\n• usearch HNSW (Index::view mmap + Delta <2k)\n• Fusión Híbrida RRF (<15ms)"]
        CACHE["Caché Local AppData\nMiniaturas WebP 256px / 640px"]
    end

    subgraph UI["Tauri v2 + WebView2 (Svelte 5 + PixiJS v8)"]
        PROTO["Protocolo Asíncrono thumb://\n(CORS + Immutable Cache)"]
        SPOT["Barra Spotlight Global\n(Atajo OS -> Búsqueda <15ms)"]
        CANVAS["Lienzo Espacial WebGL2 (PixiJS v8)\nR-Tree rbush + 3-Tier LOD + LRU 128MB VRAM"]
    end

    FS --> W --> Q --> INF
    INF --> DB
    INF --> CACHE --> PROTO
    SPOT <-->|"IPC Tipado (tauri-specta v2)"| DB
    PROTO --> SPOT
    PROTO --> CANVAS
    CANVAS <-->|"Coordenadas / Tableros"| DB
```

### 5.2. Estructura Exacta del Monorepo, Fundición Colab Pro y Mapa de Skills por Módulo

```text
memex/
├── Cargo.toml                        # Cargo Workspace raíz
├── package.json                      # Frontend Svelte 5 + Vite + PixiJS v8
├── scripts/
│   └── colab/                        # FUNDICIÓN GPU DE DESARROLLO (Uso asiduo en Colab Pro L4/A100)
│       ├── 01_prune_and_fuse_onnx.py # Poda sin pérdida 256k->~50k EN/ES/Code + fusión de nodos ONNX para DirectML/AVX2
│       ├── 02_domain_calibration.py  # Calibración estática INT8/mixta sobre corpus de capturas oscuras, código y PDFs
│       ├── 03_domain_lora_tune.py    # Fine-tuning contrastivo ligero (UI, diagramas técnicos, código EN/ES) -> export ONNX
│       └── 04_stress_corpus_gen.py   # Generación rápida en GPU de 50k–100k vectores reales para pruebas de estrés locales
├── crates/
│   ├── memex-types/                  # DTOs compartidos + derives specta::Type (0 deps pesadas)
│   ├── core-db/                      # rusqlite (bundled, fts5, WAL) + usearch mmap/delta + RRF
│   ├── core-inference/               # ort v2 (DirectML/CPU), oar-ocr (PP-OCRv5), gestor TTL 60s y descarga R2
│   ├── core-indexer/                 # notify-debouncer-full, FileID/BLAKE3, pdfium-render, generador WebP
│   ├── memex-cli/                    # Arnés CLI sin interfaz para Golden Benchmark (RAM, ms/archivo, Recall@10)
│   └── tauri-app/                    # Binario Tauri v2, bandeja sistema, hotkey global, protocolo async thumb://
└── ui/
    └── src/
        ├── bindings.ts               # Autogenerado por tauri-specta v2 (prohibido editar a mano)
        ├── spotlight/                # Ventana/vista ultraligera de búsqueda instantánea y previsualización
        └── canvas/                   # Motor PixiJS v8 + índice rbush + LRU VRAM 128MB + 1 overlay DOM activo
```

### 5.2.1. Protocolo de Gobernanza Autónoma de Skills para el Agente Ejecutor

> [!TIP]
> **Autorización y Criterio de Decisión Autónoma sobre Skills del Entorno:**
> El entorno local dispone de skills especializadas (incluyendo skills configuradas como manuales). **El autor autoriza expresamente al agente ejecutor a evaluar por sí mismo en cada sesión si resulta ventajoso y eficiente leer el `SKILL.md` correspondiente al módulo actual o continuar directamente sin cargarlo** cuando la decisión ya esté completamente cerrada en esta Arquitectura Maestra o la tarea sea acotada, evitando inflar innecesariamente la ventana de contexto.
>
> **Mapa de referencia por área de trabajo (rutas exactas del entorno):**
> * **Sistemas en Rust, Concurrencia y Refactorización (`crates/*`):** Evaluar `karpathy-guidelines` (`%USERPROFILE%\.gemini\config\skills\karpathy-guidelines\SKILL.md`) para forzar cambios quirúrgicos, código mínimo sin sobre-abstracción de *traits* y ciclos `paso -> verificación`.
> * **Fundición ML en Colab Pro y Sincronización de Modelos (`scripts/colab/*` ↔ PC local):** Evaluar `gdrive` (`%USERPROFILE%\.gemini\config\plugins\gdrive\skills\gdrive\SKILL.md`) junto con `colab-mcp` para subir datasets de calibración/entrenamiento y descargar pesos `.onnx` y corpus de `50k–100k` vectores desde Google Drive.
> * **Diseño de Interfaces y Experiencia Visual (`ui/spotlight`, `ui/canvas` y futura Landing Web):** Evaluar `frontend-design` (`%USERPROFILE%\.gemini\config\skills\frontend-design\SKILL.md`) para jerarquía tipográfica estricta, tokens de contraste WCAG AA y apertura inmediata al espacio de trabajo sin adornos superfluos; evaluar `generative_ui` (`%USERPROFILE%\.gemini\antigravity\builtin\skills\generative_ui\SKILL.md`) solo si es útil mostrar al usuario comparativas visuales interactivas de benchmarks en el chat.
> * **Modularización del Equipo de Agentes, Reglas y Ejecución Paralela:** Evaluar `disenador-de-agentes` (`%USERPROFILE%\.gemini\config\skills\disenador-de-agentes\SKILL.md`) y `agy-customizations` (`%USERPROFILE%\.gemini\antigravity\builtin\skills\agy-customizations\SKILL.md`) si el repositorio crece y conviene fijar reglas en `.agents/rules/` o subagentes dedicados en `.agents/agents/`; evaluar `run-workflow` (`%USERPROFILE%\.gemini\antigravity\builtin\skills\run-workflow\SKILL.md`) para auditorías o baterías de pruebas en abanico sobre múltiples crates.
> * **Re-planificación o Investigación de Bloqueos Nuevos:** `plan-profundo` y `deep-research` **ya fueron ejecutadas** para producir esta Arquitectura Maestra; **no volver a cargarlas** salvo que durante una Puerta de Revisión aparezca un bloqueo empírico imprevisto de hardware/drivers que exija abrir investigación nueva.
> * **Excluidas en Desarrollo Core:** Omitir `cinematica-lowpoly`, `nano-banana-parallax`, `theme`, `swarm_*` y la suite `canva-*` *(reservar `canva-*` exclusivamente para activos gráficos de marketing y lanzamiento comercial post-MVP)*.

### 5.3. Esquema Canónico de Datos (`SQLite WAL`)

Un único esquema relacional normalizado, sin campos redundantes:

```sql
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA foreign_keys = ON;

CREATE TABLE watched_roots (
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    enabled INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE assets (
    id INTEGER PRIMARY KEY,
    root_id INTEGER NOT NULL REFERENCES watched_roots(id) ON DELETE CASCADE,
    rel_path TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('image', 'pdf', 'text')),
    volume_serial INTEGER NOT NULL,
    file_id_128 BLOB NOT NULL,          -- 16 bytes NTFS FILE_ID_128 para detectar renombrados en O(1)
    size_bytes INTEGER NOT NULL,
    mtime_ns INTEGER NOT NULL,
    blake3_hash BLOB NOT NULL,          -- 32 bytes identidad de contenido y clave de caché WebP
    width INTEGER,
    height INTEGER,
    page_count INTEGER,
    dominant_rgb INTEGER,               -- Entero 24-bit para LOD lejano (zoom < 0.25) con 0 MB de texturas
    missing_since_ms INTEGER,           -- Ventana tombstone de 4s antes de purgar
    UNIQUE(root_id, rel_path)
);

-- Unidad buscable: archivo completo (imagen/nota) o página específica de un PDF (unit_index = nº página)
CREATE TABLE units (
    id INTEGER PRIMARY KEY,
    asset_id INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
    unit_index INTEGER NOT NULL DEFAULT 0,
    extracted_text TEXT NOT NULL DEFAULT '',
    thumb_key TEXT,                     -- Hash de la miniatura WebP 256/640 asociada
    UNIQUE(asset_id, unit_index)
);

CREATE VIRTUAL TABLE units_fts USING fts5(
    extracted_text,
    rel_path_tokens,
    content='',
    tokenize='unicode61 remove_diacritics 2'
);

-- Verdad canónica vectorial (permite reconstruir usearch sin GPU y migrar modelos limpiamente)
CREATE TABLE unit_embeddings (
    unit_id INTEGER PRIMARY KEY REFERENCES units(id) ON DELETE CASCADE,
    space_id TEXT NOT NULL,             -- Ej. 'siglip2-b-p16-256-int8-v1'
    vec_int8 BLOB NOT NULL              -- 768 bytes exactos (L2-normalizado escalado a i8)
);

-- Mesa de trabajo espacial (referencia assets/units sin mover ni duplicar archivos)
CREATE TABLE boards (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    updated_ms INTEGER NOT NULL
);

CREATE TABLE board_nodes (
    id INTEGER PRIMARY KEY,
    board_id INTEGER NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
    unit_id INTEGER NOT NULL REFERENCES units(id) ON DELETE CASCADE,
    x REAL NOT NULL,
    y REAL NOT NULL,
    w REAL NOT NULL,
    h REAL NOT NULL,
    note TEXT
);

CREATE TABLE ingest_jobs (
    asset_id INTEGER PRIMARY KEY REFERENCES assets(id) ON DELETE CASCADE,
    priority INTEGER NOT NULL DEFAULT 0,
    attempts INTEGER NOT NULL DEFAULT 0,
    next_retry_ms INTEGER NOT NULL DEFAULT 0,
    last_error TEXT
);
```

### 5.4. Ecuación Única de Búsqueda Híbrida (`< 15 ms`)
Ante una consulta `q`:
1. **Rama Léxica (`~1 ms`):** `units_fts` devuelve el top `100` ordenado por `bm25(units_fts)` → rango $r_{\text{lex}}(u)$.
2. **Rama Semántica (`~6–10 ms`):** `SigLIP 2 Text INT8` (o `Vision` si `q` es una imagen pegada) genera el vector `768d` normalizado L2 → consulta `usearch` (`base_view` + `delta` filtrando `missing_since_ms IS NULL` y filtros opcionales de carpeta/tipo) devolviendo top `100` → rango $r_{\text{vec}}(u)$.
3. **Fusión RRF sin parámetros mágicos:**
   $$\operatorname{Score}(u) = \frac{1}{60 + r_{\text{vec}}(u)} + \frac{1}{60 + r_{\text{lex}}(u)}$$

---

## 6. Plan de Ejecución Minimalista y Puertas de Revisión (`Review Gates`)

> [!NOTE]
> El agente ejecutor (`Orchestrator` + `/karpathy-guidelines`) debe detenerse brevemente en cada **Puerta de Revisión (`Gate`)** reportando las métricas verificadas antes de pasar a la siguiente fase.

### Fase 0: Toolchain Nativo, Fundición Inicial en Colab Pro y *Golden Benchmark* (`memex-cli`)
* **Skills sugeridas a evaluar por el agente:** `karpathy-guidelines` (para mantener `core-inference` y `memex-cli` minimalistas), `gdrive` + `colab-mcp` (para sincronizar modelos podados/calibrados desde Colab Pro) y opcionalmente `agy-customizations` (para fijar reglas base de `cargo clippy`/RAM en `.agents/rules/`). *Omitir `deep-research` salvo incompatibilidad imprevista del driver Intel Arc.*
* **Trabajo esencial:**
  1. Instalar y verificar `rustup` (`stable-x86_64-pc-windows-msvc`), Visual Studio 2022 C++ Build Tools (MSVC + Windows 11 SDK) y `pnpm` (`corepack enable`).
  2. Crear el Cargo Workspace con `memex-types`, `core-inference` (`ort` v2 `DirectML`+`CPU`, `oar-ocr` `PP-OCRv5`) y `memex-cli`, apoyándose en **Colab Pro** para preparar `01_prune_and_fuse_onnx.py` (poda sin pérdida `EN+ES+Código` y fusión de operadores ONNX) o partiendo en paralelo con `onnx-community/siglip2-base-patch16-256-ONNX`.
  3. Ejecutar benchmark sobre un directorio local de ~100 activos mixtos reales (capturas oscuras con código, diagramas, PDFs técnicos en inglés y consultas en español/inglés).
* **🛑 Puerta de Revisión 1 (Decisión Empírica de Memoria y Precisión):**
  * Medir RAM privada del proceso antes de cargar modelos, en pico de indexación y **5 segundos después de `drop(session)` + `HeapCompact`**.
  * *Regla de decisión cerrada:* Si el driver `Intel Arc` retiene `<= 20 MB` tras `drop`, mantener inferencia *in-process*; si retiene `> 25 MB`, encapsular `core-inference` como subproceso worker desechable (`memex-worker.exe`) que sale tras `60s` en reposo. Fijar `INT8` calibrado vs `FP16` de `vision_model` según latencia/recall medidos.

### Fase 1: Motor de Persistencia Híbrida, Corpus de Estrés en Colab e Indexador NTFS (`core-db` + `core-indexer`)
* **Skills sugeridas a evaluar por el agente:** `karpathy-guidelines` (invariantes transaccionales ACID y manejo limpio de errores NTFS), `gdrive` + `colab-mcp` (para generar en minutos en GPU L4 un banco sintético/real de `50,000–100,000` vectores `int8[768]` con `04_stress_corpus_gen.py` y validar latencias a escala real sin esperar horas de ingesta en laptop), y `run-workflow` si se requiere auditar casos borde en paralelo.
* **Trabajo esencial:**
  1. Implementar `core-db` (`SQLite WAL`, `FTS5`, `usearch` `mmap` + `delta` + compactación atómica, consulta híbrida `RRF`).
  2. Implementar `core-indexer` (`notify-debouncer-full`, reconciliación `(volume_serial, file_id_128)` / `BLAKE3` con ventana tombstone de `4s`, `pdfium-render` dinámico con descarga `FreeLibrary` en idle y caché de miniaturas `WebP` `256px`/`640px`).
* **🛑 Puerta de Revisión 2:**
  * Tests automatizados pasando al 100%: renombrar y mover archivos conserva `unit_id` sin re-ejecutar GPU; matar el proceso a mitad de ingesta deja `SQLite` íntegro; consulta híbrida CLI sobre el corpus de `100,000` vectores generados en Colab responde en **`< 15 ms`** y tras `60s` en reposo el proceso CLI baja a **`< 25 MB` de RAM**.

### Fase 2: Shell Tauri v2, Protocolo `thumb://` y Barra Spotlight (`tauri-app` + `ui/spotlight`)
* **Skills sugeridas a evaluar por el agente:** `frontend-design` (altamente recomendada al diseñar el sistema visual, tipografía tabular y contraste de `ui/spotlight`), `karpathy-guidelines` (en la frontera IPC `tauri-specta` y bandeja del sistema) y `disenador-de-agentes` (solo si en este punto resulta eficiente separar un subagente de UI frente al de Rust Core).
* **Trabajo esencial:**
  1. Levantar `tauri-app` con `tauri-specta` v2, icono en bandeja del sistema, atajo global (`Alt+Space` configurable) y protocolo asíncrono `thumb://` con cabeceras `Cache-Control: immutable` y `Access-Control-Allow-Origin: *`.
  2. Construir la vista **Spotlight** en `Svelte 5` (apertura directa al input y rejilla densa sin banners superfluos, navegación total por teclado, salto a página exacta del PDF, copia rápida al portapapeles y búsqueda por imagen pegada `Ctrl+V`).
* **🛑 Puerta de Revisión 3:**
  * Verificar visualmente y medir con Administrador de Tareas / contadores de proceso en Windows 11: consumo total en bandeja **`< 65–80 MB`**, cero errores CORS/CSP en consola WebView2 y fluidez instantánea al escribir.

### Fase 3: Lienzo Espacial Virtualizado a `60 FPS` (`ui/canvas`)
* **Skills sugeridas a evaluar por el agente:** `frontend-design` (consistencia visual entre Spotlight, barra de herramientas mínima del lienzo y overlay de tarjeta activa) y `karpathy-guidelines` (disciplina estricta de liberación `texture.source.unload()` en la caché LRU de VRAM).
* **Trabajo esencial:**
  1. Integrar `PixiJS v8` (WebGL2) con índice espacial `rbush`, los 3 niveles de LOD semántico (`color dominante` / `256px` / `640px`), decodificación `createImageBitmap`, caché LRU estricta de **`128 MB` de VRAM** (`texture.source.unload()`) y `1` único overlay HTML para la tarjeta seleccionada.
  2. Verificar que cerrar la ventana del lienzo a la bandeja destruye el contexto WebGL2 liberando toda la memoria gráfica compartida.
* **🛑 Puerta de Revisión 4:**
  * Prueba de estrés con un tablero de **`1,000` tarjetas**: paneo y zoom sostenidos a `60 FPS`, VRAM de texturas clavada `<= 128 MB`, y caída limpia a `< 65 MB` totales al minimizar a bandeja.

### Fase 4: Especialización de Modelos en Colab Pro (Calibración + Fine-Tuning de Dominio), R2 e Instalador Comercial
* **Skills sugeridas a evaluar por el agente:** `gdrive` + `colab-mcp` (transferencia y validación de artefactos entrenados/calibrados en GPU), `generative_ui` (opcional para visualizar curvas comparativas de *Recall@10* antes/después del ajuste en Colab), `frontend-design` (para la pantalla de bienvenida/descarga inicial y la Landing Page comercial en Cloudflare Pages).
* **Trabajo esencial:**
  1. Explotar a fondo **Colab Pro (`L4` / `A100`)** para producir un foso técnico propio superior a los pesos genéricos públicos:
     * Ejecutar `02_domain_calibration.py` (calibración estática `INT8` / precisión mixta sobre miles de capturas reales de código oscuro, UIs, diagramas técnicos y figuras de PDFs).
     * Ejecutar `03_domain_lora_tune.py` (fine-tuning contrastivo ligero bilingüe `EN`/`ES` sobre pares sintéticos/reales de interfaces, diagramas de arquitectura y tablas técnicas, fusionando los pesos de vuelta al grafo ONNX sin aumentar un solo megabyte el tamaño final `~209 MB` ni la latencia en el cliente).
     * Firmar el manifiesto `models.json` con hashes `SHA-256` y publicar el paquete (`~221 MB` incluyendo `PP-OCRv5`) en **Cloudflare R2**.
  2. Implementar pantalla limpia de primer arranque con descarga reanudable, verificación `SHA-256` y empaquetado final NSIS/MSI de Windows (`~20–25 MB`).
* **🛑 Puerta de Revisión 5 (Release Candidate v1.0):**
  * Instalación limpia desde cero en Windows 11 verificando flujo completo: descarga de modelos propios → vinculación de carpeta real → indexación cortés en segundo plano → búsqueda bilingüe `< 15 ms` con recall superior al baseline público → organización en lienzo → reposo en bandeja `< 80 MB`.

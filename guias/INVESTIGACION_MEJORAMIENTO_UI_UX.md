# Investigación y Diagnóstico de Mejoramiento UI/UX y Versatilidad Funcional — Fovea (`v1.0.1` → `v1.1`)

**Rama base auditada:** `main` (`v1.0.1`, commit `0bf54b9`)  
**Restricciones duras preservadas:** `< 80 MB` RAM en bandeja (actual: `7.35–7.57 MB` privada / `31.9 MB` working set), búsqueda híbrida `< 35 ms` (actual: `4.35–12.02 ms` en `100k` vectores), `<= 128 MB` VRAM en Lienzo Espacial a `60 FPS`, máximo `1` nodo HTML superpuesto en el lienzo y filosofía *Zero-Lock-In*.

---

## 1. Marco Crítico y Fuentes Sólidas de Referencia

Este diagnóstico integra principios probados de interacción persona-computador (HCI) con la dirección estética editorial y funcional solicitada:

1. **Gramática Editorial Publicitaria Mid-Century (1950–1962 — *Helmut Krone / DDB "Think small."*, *Pontiac Silver Anniversary*, *Lincoln Cosmopolitan*, *Mercury Meteor*):**
   - **Montaje en *Passe-Partout* (Hoja de Contacto de Imprenta):** Las imágenes no sangran caóticamente contra bordes plásticos redondeados; descansan dentro de un margen limpio de papel algodón con esquinas vivas de imprenta (`2px`), filetes capilares (`1px`) y un colofón tipográfico estructurado al pie.
   - **Tensión entre Espacio Negativo, Titular con Carácter y Grilla de Especificaciones:** Como demuestra el afiche central *"Think small."* de 1959 de la lámina de referencia, el magnetismo visual nace de combinar **superficies amplias de papel sin ruido**, **un titular con autoridad tipográfica** y **bloques inferiores multi-columna separados por filetes finos** donde los datos técnicos se leen con precisión quirúrgica.
   - **Paleta de Lacas Automotrices sobre Papel Algodón (*Coachwork Enamel & Cotton Rag*):** Contraste cálido y profundo entre papeles sin estucar (`#F2EDE2` / `#FAF7F0`) o cabinas nocturnas (`#131615`, inspirado en el póster nocturno de tablero Lincoln) y esmaltes saturados pero sobrios: **Verde Carrocería Lincoln (`#1B5E49`)**, **Carmín Pontiac (`#9E3329`)**, **Azul Cobalto Hudson (`#234E68`)** y **Ocre Bronce Cadillac (`#B8862D`)**.
2. **Jakob Nielsen & Nielsen Norman Group (NN/g) — *Umbrales de Respuesta (`100 ms`), Information Scent y Revelación Progresiva*:**
   - Feedback visual instantáneo al escribir, pistas inmediatas de **por qué** coincidió un archivo (`OCR` vs. `Visual` + resaltado `<mark>`) y limpieza de controles secundarios para no ahogar la caja de búsqueda.
3. **Sistemas *Keyboard-First* y Gestión de Activos Visuales (*Raycast*, *Linear*, *Eagle*, *Adobe Lightroom Collections*):**
   - Navegación total por teclado (`Ctrl+1..9`, `Espacio` para *Quick Look*, `Ctrl+L` vista lista/mosaico) combinada con **colecciones/carpetas internas rápidas, arrastrar-y-soltar y fusión atómica de carpetas**.
4. **Hipertexto Espacial y Lienzos Infinitos (*Shipman & Marshall, 1999*; *PureRef*, *Kinopio*, *Figma*):**
   - Eliminación del *"Desert Fog"* (desorientación en vacío plano), memoria espacial persistente por tablero, inserción en el punto de mirada activo y selección múltiple por recuadro.

---

## 2. Evaluación e Integración Lógica de la Estética de Pósters Automotrices Mid-Century en Fovea

### 2.1. Veredicto de Viabilidad: ¿Es posible integrarlo de manera lógica en una herramienta técnica?
**Sí, y encaja de forma extraordinariamente natural con el ADN actual de Fovea**, siempre que adoptemos su **arquitectura gráfica estructural** (proporción, *passe-partout*, tipografía editorial, filetes de colofón y lacas de color) y **evitemos el pastiche retro** (texturas pesadas de papel rasgado, filtros sepia encima de las capturas del usuario o tipografías cursivas difíciles de leer).

En una herramienta que busca códigos de error, diagramas y fotos, **la imagen del usuario debe verse con fidelidad RGB 100% intacta**, mientras que **el marco que la sostiene** se comporta como una lámina de catálogo impreso de alta gama de 1959.

### 2.2. Los 5 Pilares Concretos de Traducción Visual (`0 MB` de impacto en RAM)

| Elemento del Póster Mid-Century | Traducción Lógica y Funcional en Fovea (`Spotlight` + `Canvas` + `Setup`) | Costo Técnico |
| :--- | :--- | :--- |
| **1. Láminas enmarcadas en *Passe-Partout* (Hoja de Contacto 5×3)** | En `.plate` (`SpotlightApp`) y en `CardSlot` (`canvasEngine.ts`), añadir un margen interior de papel (`padding: 6px 6px 0` sobre `--surface` `#FAF7F0` encima de `--bg` `#ECE6D8`) con un filete interno sutil alrededor de la imagen y esquinas de corte editorial (`--radius: 2px`). En WebGL2 (`CardSlot`) basta ajustar `position` y `width/height` de `mediaBg`/`media` por `6px`: **`0` draw calls extra y `0` bytes extra de VRAM**. | Solo CSS + 4 líneas en `canvasEngine.ts` |
| **2. Pareja Tipográfica Editorial (Serif de Catálogo + Grotesca Limpia)** | Empaquetar localmente 1 fuente variable editorial open-source (`Newsreader` o `Instrument Serif` / `Fraunces` en `WOFF2` subset `< 32 KB`, `100% offline`, licencia SIL OFL) **exclusivamente** para la marca `Fovea`, títulos de carpetas/tableros, encabezados de estados vacíos y el título principal de la ficha derecha; mantener `Segoe UI Variable Text` para controles densos (como el cuerpo limpio de *"Think small."*) y `Cascadia Mono` solo para extractos OCR/rutas. | `< 32 KB` estáticos locales (`0` red) |
| **3. Doble Filete de Imprenta y Ficha Técnica Multi-Columna (*Colophon*)** | Rediseñar el panel derecho de vista previa (`preview-pane`) y `ActiveCardOverlay` como una **Ficha de Especificación de Catálogo**: debajo de la lámina ampliada, un filete doble clásico (`border-top: 2px solid var(--ink)` + `1px` inferior) seguido de una grilla de 3 celdas separadas por filetes verticales de `1px` (`FORMATO / PÁG.` \| `RESOLUCIÓN` \| `SEÑAL: OCR · VIS`) con numerales tabulares. | Solo HTML/CSS |
| **4. Paleta *Coachwork Lacquer & Nocturnal Cockpit*** | Refinar `tokens.css`:<br>• **Tema Claro (*Cotton & Enamel*):** Papel algodón cálido `#EFEAE0`, lámina `#FAF8F3`, tinta carbón `#171816`, esmalte primario **Verde Lincoln `#1B5E49`**.<br>• **Tema Oscuro (*Night Cockpit*, inspirado en el afiche nocturno de tablero Lincoln):** Obsidiana pizarra `#121514`, superficie `#191D1B`, crema dial `#EDE8DD`, verde esmeralda `#4CA98A`.<br>• **Lacas Semánticas Secundarias (solo para estados reales):** **Ámbar Bronce Cadillac** (`rgba(184, 134, 45, 0.24)`) para el resaltado `<mark>` de aciertos OCR (aspecto de tinta cálida en vez de amarillo neón), **Azul Cobalto Hudson** (`#234E68`) para etiquetas de carpetas/coincidencia visual y **Carmín Pontiac** (`#9E3329`) para alertas/acciones destructivas. | Solo variables CSS (contraste WCAG AA `>= 4.8:1`) |
| **5. Composición *"Think small."* en Estados Vacíos y Bienvenida** | Cuando la librería o un tablero están vacíos (o en `SetupView`), reemplazar la caja centrada genérica por una composición editorial con aire generoso arriba, titular serif contundente y una banda inferior de 3 columnas con filetes de `1px` explicando las acciones clave (`Añadir o pegar`, `Buscar por texto o concepto`, `Agrupar en carpetas o tablero`). | Solo Svelte/CSS |

---

## 3. Nueva Arquitectura Funcional: Barra de Carpetas Propias de Fovea, Transferencia Local y Fusión de Carpetas

### 3.1. Análisis Arquitectónico frente a *Zero-Lock-In*
Tu idea de incorporar una **barra lateral de carpetas propias dentro de Fovea** donde el usuario pueda organizar documentos traídos desde su equipo y **fusionar dos carpetas** aporta una versatilidad enorme (convierte a Fovea de un simple "buscador efímero" en un **organizador personal duradero**).

Para que esta capacidad sea **100% compatible con la Regla Dura #10 (*Zero-Lock-In*: nunca secuestrar, bloquear ni mover silenciosamente los archivos originales del usuario)**:

```mermaid
flowchart TB
    subgraph Sidebar["Nueva Barra Lateral Plegable (210px · Ctrl+Shift+E)"]
        ALL["Todo el Catálogo (N)"]
        PIN["Favoritos / Búsquedas Fijadas"]
        subgraph NativeFolders["CARPETAS DE FOVEA (Colecciones Nativas)"]
            C1["● Arquitectura Tesis (24)"]
            C2["● Referencias Diseño (18)"]
            C3["● Facturas 2026 (12)"]
        end
        subgraph DiskRoots["FUENTES EN DISCO (Vigiladas)"]
            R1["Capturas de pantalla"]
            R2["Documentos\\PDFs"]
        end
    end

    DROP["Arrastrar / Transferir desde Windows\no desde Resultados de Búsqueda"] -->|"Modo por Defecto (Zero-Lock-In):\nIndexa in-place + vincula en SQLite (0 bytes duplicados)"| NativeFolders
    C2 -->|"Arrastrar C2 sobre C1\no clic 'Fusionar con...'"| MERGE["Fusión Atómica ACID (< 1 ms)\nDeduplica activos comunes + conserva notas/tablero"]
    NativeFolders -.->|"Acción explícita opcional:\n'Exportar carpeta a disco...'"| EXPORT["Crea carpeta estándar en Windows\nsolo cuando el usuario lo pide"]
```

### 3.2. Cómo Funcionan las 4 Operaciones en la Práctica

1. **Barra Lateral Plegable de Doble Nivel (*"Mis Carpetas"* + *"Fuentes en Disco"*):**
   - Ubicada a la izquierda del área de resultados (`208px` de ancho, plegable con un clic o `Ctrl+Shift+E` para conservar modo compacto en ventanas de `680px`).
   - Cada **Carpeta de Fovea** tiene nombre editable inline, contador tabular de elementos y un marcador opcional en una de las 4 lacas Mid-Century (Esmeralda, Cobalto, Ocre, Carmín).
2. **Transferencia de Documentos desde el Equipo hacia una Carpeta de Fovea:**
   - **Vía directa desde Windows:** El usuario puede soltar (*Drag & Drop*), pegar (`Ctrl+V`) o elegir `+ Transferir archivos a esta carpeta` desde cualquier ruta del PC directamente sobre una Carpeta de Fovea.
   - **Comportamiento *Zero-Lock-In* por defecto (0 duplicación en disco):** Fovea registra el archivo *in-place* en su ubicación original de Windows (`register_file_root`) y lo asocia a la carpeta interna mediante una tabla relacional ultraligera `collections` + `collection_assets` (`16 bytes` por vínculo). Un mismo PDF o captura puede vivir en 2 o 3 carpetas temáticas de Fovea sin gastar un solo megabyte extra de SSD.
   - **Consolidación física opcional (bajo consentimiento explícito):** Si el usuario tiene archivos regados en *Descargas* y desea materializar una Carpeta de Fovea como carpeta real en su sistema de archivos, el menú de la carpeta ofrece **`Exportar / Consolidar copia en carpeta de Windows…`**, copiando los archivos a la ruta abierta que el usuario elija (nunca ocultos dentro de `AppData`).
3. **Fusión Instantánea de Dos Carpetas (`Merge Folders`):**
   - El usuario puede arrastrar una Carpeta de Fovea encima de otra (con confirmación limpia: *"¿Fusionar 'Borradores' dentro de 'Tesis'? Se unirán 42 elementos sin duplicados"*) o usar el botón `Fusionar…`.
   - En SQLite (`core-db`), la fusión ocurre en **menos de `1 ms`** mediante una única transacción ACID:
     ```sql
     INSERT OR IGNORE INTO collection_assets (collection_id, asset_id, added_ms)
     SELECT ?target_id, asset_id, added_ms
     FROM collection_assets
     WHERE collection_id = ?source_id;

     DELETE FROM collections WHERE id = ?source_id;
     ```
   - **Ventajas críticas:** Deduplicación matemática instantánea (si un archivo estaba en ambas carpetas, queda una sola vez), cero riesgo de pérdida de archivos en NTFS y posibilidad incluso de **Deshacer (`Undo`)** o elegir *"Mantener carpeta origen"* vs. *"Absorber y eliminar carpeta origen"*.
4. **Funcionalidades Hermanas de Alta Versatilidad que aprovechan la misma infraestructura:**
   - **Enviar Carpeta entera al Tablero Espacial (`Abrir carpeta en Tablero`):** Con un clic, crea o abre un Tablero Visual pre-poblado únicamente con los documentos de esa Carpeta de Fovea organizados en bloque.
   - **Fusión de Dos Tableros Espaciales (`Merge Boards`):** Permite unir dos tableros desplazando automáticamente las coordenadas `(x, y)` del segundo tablero a la derecha del primero (`offset_x = max_x_A + 120px`) para que ninguna tarjeta se pise.
   - **Carpetas Inteligentes / Búsquedas Fijadas (*Saved Searches*):** Fijar una consulta frecuente (ej. `"factura" + PDF`) en la barra lateral para consultarla con un clic en `< 15 ms`.
   - **Selección Múltiple por Lotes en Resultados (`Ctrl+Clic` / `Shift+Clic`):** Seleccionar varias láminas a la vez en Spotlight para arrastrarlas juntas a una Carpeta de Fovea, fusionarlas en otra colección o fijarlas en bloque al Tablero.

### 3.3. Esquema SQLite Mínimo Adicional en `core-db` (Compatible con `v1.0.1` sin romper datos)

```sql
CREATE TABLE IF NOT EXISTS collections (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    color_tag TEXT NOT NULL DEFAULT 'emerald', -- 'emerald' | 'cobalt' | 'ochre' | 'carmine'
    created_ms INTEGER NOT NULL,
    updated_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS collection_assets (
    collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    asset_id INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
    added_ms INTEGER NOT NULL,
    PRIMARY KEY (collection_id, asset_id)
);

CREATE INDEX IF NOT EXISTS idx_collection_assets_asset
    ON collection_assets(asset_id);
```
*Impacto en rendimiento:* `SearchFilter` añade únicamente `collection_id: Option<i64>`. Filtrar `100,000` activos por `collection_id` usa el `PRIMARY KEY (collection_id, asset_id)` en **`< 0.2 ms`**, manteniendo intacto el presupuesto `< 35 ms`.

---

## 4. Diagnóstico Consolidado de Fricciones UI/UX Actuales y Soluciones

Integrando la estética Mid-Century y la barra de carpetas propias con las fricciones detectadas en el código actual (`v1.0.1`):

1. **Explicabilidad inmediata del hallazgo (`<mark>` Ámbar + Señal `OCR` / `Visual`):**
   - Resaltar en el panel derecho (`preview-excerpt`) los términos buscados con fondo ámbar cálido estilo imprenta (`rgba(184, 134, 45, 0.24)`) haciendo auto-scroll a la primera coincidencia, e indicar discretamente en el colofón de cada lámina si coincidió por `OCR`, `Visual` o `OCR+Vis`.
2. **Desahogo del Masthead Principal + Vista Mosaico vs. Lista de Catálogo (`Ctrl+L`):**
   - Fila 1 dedicada 100% a la marca editorial `Fovea`, un `<input>` amplio sin truncados en Español y el acceso directo al `Tablero visual`.
   - Fila 2 dedicada a filtros (`Todo | Imágenes | PDF | Notas`), toggle de la barra lateral `Carpetas (N)` y botones de ingesta (`+ Añadir archivos`, `Vigilar carpeta`), más conmutador entre **Mosaico Passe-Partout (`4:3`)** y **Lista Editorial Densa** (miniatura + ruta + línea OCR resaltada).
3. ***Quick Look* Interno (`Espacio` / clic en lámina de vista previa):**
   - Ampliar cualquier captura de código ancho, diagrama o página de PDF a tamaño completo dentro de Spotlight sin tener que lanzar visores externos solo para leer letra pequeña.
4. **Refinamiento del Tablero Espacial (`CanvasApp` + `canvasEngine.ts`):**
   - **Retícula de puntos editorial en WebGL2** (`TilingSprite` `32×32` = `< 4 KB` VRAM) que elimina el *"Desert Fog"* al hacer pan/zoom.
   - **Cámara persistente por tablero** (guardar `cameraX, cameraY, zoom` para no perder la zona de trabajo al volver).
   - **Inserción en el centro de la cámara activa** al pegar/soltar archivos + **multi-selección con `Shift+Arrastrar`** y auto-alineación en rejilla (`G`).
   - **Indicador visual de Nota en `CardSlot`**, conexión de los comandos huérfanos **`renameBoard` y `deleteBoard`**, y ocultamiento de la telemetría cruda (`LOD / MB VRAM`) detrás de `Ctrl+Shift+D`.
5. **Ergonomía Nativa Multi-Monitor Windows (`Alt+Space`):**
   - Abrir Spotlight en el monitor activo del cursor (`cursor_position` + `monitor_from_point`), auto-seleccionar la consulta previa para sobrescribir al instante y permitir cambiar el atajo global haciendo clic sobre `Alt+Space` en el pie de ventana.

---

## 5. Matriz de Implementación Recomendada por Fases

| Fase | Alcance | Archivos Principales | Impacto en RAM / Latencia |
| :---: | :--- | :--- | :--- |
| **Fase UI-1 (Identidad Mid-Century + Quick Wins)** | Tokens *Cotton & Coachwork Enamel* / *Night Cockpit*, fuente serif local `< 32 KB`, láminas *passe-partout* en Spotlight y Canvas, colofón de doble filete, resaltado `<mark>` OCR, rejerarquización del Masthead y limpieza del footer VRAM. | `ui/src/styles/tokens.css`, `SpotlightApp.svelte`, `spotlight/styles.css`, `canvasEngine.ts`, `SetupView.svelte` | **`+0 MB` RAM en tray** (`~32 KB` WOFF2 estático) · `60 FPS` intactos |
| **Fase UI-2 (Barra de Carpetas Propias + Fusión)** | Tablas `collections` y `collection_assets` en `core-db`, comandos IPC (`create/rename/delete/merge_collections`, `assign_assets_to_collection`, exportación opcional a carpeta real), barra lateral plegable con Drag & Drop desde Windows y desde resultados, selección múltiple por lotes y fusión de carpetas/tableros. | `crates/core-db/*`, `crates/memex-types/*`, `crates/tauri-app/src/commands.rs`, `SpotlightApp.svelte`, `CanvasApp.svelte` | **`+0 MB` en tray** · Fusión `< 1 ms` · Filtro `< 0.2 ms` |
| **Fase UI-3 (Ergonomía Avanzada Desktop)** | *Quick Look* (`Espacio`), Vista Lista Editorial (`Ctrl+L`), retícula WebGL2 anti-*Desert Fog*, cámara persistente, multi-selección `Shift+Drag` en Canvas y apertura `Alt+Space` en monitor activo. | `SpotlightApp.svelte`, `canvasEngine.ts`, `crates/tauri-app/src/lib.rs` | **`< 4 KB` VRAM** cuando Canvas está abierto · `0 MB` cerrado en tray |

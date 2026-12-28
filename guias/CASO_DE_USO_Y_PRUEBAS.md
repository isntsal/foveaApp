# Guía Sencilla de Fovea — Qué Hace y Cómo Probarlo en 5 Minutos

## 1. En palabras simples: ¿qué es Fovea?

**Fovea es un buscador visual instantáneo + mesa de trabajo offline para los archivos de tu propio computador.**

Piensa en todas las veces que guardas una captura de pantalla, una foto, un diagrama o un PDF con un nombre inútil como `Captura de pantalla 2026-01-15 104200.png` y una semana después no recuerdas dónde quedó. Con el Explorador de Windows no puedes buscar por **lo que se ve dentro de la imagen** ni por **el texto que aparece dentro de una captura**.

Fovea resuelve exactamente eso, **100% en tu PC y sin subir nada a internet**:
- **Ve lo que hay en tus imágenes y páginas de PDF** (IA visual local *SigLIP 2*): puedes escribir `"paisaje"`, `"sunset"`, `"diagrama"`, `"código"`, `"gráfica"` o `"kanban"`, y Fovea filtra automáticamente los archivos que coinciden visualmente.
- **Lee el texto dentro de tus capturas y PDFs** (OCR local *PP-OCRv5*): si buscas una palabra exacta, un comando o un mensaje de error que aparecía dentro de una foto, la encuentra al instante y te deja copiar ese texto.
- **Nunca mueve ni duplica tus archivos (*Zero-Lock-In*):** tus fotos y documentos siguen exactamente en sus carpetas originales. Si cierras o desinstalas Fovea, no pierdes nada.
- **Te da un tablero infinito (*Spatial board*):** para reunir varias capturas, PDFs y notas lado a lado, moverlas libremente y anotar referencias.

> **Qué NO es Fovea:** no es un chat tipo ChatGPT ni un editor de fotos. No inventa resúmenes ni modifica tus archivos; es una memoria visual rápida y directa para **encontrar** y **organizar** lo que ya tienes.

---

## 2. Mapa rápido de botones (sin adivinar nada)

### Pantalla principal (**Buscar** / Search)
- **Selector de idioma `EN | ES` (abajo a la derecha):** cambia al instante toda la interfaz entre **Español** e **Inglés** (incluso los títulos de los selectores de Windows), y sincroniza el idioma automáticamente con el Tablero visual y la pantalla de configuración.
- **Barra de búsqueda (arriba):** escribe lo que recuerdes — puede ser el **contenido visual** (`paisaje`, `sunset`, `diagrama`, `error terminal`), **texto que aparecía dentro de la captura** o parte del **nombre del archivo**.
- **`Añadir archivos` / `Add files` (botón verde principal):** abre el explorador de Windows **mostrando todas tus imágenes, PDFs y notas** para que selecciones uno o varios archivos directamente (ideal para probar con capturas sueltas).
- **`Vigilar carpeta` / `Watch folder`:** elige una carpeta entera (por ejemplo *Capturas de pantalla* o *Documentos*) para que Fovea la vigile y agregue automáticamente cada archivo nuevo que guardes ahí.
  - *Nota de Windows:* en el selector de carpetas de Windows los archivos sueltos no se muestran (parece "vacía" y Windows dice *"Ningún elemento coincide con el criterio de búsqueda"*). Es normal: solo entra a la carpeta y pulsa **Seleccionar carpeta**. Si quieres ver cada imagen al elegirla, usa **`Añadir archivos`**.
- **`Tablero visual` / `Spatial board`:** abre la segunda ventana con el lienzo infinito para acomodar tus archivos como tarjetas.
- **Fila `Filtrar: Todo | Imágenes | PDF | Notas`:** NO son barras de búsqueda separadas; solo filtran los resultados que ves abajo por tipo de archivo.
- **`Fuentes (N)` / `Sources (N)`:** abre la lista de carpetas vigiladas y archivos agregados para ver cuántos hay o quitar cualquiera del índice (sin borrar nada de tu disco).
- **Panel derecho (vista previa):** al hacer clic en cualquier tarjeta de la izquierda, te muestra la imagen ampliada, el texto OCR extraído y botones para **Abrir**, **Copiar texto**, **Fijar en tablero** y **Ver en carpeta**.

### Segunda ventana (**Tablero visual** / Spatial board)
- **`Añadir archivos` / `Add files`:** elige imágenes, PDFs o notas directamente y los pega en el tablero.
- **`Traer indexados` / `Add all indexed`:** trae al tablero todo lo que ya tienes indexado en tu librería.
- **`+ Tablero` / `+ Board`:** crea tableros separados por tema o proyecto (ej. *"Arquitectura"*, *"Referencias"*).
- **`Buscar` / `Search`:** vuelve a abrir o enfocar la ventana principal de búsqueda.
- **Controles del lienzo:** arrastra el fondo para moverte, rueda del ratón para hacer zoom, arrastra cualquier tarjeta para reordenarla, clic en una tarjeta para ver su texto y agregarle una nota personal. También tiene el botón **`EN | ES`** abajo a la derecha.

### Atajos útiles
- **`Alt+Space`:** abre o esconde Fovea desde cualquier programa.
- **`Ctrl+V`:**
  - Si copias **varios archivos** en el Explorador de Windows y presionas `Ctrl+V` en Fovea → los agrega e indexa **todos** a la vez (y si lo haces en el Board, los coloca todos en el tablero).
  - Si tomas **1 recorte de pantalla** (`Win+Shift+S`) y presionas `Ctrl+V` en la búsqueda → busca imágenes visualmente parecidas en tu librería (y te ofrece el botón **Save & index** por si quieres guardarlo también).
- **Arrastrar y soltar (*Drag & Drop*):** arrastra cualquier carpeta o grupo de imágenes desde Windows directamente sobre la ventana de búsqueda o sobre el Board.
- **`Esc` / botón `X`:** cierra la ventana actual liberando memoria GPU/WebView2 y deja Fovea liviano en la bandeja del sistema (`< 80 MB`).
- **`Ctrl+Q` (o clic derecho en el icono de la bandeja → `Quit Fovea`):** cierra Fovea por completo.

---

## 3. Recorrido guiado para probarlo hoy (5 minutos)

### Prueba 1 — Agregar tus primeras imágenes reales
1. Abre Fovea.
2. Haz clic en **`Add files`**, entra a tu carpeta de capturas o fotos y selecciona **entre 5 y 10 imágenes variadas** (por ejemplo: un paisaje o foto personal, una captura con texto o código, un gráfico o un PDF).
3. Verás aparecer una barra verde arriba indicando **`Indexing in background...`** mientras analiza cada archivo localmente. En unos segundos las tarjetas aparecerán en la cuadrícula.
   - *(También puedes seleccionar 3 o 4 imágenes en el Explorador de Windows, copiarlas con `Ctrl+C`, volver a Fovea y pegarlas con `Ctrl+V`: deben agregarse todas).*

### Prueba 2 — Buscar por lo que se ve (búsqueda visual semántica)
1. Haz clic en la barra de búsqueda y escribe una descripción visual sencilla de alguna de tus fotos, por ejemplo:
   - **`paisaje`** o **`sunset`** (si tienes una foto de paisaje/atardecer).
   - **`diagram`** o **`diagrama`** (si tienes un esquema o PDF técnico).
   - **`error terminal`** o **`codigo`** (si tienes una captura de consola o código).
2. **Qué debes ver:** la lista se filtra mostrando **solo las imágenes que realmente coinciden** (no todas las de tu librería), sin abrir ninguna consola CMD.
3. Prueba escribir algo que **NO** exista en tus imágenes (por ejemplo **`gato perro bicicleta`**): debe quedar vacío mostrando **`No matching files`**.
   - *Nota actual sobre idioma:* la IA visual entiende tanto español como inglés, aunque hoy tiene vocabulario aún más rico en inglés (`sunset`, `chart`, `dark code`, `kanban`). Mejorar aún más el vocabulario español es una mejora fácil para una siguiente iteración.

### Prueba 3 — Buscar por texto dentro de una captura o PDF (OCR)
1. Haz clic en una de tus capturas que tenga texto y mira el cuadro de texto extraído en el panel derecho.
2. Escribe en la barra de búsqueda una palabra que aparezca **dentro** de esa imagen (aunque no esté en el nombre del archivo) y prueba con y sin tildes.
3. Si indexaste un PDF multipágina, selecciona un resultado y pulsa **`Enter`**: debería abrirse directamente en esa página.

### Prueba 4 — Probar el tablero visual (*Spatial board*) y el cierre limpio
1. Pulsa **`Spatial board`** arriba a la derecha.
2. Pulsa **`Add all indexed`** (o arrastra/pega 3 imágenes con `Ctrl+V` directo al tablero).
3. Mueve las tarjetas, haz zoom con la rueda del ratón, haz clic en una y escríbele una nota corta.
4. Cierra la ventana principal de búsqueda con **`X`** y luego cierra el **Spatial board** con **`X`** (o `Esc`).
   - **Qué debes ver:** ambas ventanas se cierran al instante sin bloquearse.
5. Presiona **`Alt+Space`** para despertar Fovea al instante, o **`Ctrl+Q`** cuando quieras cerrarlo del todo.

### Prueba 5 — Carpetas de Fovea, búsquedas fijadas, transferencia *in-place* y fusión (Fase 4)
1. En **Buscar**, pulsa **`Carpetas`** (o **`Ctrl+Shift+E`**) para abrir la barra lateral con *Todo el catálogo*, *Búsquedas fijadas*, *Carpetas de Fovea* y *Fuentes en disco*.
2. Crea dos carpetas con **`+`** en *Carpetas de Fovea* (elige nombre y color de laca: Esmeralda, Cobalto, Ocre o Carmín). Tus archivos originales **no se mueven ni duplican**.
3. Arrastra archivos desde Windows sobre una carpeta (o usa su menú **`⋯` → `Transferir archivos…`**) para indexarlos *in-place* y vincularlos al instante. Si alguna vez deseas reunir copias físicas en una carpeta normal de Windows, usa **`⋯` → `Exportar copia a Windows…`**.
4. Selecciona varios resultados con **`Ctrl+Clic`** o **`Shift+Clic`** y asígnalos en bloque desde la barra superior o arrastrándolos sobre una carpeta de la barra lateral.
5. Para unir dos carpetas, arrastra una sobre otra (o pulsa **`Fusionar…`**): elige si *Absorber y eliminar origen* o *Mantener carpeta origen*. La fusión deduplica vínculos en una sola transacción sin tocar el disco.
6. En el **Tablero visual**, abre el menú del título del tablero para usar **`Traer carpeta de Fovea…`** o **`Fusionar con otro tablero…`** (las tarjetas origen se añaden `120 px` a la derecha sin solaparse, conservando sus notas).

---

## 4. Bitácora rápida de tus impresiones

Anota aquí (o cuéntame en el chat) qué te resultó claro, qué sigue sin convencerte y qué cambiarías:

| Prueba | ¿Funcionó bien? | ¿Qué te confundió o qué cambiarías? |
| :--- | :---: | :--- |
| 1. Agregar archivos (`Add files` / `Ctrl+V` / arrastrar) | | |
| 2. Búsqueda visual (`paisaje`, `diagrama`, `sunset`, etc.) | | |
| 3. Búsqueda de texto dentro de imágenes / PDFs | | |
| 4. Tablero visual (*Spatial board*) y notas | | |
| 5. Cierre de ventanas (`X` / `Esc` / `Alt+Space` / `Ctrl+Q`) | | |

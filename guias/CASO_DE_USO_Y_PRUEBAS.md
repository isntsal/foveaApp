# Caso de Uso Concreto y Protocolo de Pruebas (*Dogfooding*) — Fovea

Objetivo: probar **Fovea** en tu día a día con **tus archivos reales** para interiorizar el flujo, detectar fricciones de UX y recopilar mejoras concretas antes de tocar el código o reabrir `usefovea.app`.

---

## Preparación (2 minutos)

Elige una carpeta real tuya —o crea una carpeta temporal con **`15` a `30` archivos variados**— que incluya:
- **Capturas de pantalla** de código, errores de terminal o interfaces (`PNG`/`JPG`).
- **`1` o `2` PDFs multipágina** (apuntes, documentación técnica o facturas) en español o inglés.
- **Imágenes / diagramas** (arquitectura, esquemas o fotos).
- **`1` o `2` notas de texto** (`.md` o `.txt`).

*(Fovea nunca mueve, duplica ni bloquea tus archivos originales.)*

---

## Caso 1 — Primer arranque y descarga verificada de modelos
1. Abre **Fovea** desde el icono del **Escritorio** o del **Menú Inicio**.
2. Confirma que aparece la pantalla inicial **Setup** (*Archival Paper*, botón **`Download models (312.2 MB)`**).
3. Pulsa el botón de descarga y observa:
   - ¿La barra de progreso y la lista tabular se entienden bien?
   - ¿La descarga termina verificando **`SHA-256`** y salta automáticamente a **Spotlight** sin errores?

## Caso 2 — Indexación real y prueba *Zero-Lock-In*
1. Desde Spotlight, añade la carpeta preparada en el paso anterior.
2. Mientras o después de indexar, observa la fluidez de la app y el tiempo de procesamiento.
3. **Prueba clave de bloqueo:** con **Fovea abierta**, abre el Explorador de Windows, **renombra un archivo indexado** y **muévelo a una subcarpeta** dentro de la misma carpeta vigilada.
   - ¿Windows te deja renombrarlo y moverlo al instante (sin error de "archivo en uso")?
   - ¿Fovea sigue encontrándolo con su nueva ruta al buscarlo?

## Caso 3 — Búsqueda híbrida bilingüe (`EN`/`ES`), OCR, PDF y `Ctrl+V`
1. **Búsqueda por concepto visual:** escribe consultas como `"diagram"`, `"dark interface"`, `"código"`, `"captura error"` o el tema de tus fotos.
2. **Búsqueda por texto exacto dentro de imágenes/PDF:** busca una palabra literal (prueba **con y sin tildes** en español).
3. **Filtros:** alterna entre `All`, `Images`, `PDF` y `Notes` y verifica que responden al instante.
4. **Acciones sobre un resultado:**
   - Selecciona una página de PDF y pulsa **`Enter`** → ¿se abre en la página correcta (`#page=N`)?
   - Prueba copiar el texto OCR y la opción de revelar el archivo en el Explorador.
5. **Búsqueda visual con portapapeles:** toma un recorte con **`Win+Shift+S`** sobre alguna de tus imágenes o diagramas, vuelve a Spotlight y pulsa **`Ctrl+V`** → ¿devuelve el archivo coincidente o similares en primer lugar?

## Caso 4 — Ergonomía diaria y atajo global (`Alt+Space`)
1. Pulsa **`Esc`** (o cierra la ventana con `X`) para enviar Fovea a la bandeja.
2. Abre otra aplicación (navegador o editor) y pulsa **`Alt+Space`**.
   - ¿Spotlight aparece rápido y con el foco listo en la barra de búsqueda?
   - ¿Hay algún conflicto con otro programa que uses?
3. Alterna los temas **`Paper` / `Charcoal` / `Auto`** en el pie y comprueba contraste y legibilidad en ambos modos.

## Caso 5 — Tablero espacial (*Spatial Board*)
1. Abre el lienzo desde el botón **`Board`** en Spotlight o haciendo clic derecho en el icono de **Fovea** en la bandeja → **`Open Spatial Board`**.
2. Crea un tablero nuevo (ej. `"Prueba real"`).
3. Vuelve a Spotlight y fija (**`Pin to board`**) entre `5` y `10` resultados (mezclando capturas, PDFs y notas).
4. En el tablero:
   - Haz **pan** (arrastrar fondo) y **zoom** (rueda del ratón) para sentir los `60 FPS` y el cambio de nitidez.
   - Arrastra y reorganiza tarjetas.
   - Haz clic en una tarjeta para abrir el **overlay único** y **edita una nota**.
5. Cierra la ventana del tablero, vuélvela a abrir y confirma que **posiciones y notas se guardaron** exactamente como las dejaste.

## Caso 6 — Hibernación en bandeja y consumo de memoria
1. Cierra todas las ventanas visibles de Fovea (sin pulsar **`Quit Fovea`** en la bandeja).
2. Espera **5 segundos**.
3. Abre el **Administrador de Tareas** (`Ctrl+Shift+Esc`) → pestaña *Procesos* o *Detalles*.
   - Comprueba que `tauri-app.exe` queda ligero (objetivo `< 80 MB`, sin procesos WebView2 colgados).
   - Pulsa **`Alt+Space`** una vez más y confirma que despierta al instante.

---

## Plantilla rápida para anotar resultados

Copia tus hallazgos relevantes a la tabla de **Bitácora de pruebas** en [ROADMAP_Y_PRUEBAS.md](../ROADMAP_Y_PRUEBAS.md):

| Caso | ¿Pasó? (`Sí` / `Parcial` / `No`) | Fricción detectada o sorpresa | Idea de mejora |
| :--- | :---: | :--- | :--- |
| 1. Primer arranque y descarga | | | |
| 2. Indexación y *Zero-Lock-In* | | | |
| 3. Búsqueda EN/ES, OCR, PDF y `Ctrl+V` | | | |
| 4. Atajo `Alt+Space` y temas | | | |
| 5. Tablero espacial y persistencia | | | |
| 6. Hibernación y memoria | | | |

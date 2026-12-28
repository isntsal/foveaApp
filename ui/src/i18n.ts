export type LangChoice = "en" | "es";

const STORAGE_KEY = "fovea-lang";

export function loadSavedLang(): LangChoice {
  try {
    const saved = localStorage.getItem(STORAGE_KEY);
    if (saved === "en" || saved === "es") return saved;
  } catch {
    // ignore storage errors
  }
  return "en";
}

export function saveLang(lang: LangChoice) {
  try {
    localStorage.setItem(STORAGE_KEY, lang);
  } catch {
    // ignore storage errors
  }
  if (typeof document !== "undefined") {
    document.documentElement.lang = lang;
  }
}

export const STRINGS = {
  en: {
    // Shared
    langToggleTitle: "Switch interface language (EN / ES)",
    langToggleLabel: "EN",
    themeToggleTitle: "Switch theme",
    themeGallery: "Gallery",
    themePaper: "Paper",
    themeCharcoal: "Charcoal",
    themeAuto: "Gallery",

    // Spotlight header & toolbar
    searchPlaceholder: "Search by meaning, text in screenshots, or filenames...",
    clearSearchAria: "Clear search",
    addFiles: "Add files",
    addFilesOpening: "Opening…",
    addFilesTitle: "Pick screenshots, images, PDFs, or notes directly",
    watchFolder: "Watch folder",
    watchFolderTitle: "Auto-index an entire local folder",
    spatialBoard: "Spatial board",
    spatialBoardTitle: "Open infinite visual board window",
    filterLabel: "Filter",
    filterAll: "All",
    filterImages: "Images",
    filterPdf: "PDF",
    filterNotes: "Notes",
    itemSingular: "item",
    itemPlural: "items",
    indexedSuffix: "indexed",
    sources: "Sources",
    watchedFolderBadge: "Watched folder",
    addedFilesBadge: "Added files",
    fileSingular: "file",
    filePlural: "files",
    remove: "Remove",

    // Indexing & visual strip
    indexingBanner: (remaining: number, file: string | null) =>
      `Indexing in background: ${remaining} remaining${file ? ` (${file})` : ""}`,
    visualMatchFor: (name: string) => `Visual match for ${name}`,
    visualSearchDefault: "Searching by pasted image similarity",
    indexFile: "Index file",
    saveAndIndex: "Save & index",
    clear: "Clear",

    // Empty states
    emptyLibraryTitle: "Add your first files or folder",
    emptyLibraryBody:
      "Search screenshots, diagrams, PDFs, and notes offline on your PC. Your original files stay untouched where they live.",
    emptyAddFilesOpening: "Opening file picker…",
    emptyWatchFolder: "Watch a folder",
    emptyWatchFolderOpening: "Opening folder picker…",
    emptyTipPrefix: "Tip: Use",
    emptyTipMid:
      "to see and pick individual screenshots. In Windows' folder picker, files inside a folder are hidden; just click",
    emptyTipSelectFolder: "Select Folder",
    emptyTipSuffix:
      ". You can also drag & drop or paste (Ctrl+V) multiple images directly here.",
    noMatchesTitle: "No matching files",
    noMatchesBody:
      "Try a shorter keyword, switch the type filter above, or paste an image with Ctrl+V to search visually.",
    clearSearchAndFilter: "Clear search and filter",

    // Preview pane
    pageOf: (page: number, total: number) => `Page ${page} of ${total}`,
    textDocument: "Text document",
    openPage: (page: number) => `Open page ${page}`,
    open: "Open",
    copyText: "Copy text",
    pinToBoard: "Pin to board",
    revealInFolder: "Reveal in folder",
    previewEmpty:
      "Select any result on the left to preview it, read extracted OCR text, or pin it to your board.",

    // Drag & drop Spotlight
    dropSpotlightTitle: "Drop folders or files to index in Fovea",
    dropSpotlightSub: "Files stay in their original location · 100% offline",

    // Footer Spotlight
    resultSingular: "result",
    resultPlural: "results",
    hybridTag: "hybrid",
    spotlightHints: (sc: string) =>
      `${sc} toggle · Enter open · Ctrl+V paste · Esc hide · Ctrl+Q quit`,

    // Toasts Spotlight
    pinnedToBoard: "Pinned to board",
    watchingScanning: (name: string) => `Watching ${name} · scanning in background`,
    removedSource: (name: string) => `Removed ${name}`,
    savedClipIndexing: "Saved image to Clips · indexing",
    savedClipboardIndexing: "Saved clipboard image · indexing",
    importWatchingOne: "Watching 1 folder",
    importWatchingMany: (n: number) => `Watching ${n} folders`,
    importIndexingOne: "Indexing 1 file",
    importIndexingMany: (n: number) => `Indexing ${n} files`,
    importAlreadyOne: "1 file already indexed",
    importAlreadyMany: (n: number) => `${n} files already indexed`,
    importNoSupported: "No supported images, PDFs, or notes found",
    importNothingNew: "Nothing new to add",
    importSkipped: (n: number) => `${n} skipped`,

    // Canvas / Spatial Board
    newBoardBtn: "+ Board",
    boardNamePlaceholder: "Board name",
    createBtn: "Create",
    addAllIndexed: "Add all indexed",
    fitBtn: "Fit",
    searchBtn: "Search",
    boardEmptyTitle: "Your board is empty",
    boardEmptyBody:
      "Arrange screenshots, diagrams, PDFs, and notes on an infinite canvas. Pick files below, paste with Ctrl+V, or drag images directly here.",
    addAllFromLibrary: "Add all from library",
    dropBoardTitle: "Drop images, PDFs, or folders onto this board",
    dropBoardSub: "Files stay in their original location · auto-pinned when indexed",
    cardSingular: "card",
    cardPlural: "cards",
    visibleWord: "visible",
    boardHints: "Drag pan · Wheel zoom · Ctrl+V paste · 0 fit · Esc close · Ctrl+Q quit",
    boardIndexing: (remaining: number, file: string | null) =>
      `Indexing (${remaining} left${file ? ` · ${file}` : ""})`,
    createdBoard: (name: string) => `Created ${name}`,
    addedIndexedItems: (n: number) => `Added ${n} indexed ${n === 1 ? "item" : "items"}`,
    boardSavedClip: "Saved clipboard image · adding to board",
    boardPinnedAndMore: (p: number, m: number) => `Pinned ${p} · indexing ${m} more`,
    boardIndexingOne: "Indexing 1 file to board…",
    boardIndexingMany: (n: number) => `Indexing ${n} files to board…`,
    boardAddedOne: "Added 1 item to board",
    boardAddedMany: (n: number) => `Added ${n} items to board`,
    boardWatchingFolders: (n: number) =>
      `Watching ${n} ${n === 1 ? "folder" : "folders"} · use Add all indexed when ready`,
    boardNothingNew: "Nothing new to add to board",

    // ActiveCardOverlay
    closeInspectorAria: "Close card inspector",
    textNote: "Text note",
    noteLabel: "Note",
    notePlaceholder: "Add a reference note...",
    copy: "Copy",
    reveal: "Reveal",

    // Board rename/delete & errors
    renameBoardBtn: "Rename",
    deleteBoardBtn: "Delete",
    confirmDeleteBoard: "Confirm?",
    renameBoardTitle: "Rename active board",
    deleteBoardTitle: "Delete active board",
    renamedBoard: (name: string) => `Renamed to ${name}`,
    deletedBoard: (name: string) => `Deleted ${name}`,
    cancelBtn: "Cancel",
    saveBtn: "Save",

    // Shortcut editor, source filter & indexing errors
    changeShortcutTitle: "Click to change global shortcut",
    shortcutSaved: (sc: string) => `Shortcut updated to ${sc}`,
    shortcutLabel: "Global shortcut",
    shortcutApply: "Apply",
    filterBySource: "Filter results to this source",
    filteringSource: (name: string) => `Source: ${name}`,
    allSources: "All sources",
    indexingErrorPrefix: "Indexing issue:",
    dismiss: "Dismiss",

    // SetupView
    setupTitle: "Download local AI models",
    setupSubtitle: "100% offline after setup · SHA-256 verified · zero cloud uploads",
    setupReady: "Ready to download",
    setupOpenFovea: "Open Fovea",
    setupPause: "Pause download",
    setupRetry: "Retry download",
    setupResume: "Resume download",
    setupDownload: (size: string) => `Download models (${size})`,
    setupSource: "Source:",
    setupFooter: "Resumable HTTPS · Verified with SHA-256 before activation",
    stateVerified: "Verified",
    statePending: "Pending",
    stateSaved: (size: string) => `${size} saved`,
    setupCol1Title: "Local inference",
    setupCol1Body: "SigLIP 2 and OCR run on your PC with zero cloud queries.",
    setupCol2Title: "Zero-Lock-In",
    setupCol2Body: "Original screenshots, PDFs, and notes stay untouched in place.",
    setupCol3Title: "Verified weights",
    setupCol3Body: "Every artifact passes streaming SHA-256 checks before activation.",
    setupScreenshotsTitle: "Watch Windows Screenshots?",
    setupScreenshotsSubtitle:
      "Auto-index new screenshots in the background. Original files stay untouched in place.",
    setupScreenshotsPathLabel: "Detected folder",
    setupWatchScreenshots: "Watch Windows Screenshots",
    setupWatchScreenshotsBusy: "Activating…",
    setupNotNow: "Not now",
    exportBoardMarkdownAction: "Export to Markdown…",
    exportBoardMarkdownTitle: "Export spatial board to Markdown",
    exportFolderMarkdown: "Export to Markdown…",
    exportFolderMarkdownTitle: "Export Fovea folder to Markdown",
    activeFolderMarkdown: "Markdown…",
    exportedMarkdownToast: (n: number) =>
      `Exported ${n} ${n === 1 ? "item" : "items"} to Markdown`,

    // Fase 3 editorial additions
    emptyCol1Title: "Add or paste",
    emptyCol1Body: "Pick files, watch a folder, drag & drop, or paste with Ctrl+V.",
    emptyCol2Title: "Search OCR & visual",
    emptyCol2Body: "Find text inside screenshots, scanned PDFs, or similar images.",
    emptyCol3Title: "Arrange in board",
    emptyCol3Body: "Pin key plates onto an infinite WebGL2 spatial canvas.",
    viewGrid: "Plates",
    viewList: "List",
    viewToggleTitle: "Toggle plate grid or editorial list (Ctrl+L)",
    colFormat: "Format",
    colResolution: "Resolution",
    colSignal: "Signal",
    signalOcr: "OCR",
    signalVisual: "Visual",
    signalBoth: "OCR · Visual",
    signalIndex: "Index",
    quickLook: "Quick Look",
    quickLookClose: "Close",
    quickLookHint: "←/→ navigate · Space / Esc close",
    formatImage: "Image",
    formatPdf: "PDF",
    formatText: "Note",
    alignGridBtn: "Align grid",
    alignGridTitle: "Align selected cards into a grid (G)",
    alignedCards: (n: number) => `Aligned ${n} cards into a grid`,
    selectedCardsCount: (n: number) => `${n} selected`,
    diagnosticsHint: "Ctrl+Shift+D diagnostics",
    hasNoteBadge: "Note attached",
    boardEmptyCol1Title: "Paste or drop",
    boardEmptyCol1Body: "New files land right in the center of your current view.",
    boardEmptyCol2Title: "Select & align",
    boardEmptyCol2Body: "Hold Shift+Drag to marquee select, then press G to align.",
    boardEmptyCol3Title: "Persistent view",
    boardEmptyCol3Body: "Each board remembers its exact zoom and camera position.",
    colBoardFormat: "Format",
    colBoardDim: "Dimensions",
    shortcutsBtn: "Shortcuts",
    shortcutsTitle: "Keyboard shortcuts",
    scGroupNav: "Navigation",
    scGroupActions: "Actions",
    scGroupWindow: "Window",
    scGroupCanvas: "Canvas",
    scGroupSelection: "Selection",
    scMoveSelection: "Move selection",
    scToggleView: "Switch grid and list",
    scQuickSelect: "Select result 1 to 9",
    scQuickLook: "Open Quick Look",
    scOpenItem: "Open selected item",
    scRevealItem: "Reveal in folder",
    scCopyItem: "Copy extracted text",
    scPasteItem: "Paste image or files",
    scHideWindow: "Clear or hide window",
    scQuitApp: "Quit Fovea",
    scPanCanvas: "Pan camera",
    scZoomCanvas: "Zoom in and out",
    scFitCanvas: "Fit all cards",
    scMarqueeSelect: "Marquee select cards",
    scAlignGrid: "Align selected to grid",
    scToggleDiag: "Toggle diagnostics",
    boardMenuAria: "Board menu",
    boardsListLabel: "Boards",
    boardActionsLabel: "Board actions",
    changeShortcutBtn: "Edit",

    // Fase 4: Fovea folders, saved searches, transfer, export & merge
    foldersSidebarBtn: "Folders",
    foldersSidebarTitle: "Toggle folders sidebar (Ctrl+Shift+E)",
    sidebarAllItems: "All items",
    sidebarSavedSearches: "Saved searches",
    sidebarFoveaFolders: "Fovea folders",
    sidebarDiskSources: "Disk sources",
    sidebarEmptyFolders: "Create a folder to group files without moving them.",
    sidebarEmptySearches: "Save the current query or filter to jump back fast.",
    newFolderBtn: "New folder",
    folderNamePlaceholder: "Folder name",
    saveSearchBtn: "Save search",
    saveSearchTitle: "Save current search and filter",
    saveSearchPlaceholder: "Search name",
    folderActionsAria: "Folder actions",
    folderColorLabel: "Folder color",
    colorEmerald: "Emerald",
    colorCobalt: "Cobalt",
    colorOchre: "Ochre",
    colorCarmine: "Carmine",
    transferFilesAction: "Transfer files…",
    openFolderInBoard: "Open in board",
    mergeIntoFolder: "Merge into folder…",
    exportFolderCopy: "Export copy to Windows…",
    deleteFolderAction: "Delete folder",
    deleteFolderConfirm: "Confirm delete?",
    zeroLockInShort: "Originals stay untouched on disk.",
    folderCreated: (name: string) => `Created folder ${name}`,
    folderRenamed: (name: string) => `Renamed folder to ${name}`,
    folderDeleted: (name: string) => `Deleted folder ${name} (files kept on disk)`,
    savedSearchCreated: (name: string) => `Saved search ${name}`,
    savedSearchRemoved: (name: string) => `Removed saved search ${name}`,
    assignedToFolder: (n: number, name: string) =>
      `Added ${n} ${n === 1 ? "item" : "items"} to ${name}`,
    removedFromFolder: (n: number, name: string) =>
      `Removed ${n} ${n === 1 ? "item" : "items"} from ${name}`,
    transferDone: (assigned: number, queued: number, name: string) =>
      queued > 0
        ? `Linked ${assigned} ${assigned === 1 ? "file" : "files"} to ${name} · indexing ${queued}`
        : `Linked ${assigned} ${assigned === 1 ? "file" : "files"} to ${name}`,
    exportDone: (copied: number, renamed: number, skipped: number) => {
      const parts = [`Copied ${copied} ${copied === 1 ? "file" : "files"}`];
      if (renamed > 0) parts.push(`${renamed} renamed`);
      if (skipped > 0) parts.push(`${skipped} missing`);
      return parts.join(" · ");
    },
    dropOntoFolderHint: (name: string) => `Drop files to link into ${name}`,
    addToFolderPlaceholder: "Add to folder…",
    removeFromFolderBtn: "Remove from folder",
    pinSelectedBtn: "Pin to board",
    pinnedBatch: (n: number) => `Pinned ${n} ${n === 1 ? "item" : "items"} to board`,
    itemFoldersLabel: "Folders",
    addFolderTagBtn: "+ Folder",
    mergeFoldersTitle: "Merge folders",
    mergeBoardsTitle: "Merge boards",
    mergeSourceLabel: "Source",
    mergeTargetLabel: "Destination",
    mergeAbsorbOption: "Absorb and delete source",
    mergeKeepFolderOption: "Keep source folder",
    mergeKeepBoardOption: "Keep source board",
    selectedItemsCount: (n: number) => `${n} selected`,
    mergeConfirmBtn: "Merge",
    mergeFoldersNotice:
      "Links are combined atomically without duplicates. Original files on disk are never moved or modified.",
    mergeBoardsNotice:
      "Source cards are placed 120 px to the right of destination cards with no overlap, keeping all notes.",
    mergeSummaryCount: (srcCount: number, dstCount: number) =>
      `Source: ${srcCount} · Destination: ${dstCount}`,
    mergedFoldersToast: (added: number, dups: number, total: number) =>
      `Merged ${added} (${dups} duplicates skipped) · ${total} total`,
    mergedBoardsToast: (moved: number) =>
      `Merged ${moved} ${moved === 1 ? "card" : "cards"} with +120 px spacing`,
    mergeWithBoardAction: "Merge with another board…",
    addFromFolderAction: "Add from Fovea folder…",
    noFoveaFoldersYet: "No Fovea folders yet",
    addedFromFolderToast: (n: number, name: string) =>
      n > 0
        ? `Added ${n} ${n === 1 ? "card" : "cards"} from ${name}`
        : `All cards from ${name} are already on this board`,
    scToggleSidebar: "Toggle folders sidebar",
    scMultiSelect: "Multi-select items",
    activeFolderTransfer: "Transfer files",
    activeFolderBoard: "Board",
    activeFolderMerge: "Merge…",
    activeFolderExport: "Export…",
    mergeDialogNeedTwoFolders: "Create at least two folders to merge.",
    mergeDialogNeedTwoBoards: "Create at least two boards to merge.",
    moreActionsAria: "More actions",
    addMenuAria: "Add options",
    cardStatusIndexing: "Indexing…",
    cardStatusNoPreview: "No preview",
    loadingLabel: "Loading…",
  },

  es: {
    // Shared
    langToggleTitle: "Cambiar idioma de la interfaz (EN / ES)",
    langToggleLabel: "ES",
    themeToggleTitle: "Cambiar tema visual",
    themeGallery: "Galería",
    themePaper: "Papel",
    themeCharcoal: "Charcoal",
    themeAuto: "Galería",

    // Spotlight header & toolbar
    searchPlaceholder: "Busca por lo que se ve, texto en capturas o nombre de archivo...",
    clearSearchAria: "Limpiar búsqueda",
    addFiles: "Añadir archivos",
    addFilesOpening: "Abriendo…",
    addFilesTitle: "Elige capturas, imágenes, PDFs o notas directamente",
    watchFolder: "Vigilar carpeta",
    watchFolderTitle: "Indexar automáticamente una carpeta local completa",
    spatialBoard: "Tablero visual",
    spatialBoardTitle: "Abrir ventana del tablero espacial infinito",
    filterLabel: "Filtro",
    filterAll: "Todo",
    filterImages: "Imágenes",
    filterPdf: "PDF",
    filterNotes: "Notas",
    itemSingular: "elemento",
    itemPlural: "elementos",
    indexedSuffix: "indexados",
    sources: "Fuentes",
    watchedFolderBadge: "Carpeta vigilada",
    addedFilesBadge: "Archivos añadidos",
    fileSingular: "archivo",
    filePlural: "archivos",
    remove: "Quitar",

    // Indexing & visual strip
    indexingBanner: (remaining: number, file: string | null) =>
      `Indexando en segundo plano: faltan ${remaining}${file ? ` (${file})` : ""}`,
    visualMatchFor: (name: string) => `Coincidencia visual con ${name}`,
    visualSearchDefault: "Buscando imágenes visualmente parecidas",
    indexFile: "Indexar archivo",
    saveAndIndex: "Guardar e indexar",
    clear: "Limpiar",

    // Empty states
    emptyLibraryTitle: "Añade tus primeros archivos o carpetas",
    emptyLibraryBody:
      "Busca capturas, diagramas, PDFs y notas sin internet en tu PC. Tus archivos originales nunca se mueven.",
    emptyAddFilesOpening: "Abriendo selector de archivos…",
    emptyWatchFolder: "Vigilar una carpeta",
    emptyWatchFolderOpening: "Abriendo selector de carpetas…",
    emptyTipPrefix: "Consejo: Usa",
    emptyTipMid:
      "para ver y seleccionar capturas individuales. En el selector de carpetas de Windows los archivos se ocultan; solo pulsa",
    emptyTipSelectFolder: "Seleccionar carpeta",
    emptyTipSuffix:
      ". También puedes arrastrar o pegar (Ctrl+V) varias imágenes aquí directamente.",
    noMatchesTitle: "Sin coincidencias",
    noMatchesBody:
      "Prueba con otro término, cambia el filtro arriba o pega una imagen con Ctrl+V para buscar similares.",
    clearSearchAndFilter: "Limpiar búsqueda y filtro",

    // Preview pane
    pageOf: (page: number, total: number) => `Página ${page} de ${total}`,
    textDocument: "Documento de texto",
    openPage: (page: number) => `Abrir página ${page}`,
    open: "Abrir",
    copyText: "Copiar texto",
    pinToBoard: "Fijar al tablero",
    revealInFolder: "Mostrar en carpeta",
    previewEmpty:
      "Selecciona cualquier resultado a la izquierda para verlo, leer su texto OCR o fijarlo en tu tablero.",

    // Drag & drop Spotlight
    dropSpotlightTitle: "Suelta carpetas o archivos para indexarlos en Fovea",
    dropSpotlightSub: "Tus archivos siguen en su ubicación original · 100% offline",

    // Footer Spotlight
    resultSingular: "resultado",
    resultPlural: "resultados",
    hybridTag: "híbrido",
    spotlightHints: (sc: string) =>
      `${sc} alternar · Enter abrir · Ctrl+V pegar · Esc ocultar · Ctrl+Q salir`,

    // Toasts Spotlight
    pinnedToBoard: "Fijado al tablero",
    watchingScanning: (name: string) => `Vigilando ${name} · escaneando en segundo plano`,
    removedSource: (name: string) => `Se quitó ${name}`,
    savedClipIndexing: "Imagen guardada en Clips · indexando",
    savedClipboardIndexing: "Captura guardada · indexando",
    importWatchingOne: "Vigilando 1 carpeta",
    importWatchingMany: (n: number) => `Vigilando ${n} carpetas`,
    importIndexingOne: "Indexando 1 archivo",
    importIndexingMany: (n: number) => `Indexando ${n} archivos`,
    importAlreadyOne: "1 archivo ya estaba indexado",
    importAlreadyMany: (n: number) => `${n} archivos ya estaban indexados`,
    importNoSupported: "No se encontraron imágenes, PDFs o notas compatibles",
    importNothingNew: "Nada nuevo por añadir",
    importSkipped: (n: number) => `${n} omitidos`,

    // Canvas / Spatial Board
    newBoardBtn: "+ Tablero",
    boardNamePlaceholder: "Nombre del tablero",
    createBtn: "Crear",
    addAllIndexed: "Traer indexados",
    fitBtn: "Ajustar",
    searchBtn: "Buscar",
    boardEmptyTitle: "Tu tablero está vacío",
    boardEmptyBody:
      "Organiza capturas, diagramas, PDFs y notas en un lienzo infinito. Elige archivos abajo, pega con Ctrl+V o arrastra imágenes aquí.",
    addAllFromLibrary: "Traer todo de mi librería",
    dropBoardTitle: "Suelta imágenes, PDFs o carpetas en este tablero",
    dropBoardSub: "Tus archivos siguen en su ubicación original · se fijan al indexarse",
    cardSingular: "tarjeta",
    cardPlural: "tarjetas",
    visibleWord: "visibles",
    boardHints: "Arrastrar mover · Rueda zoom · Ctrl+V pegar · 0 ajustar · Esc cerrar · Ctrl+Q salir",
    boardIndexing: (remaining: number, file: string | null) =>
      `Indexando (faltan ${remaining}${file ? ` · ${file}` : ""})`,
    createdBoard: (name: string) => `Tablero ${name} creado`,
    addedIndexedItems: (n: number) =>
      `Se añadieron ${n} ${n === 1 ? "elemento indexado" : "elementos indexados"}`,
    boardSavedClip: "Captura guardada · añadiendo al tablero",
    boardPinnedAndMore: (p: number, m: number) => `Fijados ${p} · indexando ${m} más`,
    boardIndexingOne: "Indexando 1 archivo al tablero…",
    boardIndexingMany: (n: number) => `Indexando ${n} archivos al tablero…`,
    boardAddedOne: "1 elemento añadido al tablero",
    boardAddedMany: (n: number) => `${n} elementos añadidos al tablero`,
    boardWatchingFolders: (n: number) =>
      `Vigilando ${n} ${n === 1 ? "carpeta" : "carpetas"} · usa Traer indexados al terminar`,
    boardNothingNew: "Nada nuevo por añadir al tablero",

    // ActiveCardOverlay
    closeInspectorAria: "Cerrar inspector de tarjeta",
    textNote: "Nota de texto",
    noteLabel: "Nota",
    notePlaceholder: "Añade una nota de referencia...",
    copy: "Copiar",
    reveal: "Mostrar",

    // Board rename/delete & errors
    renameBoardBtn: "Renombrar",
    deleteBoardBtn: "Eliminar",
    confirmDeleteBoard: "¿Confirmar?",
    renameBoardTitle: "Renombrar el tablero actual",
    deleteBoardTitle: "Eliminar el tablero actual",
    renamedBoard: (name: string) => `Renombrado a ${name}`,
    deletedBoard: (name: string) => `Se eliminó ${name}`,
    cancelBtn: "Cancelar",
    saveBtn: "Guardar",

    // Shortcut editor, source filter & indexing errors
    changeShortcutTitle: "Clic para cambiar el atajo global",
    shortcutSaved: (sc: string) => `Atajo actualizado a ${sc}`,
    shortcutLabel: "Atajo global",
    shortcutApply: "Aplicar",
    filterBySource: "Filtrar resultados por esta fuente",
    filteringSource: (name: string) => `Fuente: ${name}`,
    allSources: "Todas las fuentes",
    indexingErrorPrefix: "Error de indexación:",
    dismiss: "Cerrar",

    // SetupView
    setupTitle: "Descargar modelos de IA locales",
    setupSubtitle: "100% offline tras la instalación · verificado con SHA-256 · sin nube",
    setupReady: "Listo para descargar",
    setupOpenFovea: "Abrir Fovea",
    setupPause: "Pausar descarga",
    setupRetry: "Reintentar descarga",
    setupResume: "Reanudar descarga",
    setupDownload: (size: string) => `Descargar modelos (${size})`,
    setupSource: "Origen:",
    setupFooter: "HTTPS reanudable · Verificado con SHA-256 antes de activarse",
    stateVerified: "Verificado",
    statePending: "Pendiente",
    stateSaved: (size: string) => `${size} guardados`,
    setupCol1Title: "Inferencia local",
    setupCol1Body: "SigLIP 2 y OCR se ejecutan en tu PC sin subir archivos a la nube.",
    setupCol2Title: "Zero-Lock-In",
    setupCol2Body: "Tus capturas, PDFs y notas originales permanecen intactos en su sitio.",
    setupCol3Title: "Pesos verificados",
    setupCol3Body: "Cada artefacto supera validación SHA-256 antes de activarse.",
    setupScreenshotsTitle: "¿Vigilar capturas de Windows?",
    setupScreenshotsSubtitle:
      "Indexa nuevas capturas automáticamente en segundo plano. Los archivos originales no se mueven.",
    setupScreenshotsPathLabel: "Carpeta detectada",
    setupWatchScreenshots: "Vigilar capturas de Windows",
    setupWatchScreenshotsBusy: "Activando…",
    setupNotNow: "Ahora no",
    exportBoardMarkdownAction: "Exportar a Markdown…",
    exportBoardMarkdownTitle: "Exportar tablero espacial a Markdown",
    exportFolderMarkdown: "Exportar a Markdown…",
    exportFolderMarkdownTitle: "Exportar carpeta de Fovea a Markdown",
    activeFolderMarkdown: "Markdown…",
    exportedMarkdownToast: (n: number) =>
      `Exportados ${n} ${n === 1 ? "elemento" : "elementos"} a Markdown`,

    // Fase 3 editorial additions
    emptyCol1Title: "Añadir o pegar",
    emptyCol1Body: "Elige archivos, vigila una carpeta, arrastra o pega con Ctrl+V.",
    emptyCol2Title: "Buscar OCR y visual",
    emptyCol2Body: "Encuentra texto en capturas, PDFs escaneados o imágenes similares.",
    emptyCol3Title: "Agrupar en tablero",
    emptyCol3Body: "Fija láminas clave en un lienzo espacial WebGL2 infinito.",
    viewGrid: "Láminas",
    viewList: "Lista",
    viewToggleTitle: "Alternar vista de láminas o lista editorial (Ctrl+L)",
    colFormat: "Formato",
    colResolution: "Resolución",
    colSignal: "Señal",
    signalOcr: "OCR",
    signalVisual: "Visual",
    signalBoth: "OCR · Visual",
    signalIndex: "Índice",
    quickLook: "Vista rápida",
    quickLookClose: "Cerrar",
    quickLookHint: "←/→ navegar · Espacio / Esc cerrar",
    formatImage: "Imagen",
    formatPdf: "PDF",
    formatText: "Nota",
    alignGridBtn: "Alinear rejilla",
    alignGridTitle: "Alinear tarjetas seleccionadas en rejilla (G)",
    alignedCards: (n: number) => `${n} tarjetas alineadas en rejilla`,
    selectedCardsCount: (n: number) => `${n} seleccionadas`,
    diagnosticsHint: "Ctrl+Shift+D diagnóstico",
    hasNoteBadge: "Con nota",
    boardEmptyCol1Title: "Pegar o soltar",
    boardEmptyCol1Body: "Los archivos nuevos aparecen en el centro de tu vista actual.",
    boardEmptyCol2Title: "Seleccionar y alinear",
    boardEmptyCol2Body: "Usa Shift+Arrastrar para seleccionar varias y G para alinear.",
    boardEmptyCol3Title: "Vista persistente",
    boardEmptyCol3Body: "Cada tablero recuerda su zoom y posición de cámara.",
    colBoardFormat: "Formato",
    colBoardDim: "Dimensiones",
    shortcutsBtn: "Atajos",
    shortcutsTitle: "Atajos de teclado",
    scGroupNav: "Navegación",
    scGroupActions: "Acciones",
    scGroupWindow: "Ventana",
    scGroupCanvas: "Lienzo",
    scGroupSelection: "Selección",
    scMoveSelection: "Mover selección",
    scToggleView: "Alternar láminas y lista",
    scQuickSelect: "Elegir resultado 1 a 9",
    scQuickLook: "Abrir Vista rápida",
    scOpenItem: "Abrir elemento elegido",
    scRevealItem: "Mostrar en carpeta",
    scCopyItem: "Copiar texto extraído",
    scPasteItem: "Pegar imagen o archivos",
    scHideWindow: "Limpiar u ocultar ventana",
    scQuitApp: "Salir de Fovea",
    scPanCanvas: "Desplazar cámara",
    scZoomCanvas: "Acercar y alejar",
    scFitCanvas: "Ajustar tarjetas",
    scMarqueeSelect: "Selección por recuadro",
    scAlignGrid: "Alinear en rejilla",
    scToggleDiag: "Mostrar diagnóstico",
    boardMenuAria: "Menú de tableros",
    boardsListLabel: "Tableros",
    boardActionsLabel: "Acciones del tablero",
    changeShortcutBtn: "Editar",

    // Fase 4: Carpetas de Fovea, búsquedas fijadas, transferencia, exportación y fusión
    foldersSidebarBtn: "Carpetas",
    foldersSidebarTitle: "Mostrar u ocultar barra de carpetas (Ctrl+Shift+E)",
    sidebarAllItems: "Todo el catálogo",
    sidebarSavedSearches: "Búsquedas fijadas",
    sidebarFoveaFolders: "Carpetas de Fovea",
    sidebarDiskSources: "Fuentes en disco",
    sidebarEmptyFolders: "Crea una carpeta para agrupar archivos sin moverlos.",
    sidebarEmptySearches: "Guarda la búsqueda actual para volver en un clic.",
    newFolderBtn: "Nueva carpeta",
    folderNamePlaceholder: "Nombre de la carpeta",
    saveSearchBtn: "Fijar búsqueda",
    saveSearchTitle: "Guardar la búsqueda y filtro actuales",
    saveSearchPlaceholder: "Nombre de la búsqueda",
    folderActionsAria: "Acciones de carpeta",
    folderColorLabel: "Color de carpeta",
    colorEmerald: "Esmeralda",
    colorCobalt: "Cobalto",
    colorOchre: "Ocre",
    colorCarmine: "Carmín",
    transferFilesAction: "Transferir archivos…",
    openFolderInBoard: "Abrir en tablero",
    mergeIntoFolder: "Fusionar con carpeta…",
    exportFolderCopy: "Exportar copia a Windows…",
    deleteFolderAction: "Eliminar carpeta",
    deleteFolderConfirm: "¿Confirmar?",
    zeroLockInShort: "Los archivos originales no se mueven ni alteran.",
    folderCreated: (name: string) => `Carpeta ${name} creada`,
    folderRenamed: (name: string) => `Carpeta renombrada a ${name}`,
    folderDeleted: (name: string) => `Carpeta ${name} eliminada (archivos intactos en disco)`,
    savedSearchCreated: (name: string) => `Búsqueda ${name} fijada`,
    savedSearchRemoved: (name: string) => `Búsqueda ${name} eliminada`,
    assignedToFolder: (n: number, name: string) =>
      `${n} ${n === 1 ? "elemento añadido" : "elementos añadidos"} a ${name}`,
    removedFromFolder: (n: number, name: string) =>
      `${n} ${n === 1 ? "elemento quitado" : "elementos quitados"} de ${name}`,
    transferDone: (assigned: number, queued: number, name: string) =>
      queued > 0
        ? `${assigned} ${assigned === 1 ? "archivo vinculado" : "archivos vinculados"} a ${name} · indexando ${queued}`
        : `${assigned} ${assigned === 1 ? "archivo vinculado" : "archivos vinculados"} a ${name}`,
    exportDone: (copied: number, renamed: number, skipped: number) => {
      const parts = [`${copied} ${copied === 1 ? "archivo copiado" : "archivos copiados"}`];
      if (renamed > 0) parts.push(`${renamed} renombrados`);
      if (skipped > 0) parts.push(`${skipped} no encontrados`);
      return parts.join(" · ");
    },
    dropOntoFolderHint: (name: string) => `Suelta para vincular en ${name}`,
    addToFolderPlaceholder: "Añadir a carpeta…",
    removeFromFolderBtn: "Quitar de carpeta",
    pinSelectedBtn: "Fijar al tablero",
    pinnedBatch: (n: number) =>
      `${n} ${n === 1 ? "elemento fijado" : "elementos fijados"} al tablero`,
    itemFoldersLabel: "Carpetas",
    addFolderTagBtn: "+ Carpeta",
    mergeFoldersTitle: "Fusionar carpetas",
    mergeBoardsTitle: "Fusionar tableros",
    mergeSourceLabel: "Origen",
    mergeTargetLabel: "Destino",
    mergeAbsorbOption: "Absorber y eliminar origen",
    mergeKeepFolderOption: "Mantener carpeta origen",
    mergeKeepBoardOption: "Mantener tablero origen",
    selectedItemsCount: (n: number) => `${n} seleccionados`,
    mergeConfirmBtn: "Fusionar",
    mergeFoldersNotice:
      "Los vínculos se unen en una transacción sin duplicados. Los archivos originales en disco nunca se mueven ni modifican.",
    mergeBoardsNotice:
      "Las tarjetas de origen se colocan 120 px a la derecha del destino sin solaparse, conservando todas sus notas.",
    mergeSummaryCount: (srcCount: number, dstCount: number) =>
      `Origen: ${srcCount} · Destino: ${dstCount}`,
    mergedFoldersToast: (added: number, dups: number, total: number) =>
      `Fusionados ${added} (${dups} duplicados omitidos) · ${total} en total`,
    mergedBoardsToast: (moved: number) =>
      `${moved} ${moved === 1 ? "tarjeta fusionada" : "tarjetas fusionadas"} con separación +120 px`,
    mergeWithBoardAction: "Fusionar con otro tablero…",
    addFromFolderAction: "Traer carpeta de Fovea…",
    noFoveaFoldersYet: "Aún no hay carpetas de Fovea",
    addedFromFolderToast: (n: number, name: string) =>
      n > 0
        ? `${n} ${n === 1 ? "tarjeta añadida" : "tarjetas añadidas"} desde ${name}`
        : `Todas las tarjetas de ${name} ya están en este tablero`,
    scToggleSidebar: "Barra de carpetas",
    scMultiSelect: "Selección múltiple",
    activeFolderTransfer: "Transferir archivos",
    activeFolderBoard: "Tablero",
    activeFolderMerge: "Fusionar…",
    activeFolderExport: "Exportar…",
    mergeDialogNeedTwoFolders: "Crea al menos dos carpetas para fusionar.",
    mergeDialogNeedTwoBoards: "Crea al menos dos tableros para fusionar.",
    moreActionsAria: "Más acciones",
    addMenuAria: "Opciones para añadir",
    cardStatusIndexing: "Indexando…",
    cardStatusNoPreview: "Sin vista previa",
    loadingLabel: "Cargando…",
  },
} as const;

export function formatShortcutLabel(raw: string): string {
  return raw
    .split("+")
    .filter(Boolean)
    .map((part) => {
      const p = part.trim().toLowerCase();
      if (p === "ctrl" || p === "control") return "Ctrl";
      if (p === "alt") return "Alt";
      if (p === "shift") return "Shift";
      if (p === "space") return "Space";
      if (p === "super" || p === "meta" || p === "win") return "Win";
      return p.length === 1 ? p.toUpperCase() : p[0].toUpperCase() + p.slice(1);
    })
    .join("+");
}

export function localizeDownloadStage(stage: string, lang: LangChoice): string {
  if (lang === "en") return stage;
  switch (stage) {
    case "Ready to download":
      return "Listo para descargar";
    case "Ready":
      return "Listo";
    case "Fetching manifest":
      return "Consultando manifiesto";
    case "Downloading":
      return "Descargando";
    case "Downloading (preview)":
      return "Descargando (vista previa)";
    case "Verifying SHA-256":
      return "Verificando SHA-256";
    case "Verified":
      return "Verificado";
    case "Paused":
      return "Pausado";
    case "Error":
      return "Error";
    default:
      return stage;
  }
}

export function localizeModelRole(id: string, fallback: string, lang: LangChoice): string {
  if (lang === "en") return fallback;
  switch (id) {
    case "text_model":
      return "Codificador de texto (EN/ES/Código INT8)";
    case "tokenizer":
      return "Tokenizador podado (50k)";
    case "vision_model":
      return "Codificador visual (DirectML)";
    case "ocr_det":
      return fallback.includes("v6")
        ? "Detector OCR (PP-OCRv6 Small)"
        : "Detector OCR (PP-OCRv5)";
    case "ocr_rec":
      return fallback.includes("v6")
        ? "Reconocedor OCR (PP-OCRv6 Small EN/ES)"
        : "Reconocedor OCR (Latín EN/ES)";
    case "ocr_dict":
      return fallback.includes("v6")
        ? "Tabla de caracteres OCR (PP-OCRv6, 50 idiomas)"
        : "Tabla de caracteres OCR";
    default:
      return fallback;
  }
}

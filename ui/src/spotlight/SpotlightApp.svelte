<script lang="ts">
  import { onMount, tick } from "svelte";
  import { save } from "@tauri-apps/plugin-dialog";
  import { commands, events } from "../bindings";
  import BrandMark from "../components/BrandMark.svelte";
  import MergeDialog from "../components/MergeDialog.svelte";
  import CollectionsSidebar from "./CollectionsSidebar.svelte";
  import {
    formatShortcutLabel,
    loadSavedLang,
    saveLang,
    STRINGS,
    type LangChoice,
  } from "../i18n";
  import {
    applyThemeChoice,
    loadSavedTheme,
    normalizeTheme,
    parsePreviewThemeParam,
    THEME_STORAGE_KEY,
    type ThemeChoice,
  } from "../theme";
  import {
    formatDetailMetaSuffix,
    getCardExceptionIndicator,
    splitHighlightSegments,
  } from "./highlight";
  import {
    lacquerVar,
    rangeMultiSelect,
    toggleMultiSelect,
    uniqueAssetIdsFromSelection,
  } from "./selection";
  import type {
    AssetKind,
    CollectionColor,
    CollectionSummary,
    ImportPathsResult,
    IndexingProgress_Serialize as IndexingProgress,
    SavedSearch_Serialize as SavedSearch,
    SearchFilter_Deserialize as SearchFilter,
    SearchHit_Serialize as SearchHit,
    UnitDetail_Serialize as UnitDetail,
    WatchedRootInfo,
  } from "../bindings";

  type FilterChoice = "all" | AssetKind;
  type ViewMode = "grid" | "list";

  function loadSavedViewMode(): ViewMode {
    try {
      const saved = localStorage.getItem("fovea-spotlight-view");
      if (saved === "grid" || saved === "list") return saved;
    } catch {
      // ignore storage errors
    }
    return "grid";
  }

  const isTauri =
    typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

  const IMAGE_EXTS = new Set(["png", "jpg", "jpeg", "webp"]);

  function loadSavedSidebarOpen(): boolean {
    if (typeof window !== "undefined" && window.innerWidth < 860) return false;
    try {
      const saved = localStorage.getItem("fovea-sidebar-open");
      if (saved === "1") return true;
      if (saved === "0") return false;
    } catch {
      // ignore storage errors
    }
    return true;
  }

  let query = $state("");
  let filterKind = $state<FilterChoice>("all");
  let filterRootId = $state<number | null>(null);
  let filterCollectionId = $state<number | null>(null);
  let sidebarOpen = $state(loadSavedSidebarOpen());
  let collections = $state<CollectionSummary[]>([]);
  let savedSearches = $state<SavedSearch[]>([]);
  let multiSelectedUnitIds = $state<Set<number>>(new Set());
  let anchorIndex = $state(0);
  let dropTargetCollectionId = $state<number | null>(null);
  let mergeModal = $state<{ sourceId: number; targetId: number | null } | null>(null);
  let mergeBusy = $state(false);
  let showDetailFolderMenu = $state(false);
  let saveSearchTrigger = $state(0);
  let hits = $state<SearchHit[]>([]);
  let selectedIndex = $state(0);
  let detail = $state<UnitDetail | null>(null);
  let elapsedMs = $state(0);
  let usedSemantic = $state(false);
  let totalUnits = $state(0);
  let watchedRoots = $state<WatchedRootInfo[]>([]);
  let pickingFolder = $state(false);
  let pickingFiles = $state(false);
  let isDraggingOver = $state(false);
  let shortcutLabel = $state("Alt+Space");
  let showShortcutsPopover = $state(false);
  let showShortcutEditor = $state(false);
  let showAddMenu = $state(false);
  let showMoreActionsMenu = $state(false);
  let showActiveColMenu = $state(false);
  let shortcutDraft = $state("alt+space");
  let shortcutError = $state<string | null>(null);
  let dismissedIndexingError = $state<string | null>(null);
  let toast = $state<string | null>(null);
  let searching = $state(false);
  let hasLoadedOnce = $state(false);
  let previewLoadingDemo = $state(false);
  let viewportWidth = $state(typeof window !== "undefined" ? window.innerWidth : 1280);
  let previewPaneWidth = $state(0);
  let lastSearchedQuery = $state("");
  let errorMessage = $state<string | null>(null);
  let pastedPreviewUrl = $state<string | null>(null);
  let pastedSourcePath = $state<string | null>(null);
  let pastedBase64 = $state<string | null>(null);
  let pastedLabel = $state("Searching by pasted image similarity");
  let progress = $state<IndexingProgress | null>(null);
  let theme = $state<ThemeChoice>(loadSavedTheme());
  let lang = $state<LangChoice>(loadSavedLang());
  let viewMode = $state<ViewMode>(loadSavedViewMode());
  let quickLookOpen = $state(false);
  let previewEmptyDemo = $state(false);
  const t = $derived(STRINGS[lang]);

  let inputEl: HTMLInputElement | undefined = $state();
  let gridEl: HTMLDivElement | undefined = $state();
  let excerptEl: HTMLPreElement | undefined = $state();
  let searchTimer: ReturnType<typeof setTimeout> | null = null;
  let toastTimer: ReturnType<typeof setTimeout> | null = null;
  let lastProgressRefreshMs = 0;
  let searchToken = 0;

  const selectedHit = $derived(hits[selectedIndex] ?? null);
  const activeRoot = $derived(
    filterRootId === null ? null : watchedRoots.find((r) => r.id === filterRootId) ?? null,
  );
  const activeCollection = $derived(
    filterCollectionId === null
      ? null
      : collections.find((c) => c.id === filterCollectionId) ?? null,
  );
  const canSaveCurrentSearch = $derived(
    Boolean(
      query.trim() ||
        filterKind !== "all" ||
        filterRootId !== null ||
        filterCollectionId !== null,
    ),
  );
  const selectedAssetIds = $derived(
    uniqueAssetIdsFromSelection(hits, multiSelectedUnitIds),
  );
  const mergeOptions = $derived(
    collections.map((c) => ({
      id: c.id,
      name: c.name,
      count: c.asset_count,
      color: lacquerVar(c.color_tag),
    })),
  );
  const visibleIndexingError = $derived(
    progress?.last_error && progress.last_error !== dismissedIndexingError
      ? progress.last_error
      : null,
  );

  function basename(relPath: string): string {
    const parts = relPath.split(/[\\/]/).filter(Boolean);
    return parts[parts.length - 1] || relPath;
  }

  function isImagePath(path: string): boolean {
    const dot = path.lastIndexOf(".");
    if (dot < 0) return false;
    return IMAGE_EXTS.has(path.slice(dot + 1).toLowerCase());
  }

  function thumbUrl(size: 256 | 640, key: string): string {
    return `http://thumb.localhost/${size}/${key}.webp`;
  }

  function rgbHex(value: number | null): string {
    if (value === null || value === undefined) return "var(--surface-subtle)";
    return `#${(value & 0xffffff).toString(16).padStart(6, "0")}`;
  }

  function currentFilter(): SearchFilter {
    return {
      root_id: filterRootId,
      kind: filterKind === "all" ? null : filterKind,
      collection_id: filterCollectionId,
    };
  }

  function setSidebarOpen(next: boolean, persist = true) {
    sidebarOpen = next;
    if (persist) {
      try {
        localStorage.setItem("fovea-sidebar-open", next ? "1" : "0");
      } catch {
        // ignore storage errors
      }
    }
  }

  function clearMultiSelection() {
    if (multiSelectedUnitIds.size > 0) {
      multiSelectedUnitIds = new Set();
    }
  }

  function selectAllScope() {
    filterCollectionId = null;
    filterRootId = null;
    clearMultiSelection();
    if (typeof window !== "undefined" && window.innerWidth <= 820) {
      sidebarOpen = false;
    }
    void runSearch(query);
    inputEl?.focus();
  }

  function selectCollectionScope(collectionId: number) {
    filterCollectionId = filterCollectionId === collectionId ? null : collectionId;
    filterRootId = null;
    clearMultiSelection();
    if (typeof window !== "undefined" && window.innerWidth <= 820) {
      sidebarOpen = false;
    }
    void runSearch(query);
    inputEl?.focus();
  }

  function toggleRootFilter(rootId: number) {
    filterRootId = filterRootId === rootId ? null : rootId;
    filterCollectionId = null;
    clearMultiSelection();
    if (typeof window !== "undefined" && window.innerWidth <= 820) {
      sidebarOpen = false;
    }
    void runSearch(query);
    inputEl?.focus();
  }

  async function saveShortcut(next?: string) {
    const raw = (next ?? shortcutDraft).trim().toLowerCase();
    if (!raw) return;
    shortcutError = null;
    if (!isTauri) {
      shortcutLabel = formatShortcutLabel(raw);
      shortcutDraft = raw;
      showShortcutEditor = false;
      showToast(t.shortcutSaved(shortcutLabel));
      return;
    }
    const res = await commands.setGlobalShortcut(raw);
    if (res.status === "ok") {
      shortcutLabel = formatShortcutLabel(res.data);
      shortcutDraft = res.data;
      showShortcutEditor = false;
      showToast(t.shortcutSaved(shortcutLabel));
    } else {
      shortcutError = res.error;
    }
  }

  function showToast(msg: string) {
    toast = msg;
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      toast = null;
    }, 2800);
  }

  function setTheme(next: ThemeChoice, persist = true) {
    theme = next;
    applyThemeChoice(next, persist);
  }

  function setViewMode(next: ViewMode, persist = true) {
    viewMode = next;
    if (!persist) return;
    try {
      localStorage.setItem("fovea-spotlight-view", next);
    } catch {
      // ignore storage errors
    }
  }

  function closeAllPopovers() {
    showDetailFolderMenu = false;
    showMoreActionsMenu = false;
    showAddMenu = false;
    showActiveColMenu = false;
    showShortcutsPopover = false;
    showShortcutEditor = false;
  }

  function openQuickLook() {
    if (!detail) return;
    closeAllPopovers();
    mergeModal = null;
    quickLookOpen = true;
  }

  function openMergeModal(sourceId: number, targetId: number | null = null) {
    closeAllPopovers();
    quickLookOpen = false;
    mergeModal = { sourceId, targetId };
  }

  const detailMetaSuffix = $derived(detail ? formatDetailMetaSuffix(detail) : null);
  const activeIndexingFile = $derived(progress?.active ? progress.current_file : null);
  const indicatorsByUnit = $derived(
    new Map(hits.map((h) => [h.unit_id, getCardExceptionIndicator(h, activeIndexingFile)])),
  );
  const showSkeleton = $derived(previewLoadingDemo || (!hasLoadedOnce && searching));
  const compactInspectorActions = $derived(
    viewportWidth <= 860 || (previewPaneWidth > 0 && previewPaneWidth < 495),
  );
  const ultraCompactActions = $derived(previewPaneWidth > 0 && previewPaneWidth < 290);
  const excerptSegments = $derived(
    detail?.extracted_text ? splitHighlightSegments(detail.extracted_text, query) : [],
  );

  $effect(() => {
    const _uid = detail?.unit_id;
    const _q = query.trim();
    if (!_uid || !_q || !excerptEl) return;
    void tick().then(() => {
      const firstMark = excerptEl?.querySelector("mark.ocr-mark");
      if (firstMark instanceof HTMLElement) {
        firstMark.scrollIntoView({ block: "center" });
      }
    });
  });

  function setLang(next: LangChoice) {
    lang = next;
    saveLang(next);
  }

  async function fileToBase64(file: File): Promise<string> {
    const buf = await file.arrayBuffer();
    const bytes = new Uint8Array(buf);
    const chunkSize = 0x8000;
    let binary = "";
    for (let i = 0; i < bytes.length; i += chunkSize) {
      binary += String.fromCharCode(...bytes.subarray(i, i + chunkSize));
    }
    return btoa(binary);
  }

  function formatImportSummary(res: ImportPathsResult): string {
    const parts: string[] = [];
    if (res.folders_added > 0) {
      parts.push(
        res.folders_added === 1
          ? t.importWatchingOne
          : t.importWatchingMany(res.folders_added),
      );
    }
    if (res.files_queued > 0) {
      parts.push(
        res.files_queued === 1
          ? t.importIndexingOne
          : t.importIndexingMany(res.files_queued),
      );
    }
    if (res.files_already_indexed > 0 && res.files_queued === 0 && res.folders_added === 0) {
      parts.push(
        res.files_already_indexed === 1
          ? t.importAlreadyOne
          : t.importAlreadyMany(res.files_already_indexed),
      );
    }
    if (parts.length === 0) {
      if (res.unsupported_skipped > 0) {
        return t.importNoSupported;
      }
      return t.importNothingNew;
    }
    if (res.unsupported_skipped > 0) {
      parts.push(t.importSkipped(res.unsupported_skipped));
    }
    return parts.join(" · ");
  }

  // Safe static preview fixture shown ONLY when opened outside Tauri (e.g. browser visual QA).
  function makePreviewDemo(): { hits: SearchHit[]; details: Record<number, UnitDetail> } {
    const escXml = (s: string) =>
      s.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
    const svgPlate = (bg: string, fg: string, title: string, lines: string[]) => {
      const body = lines
        .map(
          (l, idx) =>
            `<text x="24" y="${108 + idx * 32}" fill="${fg}" font-family="Consolas,monospace" font-size="18">${escXml(l)}</text>`,
        )
        .join("");
      return `data:image/svg+xml;utf8,${encodeURIComponent(
        `<svg xmlns="http://www.w3.org/2000/svg" width="640" height="480" viewBox="0 0 640 480">
          <rect width="640" height="480" fill="${bg}"/>
          <rect x="0" y="0" width="640" height="48" fill="#232622"/>
          <text x="24" y="30" fill="#ECEAE4" font-family="Segoe UI,sans-serif" font-size="16" font-weight="600">${escXml(title)}</text>
          ${body}
        </svg>`,
      )}`;
    };

    const hitsData: SearchHit[] = [
      {
        unit_id: 1,
        asset_id: 1,
        root_id: 1,
        rel_path: "crates/core-inference/env.rs",
        kind: "image",
        unit_index: 0,
        score: 0.032,
        rank_vec: 1,
        rank_lex: 1,
        thumb_key: svgPlate(
          "#1B1D1A",
          "#4CA98A",
          "code_01_rust_directml.png",
          [
            "Session::builder(&env)?",
            "  .with_memory_pattern(false)?",
            "  .with_parallel_execution(false)?",
            "  .commit_from_file(model_path)?;",
          ],
        ),
        dominant_rgb: 0x1b1d1a,
        snippet:
          "DirectML session builder configured with memory pattern disabled, parallel execution off, and commit_from_file for stable GPU inference on Windows.\n\nWhen FOVEA_FORCE_CPU=1 is active, session initialization skips DirectML and binds strictly to AVX2 CPU execution without altering indexed vectors.",
      },
      {
        unit_id: 2,
        asset_id: 2,
        root_id: 1,
        rel_path: "diagrams/ingestion_pipeline.png",
        kind: "image",
        unit_index: 0,
        score: 0.029,
        rank_vec: 2,
        rank_lex: 3,
        thumb_key: svgPlate(
          "#F3F1EC",
          "#1F5E4B",
          "Ingestion Pipeline",
          [
            "[ NTFS Watcher ]  ->  [ Queue <= 4 ]",
            "[ Worker FP16  ]  ->  [ SQLite WAL ]",
            "Zero-Lock-In · 60s idle unload",
          ],
        ),
        dominant_rgb: 0xf3f1ec,
        snippet: "Ingestion pipeline diagram from NTFS watcher to SQLite WAL.",
      },
      {
        unit_id: 3,
        asset_id: 3,
        root_id: 1,
        rel_path: "specs/architecture_diagrams.pdf",
        kind: "pdf",
        unit_index: 1,
        score: 0.027,
        rank_vec: 3,
        rank_lex: 2,
        thumb_key: svgPlate(
          "#FAF9F6",
          "#171816",
          "architecture_diagrams.pdf (p. 2)",
          [
            "Vector Pipeline & Memory Curve",
            "Worker Peak: 680.4 MB (< 1.2 GB)",
            "Idle Tray Target: < 80 MB",
          ],
        ),
        dominant_rgb: 0xfaf9f6,
        snippet: "Vector pipeline diagram and worker memory lifecycle curve.",
      },
      {
        unit_id: 4,
        asset_id: 4,
        root_id: 1,
        rel_path: "notes/release_notes.md",
        kind: "text",
        unit_index: 0,
        score: 0.024,
        rank_vec: null,
        rank_lex: 4,
        thumb_key: null,
        dominant_rgb: null,
        snippet:
          "Local-first multimodal retrieval under 15 ms using SQLite WAL, FTS5 BM25, usearch HNSW mmap, and disposable workers.",
      },
      {
        unit_id: 5,
        asset_id: 5,
        root_id: 1,
        rel_path: "sql/schema_wal.png",
        kind: "image",
        unit_index: 0,
        score: 0.022,
        rank_vec: 5,
        rank_lex: 5,
        thumb_key: svgPlate(
          "#1B1D1A",
          "#ECEAE4",
          "code_04_sql_schema.png",
          [
            "PRAGMA journal_mode = WAL;",
            "CREATE VIRTUAL TABLE units_fts",
            "  USING fts5(extracted_text);",
          ],
        ),
        dominant_rgb: 0x1b1d1a,
        snippet: "SQLite WAL canonical schema with contentless FTS5 index.",
      },
      {
        unit_id: 6,
        asset_id: 6,
        root_id: 1,
        rel_path: "charts/ram_curve.png",
        kind: "image",
        unit_index: 0,
        score: 0.019,
        rank_vec: 6,
        rank_lex: null,
        thumb_key: svgPlate(
          "#EAE6DD",
          "#1F5E4B",
          "chart_02_ram_curve.png",
          [
            "Idle: 4.39 MB CLI private",
            "Search 100k: 12.02 ms hybrid",
            "Worker exit frees 100% Arc RAM",
          ],
        ),
        dominant_rgb: 0xeae6dd,
        snippet: "Private RAM lifecycle across idle, indexing, and worker shutdown.",
      },
    ];

    const details: Record<number, UnitDetail> = {};
    const demoCollectionMap: Record<number, number[]> = {
      1: [1, 2],
      2: [1],
      3: [1, 3],
      4: [2],
      5: [2],
      6: [3],
    };
    for (const h of hitsData) {
      details[h.unit_id] = {
        unit_id: h.unit_id,
        asset_id: h.asset_id,
        abs_path: `C:\\Users\\demo\\Docs\\${h.rel_path.replaceAll("/", "\\")}`,
        rel_path: h.rel_path,
        kind: h.kind,
        unit_index: h.unit_index,
        page_count: h.kind === "pdf" ? 3 : null,
        width: h.kind === "text" ? null : 1280,
        height: h.kind === "text" ? null : 720,
        thumb_key: h.thumb_key,
        dominant_rgb: h.dominant_rgb,
        extracted_text: h.snippet,
        collection_ids: demoCollectionMap[h.asset_id] ?? [],
      };
    }
    return { hits: hitsData, details };
  }

  let demoData: { hits: SearchHit[]; details: Record<number, UnitDetail> } | null = null;

  function initPreviewFixtures() {
    if (!demoData) demoData = makePreviewDemo();
    const now = Date.now();
    collections = [
      { id: 1, name: "Arquitectura Core", color_tag: "emerald", asset_count: 3, created_ms: now, updated_ms: now },
      { id: 2, name: "Referencias SQL", color_tag: "cobalt", asset_count: 3, created_ms: now, updated_ms: now },
      { id: 3, name: "Benchmarks RAM", color_tag: "ochre", asset_count: 2, created_ms: now, updated_ms: now },
      { id: 4, name: "Por revisar", color_tag: "carmine", asset_count: 0, created_ms: now, updated_ms: now },
    ];
    savedSearches = [
      { id: 1, name: "DirectML + Rust", query: "DirectML", kind: "image", root_id: null, collection_id: 1, created_ms: now, updated_ms: now },
      { id: 2, name: "PDFs arquitectura", query: "pipeline", kind: "pdf", root_id: null, collection_id: null, created_ms: now, updated_ms: now },
    ];
    watchedRoots = [
      { id: 1, path: "C:\\Users\\demo\\Pictures\\Capturas", enabled: true, asset_count: 5 },
      { id: 2, path: "C:\\Users\\demo\\Documents\\Specs", enabled: false, asset_count: 1 },
    ];
  }

  function resolveImageSrc(size: 256 | 640, key: string): string {
    if (key.startsWith("data:")) return key;
    return thumbUrl(size, key);
  }

  async function refreshAppStatus() {
    if (!isTauri) return;
    try {
      const res = await commands.getAppStatus();
      if (res.status === "ok") {
        shortcutLabel = formatShortcutLabel(res.data.shortcut);
        if (!showShortcutEditor) {
          shortcutDraft = res.data.shortcut;
        }
        totalUnits = res.data.total_units;
        watchedRoots = res.data.watched_roots;
      }
    } catch {
      // ignore transient status errors
    }
  }

  async function refreshCollections() {
    if (!isTauri) return;
    try {
      const [colRes, ssRes] = await Promise.all([
        commands.listCollections(),
        commands.listSavedSearches(),
      ]);
      if (colRes.status === "ok") {
        collections = colRes.data;
        if (
          filterCollectionId !== null &&
          !collections.some((c) => c.id === filterCollectionId)
        ) {
          filterCollectionId = null;
        }
      }
      if (ssRes.status === "ok") {
        savedSearches = ssRes.data;
      }
    } catch {
      // ignore transient errors
    }
  }

  async function createCollectionAction(name: string, color: CollectionColor) {
    if (!isTauri) {
      const now = Date.now();
      const id = collections.reduce((m, c) => Math.max(m, c.id), 0) + 1;
      collections = [
        { id, name, color_tag: color, asset_count: 0, created_ms: now, updated_ms: now },
        ...collections,
      ];
      showToast(t.folderCreated(name));
      return;
    }
    const res = await commands.createCollection(name, color);
    if (res.status === "ok") {
      await refreshCollections();
      showToast(t.folderCreated(res.data.name));
    } else {
      errorMessage = res.error;
    }
  }

  async function renameCollectionAction(collectionId: number, name: string) {
    if (!isTauri) {
      collections = collections.map((c) => (c.id === collectionId ? { ...c, name } : c));
      showToast(t.folderRenamed(name));
      return;
    }
    const res = await commands.renameCollection(collectionId, name);
    if (res.status === "ok") {
      await refreshCollections();
      showToast(t.folderRenamed(res.data.name));
    } else {
      errorMessage = res.error;
    }
  }

  async function setCollectionColorAction(collectionId: number, color: CollectionColor) {
    if (!isTauri) {
      collections = collections.map((c) =>
        c.id === collectionId ? { ...c, color_tag: color } : c,
      );
      return;
    }
    const res = await commands.setCollectionColor(collectionId, color);
    if (res.status === "ok") {
      await refreshCollections();
    } else {
      errorMessage = res.error;
    }
  }

  async function deleteCollectionAction(collectionId: number) {
    const targetName = collections.find((c) => c.id === collectionId)?.name ?? "";
    if (!isTauri) {
      collections = collections.filter((c) => c.id !== collectionId);
      if (filterCollectionId === collectionId) filterCollectionId = null;
      showToast(t.folderDeleted(targetName));
      return;
    }
    const res = await commands.deleteCollection(collectionId);
    if (res.status === "ok") {
      if (filterCollectionId === collectionId) {
        filterCollectionId = null;
        void runSearch(query);
      }
      await refreshCollections();
      if (detail) await loadDetail(detail.unit_id);
      showToast(t.folderDeleted(targetName));
    } else {
      errorMessage = res.error;
    }
  }

  async function assignAssetsAction(collectionId: number, assetIds: number[]) {
    if (assetIds.length === 0) return;
    const colName = collections.find((c) => c.id === collectionId)?.name ?? "";
    if (!isTauri) {
      if (demoData) {
        for (const d of Object.values(demoData.details)) {
          if (assetIds.includes(d.asset_id) && !d.collection_ids.includes(collectionId)) {
            d.collection_ids = [...d.collection_ids, collectionId];
          }
        }
        if (detail) {
          detail = demoData.details[detail.unit_id] ?? detail;
        }
      }
      clearMultiSelection();
      showToast(t.assignedToFolder(assetIds.length, colName));
      return;
    }
    const res = await commands.assignAssetsToCollection(collectionId, assetIds);
    if (res.status === "ok") {
      clearMultiSelection();
      await refreshCollections();
      if (detail) await loadDetail(detail.unit_id);
      if (filterCollectionId === collectionId) void runSearch(query);
      showToast(t.assignedToFolder(assetIds.length, colName));
    } else {
      errorMessage = res.error;
    }
  }

  async function removeAssetsFromActiveCollection(assetIds: number[]) {
    if (filterCollectionId === null || assetIds.length === 0) return;
    const cid = filterCollectionId;
    const colName = collections.find((c) => c.id === cid)?.name ?? "";
    if (!isTauri) {
      if (demoData) {
        for (const d of Object.values(demoData.details)) {
          if (assetIds.includes(d.asset_id)) {
            d.collection_ids = d.collection_ids.filter((id) => id !== cid);
          }
        }
      }
      clearMultiSelection();
      void runSearch(query);
      showToast(t.removedFromFolder(assetIds.length, colName));
      return;
    }
    const res = await commands.removeAssetsFromCollection(cid, assetIds);
    if (res.status === "ok") {
      clearMultiSelection();
      await refreshCollections();
      if (detail) await loadDetail(detail.unit_id);
      void runSearch(query);
      showToast(t.removedFromFolder(assetIds.length, colName));
    } else {
      errorMessage = res.error;
    }
  }

  async function toggleDetailCollection(collectionId: number) {
    if (!detail) return;
    const has = detail.collection_ids.includes(collectionId);
    const colName = collections.find((c) => c.id === collectionId)?.name ?? "";
    if (!isTauri) {
      const nextIds = has
        ? detail.collection_ids.filter((id) => id !== collectionId)
        : [...detail.collection_ids, collectionId];
      if (demoData && demoData.details[detail.unit_id]) {
        demoData.details[detail.unit_id].collection_ids = nextIds;
      }
      detail = { ...detail, collection_ids: nextIds };
      showToast(
        has ? t.removedFromFolder(1, colName) : t.assignedToFolder(1, colName),
      );
      return;
    }
    const res = has
      ? await commands.removeAssetsFromCollection(collectionId, [detail.asset_id])
      : await commands.assignAssetsToCollection(collectionId, [detail.asset_id]);
    if (res.status === "ok") {
      await refreshCollections();
      await loadDetail(detail.unit_id);
      if (filterCollectionId === collectionId) void runSearch(query);
      showToast(
        has ? t.removedFromFolder(1, colName) : t.assignedToFolder(1, colName),
      );
    } else {
      errorMessage = res.error;
    }
  }

  async function transferPathsIntoCollection(collectionId: number, paths: string[]) {
    if (!isTauri || paths.length === 0) return;
    const colName = collections.find((c) => c.id === collectionId)?.name ?? "";
    const res = await commands.transferPathsToCollection(collectionId, paths);
    if (res.status === "ok") {
      await refreshAppStatus();
      await refreshCollections();
      if (filterCollectionId === collectionId || filterCollectionId === null) {
        void runSearch(query);
      }
      showToast(t.transferDone(res.data.assigned_count, res.data.files_queued, colName));
    } else {
      errorMessage = res.error;
    }
  }

  async function pickFilesIntoCollection(collectionId: number) {
    if (!isTauri) {
      showToast("Preview mode: file picker disabled");
      return;
    }
    const colName = collections.find((c) => c.id === collectionId)?.name ?? "";
    const res = await commands.pickFilesForCollection(collectionId, lang);
    if (res.status === "ok" && res.data) {
      await refreshAppStatus();
      await refreshCollections();
      if (filterCollectionId === collectionId) void runSearch(query);
      showToast(t.transferDone(res.data.assigned_count, res.data.files_queued, colName));
    } else if (res.status === "error") {
      errorMessage = res.error;
    }
  }

  function sanitizeMdFilename(name: string, fallback: string): string {
    const cleaned = name.replaceAll(/[\\/:*?"<>|]+/g, "-").trim();
    return `${cleaned || fallback}.md`;
  }

  async function exportCollectionMarkdownAction(collectionId: number) {
    const col = collections.find((c) => c.id === collectionId);
    if (!isTauri) {
      showToast(t.exportedMarkdownToast(col?.asset_count ?? 0));
      return;
    }
    try {
      const targetPath = await save({
        title: t.exportFolderMarkdownTitle,
        defaultPath: sanitizeMdFilename(col?.name ?? "", "fovea-folder"),
        filters: [{ name: "Markdown", extensions: ["md"] }],
      });
      if (!targetPath) return;
      const res = await commands.exportCollectionMarkdown(collectionId, targetPath);
      if (res.status === "ok") {
        showToast(t.exportedMarkdownToast(res.data.item_count));
      } else {
        errorMessage = res.error;
      }
    } catch (err) {
      errorMessage = err instanceof Error ? err.message : String(err);
    }
  }

  async function exportCollectionAction(collectionId: number) {
    if (!isTauri) {
      showToast("Preview mode: export disabled");
      return;
    }
    const res = await commands.exportCollectionToFolder(collectionId, lang);
    if (res.status === "ok" && res.data) {
      showToast(
        t.exportDone(
          res.data.copied_count,
          res.data.renamed_collisions,
          res.data.skipped_missing,
        ),
      );
    } else if (res.status === "error") {
      errorMessage = res.error;
    }
  }

  async function openCollectionInBoardAction(collectionId: number) {
    if (!isTauri) {
      window.location.href = "/?view=canvas";
      return;
    }
    const res = await commands.openCollectionInBoard(collectionId);
    if (res.status === "error") {
      errorMessage = res.error;
    }
  }

  async function confirmMergeCollections(
    sourceId: number,
    targetId: number,
    keepSource: boolean,
  ) {
    if (!isTauri) {
      mergeModal = null;
      showToast(t.mergedFoldersToast(2, 1, 4));
      return;
    }
    mergeBusy = true;
    try {
      const res = await commands.mergeCollections(sourceId, targetId, keepSource);
      if (res.status === "ok") {
        mergeModal = null;
        if (!keepSource && filterCollectionId === sourceId) {
          filterCollectionId = targetId;
        }
        await refreshCollections();
        if (detail) await loadDetail(detail.unit_id);
        void runSearch(query);
        showToast(
          t.mergedFoldersToast(
            res.data.merged_count,
            res.data.duplicate_count,
            res.data.total_after,
          ),
        );
      } else {
        errorMessage = res.error;
      }
    } finally {
      mergeBusy = false;
    }
  }

  async function pinBatchToBoard() {
    const unitIds = Array.from(multiSelectedUnitIds);
    if (unitIds.length === 0) return;
    if (!isTauri) {
      showToast(t.pinnedBatch(unitIds.length));
      return;
    }
    const res = await commands.pinUnitsToBoard(unitIds, null);
    if (res.status === "ok") {
      clearMultiSelection();
      showToast(t.pinnedBatch(res.data));
    } else {
      errorMessage = res.error;
    }
  }

  async function createSavedSearchAction(name: string) {
    if (!isTauri) {
      const now = Date.now();
      savedSearches = [
        {
          id: savedSearches.reduce((m, s) => Math.max(m, s.id), 0) + 1,
          name,
          query: query.trim(),
          kind: filterKind === "all" ? null : filterKind,
          root_id: filterRootId,
          collection_id: filterCollectionId,
          created_ms: now,
          updated_ms: now,
        },
        ...savedSearches,
      ];
      showToast(t.savedSearchCreated(name));
      return;
    }
    const res = await commands.createSavedSearch(name, query.trim(), currentFilter());
    if (res.status === "ok") {
      await refreshCollections();
      showToast(t.savedSearchCreated(res.data.name));
    } else {
      errorMessage = res.error;
    }
  }

  async function applySavedSearchAction(saved: SavedSearch) {
    query = saved.query;
    filterKind = saved.kind ?? "all";
    filterRootId = saved.root_id;
    filterCollectionId = saved.collection_id;
    clearMultiSelection();
    if (typeof window !== "undefined" && window.innerWidth <= 820) {
      sidebarOpen = false;
    }
    await runSearch(saved.query);
    inputEl?.focus();
  }

  async function deleteSavedSearchAction(id: number) {
    const name = savedSearches.find((s) => s.id === id)?.name ?? "";
    if (!isTauri) {
      savedSearches = savedSearches.filter((s) => s.id !== id);
      showToast(t.savedSearchRemoved(name));
      return;
    }
    const res = await commands.deleteSavedSearch(id);
    if (res.status === "ok") {
      await refreshCollections();
      showToast(t.savedSearchRemoved(name));
    } else {
      errorMessage = res.error;
    }
  }

  async function runSearch(text: string) {
    const token = ++searchToken;
    errorMessage = null;
    searching = true;

    if (!isTauri) {
      if (previewEmptyDemo) {
        hits = [];
        selectedIndex = 0;
        elapsedMs = 0;
        usedSemantic = false;
        totalUnits = 0;
        detail = null;
        lastSearchedQuery = text.trim();
        searching = false;
        return;
      }
      if (!demoData) demoData = makePreviewDemo();
      const q = text.trim().toLowerCase();
      const f = currentFilter();
      const filtered = demoData.hits.filter((h) => {
        if (f.kind && h.kind !== f.kind) return false;
        if (f.collection_id !== null && f.collection_id !== undefined) {
          const det = demoData?.details[h.unit_id];
          if (!det || !det.collection_ids.includes(f.collection_id)) return false;
        }
        if (!q) return true;
        return (
          h.rel_path.toLowerCase().includes(q) ||
          h.snippet.toLowerCase().includes(q)
        );
      });
      hits = filtered;
      selectedIndex = 0;
      elapsedMs = q ? 11.4 : 1.2;
      usedSemantic = Boolean(q);
      totalUnits = demoData.hits.length;
      detail = filtered[0] ? demoData.details[filtered[0].unit_id] : null;
      lastSearchedQuery = text.trim();
      hasLoadedOnce = true;
      searching = false;
      return;
    }

    try {
      const res = await commands.searchAssets(text, currentFilter(), 60);
      if (token !== searchToken) return;
      if (res.status === "error") {
        errorMessage = res.error;
        return;
      }
      hits = res.data.hits;
      elapsedMs = res.data.elapsed_ms ?? 0;
      usedSemantic = res.data.used_semantic;
      totalUnits = res.data.total_indexed_units;
      lastSearchedQuery = text.trim();
      selectedIndex = 0;
      await loadDetail(hits[0]?.unit_id ?? null);
    } catch (err) {
      if (token === searchToken) {
        errorMessage = err instanceof Error ? err.message : String(err);
      }
    } finally {
      if (token === searchToken) {
        hasLoadedOnce = true;
        searching = false;
      }
    }
  }

  function scheduleSearch(text: string) {
    if (searchTimer) clearTimeout(searchTimer);
    searchTimer = setTimeout(() => {
      void runSearch(text);
    }, text.trim() ? 160 : 0);
  }

  function resetSearchAndFilter() {
    query = "";
    filterKind = "all";
    filterRootId = null;
    filterCollectionId = null;
    clearMultiSelection();
    clearVisualStripOnly();
    void runSearch("");
    inputEl?.focus();
  }

  async function loadDetail(unitId: number | null) {
    if (unitId === null) {
      detail = null;
      return;
    }
    if (!isTauri) {
      detail = demoData?.details[unitId] ?? null;
      return;
    }
    const res = await commands.getUnitDetail(unitId);
    if (res.status === "ok") {
      detail = res.data;
    }
  }

  async function selectIndex(next: number) {
    if (hits.length === 0) return;
    const clamped = Math.max(0, Math.min(hits.length - 1, next));
    if (clamped === selectedIndex && detail?.unit_id === hits[clamped].unit_id) return;
    selectedIndex = clamped;
    anchorIndex = clamped;
    await loadDetail(hits[clamped].unit_id);
    await tick();
    const active = gridEl?.querySelector(`[data-plate-idx="${clamped}"]`);
    active?.scrollIntoView({ block: "nearest" });
  }

  async function handlePlateClick(ev: MouseEvent, idx: number, hit: SearchHit) {
    if (ev.shiftKey) {
      const ordered = hits.map((h) => h.unit_id);
      multiSelectedUnitIds = rangeMultiSelect(ordered, anchorIndex, idx);
      selectedIndex = idx;
      await loadDetail(hit.unit_id);
      return;
    }
    if (ev.ctrlKey || ev.metaKey) {
      const currentActiveUid = hits[selectedIndex]?.unit_id ?? null;
      multiSelectedUnitIds = toggleMultiSelect(
        multiSelectedUnitIds,
        hit.unit_id,
        currentActiveUid,
      );
      selectedIndex = idx;
      anchorIndex = idx;
      await loadDetail(hit.unit_id);
      return;
    }
    clearMultiSelection();
    await selectIndex(idx);
  }

  function handlePlateDragStart(ev: DragEvent, hit: SearchHit) {
    const ids =
      multiSelectedUnitIds.has(hit.unit_id) && multiSelectedUnitIds.size > 0
        ? uniqueAssetIdsFromSelection(hits, multiSelectedUnitIds)
        : [hit.asset_id];
    ev.dataTransfer?.setData("application/x-fovea-assets", JSON.stringify(ids));
    if (ev.dataTransfer) {
      ev.dataTransfer.effectAllowed = "copy";
    }
  }

  async function openSelected() {
    if (!selectedHit) return;
    if (!isTauri) {
      showToast("Preview mode: open action disabled");
      return;
    }
    const res = await commands.openUnit(selectedHit.unit_id);
    if (res.status === "error") errorMessage = res.error;
  }

  async function pinSelectedToBoard() {
    if (!selectedHit) return;
    if (!isTauri) {
      showToast("Preview mode: pin disabled");
      return;
    }
    const res = await commands.pinUnitToBoard(selectedHit.unit_id, null);
    if (res.status === "ok") {
      showToast(t.pinnedToBoard);
    } else {
      errorMessage = res.error;
    }
  }

  async function openBoardWindow() {
    if (!isTauri) {
      window.location.href = "/?view=canvas";
      return;
    }
    errorMessage = null;
    try {
      const res = await commands.openCanvas(null);
      if (res.status === "error") {
        errorMessage = res.error;
      }
    } catch (err) {
      errorMessage = err instanceof Error ? err.message : String(err);
    }
  }

  async function revealSelected() {
    if (!selectedHit || !isTauri) return;
    const res = await commands.revealUnit(selectedHit.unit_id);
    if (res.status === "error") errorMessage = res.error;
  }

  async function copySelected() {
    if (!selectedHit) return;
    if (!isTauri) {
      showToast("Copied excerpt");
      return;
    }
    const res = await commands.copyUnitText(selectedHit.unit_id);
    if (res.status === "ok") {
      showToast(res.data);
    } else {
      errorMessage = res.error;
    }
  }

  async function addFiles() {
    if (!isTauri) {
      showToast("Preview mode: file picker disabled");
      return;
    }
    if (pickingFiles) return;
    pickingFiles = true;
    errorMessage = null;
    try {
      const res = await commands.pickFilesAndAdd(null, lang);
      if (res.status === "ok") {
        if (res.data) {
          clearVisualStripOnly();
          showToast(formatImportSummary(res.data));
          await refreshAppStatus();
          void runSearch(query);
        }
      } else {
        errorMessage = res.error;
      }
    } catch (err) {
      errorMessage = err instanceof Error ? err.message : String(err);
    } finally {
      pickingFiles = false;
      inputEl?.focus();
    }
  }

  async function addFolder() {
    if (!isTauri) {
      showToast("Preview mode: folder picker disabled");
      return;
    }
    if (pickingFolder) return;
    pickingFolder = true;
    errorMessage = null;
    try {
      const res = await commands.pickFolderAndAdd(lang);
      if (res.status === "ok") {
        if (res.data) {
          showToast(t.watchingScanning(basename(res.data.path)));
          await refreshAppStatus();
          void runSearch(query);
        }
      } else {
        errorMessage = res.error;
      }
    } catch (err) {
      errorMessage = err instanceof Error ? err.message : String(err);
    } finally {
      pickingFolder = false;
      inputEl?.focus();
    }
  }

  async function removeFolder(rootId: number, path: string) {
    if (!isTauri) return;
    errorMessage = null;
    try {
      const res = await commands.removeWatchedFolder(rootId);
      if (res.status === "ok") {
        if (filterRootId === rootId) {
          filterRootId = null;
        }
        showToast(t.removedSource(basename(path)));
        await refreshAppStatus();
        void runSearch(query);
      } else {
        errorMessage = res.error;
      }
    } catch (err) {
      errorMessage = err instanceof Error ? err.message : String(err);
    }
  }

  async function importLocalPaths(paths: string[]) {
    if (!isTauri || paths.length === 0) return;
    errorMessage = null;
    try {
      const res = await commands.importPaths(paths, null);
      if (res.status === "ok") {
        clearVisualStripOnly();
        showToast(formatImportSummary(res.data));
        await refreshAppStatus();
        void runSearch(query);
      } else {
        errorMessage = res.error;
      }
    } catch (err) {
      errorMessage = err instanceof Error ? err.message : String(err);
    }
  }

  function clearVisualStripOnly() {
    if (pastedPreviewUrl) {
      URL.revokeObjectURL(pastedPreviewUrl);
      pastedPreviewUrl = null;
    }
    pastedSourcePath = null;
    pastedBase64 = null;
  }

  function clearVisualSearch() {
    clearVisualStripOnly();
    void runSearch(query);
  }

  async function indexCurrentPastedImage() {
    if (!isTauri) return;
    errorMessage = null;
    try {
      if (pastedSourcePath) {
        await importLocalPaths([pastedSourcePath]);
        return;
      }
      const res = await commands.saveClipboardImageAndIndex(
        pastedBase64,
        null,
        filterCollectionId,
      );
      if (res.status === "ok") {
        clearVisualStripOnly();
        showToast(t.savedClipIndexing);
        await refreshAppStatus();
        void runSearch(query);
      } else {
        errorMessage = res.error;
      }
    } catch (err) {
      errorMessage = err instanceof Error ? err.message : String(err);
    }
  }

  async function handleSmartClipboardPaste(event?: ClipboardEvent) {
    if (!isTauri) {
      const items = event?.clipboardData?.items;
      if (!items) return;
      for (const item of items) {
        if (item.type.startsWith("image/")) {
          event?.preventDefault();
          const file = item.getAsFile();
          if (!file) return;
          clearVisualStripOnly();
          pastedPreviewUrl = URL.createObjectURL(file);
          showToast("Visual query preview");
          return;
        }
      }
      return;
    }

    errorMessage = null;
    let domImageFile: File | null = null;
    const items = event?.clipboardData?.items;
    if (items) {
      for (const item of items) {
        if (item.type.startsWith("image/")) {
          domImageFile = item.getAsFile();
          break;
        }
      }
    }

    let inspection = { file_paths: [] as string[], has_bitmap: false };
    try {
      const res = await commands.inspectClipboard();
      if (res.status === "ok") {
        inspection = res.data;
      }
    } catch {
      // Fall back to DOM clipboard image below.
    }

    if (inspection.file_paths.length >= 2) {
      if (filterCollectionId !== null) {
        await transferPathsIntoCollection(filterCollectionId, inspection.file_paths);
      } else {
        await importLocalPaths(inspection.file_paths);
      }
      return;
    }

    if (inspection.file_paths.length === 1) {
      const singlePath = inspection.file_paths[0];
      if (filterCollectionId !== null || totalUnits === 0 || !isImagePath(singlePath)) {
        if (filterCollectionId !== null) {
          await transferPathsIntoCollection(filterCollectionId, [singlePath]);
        } else {
          await importLocalPaths([singlePath]);
        }
        return;
      }
      clearVisualStripOnly();
      pastedSourcePath = singlePath;
      pastedLabel = t.visualMatchFor(basename(singlePath));
      if (domImageFile) {
        pastedPreviewUrl = URL.createObjectURL(domImageFile);
      }
      const res = await commands.searchByImagePath(singlePath, currentFilter(), 60);
      if (res.status === "ok") {
        hits = res.data.hits;
        elapsedMs = res.data.elapsed_ms ?? 0;
        usedSemantic = true;
        selectedIndex = 0;
        await loadDetail(hits[0]?.unit_id ?? null);
      } else {
        errorMessage = res.error;
      }
      return;
    }

    if (domImageFile || inspection.has_bitmap) {
      const b64 = domImageFile ? await fileToBase64(domImageFile) : null;
      if (totalUnits === 0) {
        const res = await commands.saveClipboardImageAndIndex(b64, null, filterCollectionId);
        if (res.status === "ok") {
          clearVisualStripOnly();
          showToast(t.savedClipboardIndexing);
          await refreshAppStatus();
          void runSearch(query);
        } else {
          errorMessage = res.error;
        }
        return;
      }

      clearVisualStripOnly();
      pastedBase64 = b64;
      pastedLabel = t.visualSearchDefault;
      if (domImageFile) {
        pastedPreviewUrl = URL.createObjectURL(domImageFile);
      }
      const res = b64
        ? await commands.searchByImageBytes(b64, currentFilter(), 60)
        : await commands.searchByClipboardImage(currentFilter(), 60);
      if (res.status === "ok") {
        hits = res.data.hits;
        elapsedMs = res.data.elapsed_ms ?? 0;
        usedSemantic = true;
        selectedIndex = 0;
        await loadDetail(hits[0]?.unit_id ?? null);
      } else {
        errorMessage = res.error;
      }
    }
  }

  function handlePaste(event: ClipboardEvent) {
    const dt = event.clipboardData;
    const plainText = dt?.getData("text/plain") ?? "";
    const hasFilesOrImages =
      (dt?.files && dt.files.length > 0) ||
      Array.from(dt?.items ?? []).some(
        (i) => i.kind === "file" || i.type.startsWith("image/"),
      );

    if (document.activeElement === inputEl && plainText.length > 0 && !hasFilesOrImages) {
      return;
    }

    if (hasFilesOrImages || plainText.length === 0) {
      event.preventDefault();
      void handleSmartClipboardPaste(event);
    }
  }

  function gridColumns(): number {
    if (!gridEl) return 3;
    const tpl = getComputedStyle(gridEl).gridTemplateColumns;
    const count = tpl.split(" ").filter(Boolean).length;
    return Math.max(1, count);
  }

  function handleKeydown(event: KeyboardEvent) {
    if (event.key.toLowerCase() === "q" && (event.ctrlKey || event.metaKey)) {
      event.preventDefault();
      if (isTauri) {
        void commands.quitApp();
      }
      return;
    }

    if (event.key.toLowerCase() === "v" && (event.ctrlKey || event.metaKey)) {
      if (document.activeElement !== inputEl) {
        event.preventDefault();
        void handleSmartClipboardPaste();
        return;
      }
    }

    if (event.key.toLowerCase() === "l" && (event.ctrlKey || event.metaKey)) {
      event.preventDefault();
      setViewMode(viewMode === "grid" ? "list" : "grid");
      return;
    }

    if (event.key.toLowerCase() === "e" && (event.ctrlKey || event.metaKey) && event.shiftKey) {
      event.preventDefault();
      setSidebarOpen(!sidebarOpen);
      return;
    }

    if ((event.ctrlKey || event.metaKey) && event.key >= "1" && event.key <= "9") {
      const idx = Number.parseInt(event.key, 10) - 1;
      if (idx < hits.length) {
        event.preventDefault();
        void selectIndex(idx);
      }
      return;
    }

    if (event.code === "Space" && event.ctrlKey && detail) {
      event.preventDefault();
      if (quickLookOpen) {
        quickLookOpen = false;
      } else {
        openQuickLook();
      }
      return;
    }

    if (event.key === "Escape") {
      event.preventDefault();
      if (mergeModal) {
        mergeModal = null;
      } else if (showDetailFolderMenu) {
        showDetailFolderMenu = false;
      } else if (showMoreActionsMenu) {
        showMoreActionsMenu = false;
      } else if (showAddMenu) {
        showAddMenu = false;
      } else if (showActiveColMenu) {
        showActiveColMenu = false;
      } else if (quickLookOpen) {
        quickLookOpen = false;
      } else if (multiSelectedUnitIds.size > 0) {
        clearMultiSelection();
      } else if (showShortcutEditor) {
        showShortcutEditor = false;
        shortcutError = null;
      } else if (showShortcutsPopover) {
        showShortcutsPopover = false;
      } else if (pastedPreviewUrl || pastedSourcePath || pastedBase64) {
        clearVisualSearch();
      } else if (query.trim()) {
        query = "";
        void runSearch("");
      } else if (isTauri) {
        void commands.dismissSpotlight();
      }
      return;
    }

    if (quickLookOpen) {
      if (event.code === "Space") {
        event.preventDefault();
        quickLookOpen = false;
      } else if (event.key === "ArrowRight") {
        event.preventDefault();
        void selectIndex(selectedIndex + 1);
      } else if (event.key === "ArrowLeft") {
        event.preventDefault();
        void selectIndex(selectedIndex - 1);
      }
      return;
    }

    if (
      event.code === "Space" &&
      document.activeElement !== inputEl &&
      !showShortcutEditor &&
      detail
    ) {
      event.preventDefault();
      openQuickLook();
      return;
    }

    if (showShortcutEditor && document.activeElement !== inputEl) {
      return;
    }

    if (event.key === "ArrowRight") {
      const inputFocused = document.activeElement === inputEl;
      if (inputFocused && inputEl && inputEl.selectionStart !== inputEl.value.length) return;
      event.preventDefault();
      void selectIndex(selectedIndex + 1);
    } else if (event.key === "ArrowLeft") {
      const inputFocused = document.activeElement === inputEl;
      if (inputFocused && inputEl && inputEl.selectionStart !== 0) return;
      event.preventDefault();
      void selectIndex(selectedIndex - 1);
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      void selectIndex(selectedIndex + (viewMode === "list" ? 1 : gridColumns()));
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      void selectIndex(selectedIndex - (viewMode === "list" ? 1 : gridColumns()));
    } else if (event.key === "Enter" && event.ctrlKey) {
      event.preventDefault();
      void revealSelected();
    } else if (event.key === "Enter") {
      if (
        document.activeElement === inputEl &&
        (searching || query.trim() !== lastSearchedQuery || (query.trim() && hits.length === 0))
      ) {
        event.preventDefault();
        if (searchTimer) {
          clearTimeout(searchTimer);
          searchTimer = null;
        }
        void runSearch(query);
        return;
      }
      event.preventDefault();
      void openSelected();
    } else if (event.key.toLowerCase() === "c" && (event.ctrlKey || event.metaKey)) {
      const hasInputSel =
        document.activeElement === inputEl &&
        inputEl &&
        inputEl.selectionStart !== inputEl.selectionEnd;
      const winSel = window.getSelection()?.toString() ?? "";
      if (!hasInputSel && !winSel && selectedHit) {
        event.preventDefault();
        void copySelected();
      }
    }
  }

  function setFilter(next: FilterChoice) {
    filterKind = next;
    void runSearch(query);
    inputEl?.focus();
  }

  onMount(() => {
    setTheme(loadSavedTheme(), false);

    let initialQuery = "";
    let openQuickLookAfterLoad = false;
    if (!isTauri) {
      initPreviewFixtures();
      const params = new URLSearchParams(window.location.search);
      const qTheme = parsePreviewThemeParam(window.location.search);
      if (qTheme) setTheme(qTheme, false);
      const qLang = params.get("lang");
      if (qLang === "en" || qLang === "es") {
        setLang(qLang);
      }
      const qView = params.get("viewMode");
      if (qView === "grid" || qView === "list") {
        setViewMode(qView, false);
      }
      const qSidebar = params.get("sidebar");
      if (qSidebar === "1") sidebarOpen = true;
      else if (qSidebar === "0") sidebarOpen = false;
      const qCol = params.get("collection");
      if (qCol) {
        const cid = Number.parseInt(qCol, 10);
        if (Number.isFinite(cid)) filterCollectionId = cid;
      }
      if (params.get("empty") === "1") {
        previewEmptyDemo = true;
      }
      if (params.get("loading") === "1") {
        previewLoadingDemo = true;
      }
      const qText = params.get("q");
      if (qText !== null) {
        initialQuery = qText;
        query = qText;
      }
      if (params.get("ql") === "1") {
        openQuickLookAfterLoad = true;
      }
      if (params.get("shortcuts") === "1") {
        showShortcutsPopover = true;
      }
      if (params.get("mergeDialog") === "1") {
        openMergeModal(2, 1);
      }
    }

    inputEl?.focus();
    void runSearch(initialQuery).then(() => {
      if (!isTauri && new URLSearchParams(window.location.search).get("multiselect") === "1") {
        multiSelectedUnitIds = new Set(hits.slice(0, 3).map((h) => h.unit_id));
      }
      if (openQuickLookAfterLoad && detail) {
        openQuickLook();
      }
    });

    const onFocus = () => {
      if (!showShortcutEditor && !showShortcutsPopover && !quickLookOpen && inputEl) {
        inputEl.focus();
        if (query.trim().length > 0) {
          inputEl.select();
        }
      }
    };
    window.addEventListener("focus", onFocus);

    let unlistenProgress: (() => void) | null = null;
    let unlistenCollections: (() => void) | null = null;
    let unlistenDrag: (() => void) | null = null;

    if (isTauri) {
      void refreshAppStatus();
      void refreshCollections();

      void events.collectionsUpdatedEvent
        .listen(() => {
          void refreshCollections();
          if (detail) void loadDetail(detail.unit_id);
        })
        .then((fn) => {
          unlistenCollections = fn;
        });

      void events.indexingProgressEvent
        .listen((ev) => {
          progress = ev.payload;
          const now = Date.now();
          if (
            !ev.payload.active ||
            (ev.payload.indexed_session > 0 && now - lastProgressRefreshMs >= 650)
          ) {
            lastProgressRefreshMs = now;
            void refreshAppStatus();
            void refreshCollections();
            if (!pastedPreviewUrl && !pastedSourcePath && !pastedBase64) {
              void runSearch(query);
            }
          }
        })
        .then((fn) => {
          unlistenProgress = fn;
        });

      void import("@tauri-apps/api/webview")
        .then(({ getCurrentWebview }) =>
          getCurrentWebview().onDragDropEvent((ev) => {
            if (ev.payload.type === "enter" || ev.payload.type === "over") {
              isDraggingOver = true;
              const pos = ev.payload.position;
              const dpr = window.devicePixelRatio || 1;
              const el = document.elementFromPoint(pos.x / dpr, pos.y / dpr);
              const folderEl = el?.closest("[data-collection-id]") as HTMLElement | null;
              const rawId = folderEl?.dataset.collectionId;
              const parsed = rawId ? Number.parseInt(rawId, 10) : NaN;
              dropTargetCollectionId = Number.isFinite(parsed) ? parsed : null;
            } else if (ev.payload.type === "leave") {
              isDraggingOver = false;
              dropTargetCollectionId = null;
            } else if (ev.payload.type === "drop") {
              const targetColId = dropTargetCollectionId ?? filterCollectionId;
              isDraggingOver = false;
              dropTargetCollectionId = null;
              if (targetColId !== null) {
                void transferPathsIntoCollection(targetColId, ev.payload.paths);
              } else {
                void importLocalPaths(ev.payload.paths);
              }
            }
          }),
        )
        .then((fn) => {
          unlistenDrag = fn;
        })
        .catch(() => {
          // ignore if drag-drop listener unavailable
        });
    }

    const onStorage = (ev: StorageEvent) => {
      if (ev.key === "fovea-lang" && (ev.newValue === "en" || ev.newValue === "es")) {
        lang = ev.newValue;
      } else if (ev.key === THEME_STORAGE_KEY) {
        const next = normalizeTheme(ev.newValue);
        if (next) setTheme(next, false);
      }
    };
    const onDocClick = (ev: MouseEvent) => {
      const target = ev.target as HTMLElement | null;
      if (
        showShortcutsPopover &&
        !target?.closest(".shortcuts-popover") &&
        !target?.closest(".shortcuts-toggle-btn")
      ) {
        showShortcutsPopover = false;
        showShortcutEditor = false;
      }
      if (showDetailFolderMenu && !target?.closest(".detail-folders-row")) {
        showDetailFolderMenu = false;
      }
      if (showMoreActionsMenu && !target?.closest(".more-actions-wrap")) {
        showMoreActionsMenu = false;
      }
      if (showAddMenu && !target?.closest(".add-split")) {
        showAddMenu = false;
      }
      if (showActiveColMenu && !target?.closest(".active-col-menu-wrap")) {
        showActiveColMenu = false;
      }
    };
    window.addEventListener("storage", onStorage);
    window.addEventListener("mousedown", onDocClick);
    document.documentElement.lang = lang;

    return () => {
      window.removeEventListener("focus", onFocus);
      window.removeEventListener("storage", onStorage);
      window.removeEventListener("mousedown", onDocClick);
      if (searchTimer) clearTimeout(searchTimer);
      if (toastTimer) clearTimeout(toastTimer);
      clearVisualStripOnly();
      if (unlistenProgress) unlistenProgress();
      if (unlistenCollections) unlistenCollections();
      if (unlistenDrag) unlistenDrag();
    };
  });

  const hasVisualQuery = $derived(
    Boolean(pastedPreviewUrl || pastedSourcePath || pastedBase64),
  );
</script>

<svelte:window bind:innerWidth={viewportWidth} onkeydown={handleKeydown} onpaste={handlePaste} />

<div class="shell">
  <header class="masthead">
    <div class="search-row">
      <div class="brand-lockup" aria-hidden="true">
        <BrandMark />
        <span class="brand-name">Fovea</span>
      </div>

      <div class="search-input-wrap">
        <svg class="search-icon" viewBox="0 0 20 20" fill="none" aria-hidden="true">
          <circle cx="9" cy="9" r="5.5" stroke="currentColor" stroke-width="1.6" />
          <path d="M13.2 13.2L17 17" stroke="currentColor" stroke-width="1.6" stroke-linecap="square" />
        </svg>
        <input
          bind:this={inputEl}
          bind:value={query}
          oninput={() => scheduleSearch(query)}
          class="search-input"
          type="text"
          spellcheck="false"
          autocomplete="off"
          placeholder={t.searchPlaceholder}
        />
        {#if query.trim()}
          <button
            type="button"
            class="search-clear"
            aria-label={t.clearSearchAria}
            onclick={() => {
              query = "";
              void runSearch("");
              inputEl?.focus();
            }}
          >
            ×
          </button>
        {/if}
        {#if canSaveCurrentSearch}
          <button
            type="button"
            class="search-pin-btn"
            title={t.saveSearchTitle}
            aria-label={t.saveSearchBtn}
            onclick={() => {
              if (!sidebarOpen) setSidebarOpen(true);
              saveSearchTrigger += 1;
            }}
          >
            +
          </button>
        {/if}
      </div>

      <div class="header-actions">
        <button
          type="button"
          class="ghost-link"
          onclick={() => void openBoardWindow()}
          title={t.spatialBoardTitle}
        >
          {t.spatialBoard}
        </button>
      </div>
    </div>

    <div class="toolbar-row">
      <div class="toolbar-left">
        <button
          type="button"
          class={["ghost-link", "sidebar-toggle-btn", sidebarOpen && "active-link"]}
          aria-expanded={sidebarOpen}
          aria-label={t.foldersSidebarBtn}
          title={t.foldersSidebarTitle}
          onclick={() => setSidebarOpen(!sidebarOpen)}
        >
          <span class="sb-toggle-label">{t.foldersSidebarBtn}</span>
        </button>

        <div class="segmented" role="group" aria-label={t.filterLabel}>
          <button
            type="button"
            class="seg-btn"
            aria-pressed={filterKind === "all"}
            onclick={() => setFilter("all")}>{t.filterAll}</button
          >
          <button
            type="button"
            class="seg-btn"
            aria-pressed={filterKind === "image"}
            onclick={() => setFilter("image")}>{t.filterImages}</button
          >
          <button
            type="button"
            class="seg-btn"
            aria-pressed={filterKind === "pdf"}
            onclick={() => setFilter("pdf")}>{t.filterPdf}</button
          >
          <button
            type="button"
            class="seg-btn"
            aria-pressed={filterKind === "text"}
            onclick={() => setFilter("text")}>{t.filterNotes}</button
          >
        </div>

        <div class="segmented view-toggle" role="group" aria-label={t.viewToggleTitle} title={t.viewToggleTitle}>
          <button
            type="button"
            class="seg-btn"
            aria-pressed={viewMode === "grid"}
            onclick={() => setViewMode("grid")}>{t.viewGrid}</button
          >
          <button
            type="button"
            class="seg-btn"
            aria-pressed={viewMode === "list"}
            onclick={() => setViewMode("list")}>{t.viewList}</button
          >
        </div>
      </div>

      <div class="toolbar-right">
        {#if activeRoot}
          <button
            type="button"
            class="source-filter-pill"
            title={t.allSources}
            onclick={() => {
              filterRootId = null;
              void runSearch(query);
            }}
          >
            {t.filteringSource(basename(activeRoot.path))} ×
          </button>
        {/if}
        <div class="add-split">
          <button
            type="button"
            class="primary-action primary-compact add-split-main"
            disabled={pickingFiles}
            onclick={() => {
              showAddMenu = false;
              void addFiles();
            }}
            title={t.addFilesTitle}
          >
            {pickingFiles ? t.addFilesOpening : `+ ${t.addFiles}`}
          </button>
          <button
            type="button"
            class="primary-action primary-compact add-split-caret"
            aria-label={t.addMenuAria}
            aria-expanded={showAddMenu}
            onclick={() => {
              const next = !showAddMenu;
              closeAllPopovers();
              showAddMenu = next;
            }}
          >
            ▾
          </button>
          {#if showAddMenu}
            <div class="toolbar-popover" role="menu" aria-label={t.addMenuAria}>
              <button
                type="button"
                role="menuitem"
                class="toolbar-pop-item"
                disabled={pickingFiles}
                onclick={() => {
                  showAddMenu = false;
                  void addFiles();
                }}
              >
                {t.addFiles}
              </button>
              <button
                type="button"
                role="menuitem"
                class="toolbar-pop-item"
                disabled={pickingFolder}
                onclick={() => {
                  showAddMenu = false;
                  void addFolder();
                }}
              >
                {pickingFolder ? t.addFilesOpening : t.watchFolder}
              </button>
            </div>
          {/if}
        </div>
      </div>
    </div>
    {#if searching && hasLoadedOnce}
      <div class="search-progress-line" aria-hidden="true"></div>
    {/if}
  </header>

  {#if progress?.active}
    <div class="indexing-banner" role="status" aria-live="polite">
      <span>{t.indexingBanner(progress.queued, progress.current_file)}</span>
      <span class="indexing-bar" aria-hidden="true"></span>
    </div>
  {/if}

  {#if visibleIndexingError}
    <div class="indexing-error-banner" role="alert">
      <span>{t.indexingErrorPrefix} {visibleIndexingError}</span>
      <button
        type="button"
        class="text-action"
        onclick={() => (dismissedIndexingError = visibleIndexingError)}
      >
        {t.dismiss}
      </button>
    </div>
  {/if}

  {#if hasVisualQuery}
    <div class="visual-strip">
      {#if pastedPreviewUrl}
        <img src={pastedPreviewUrl} alt={pastedLabel} />
      {/if}
      <span>{pastedLabel}</span>
      <div class="visual-strip-actions">
        <button type="button" class="clear-link" onclick={() => void indexCurrentPastedImage()}>
          {pastedSourcePath ? t.indexFile : t.saveAndIndex}
        </button>
        <button type="button" class="text-action" onclick={clearVisualSearch}>{t.clear}</button>
      </div>
    </div>
  {/if}

  <main class={["workspace", sidebarOpen && "sidebar-open"]}>
    {#if sidebarOpen}
      <CollectionsSidebar
        {lang}
        {totalUnits}
        {collections}
        {savedSearches}
        {watchedRoots}
        activeCollectionId={filterCollectionId}
        activeRootId={filterRootId}
        {dropTargetCollectionId}
        {canSaveCurrentSearch}
        {saveSearchTrigger}
        onSelectAll={selectAllScope}
        onSelectCollection={selectCollectionScope}
        onSelectRoot={toggleRootFilter}
        onRemoveRoot={(id, path) => void removeFolder(id, path)}
        onWatchFolder={() => void addFolder()}
        onCreateCollection={(name, color) => void createCollectionAction(name, color)}
        onRenameCollection={(id, name) => void renameCollectionAction(id, name)}
        onSetCollectionColor={(id, color) => void setCollectionColorAction(id, color)}
        onDeleteCollection={(id) => void deleteCollectionAction(id)}
        onTransferFiles={(id) => void pickFilesIntoCollection(id)}
        onOpenCollectionInBoard={(id) => void openCollectionInBoardAction(id)}
        onOpenMergeModal={(srcId, dstId = null) => openMergeModal(srcId, dstId)}
        onExportCollectionMarkdown={(id) => void exportCollectionMarkdownAction(id)}
        onExportCollection={(id) => void exportCollectionAction(id)}
        onAssignAssetsByDrop={(cid, assetIds) => void assignAssetsAction(cid, assetIds)}
        onDropFolderOnFolder={(srcId, dstId) => openMergeModal(srcId, dstId)}
        onApplySavedSearch={(saved) => void applySavedSearchAction(saved)}
        onCreateSavedSearch={(name) => void createSavedSearchAction(name)}
        onDeleteSavedSearch={(id) => void deleteSavedSearchAction(id)}
      />
    {/if}

    <section class="grid-pane" aria-label="Search results">
      {#if activeCollection}
        <div class="active-col-bar">
          <div class="active-col-left">
            <span
              class="col-dot-lg"
              style:background={lacquerVar(activeCollection.color_tag)}
            ></span>
            <h2 class="active-col-title">{activeCollection.name}</h2>
            <span class="active-col-count">
              {activeCollection.asset_count} {activeCollection.asset_count === 1 ? t.fileSingular : t.filePlural}
            </span>
          </div>
          <div class="active-col-actions">
            <button
              type="button"
              class="text-action"
              onclick={() => void pickFilesIntoCollection(activeCollection.id)}
            >
              {t.activeFolderTransfer}
            </button>
            <button
              type="button"
              class="text-action"
              onclick={() => void openCollectionInBoardAction(activeCollection.id)}
            >
              {t.activeFolderBoard}
            </button>
            <div class="active-col-menu-wrap">
              <button
                type="button"
                class="more-actions-btn"
                aria-label={t.moreActionsAria}
                aria-expanded={showActiveColMenu}
                onclick={() => {
                  const next = !showActiveColMenu;
                  closeAllPopovers();
                  showActiveColMenu = next;
                }}
              >
                ···
              </button>
              {#if showActiveColMenu}
                <div class="toolbar-popover" role="menu" aria-label={activeCollection.name}>
                  {#if collections.length >= 2}
                    <button
                      type="button"
                      role="menuitem"
                      class="toolbar-pop-item"
                      onclick={() => openMergeModal(activeCollection.id, null)}
                    >
                      {t.mergeIntoFolder}
                    </button>
                  {/if}
                  <button
                    type="button"
                    role="menuitem"
                    class="toolbar-pop-item"
                    onclick={() => {
                      showActiveColMenu = false;
                      void exportCollectionMarkdownAction(activeCollection.id);
                    }}
                  >
                    {t.exportFolderMarkdown}
                  </button>
                  <button
                    type="button"
                    role="menuitem"
                    class="toolbar-pop-item"
                    onclick={() => {
                      showActiveColMenu = false;
                      void exportCollectionAction(activeCollection.id);
                    }}
                  >
                    {t.exportFolderCopy}
                  </button>
                </div>
              {/if}
            </div>
          </div>
        </div>
      {/if}

      {#if multiSelectedUnitIds.size >= 2}
        <div class="batch-bar" role="region" aria-label={t.selectedItemsCount(multiSelectedUnitIds.size)}>
          <span class="batch-count">{t.selectedItemsCount(multiSelectedUnitIds.size)}</span>
          <div class="batch-actions">
            {#if collections.length > 0}
              <select
                class="batch-select"
                aria-label={t.addToFolderPlaceholder}
                onchange={(e) => {
                  const raw = (e.currentTarget as HTMLSelectElement).value;
                  const cid = Number.parseInt(raw, 10);
                  (e.currentTarget as HTMLSelectElement).value = "";
                  if (Number.isFinite(cid)) {
                    void assignAssetsAction(cid, selectedAssetIds);
                  }
                }}
              >
                <option value="">{t.addToFolderPlaceholder}</option>
                {#each collections as c (c.id)}
                  <option value={c.id}>{c.name}</option>
                {/each}
              </select>
            {/if}
            {#if filterCollectionId !== null}
              <button
                type="button"
                class="text-action danger-action"
                onclick={() => void removeAssetsFromActiveCollection(selectedAssetIds)}
              >
                {t.removeFromFolderBtn}
              </button>
            {/if}
            <button type="button" class="text-action" onclick={() => void pinBatchToBoard()}>
              {t.pinSelectedBtn}
            </button>
            <button type="button" class="text-action" onclick={clearMultiSelection}>
              {t.clear}
            </button>
          </div>
        </div>
      {/if}

      {#if errorMessage}
        <p class="error-line">{errorMessage}</p>
      {/if}

      {#if showSkeleton}
        {#if viewMode === "list"}
          <div class="plate-list" aria-busy="true" aria-label={t.loadingLabel}>
            {#each [0, 1, 2, 3, 4] as s (s)}
              <div class="list-row list-row-skeleton">
                <div class="list-thumb-frame skeleton-block"></div>
                <div class="list-body">
                  <div class="skeleton-block skeleton-line skeleton-w-50"></div>
                  <div class="skeleton-block skeleton-line skeleton-w-75"></div>
                </div>
              </div>
            {/each}
          </div>
        {:else}
          <div class="plate-grid" aria-busy="true" aria-label={t.loadingLabel}>
            {#each [0, 1, 2, 3, 4, 5] as s (s)}
              <div class="plate plate-skeleton">
                <div class="plate-mat">
                  <div class="plate-frame skeleton-block"></div>
                </div>
                <div class="plate-caption">
                  <div class="skeleton-block skeleton-line skeleton-w-70"></div>
                </div>
              </div>
            {/each}
          </div>
        {/if}
      {:else if hits.length === 0}
        <div class="empty-state">
          {#if totalUnits === 0}
            <div class="empty-hero">
              <BrandMark className="empty-mark" />
              <h2>{t.emptyLibraryTitle}</h2>
              <p>{t.emptyLibraryBody}</p>
              <div class="empty-actions">
                <button
                  type="button"
                  class="primary-action"
                  disabled={pickingFiles}
                  onclick={() => void addFiles()}
                >
                  {pickingFiles ? t.emptyAddFilesOpening : t.addFiles}
                </button>
                <button
                  type="button"
                  class="folder-link"
                  disabled={pickingFolder}
                  onclick={() => void addFolder()}
                >
                  {pickingFolder ? t.emptyWatchFolderOpening : t.emptyWatchFolder}
                </button>
              </div>
            </div>
            <div class="editorial-strip" role="list">
              <div class="editorial-col" role="listitem">
                <strong>{t.emptyCol1Title}</strong>
                <span>{t.emptyCol1Body}</span>
              </div>
              <div class="editorial-col" role="listitem">
                <strong>{t.emptyCol2Title}</strong>
                <span>{t.emptyCol2Body}</span>
              </div>
              <div class="editorial-col" role="listitem">
                <strong>{t.emptyCol3Title}</strong>
                <span>{t.emptyCol3Body}</span>
              </div>
            </div>
          {:else}
            <h2>{t.noMatchesTitle}</h2>
            <p>{t.noMatchesBody}</p>
            <button type="button" class="folder-link" onclick={resetSearchAndFilter}>
              {t.clearSearchAndFilter}
            </button>
          {/if}
        </div>
      {:else if viewMode === "list"}
        <div class="plate-list" bind:this={gridEl}>
          {#each hits as hit, idx (hit.unit_id)}
            <button
              type="button"
              data-plate-idx={idx}
              draggable="true"
              ondragstart={(e) => handlePlateDragStart(e, hit)}
              class={[
                "list-row",
                idx === selectedIndex && "selected",
                multiSelectedUnitIds.has(hit.unit_id) && "multi-selected",
              ]}
              onclick={(e) => void handlePlateClick(e, idx, hit)}
              ondblclick={() => void openSelected()}
            >
              <div class="list-thumb-frame" style:background={rgbHex(hit.dominant_rgb)}>
                {#if hit.thumb_key}
                  <img
                    src={resolveImageSrc(256, hit.thumb_key)}
                    alt={basename(hit.rel_path)}
                    loading="lazy"
                    decoding="async"
                  />
                {:else}
                  <span class="list-text-glyph">¶</span>
                {/if}
              </div>
              <div class="list-body">
                <div class="list-top-line">
                  <span class="list-name">{basename(hit.rel_path)}</span>
                  {#if indicatorsByUnit.get(hit.unit_id)}
                    <span class={["plate-exception", indicatorsByUnit.get(hit.unit_id)?.kind !== "page" && "is-status"]}>
                      {#if indicatorsByUnit.get(hit.unit_id)?.kind === "page"}
                        p. {hit.unit_index + 1}
                      {:else if indicatorsByUnit.get(hit.unit_id)?.kind === "pending"}
                        {t.cardStatusIndexing}
                      {:else}
                        {t.cardStatusNoPreview}
                      {/if}
                    </span>
                  {/if}
                </div>
                <span class="list-path">{hit.rel_path}</span>
                {#if hit.snippet}
                  <span class="list-snippet">
                    {#each splitHighlightSegments(hit.snippet, query) as seg}
                      {#if seg.match}<mark class="ocr-mark">{seg.text}</mark>{:else}{seg.text}{/if}
                    {/each}
                  </span>
                {/if}
              </div>
            </button>
          {/each}
        </div>
      {:else}
        <div class="plate-grid" bind:this={gridEl}>
          {#each hits as hit, idx (hit.unit_id)}
            <button
              type="button"
              data-plate-idx={idx}
              draggable="true"
              ondragstart={(e) => handlePlateDragStart(e, hit)}
              class={[
                "plate",
                idx === selectedIndex && "selected",
                multiSelectedUnitIds.has(hit.unit_id) && "multi-selected",
              ]}
              onclick={(e) => void handlePlateClick(e, idx, hit)}
              ondblclick={() => void openSelected()}
            >
              <div class="plate-mat">
                <div class="plate-frame" style:background={rgbHex(hit.dominant_rgb)}>
                  {#if hit.thumb_key}
                    <img
                      src={resolveImageSrc(256, hit.thumb_key)}
                      alt={basename(hit.rel_path)}
                      loading="lazy"
                      decoding="async"
                    />
                  {:else}
                    <div class="plate-text-well"><span>{hit.snippet || basename(hit.rel_path)}</span></div>
                  {/if}
                </div>
              </div>
              <div class="plate-caption">
                <span class="plate-name">{basename(hit.rel_path)}</span>
                {#if indicatorsByUnit.get(hit.unit_id)}
                  <span class={["plate-exception", indicatorsByUnit.get(hit.unit_id)?.kind !== "page" && "is-status"]}>
                    {#if indicatorsByUnit.get(hit.unit_id)?.kind === "page"}
                      p. {hit.unit_index + 1}
                    {:else if indicatorsByUnit.get(hit.unit_id)?.kind === "pending"}
                      {t.cardStatusIndexing}
                    {:else}
                      {t.cardStatusNoPreview}
                    {/if}
                  </span>
                {/if}
              </div>
            </button>
          {/each}
        </div>
      {/if}
    </section>

    <aside
      class="preview-pane"
      aria-label="Selected item preview"
      bind:clientWidth={previewPaneWidth}
    >
      {#if showSkeleton}
        <div class="preview-media preview-media-skeleton skeleton-block" aria-busy="true" aria-label={t.loadingLabel}></div>
        <div class="colophon-head">
          <div class="skeleton-block skeleton-line skeleton-w-60"></div>
          <div class="skeleton-block skeleton-line skeleton-w-85"></div>
        </div>
        <div class="preview-excerpt-skeleton skeleton-block"></div>
        <div class="preview-actions">
          <div class="skeleton-block preview-action-skeleton"></div>
        </div>
      {:else if detail}
        {#if detail.thumb_key}
          <button
            type="button"
            class="preview-media"
            onclick={openQuickLook}
            title={`${t.quickLook} (Space)`}
          >
            <img
              src={resolveImageSrc(640, detail.thumb_key)}
              alt={basename(detail.rel_path)}
            />
          </button>
        {/if}

        <div class="colophon-head">
          <div class="colophon-title-row">
            <h2 class="preview-title">{basename(detail.rel_path)}</h2>
            <button
              type="button"
              class="quicklook-trigger"
              onclick={openQuickLook}
              title={`${t.quickLook} (Space)`}
            >
              {t.quickLook}
            </button>
          </div>
          <p class="preview-path">
            <span class="preview-path-text">{detail.rel_path}</span>{#if detailMetaSuffix}<span class="preview-path-meta">{" · "}{detailMetaSuffix}</span>{/if}
          </p>
        </div>

        {#if detail.extracted_text.trim()}
          <pre
            class={["preview-excerpt", !detail.thumb_key && "preview-excerpt-tall"]}
            bind:this={excerptEl}
          >{#each excerptSegments as seg}{#if seg.match}<mark class="ocr-mark">{seg.text}</mark>{:else}{seg.text}{/if}{/each}</pre>
        {/if}

        <div class="detail-folders-row">
          <span class="detail-folders-label">{t.itemFoldersLabel}</span>
          {#each collections.filter((c) => detail?.collection_ids.includes(c.id)) as col (col.id)}
            <button
              type="button"
              class="detail-folder-btn"
              onclick={() => selectCollectionScope(col.id)}
            >
              <span class="sb-dot-inline" style:background={lacquerVar(col.color_tag)}></span>
              <span class="detail-folder-name">{col.name}</span>
            </button>
          {/each}
          <button
            type="button"
            class="detail-folder-add"
            aria-expanded={showDetailFolderMenu}
            onclick={() => {
              const next = !showDetailFolderMenu;
              closeAllPopovers();
              showDetailFolderMenu = next;
            }}
          >
            {t.addFolderTagBtn}
          </button>
          {#if showDetailFolderMenu}
            <div class="detail-folder-popover" role="menu" aria-label={t.itemFoldersLabel}>
              {#if collections.length === 0}
                <span class="detail-folder-empty">{t.noFoveaFoldersYet}</span>
              {:else}
                {#each collections as col (col.id)}
                  <button
                    type="button"
                    role="menuitemcheckbox"
                    aria-checked={detail.collection_ids.includes(col.id)}
                    class="detail-folder-option"
                    onclick={() => void toggleDetailCollection(col.id)}
                  >
                    <span class="sb-dot-inline" style:background={lacquerVar(col.color_tag)}></span>
                    <span class="detail-folder-opt-name">{col.name}</span>
                    {#if detail.collection_ids.includes(col.id)}
                      <span class="detail-folder-check">✓</span>
                    {/if}
                  </button>
                {/each}
              {/if}
            </div>
          {/if}
        </div>

        <div class="preview-actions">
          <button type="button" class="primary-action" onclick={() => void openSelected()}>
            {detail.kind === "pdf" ? t.openPage(detail.unit_index + 1) : t.open}<span class="btn-hint" aria-hidden="true">↵</span>
          </button>
          {#if !compactInspectorActions}
            <button type="button" class="text-action" onclick={() => void copySelected()}>
              {t.copyText}
            </button>
            <button type="button" class="text-action" onclick={() => void pinSelectedToBoard()}>
              {t.pinToBoard}
            </button>
            <button type="button" class="text-action" onclick={() => void revealSelected()}>
              {t.revealInFolder}
            </button>
          {:else}
            {#if !ultraCompactActions}
              <button type="button" class="text-action" onclick={() => void copySelected()}>
                {t.copyText}
              </button>
            {/if}
            <div class="more-actions-wrap">
              <button
                type="button"
                class="more-actions-btn"
                aria-label={t.moreActionsAria}
                aria-expanded={showMoreActionsMenu}
                onclick={() => {
                  const next = !showMoreActionsMenu;
                  closeAllPopovers();
                  showMoreActionsMenu = next;
                }}
              >
                ···
              </button>
              {#if showMoreActionsMenu}
                <div class="more-actions-popover" role="menu" aria-label={t.moreActionsAria}>
                  {#if ultraCompactActions}
                    <button
                      type="button"
                      role="menuitem"
                      class="toolbar-pop-item"
                      onclick={() => {
                        showMoreActionsMenu = false;
                        void copySelected();
                      }}
                    >
                      {t.copyText}
                    </button>
                  {/if}
                  <button
                    type="button"
                    role="menuitem"
                    class="toolbar-pop-item"
                    onclick={() => {
                      showMoreActionsMenu = false;
                      void pinSelectedToBoard();
                    }}
                  >
                    {t.pinToBoard}
                  </button>
                  <button
                    type="button"
                    role="menuitem"
                    class="toolbar-pop-item"
                    onclick={() => {
                      showMoreActionsMenu = false;
                      void revealSelected();
                    }}
                  >
                    {t.revealInFolder}
                  </button>
                </div>
              {/if}
            </div>
          {/if}
        </div>
      {:else}
        <div class="empty-state">
          <p>{t.previewEmpty}</p>
        </div>
      {/if}
    </aside>

    {#if quickLookOpen && detail}
      <div
        class="quicklook-backdrop"
        role="dialog"
        aria-modal="true"
        tabindex="-1"
        aria-label={basename(detail.rel_path)}
        onclick={(e) => {
          if (e.target === e.currentTarget) quickLookOpen = false;
        }}
        onkeydown={(e) => {
          if (e.key === "Escape") quickLookOpen = false;
        }}
      >
        <div class="quicklook-card">
          <div class="quicklook-head">
            <div class="quicklook-titles">
              <h2 class="quicklook-title">{basename(detail.rel_path)}</h2>
              <span class="quicklook-path">{detail.rel_path}{#if detailMetaSuffix}{" · "}{detailMetaSuffix}{/if}</span>
            </div>
            <button
              type="button"
              class="folder-link"
              onclick={() => (quickLookOpen = false)}
            >
              {t.quickLookClose}
            </button>
          </div>
          <div class="quicklook-mat">
            {#if detail.thumb_key}
              <div class="quicklook-frame">
                <img src={resolveImageSrc(640, detail.thumb_key)} alt={basename(detail.rel_path)} />
              </div>
            {:else}
              <pre class="quicklook-text">{detail.extracted_text}</pre>
            {/if}
          </div>
          <div class="quicklook-foot">
            <span>{t.quickLookHint}</span>
            <div class="quicklook-foot-actions">
              <button type="button" class="text-action" onclick={() => void copySelected()}>
                {t.copyText}
              </button>
              <button type="button" class="primary-action" onclick={() => void openSelected()}>
                {detail.kind === "pdf" ? t.openPage(detail.unit_index + 1) : t.open}<span class="btn-hint" aria-hidden="true">↵</span>
              </button>
            </div>
          </div>
        </div>
      </div>
    {/if}

    {#if mergeModal && collections.length >= 2}
      <MergeDialog
        mode="collections"
        options={mergeOptions}
        initialSourceId={mergeModal.sourceId}
        initialTargetId={mergeModal.targetId}
        {lang}
        busy={mergeBusy}
        onConfirm={(src, dst, keep) => void confirmMergeCollections(src, dst, keep)}
        onClose={() => {
          if (!mergeBusy) mergeModal = null;
        }}
      />
    {/if}

    {#if isDraggingOver}
      <div class="drop-overlay" aria-live="polite">
        <div class="drop-overlay-box">
          <strong>
            {#if dropTargetCollectionId !== null}
              {t.dropOntoFolderHint(
                collections.find((c) => c.id === dropTargetCollectionId)?.name ?? "",
              )}
            {:else if activeCollection}
              {t.dropOntoFolderHint(activeCollection.name)}
            {:else}
              {t.dropSpotlightTitle}
            {/if}
          </strong>
          <span>{t.dropSpotlightSub}</span>
        </div>
      </div>
    {/if}
  </main>

  <footer class="status-footer">
    <div class="footer-left">
      <span>
        {hits.length} {hits.length === 1 ? t.resultSingular : t.resultPlural} · {elapsedMs.toFixed(1)} ms{usedSemantic ? ` · ${t.hybridTag}` : ""}
      </span>
      {#if toast}
        <span class="footer-toast">{toast}</span>
      {/if}
    </div>

    <div class="footer-right">
      <button
        type="button"
        class="footer-btn shortcuts-toggle-btn"
        aria-expanded={showShortcutsPopover}
        onclick={() => {
          const next = !showShortcutsPopover;
          closeAllPopovers();
          shortcutError = null;
          showShortcutsPopover = next;
        }}
      >
        {t.shortcutsBtn}
      </button>
      <div class="lang-toggle" role="group" aria-label={t.langToggleTitle} title={t.langToggleTitle}>
        <button type="button" class="lang-btn" aria-pressed={lang === "en"} onclick={() => setLang("en")}>EN</button>
        <button type="button" class="lang-btn" aria-pressed={lang === "es"} onclick={() => setLang("es")}>ES</button>
      </div>
      <select
        class="theme-select"
        aria-label={t.themeToggleTitle}
        title={t.themeToggleTitle}
        value={theme}
        onchange={(e) => {
          const val = normalizeTheme((e.currentTarget as HTMLSelectElement).value);
          if (val) setTheme(val);
        }}
      >
        <option value="gallery">{t.themeGallery}</option>
        <option value="paper">{t.themePaper}</option>
        <option value="charcoal">{t.themeCharcoal}</option>
      </select>
    </div>

    {#if showShortcutsPopover}
      <div class="shortcuts-popover" role="dialog" aria-label={t.shortcutsTitle}>
        <div class="shortcuts-head">
          <h3 class="shortcuts-title">{t.shortcutsTitle}</h3>
          <button
            type="button"
            class="popover-close"
            aria-label={t.quickLookClose}
            onclick={() => {
              showShortcutsPopover = false;
              showShortcutEditor = false;
            }}
          >
            ×
          </button>
        </div>

        <div class="shortcut-group">
          <span class="shortcut-group-label">{t.scGroupNav}</span>
          <div class="shortcut-row">
            <span>{t.scMoveSelection}</span>
            <span class="shortcut-keys"><kbd class="keycap">↑</kbd><kbd class="keycap">↓</kbd><kbd class="keycap">←</kbd><kbd class="keycap">→</kbd></span>
          </div>
          <div class="shortcut-row">
            <span>{t.scToggleView}</span>
            <span class="shortcut-keys"><kbd class="keycap">Ctrl</kbd><kbd class="keycap">L</kbd></span>
          </div>
          <div class="shortcut-row">
            <span>{t.scToggleSidebar}</span>
            <span class="shortcut-keys"><kbd class="keycap">Ctrl</kbd><kbd class="keycap">Shift</kbd><kbd class="keycap">E</kbd></span>
          </div>
          <div class="shortcut-row">
            <span>{t.scMultiSelect}</span>
            <span class="shortcut-keys"><kbd class="keycap">Ctrl</kbd><kbd class="keycap">Shift</kbd></span>
          </div>
          <div class="shortcut-row">
            <span>{t.scQuickSelect}</span>
            <span class="shortcut-keys"><kbd class="keycap">Ctrl</kbd><kbd class="keycap">1..9</kbd></span>
          </div>
          <div class="shortcut-row">
            <span>{t.scQuickLook}</span>
            <span class="shortcut-keys"><kbd class="keycap">Space</kbd></span>
          </div>
        </div>

        <div class="shortcut-group">
          <span class="shortcut-group-label">{t.scGroupActions}</span>
          <div class="shortcut-row">
            <span>{t.scOpenItem}</span>
            <span class="shortcut-keys"><kbd class="keycap">Enter</kbd></span>
          </div>
          <div class="shortcut-row">
            <span>{t.scRevealItem}</span>
            <span class="shortcut-keys"><kbd class="keycap">Ctrl</kbd><kbd class="keycap">Enter</kbd></span>
          </div>
          <div class="shortcut-row">
            <span>{t.scCopyItem}</span>
            <span class="shortcut-keys"><kbd class="keycap">Ctrl</kbd><kbd class="keycap">C</kbd></span>
          </div>
          <div class="shortcut-row">
            <span>{t.scPasteItem}</span>
            <span class="shortcut-keys"><kbd class="keycap">Ctrl</kbd><kbd class="keycap">V</kbd></span>
          </div>
        </div>

        <div class="shortcut-group">
          <span class="shortcut-group-label">{t.scGroupWindow}</span>
          <div class="shortcut-row">
            <span>{t.shortcutLabel}</span>
            <span class="shortcut-keys">
              <kbd class="keycap">{shortcutLabel}</kbd>
              <button
                type="button"
                class="text-action"
                onclick={() => {
                  shortcutError = null;
                  showShortcutEditor = !showShortcutEditor;
                }}
              >
                {t.changeShortcutBtn}
              </button>
            </span>
          </div>
          {#if showShortcutEditor}
            <div class="shortcut-preset-row">
              {#each ["alt+space", "ctrl+shift+f", "ctrl+alt+f"] as preset}
                <button
                  type="button"
                  class="footer-btn"
                  onclick={() => void saveShortcut(preset)}
                >
                  {formatShortcutLabel(preset)}
                </button>
              {/each}
            </div>
            <form
              class="shortcut-edit-row"
              onsubmit={(e) => {
                e.preventDefault();
                void saveShortcut();
              }}
            >
              <input
                type="text"
                class="shortcut-input"
                bind:value={shortcutDraft}
                placeholder="alt+space"
                spellcheck="false"
              />
              <button type="submit" class="primary-action primary-compact">{t.shortcutApply}</button>
            </form>
            {#if shortcutError}
              <span class="shortcut-error">{shortcutError}</span>
            {/if}
          {/if}
          <div class="shortcut-row">
            <span>{t.scHideWindow}</span>
            <span class="shortcut-keys"><kbd class="keycap">Esc</kbd></span>
          </div>
          <div class="shortcut-row">
            <span>{t.scQuitApp}</span>
            <span class="shortcut-keys"><kbd class="keycap">Ctrl</kbd><kbd class="keycap">Q</kbd></span>
          </div>
        </div>
      </div>
    {/if}
  </footer>
</div>

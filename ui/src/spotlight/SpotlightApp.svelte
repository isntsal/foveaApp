<script lang="ts">
  import { onMount, tick } from "svelte";
  import { commands, events } from "../bindings";
  import {
    formatShortcutLabel,
    loadSavedLang,
    saveLang,
    STRINGS,
    type LangChoice,
  } from "../i18n";
  import type {
    AssetKind,
    ImportPathsResult,
    IndexingProgress_Serialize as IndexingProgress,
    SearchFilter_Deserialize as SearchFilter,
    SearchHit_Serialize as SearchHit,
    UnitDetail_Serialize as UnitDetail,
    WatchedRootInfo,
  } from "../bindings";

  type FilterChoice = "all" | AssetKind;
  type ThemeChoice = "auto" | "paper" | "charcoal";

  const isTauri =
    typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

  const IMAGE_EXTS = new Set(["png", "jpg", "jpeg", "webp"]);

  let query = $state("");
  let filterKind = $state<FilterChoice>("all");
  let filterRootId = $state<number | null>(null);
  let hits = $state<SearchHit[]>([]);
  let selectedIndex = $state(0);
  let detail = $state<UnitDetail | null>(null);
  let elapsedMs = $state(0);
  let usedSemantic = $state(false);
  let totalUnits = $state(0);
  let watchedRoots = $state<WatchedRootInfo[]>([]);
  let showFoldersPanel = $state(false);
  let pickingFolder = $state(false);
  let pickingFiles = $state(false);
  let isDraggingOver = $state(false);
  let shortcutLabel = $state("Alt+Space");
  let showShortcutEditor = $state(false);
  let shortcutDraft = $state("alt+space");
  let shortcutError = $state<string | null>(null);
  let dismissedIndexingError = $state<string | null>(null);
  let toast = $state<string | null>(null);
  let searching = $state(false);
  let lastSearchedQuery = $state("");
  let errorMessage = $state<string | null>(null);
  let pastedPreviewUrl = $state<string | null>(null);
  let pastedSourcePath = $state<string | null>(null);
  let pastedBase64 = $state<string | null>(null);
  let pastedLabel = $state("Searching by pasted image similarity");
  let progress = $state<IndexingProgress | null>(null);
  let theme = $state<ThemeChoice>("paper");
  let lang = $state<LangChoice>(loadSavedLang());
  const t = $derived(STRINGS[lang]);

  let inputEl: HTMLInputElement | undefined = $state();
  let gridEl: HTMLDivElement | undefined = $state();
  let searchTimer: ReturnType<typeof setTimeout> | null = null;
  let toastTimer: ReturnType<typeof setTimeout> | null = null;
  let lastProgressRefreshMs = 0;
  let searchToken = 0;

  const selectedHit = $derived(hits[selectedIndex] ?? null);
  const activeRoot = $derived(
    filterRootId === null ? null : watchedRoots.find((r) => r.id === filterRootId) ?? null,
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
    };
  }

  function toggleRootFilter(rootId: number) {
    filterRootId = filterRootId === rootId ? null : rootId;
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

  function applyTheme(next: ThemeChoice) {
    theme = next;
    try {
      localStorage.setItem("fovea-theme", next);
    } catch {
      // ignore storage errors
    }
    if (next === "paper") {
      document.documentElement.removeAttribute("data-theme");
    } else {
      document.documentElement.setAttribute("data-theme", next);
    }
  }

  function cycleTheme() {
    const order: ThemeChoice[] = ["paper", "charcoal", "auto"];
    const next = order[(order.indexOf(theme) + 1) % order.length];
    applyTheme(next);
  }

  function setLang(next: LangChoice) {
    lang = next;
    saveLang(next);
  }

  function themeLabel(choice: ThemeChoice): string {
    if (choice === "paper") return t.themePaper;
    if (choice === "charcoal") return t.themeCharcoal;
    return t.themeAuto;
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
        snippet: "DirectML session with memory pattern disabled and commit_from_file.",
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
      };
    }
    return { hits: hitsData, details };
  }

  let demoData: { hits: SearchHit[]; details: Record<number, UnitDetail> } | null = null;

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

  async function runSearch(text: string) {
    const token = ++searchToken;
    errorMessage = null;
    searching = true;

    if (!isTauri) {
      if (!demoData) demoData = makePreviewDemo();
      const q = text.trim().toLowerCase();
      const f = currentFilter();
      const filtered = demoData.hits.filter((h) => {
        if (f.kind && h.kind !== f.kind) return false;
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
    await loadDetail(hits[clamped].unit_id);
    await tick();
    const active = gridEl?.querySelector(`[data-plate-idx="${clamped}"]`);
    active?.scrollIntoView({ block: "nearest" });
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
      const res = await commands.saveClipboardImageAndIndex(pastedBase64, null);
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
      await importLocalPaths(inspection.file_paths);
      return;
    }

    if (inspection.file_paths.length === 1) {
      const singlePath = inspection.file_paths[0];
      if (totalUnits === 0 || !isImagePath(singlePath)) {
        await importLocalPaths([singlePath]);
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
        const res = await commands.saveClipboardImageAndIndex(b64, null);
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

    if (event.key === "Escape") {
      event.preventDefault();
      if (showShortcutEditor) {
        showShortcutEditor = false;
        shortcutError = null;
      } else if (showFoldersPanel) {
        showFoldersPanel = false;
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
      void selectIndex(selectedIndex + gridColumns());
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      void selectIndex(selectedIndex - gridColumns());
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
    try {
      const saved = (localStorage.getItem("fovea-theme") ??
        localStorage.getItem("memex-theme")) as ThemeChoice | null;
      if (saved === "paper" || saved === "charcoal" || saved === "auto") {
        applyTheme(saved);
      }
    } catch {
      // ignore storage errors
    }

    inputEl?.focus();
    void runSearch("");

    let unlistenProgress: (() => void) | null = null;
    let unlistenDrag: (() => void) | null = null;

    if (isTauri) {
      void refreshAppStatus();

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
            } else if (ev.payload.type === "leave") {
              isDraggingOver = false;
            } else if (ev.payload.type === "drop") {
              isDraggingOver = false;
              void importLocalPaths(ev.payload.paths);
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
      }
    };
    window.addEventListener("storage", onStorage);
    document.documentElement.lang = lang;

    return () => {
      window.removeEventListener("storage", onStorage);
      if (searchTimer) clearTimeout(searchTimer);
      if (toastTimer) clearTimeout(toastTimer);
      clearVisualStripOnly();
      if (unlistenProgress) unlistenProgress();
      if (unlistenDrag) unlistenDrag();
    };
  });

  const hasVisualQuery = $derived(
    Boolean(pastedPreviewUrl || pastedSourcePath || pastedBase64),
  );
</script>

<svelte:window onkeydown={handleKeydown} onpaste={handlePaste} />

<div class="shell">
  <header class="masthead">
    <div class="search-row">
      <div class="brand-lockup" aria-hidden="true">
        <svg class="brand-mark" viewBox="0 0 32 32">
          <rect x="6" y="4" width="19" height="14" fill="var(--border)" />
          <rect x="4" y="8" width="19" height="15" fill="var(--surface)" stroke="var(--ink)" stroke-width="1.5" />
          <rect x="8" y="13" width="11" height="2" fill="var(--ink)" />
          <rect x="8" y="17.5" width="7" height="2" fill="var(--ink-muted)" />
          <rect x="4" y="25.5" width="24" height="3.2" fill="var(--accent)" />
        </svg>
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
      </div>

      <div class="header-actions">
        <button
          type="button"
          class="primary-action"
          disabled={pickingFiles}
          onclick={() => void addFiles()}
          title={t.addFilesTitle}
        >
          {pickingFiles ? t.addFilesOpening : t.addFiles}
        </button>
        <button
          type="button"
          class="folder-link"
          disabled={pickingFolder}
          onclick={() => void addFolder()}
          title={t.watchFolderTitle}
        >
          {pickingFolder ? t.addFilesOpening : t.watchFolder}
        </button>
        <button
          type="button"
          class="folder-link"
          onclick={() => void openBoardWindow()}
          title={t.spatialBoardTitle}
        >
          {t.spatialBoard}
        </button>
      </div>
    </div>

    <div class="toolbar-row">
      <div class="toolbar-left">
        <span class="toolbar-label">{t.filterLabel}</span>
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
        <span class="library-count">
          {totalUnits} {totalUnits === 1 ? t.itemSingular : t.itemPlural} {t.indexedSuffix}
        </span>
        {#if watchedRoots.length > 0}
          <button
            type="button"
            class={["text-action", (showFoldersPanel || filterRootId !== null) && "active-link"]}
            aria-expanded={showFoldersPanel}
            onclick={() => (showFoldersPanel = !showFoldersPanel)}
          >
            {t.sources} ({watchedRoots.length})
          </button>
        {/if}
      </div>
    </div>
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

  {#if showFoldersPanel && watchedRoots.length > 0}
    <section class="folders-drawer" aria-label={t.sources}>
      <div class="folders-list">
        {#each watchedRoots as root (root.id)}
          <div class={["folder-row", filterRootId === root.id && "filtered"]}>
            <button
              type="button"
              class="folder-select-btn"
              title={t.filterBySource}
              aria-pressed={filterRootId === root.id}
              onclick={() => toggleRootFilter(root.id)}
            >
              <span class="folder-name">{basename(root.path)}</span>
              <span class="folder-kind">{root.enabled ? t.watchedFolderBadge : t.addedFilesBadge}</span>
              <span class="folder-path">{root.path}</span>
            </button>
            <div class="folder-row-right">
              <span class="folder-count">
                {root.asset_count} {root.asset_count === 1 ? t.fileSingular : t.filePlural}
              </span>
              <button
                type="button"
                class="text-action danger-action"
                onclick={() => void removeFolder(root.id, root.path)}
              >
                {t.remove}
              </button>
            </div>
          </div>
        {/each}
      </div>
    </section>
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

  <main class="workspace">
    <section class="grid-pane" aria-label="Search results">
      {#if errorMessage}
        <p class="error-line">{errorMessage}</p>
      {/if}

      {#if hits.length === 0}
        <div class="empty-state">
          {#if totalUnits === 0}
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
            <p class="empty-hint">
              {t.emptyTipPrefix} <strong>{t.addFiles}</strong> {t.emptyTipMid} <em>{t.emptyTipSelectFolder}</em>{t.emptyTipSuffix}
            </p>
          {:else}
            <h2>{t.noMatchesTitle}</h2>
            <p>{t.noMatchesBody}</p>
            <button type="button" class="folder-link" onclick={resetSearchAndFilter}>
              {t.clearSearchAndFilter}
            </button>
          {/if}
        </div>
      {:else}
        <div class="plate-grid" bind:this={gridEl}>
          {#each hits as hit, idx (hit.unit_id)}
            <button
              type="button"
              data-plate-idx={idx}
              class={["plate", idx === selectedIndex && "selected"]}
              onclick={() => void selectIndex(idx)}
              ondblclick={() => void openSelected()}
            >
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
              <div class="plate-caption">
                <span class="plate-name">{basename(hit.rel_path)}</span>
                {#if hit.kind === "pdf"}
                  <span class="plate-page">p. {hit.unit_index + 1}</span>
                {/if}
              </div>
            </button>
          {/each}
        </div>
      {/if}
    </section>

    <aside class="preview-pane" aria-label="Selected item preview">
      {#if detail}
        {#if detail.thumb_key}
          <div class="preview-media" style:background={rgbHex(detail.dominant_rgb)}>
            <img
              src={resolveImageSrc(640, detail.thumb_key)}
              alt={basename(detail.rel_path)}
            />
          </div>
        {/if}

        <div>
          <h2 class="preview-title">{basename(detail.rel_path)}</h2>
          <p class="preview-path">{detail.rel_path}</p>
          <p class="preview-meta">
            {#if detail.kind === "pdf" && detail.page_count}
              {t.pageOf(detail.unit_index + 1, detail.page_count)}
            {:else if detail.width && detail.height}
              {detail.width} × {detail.height}
            {:else}
              {t.textDocument}
            {/if}
          </p>
        </div>

        {#if detail.extracted_text.trim()}
          <pre class="preview-excerpt">{detail.extracted_text}</pre>
        {/if}

        <div class="preview-actions">
          <button type="button" class="primary-action" onclick={() => void openSelected()}>
            {detail.kind === "pdf" ? t.openPage(detail.unit_index + 1) : t.open}
          </button>
          <button type="button" class="text-action" onclick={() => void copySelected()}>
            {t.copyText}
          </button>
          <button type="button" class="text-action" onclick={() => void pinSelectedToBoard()}>
            {t.pinToBoard}
          </button>
          <button type="button" class="text-action" onclick={() => void revealSelected()}>
            {t.revealInFolder}
          </button>
        </div>
      {:else}
        <div class="empty-state">
          <p>{t.previewEmpty}</p>
        </div>
      {/if}
    </aside>

    {#if isDraggingOver}
      <div class="drop-overlay" aria-live="polite">
        <div class="drop-overlay-box">
          <strong>{t.dropSpotlightTitle}</strong>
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
        class="shortcut-trigger"
        title={t.changeShortcutTitle}
        aria-expanded={showShortcutEditor}
        onclick={() => {
          shortcutError = null;
          showShortcutEditor = !showShortcutEditor;
        }}
      >
        {shortcutLabel}
      </button>
      <span class="footer-hints">
        {t.spotlightHints(shortcutLabel)}
      </span>
      <div class="lang-toggle" role="group" aria-label={t.langToggleTitle} title={t.langToggleTitle}>
        <button type="button" class="lang-btn" aria-pressed={lang === "en"} onclick={() => setLang("en")}>EN</button>
        <button type="button" class="lang-btn" aria-pressed={lang === "es"} onclick={() => setLang("es")}>ES</button>
      </div>
      <button type="button" class="theme-toggle" onclick={cycleTheme} title={t.themeToggleTitle}>
        {themeLabel(theme)}
      </button>
    </div>

    {#if showShortcutEditor}
      <div class="shortcut-popover" role="dialog" aria-label={t.shortcutLabel}>
        <span class="shortcut-popover-title">{t.shortcutLabel}</span>
        <div class="shortcut-preset-row">
          {#each ["alt+space", "ctrl+shift+f", "ctrl+alt+f"] as preset}
            <button
              type="button"
              class="theme-toggle"
              onclick={() => void saveShortcut(preset)}
            >
              {formatShortcutLabel(preset)}
            </button>
          {/each}
        </div>
        <form
          class="shortcut-form"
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
          <button type="submit" class="primary-action">{t.shortcutApply}</button>
          <button
            type="button"
            class="text-action"
            onclick={() => {
              showShortcutEditor = false;
              shortcutError = null;
            }}
          >
            {t.cancelBtn}
          </button>
        </form>
        {#if shortcutError}
          <span class="shortcut-error">{shortcutError}</span>
        {/if}
      </div>
    {/if}
  </footer>
</div>

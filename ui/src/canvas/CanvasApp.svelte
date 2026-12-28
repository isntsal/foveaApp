<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { save } from "@tauri-apps/plugin-dialog";
  import { commands, events } from "../bindings";
  import BrandMark from "../components/BrandMark.svelte";
  import MergeDialog from "../components/MergeDialog.svelte";
  import { loadSavedLang, saveLang, STRINGS, type LangChoice } from "../i18n";
  import { lacquerVar } from "../spotlight/selection";
  import {
    applyThemeChoice,
    loadSavedTheme,
    normalizeTheme,
    parsePreviewThemeParam,
    THEME_STORAGE_KEY,
    type ThemeChoice,
  } from "../theme";
  import type {
    BoardNodeItem_Serialize as BoardNodeItem,
    BoardSummary,
    CollectionSummary,
    ImportPathsResult,
    IndexingProgress_Serialize as IndexingProgress,
    UnitDetail_Serialize as UnitDetail,
  } from "../bindings";
  import ActiveCardOverlay from "./ActiveCardOverlay.svelte";
  import { SpatialCanvasEngine } from "./canvasEngine";
  import {
    resolvePaletteFromCss,
    type CanvasCard,
    type CanvasTelemetry,
    type CardTextureProvider,
    type SelectedCardRect,
    type ThumbSize,
  } from "./types";

  const isTauri =
    typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

  function parseRouteParams(): { boardId: number | null; stressCount: number } {
    const search = new URLSearchParams(window.location.search);
    const hash = window.location.hash || "";
    const qIdx = hash.indexOf("?");
    const hashParams = qIdx >= 0 ? new URLSearchParams(hash.slice(qIdx + 1)) : new URLSearchParams();
    const rawBoard = search.get("board") ?? hashParams.get("board");
    const rawStress = search.get("stress") ?? hashParams.get("stress");
    const boardId = rawBoard ? Number.parseInt(rawBoard, 10) : null;
    const stressCount = rawStress ? Number.parseInt(rawStress, 10) : 0;
    return {
      boardId: boardId !== null && Number.isFinite(boardId) ? boardId : null,
      stressCount: Number.isFinite(stressCount) ? stressCount : 0,
    };
  }

  function basename(relPath: string): string {
    const parts = relPath.split(/[\\/]/).filter(Boolean);
    return parts[parts.length - 1] || relPath;
  }

  function nodeToCard(n: BoardNodeItem): CanvasCard {
    return {
      id: n.id,
      boardId: n.board_id,
      unitId: n.unit_id,
      assetId: n.asset_id,
      relPath: n.rel_path,
      title: basename(n.rel_path),
      kind: n.kind,
      unitIndex: n.unit_index,
      pageCount: n.page_count,
      width: n.width,
      height: n.height,
      thumbKey: n.thumb_key,
      dominantRgb: n.dominant_rgb,
      snippet: n.snippet,
      x: n.x ?? 0,
      y: n.y ?? 0,
      w: n.w ?? 260,
      h: n.h ?? 210,
      note: n.note,
    };
  }

  function createStressFixture(count: number): {
    cards: CanvasCard[];
    provider: CardTextureProvider;
  } {
    const palette = [
      0x1f5e4b, 0x264b5d, 0x4b463d, 0x6b3a3a, 0x3b4958,
      0x2f5340, 0x5c5346, 0x222622, 0x415660, 0x73624f,
    ];
    const kinds: Array<"image" | "pdf" | "text"> = ["image", "image", "image", "pdf", "text"];
    const cols = Math.ceil(Math.sqrt(count * 1.35));
    const cardW = 260;
    const cardH = 210;
    const gap = 24;
    const cards: CanvasCard[] = [];

    for (let i = 0; i < count; i++) {
      const col = i % cols;
      const row = Math.floor(i / cols);
      const kind = kinds[i % kinds.length];
      const color = palette[i % palette.length];
      const file =
        kind === "pdf"
          ? `spec_${String(i).padStart(4, "0")}.pdf`
          : kind === "text"
            ? `note_${String(i).padStart(4, "0")}.md`
            : `shot_${String(i).padStart(4, "0")}.png`;
      cards.push({
        id: i + 1,
        boardId: 1,
        unitId: i + 1,
        assetId: i + 1,
        relPath: `corpus/${file}`,
        title: file,
        kind,
        unitIndex: kind === "pdf" ? i % 5 : 0,
        pageCount: kind === "pdf" ? 5 : null,
        width: kind === "text" ? null : 1280,
        height: kind === "text" ? null : 960,
        thumbKey: kind === "text" ? null : `stress_${i}`,
        dominantRgb: color,
        snippet:
          kind === "pdf"
            ? `Technical architecture figure #${i}: SQLite WAL + usearch HNSW + DirectML FP16 worker pipeline.`
            : kind === "text"
              ? `Editorial note #${i}: local-first multimodal retrieval under 15 ms with zero cloud dependencies.`
              : `Captured UI/code plate #${i}: Fovea spatial board LRU cache verification asset.`,
        x: col * (cardW + gap),
        y: row * (cardH + gap),
        w: cardW,
        h: cardH,
        note: i === 0 ? "Stress fixture reference plate" : null,
      });
    }

    const provider: CardTextureProvider = {
      async loadBitmap(
        thumbKey: string,
        size: ThumbSize,
        signal: AbortSignal,
      ): Promise<ImageBitmap> {
        if (signal.aborted) {
          throw new DOMException("aborted", "AbortError");
        }
        const drawCanvas = document.createElement("canvas");
        const ctx = drawCanvas.getContext("2d")!;
        const idx = Number.parseInt(thumbKey.replace("stress_", ""), 10) || 0;
        const w = size;
        const h = Math.round(size * 0.75);
        drawCanvas.width = w;
        drawCanvas.height = h;

        const base = palette[idx % palette.length];
        const hex = `#${base.toString(16).padStart(6, "0")}`;
        const light = idx % 2 === 0;
        ctx.fillStyle = light ? "#FAF9F6" : "#1B1D1A";
        ctx.fillRect(0, 0, w, h);

        ctx.fillStyle = hex;
        ctx.fillRect(0, 0, w, Math.round(h * 0.16));

        ctx.fillStyle = light ? "#171816" : "#ECEAE4";
        ctx.font = `600 ${Math.round(w * 0.055)}px "Cascadia Mono", Consolas, monospace`;
        ctx.fillText(`PLATE #${String(idx).padStart(4, "0")}`, Math.round(w * 0.06), Math.round(h * 0.11));

        ctx.fillStyle = light ? "#EAE6DD" : "#232622";
        ctx.fillRect(Math.round(w * 0.06), Math.round(h * 0.24), Math.round(w * 0.88), Math.round(h * 0.32));

        ctx.fillStyle = hex;
        const barCount = 4;
        for (let b = 0; b < barCount; b++) {
          const bw = Math.round(w * (0.28 + ((idx * 17 + b * 23) % 48) / 100));
          ctx.fillRect(
            Math.round(w * 0.06),
            Math.round(h * (0.64 + b * 0.075)),
            bw,
            Math.max(4, Math.round(h * 0.032)),
          );
        }

        ctx.strokeStyle = hex;
        ctx.lineWidth = Math.max(2, Math.round(w * 0.008));
        ctx.strokeRect(
          Math.round(w * 0.12),
          Math.round(h * 0.30),
          Math.round(w * 0.28),
          Math.round(h * 0.20),
        );
        ctx.strokeRect(
          Math.round(w * 0.56),
          Math.round(h * 0.30),
          Math.round(w * 0.28),
          Math.round(h * 0.20),
        );
        ctx.beginPath();
        ctx.moveTo(Math.round(w * 0.40), Math.round(h * 0.40));
        ctx.lineTo(Math.round(w * 0.56), Math.round(h * 0.40));
        ctx.stroke();

        await Promise.resolve();
        if (signal.aborted) {
          throw new DOMException("aborted", "AbortError");
        }
        return await createImageBitmap(drawCanvas);
      },
    };

    return { cards, provider };
  }

  let stageEl: HTMLDivElement | undefined = $state();
  let engine: SpatialCanvasEngine | null = null;
  let boards = $state<BoardSummary[]>([]);
  let collections = $state<CollectionSummary[]>([]);
  let activeBoardId = $state<number | null>(null);
  let selectedRect = $state<SelectedCardRect | null>(null);
  let selectedDetail = $state<UnitDetail | null>(null);
  let theme = $state<ThemeChoice>(loadSavedTheme());
  let lang = $state<LangChoice>(loadSavedLang());
  const t = $derived(STRINGS[lang]);
  let toast = $state<string | null>(null);
  let errorMessage = $state<string | null>(null);
  let showBoardMenu = $state(false);
  let showFolderPickerInMenu = $state(false);
  let showMergeBoardsModal = $state(false);
  let mergeBusy = $state(false);
  let showShortcutsPopover = $state(false);
  let creatingBoard = $state(false);
  let newBoardName = $state("");
  let renamingBoard = $state(false);
  let renameBoardName = $state("");
  let confirmingDeleteBoard = $state(false);
  let dismissedIndexingError = $state<string | null>(null);
  let pickingFiles = $state(false);
  let isDraggingOver = $state(false);
  let showDiagnostics = $state(false);
  let boardLoaded = $state(false);
  let progress = $state<IndexingProgress | null>(null);
  let pendingCenterInsert = false;
  let knownCardIds = new Set<number>();
  let cameraSaveTimer: ReturnType<typeof setTimeout> | null = null;
  const activeBoard = $derived(boards.find((b) => b.id === activeBoardId) ?? null);
  const boardMergeOptions = $derived(
    boards.map((b) => ({
      id: b.id,
      name: b.name,
      count: b.node_count,
    })),
  );
  const visibleIndexingError = $derived(
    progress?.last_error && progress.last_error !== dismissedIndexingError
      ? progress.last_error
      : null,
  );
  let telemetry = $state<CanvasTelemetry>({
    totalCards: 0,
    visibleCards: 0,
    zoom: 0.55,
    lodTier: 1,
    lodLabel: "256px",
    fps: 60,
    frameTimeP50Ms: 16.6,
    frameTimeP95Ms: 16.6,
    frameTimeMaxMs: 16.6,
    vramBytes: 0,
    vramPeakBytes: 0,
    vramBudgetBytes: 128 * 1024 * 1024,
    dotGridVramBytes: 0,
    shadowVramBytes: 0,
    cachedTextures: 0,
    evictionCount: 0,
    inFlightLoads: 0,
    totalLoads: 0,
    poolActive: 0,
    poolFree: 0,
    cameraX: 0,
    cameraY: 0,
    selectedCardId: null,
    selectedCount: 0,
    destroyed: false,
    contextLost: false,
  });

  let toastTimer: ReturnType<typeof setTimeout> | null = null;
  let moveTimer: ReturnType<typeof setTimeout> | null = null;
  const pendingMoves = new Map<number, { id: number; x: number; y: number; w: number; h: number }>();

  function showToast(msg: string) {
    toast = msg;
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      toast = null;
    }, 2600);
  }

  function setLang(next: LangChoice) {
    lang = next;
    saveLang(next);
  }

  function formatBoardImportToast(res: ImportPathsResult): string {
    const totalAdded = res.pinned_immediately + res.pending_pin_assets;
    if (res.pinned_immediately > 0 && res.pending_pin_assets > 0) {
      return t.boardPinnedAndMore(res.pinned_immediately, res.pending_pin_assets);
    }
    if (res.pending_pin_assets > 0) {
      return res.pending_pin_assets === 1
        ? t.boardIndexingOne
        : t.boardIndexingMany(res.pending_pin_assets);
    }
    if (totalAdded > 0) {
      return totalAdded === 1
        ? t.boardAddedOne
        : t.boardAddedMany(totalAdded);
    }
    if (res.folders_added > 0) {
      return t.boardWatchingFolders(res.folders_added);
    }
    if (res.unsupported_skipped > 0) {
      return t.importNoSupported;
    }
    return t.boardNothingNew;
  }

  function applyTheme(next: ThemeChoice, persist = true) {
    theme = next;
    applyThemeChoice(next, persist);
    requestAnimationFrame(() => {
      engine?.setTheme(resolvePaletteFromCss());
    });
  }

  function flushPendingMoves() {
    if (!isTauri || activeBoardId === null || pendingMoves.size === 0) return;
    const batch = Array.from(pendingMoves.values());
    pendingMoves.clear();
    void commands.updateBoardNodesLayout(activeBoardId, batch);
  }

  function queueCardMove(card: CanvasCard) {
    pendingMoves.set(card.id, {
      id: card.id,
      x: card.x,
      y: card.y,
      w: card.w,
      h: card.h,
    });
    if (moveTimer) clearTimeout(moveTimer);
    moveTimer = setTimeout(() => {
      flushPendingMoves();
    }, 180);
  }

  function queueCardsMove(cards: CanvasCard[]) {
    for (const card of cards) {
      pendingMoves.set(card.id, {
        id: card.id,
        x: card.x,
        y: card.y,
        w: card.w,
        h: card.h,
      });
    }
    if (moveTimer) clearTimeout(moveTimer);
    moveTimer = setTimeout(() => {
      flushPendingMoves();
    }, 180);
  }

  function cameraStorageKey(boardId: number): string {
    return `fovea-board-cam-${boardId}`;
  }

  function loadSavedCamera(
    boardId: number,
  ): { cameraX: number; cameraY: number; zoom: number } | null {
    try {
      const raw = localStorage.getItem(cameraStorageKey(boardId));
      if (!raw) return null;
      const parsed = JSON.parse(raw) as { cameraX?: unknown; cameraY?: unknown; zoom?: unknown };
      if (
        typeof parsed.cameraX === "number" &&
        typeof parsed.cameraY === "number" &&
        typeof parsed.zoom === "number" &&
        Number.isFinite(parsed.cameraX) &&
        Number.isFinite(parsed.cameraY) &&
        Number.isFinite(parsed.zoom)
      ) {
        return { cameraX: parsed.cameraX, cameraY: parsed.cameraY, zoom: parsed.zoom };
      }
    } catch {
      // ignore storage errors
    }
    return null;
  }

  function scheduleSaveCamera(cam: { cameraX: number; cameraY: number; zoom: number }) {
    if (activeBoardId === null) return;
    const bid = activeBoardId;
    if (cameraSaveTimer) clearTimeout(cameraSaveTimer);
    cameraSaveTimer = setTimeout(() => {
      try {
        localStorage.setItem(cameraStorageKey(bid), JSON.stringify(cam));
      } catch {
        // ignore storage errors
      }
    }, 250);
  }

  function alignSelectedCards() {
    if (!engine) return;
    const moved = engine.alignSelectedToGrid();
    if (moved.length >= 2) {
      if (isTauri && activeBoardId !== null) {
        queueCardsMove(moved);
      }
      showToast(t.alignedCards(moved.length));
    }
  }

  async function loadBoard(boardId: number | null, fitView = true) {
    if (!isTauri) return;
    errorMessage = null;
    const prevCount = telemetry.totalCards;
    const listRes = await commands.listBoards();
    if (listRes.status === "ok") {
      boards = listRes.data;
    }
    const detailRes = await commands.getBoardDetail(boardId);
    if (detailRes.status === "error") {
      errorMessage = detailRes.error;
      return;
    }
    if (!detailRes.data) return;
    const nextBoardId = detailRes.data.board.id;
    activeBoardId = nextBoardId;
    const cards = detailRes.data.nodes.map(nodeToCard);

    if (pendingCenterInsert && engine && cards.length > 0) {
      const added = cards.filter((c) => !knownCardIds.has(c.id));
      if (added.length > 0) {
        const center = engine.getViewportCenterWorld();
        const cols = Math.max(1, Math.ceil(Math.sqrt(added.length * 1.25)));
        const rows = Math.ceil(added.length / cols);
        const gap = 24;
        const cellW = Math.max(...added.map((c) => c.w)) + gap;
        const cellH = Math.max(...added.map((c) => c.h)) + gap;
        const startX = center.x - (cols * cellW - gap) * 0.5;
        const startY = center.y - (rows * cellH - gap) * 0.5;
        const movedBatch: Array<{ id: number; x: number; y: number; w: number; h: number }> = [];
        added.forEach((c, idx) => {
          c.x = startX + (idx % cols) * cellW;
          c.y = startY + Math.floor(idx / cols) * cellH;
          movedBatch.push({ id: c.id, x: c.x, y: c.y, w: c.w, h: c.h });
        });
        pendingCenterInsert = false;
        void commands.updateBoardNodesLayout(nextBoardId, movedBatch);
      }
    }
    knownCardIds = new Set(cards.map((c) => c.id));

    const savedCam = fitView && cards.length > 0 ? loadSavedCamera(nextBoardId) : null;
    if (savedCam && engine) {
      engine.setCards(cards, false);
      engine.setCamera(savedCam.cameraX, savedCam.cameraY, savedCam.zoom);
    } else {
      engine?.setCards(cards, fitView || (prevCount === 0 && cards.length > 0));
    }
    boardLoaded = true;
  }

  async function importToBoard(paths: string[]) {
    if (!isTauri || paths.length === 0) return;
    errorMessage = null;
    pendingCenterInsert = true;
    try {
      const res = await commands.importPaths(paths, activeBoardId);
      if (res.status === "ok") {
        showToast(formatBoardImportToast(res.data));
        if (res.data.pinned_immediately > 0 && activeBoardId !== null) {
          await loadBoard(activeBoardId, false);
        }
      } else {
        errorMessage = res.error;
      }
    } catch (err) {
      errorMessage = err instanceof Error ? err.message : String(err);
    }
  }

  async function handleBoardPaste() {
    if (!isTauri) return;
    errorMessage = null;
    pendingCenterInsert = true;
    try {
      const clipRes = await commands.inspectClipboard();
      if (clipRes.status !== "ok") {
        errorMessage = clipRes.error;
        return;
      }
      if (clipRes.data.file_paths.length > 0) {
        await importToBoard(clipRes.data.file_paths);
        return;
      }
      if (clipRes.data.has_bitmap) {
        const res = await commands.saveClipboardImageAndIndex(null, activeBoardId, null);
        if (res.status === "ok") {
          showToast(t.boardSavedClip);
        } else {
          errorMessage = res.error;
        }
      }
    } catch (err) {
      errorMessage = err instanceof Error ? err.message : String(err);
    }
  }

  async function loadUnitDetailForSelection(card: CanvasCard | null) {
    if (!card) {
      selectedDetail = null;
      return;
    }
    if (!isTauri) {
      selectedDetail = {
        unit_id: card.unitId,
        asset_id: card.assetId,
        abs_path: `C:\\stress\\${card.relPath.replaceAll("/", "\\")}`,
        rel_path: card.relPath,
        kind: card.kind,
        unit_index: card.unitIndex,
        page_count: card.pageCount,
        width: card.width,
        height: card.height,
        thumb_key: card.thumbKey,
        dominant_rgb: card.dominantRgb,
        extracted_text: card.snippet,
        collection_ids: [],
      };
      return;
    }
    const res = await commands.getUnitDetail(card.unitId);
    if (res.status === "ok") {
      selectedDetail = res.data;
    }
  }

  async function submitNewBoard() {
    const clean = newBoardName.trim();
    if (!clean) {
      creatingBoard = false;
      return;
    }
    if (!isTauri) {
      creatingBoard = false;
      newBoardName = "";
      showToast("Preview mode: board creation disabled");
      return;
    }
    const res = await commands.createBoard(clean);
    if (res.status === "ok") {
      creatingBoard = false;
      newBoardName = "";
      confirmingDeleteBoard = false;
      await loadBoard(res.data.id, true);
      showToast(t.createdBoard(res.data.name));
    } else {
      errorMessage = res.error;
    }
  }

  function startRenameBoard() {
    if (!activeBoard) return;
    creatingBoard = false;
    confirmingDeleteBoard = false;
    renameBoardName = activeBoard.name;
    renamingBoard = true;
  }

  async function submitRenameBoard() {
    const clean = renameBoardName.trim();
    if (!clean || activeBoardId === null) {
      renamingBoard = false;
      return;
    }
    if (!isTauri) {
      boards = boards.map((b) => (b.id === activeBoardId ? { ...b, name: clean } : b));
      renamingBoard = false;
      showToast(t.renamedBoard(clean));
      return;
    }
    const res = await commands.renameBoard(activeBoardId, clean);
    if (res.status === "ok") {
      renamingBoard = false;
      await loadBoard(activeBoardId, false);
      showToast(t.renamedBoard(clean));
    } else {
      errorMessage = res.error;
    }
  }

  async function handleDeleteBoard() {
    if (!activeBoard || activeBoardId === null || boards.length <= 1) return;
    if (!confirmingDeleteBoard) {
      confirmingDeleteBoard = true;
      return;
    }
    const targetId = activeBoardId;
    const targetName = activeBoard.name;
    confirmingDeleteBoard = false;
    if (!isTauri) {
      boards = boards.filter((b) => b.id !== targetId);
      activeBoardId = boards[0]?.id ?? null;
      showToast(t.deletedBoard(targetName));
      return;
    }
    const res = await commands.deleteBoard(targetId);
    if (res.status === "ok") {
      await loadBoard(null, true);
      showToast(t.deletedBoard(targetName));
    } else {
      errorMessage = res.error;
    }
  }

  async function addFilesToBoard() {
    if (!isTauri) {
      showToast("Preview mode: file picker disabled");
      return;
    }
    if (pickingFiles) return;
    pickingFiles = true;
    errorMessage = null;
    pendingCenterInsert = true;
    try {
      const res = await commands.pickFilesAndAdd(activeBoardId, lang);
      if (res.status === "ok" && res.data) {
        showToast(formatBoardImportToast(res.data));
        if (res.data.pinned_immediately > 0 && activeBoardId !== null) {
          await loadBoard(activeBoardId, false);
        }
      } else if (res.status === "error") {
        errorMessage = res.error;
      }
    } catch (err) {
      errorMessage = err instanceof Error ? err.message : String(err);
    } finally {
      pickingFiles = false;
    }
  }

  async function refreshCollections() {
    if (!isTauri) return;
    const res = await commands.listCollections();
    if (res.status === "ok") {
      collections = res.data;
    }
  }

  async function addFromCollection(col: CollectionSummary) {
    if (!isTauri || activeBoardId === null) {
      showBoardMenu = false;
      showFolderPickerInMenu = false;
      showToast(t.addedFromFolderToast(col.asset_count, col.name));
      return;
    }
    const res = await commands.populateBoardFromCollection(activeBoardId, col.id, 1000);
    if (res.status === "ok") {
      showBoardMenu = false;
      showFolderPickerInMenu = false;
      await loadBoard(activeBoardId, false);
      showToast(t.addedFromFolderToast(res.data, col.name));
    } else {
      errorMessage = res.error;
    }
  }

  async function confirmMergeBoards(
    sourceBoardId: number,
    targetBoardId: number,
    keepSource: boolean,
  ) {
    if (!isTauri) {
      showMergeBoardsModal = false;
      showToast(t.mergedBoardsToast(6));
      return;
    }
    mergeBusy = true;
    try {
      const res = await commands.mergeBoards(sourceBoardId, targetBoardId, keepSource);
      if (res.status === "ok") {
        showMergeBoardsModal = false;
        await loadBoard(res.data.target_board_id, true);
        showToast(t.mergedBoardsToast(res.data.moved_count));
      } else {
        errorMessage = res.error;
      }
    } finally {
      mergeBusy = false;
    }
  }

  function sanitizeMdFilename(name: string, fallback: string): string {
    const cleaned = name.replaceAll(/[\\/:*?"<>|]+/g, "-").trim();
    return `${cleaned || fallback}.md`;
  }

  async function exportBoardMarkdownAction() {
    if (!activeBoard || activeBoardId === null) return;
    if (!isTauri) {
      showToast(t.exportedMarkdownToast(activeBoard.node_count));
      return;
    }
    try {
      const targetPath = await save({
        title: t.exportBoardMarkdownTitle,
        defaultPath: sanitizeMdFilename(activeBoard.name, "fovea-board"),
        filters: [{ name: "Markdown", extensions: ["md"] }],
      });
      if (!targetPath) return;
      const res = await commands.exportBoardMarkdown(activeBoardId, targetPath);
      if (res.status === "ok") {
        showToast(t.exportedMarkdownToast(res.data.item_count));
      } else {
        errorMessage = res.error;
      }
    } catch (err) {
      errorMessage = err instanceof Error ? err.message : String(err);
    }
  }

  async function populateCurrentBoard() {
    if (!isTauri || activeBoardId === null) {
      showToast("Preview mode: populate disabled");
      return;
    }
    const res = await commands.populateBoardFromIndex(activeBoardId, 1000);
    if (res.status === "ok") {
      await loadBoard(activeBoardId, true);
      showToast(t.addedIndexedItems(res.data));
    } else {
      errorMessage = res.error;
    }
  }

  async function openSelected() {
    if (!selectedRect) return;
    if (!isTauri) {
      showToast("Preview mode: open action disabled");
      return;
    }
    const res = await commands.openUnit(selectedRect.card.unitId);
    if (res.status === "error") errorMessage = res.error;
  }

  async function copySelected() {
    if (!selectedRect) return;
    if (!isTauri) {
      showToast("Copied excerpt");
      return;
    }
    const res = await commands.copyUnitText(selectedRect.card.unitId);
    if (res.status === "ok") showToast(res.data);
    else errorMessage = res.error;
  }

  async function revealSelected() {
    if (!selectedRect || !isTauri) return;
    const res = await commands.revealUnit(selectedRect.card.unitId);
    if (res.status === "error") errorMessage = res.error;
  }

  async function saveSelectedNote(note: string) {
    if (!selectedRect) return;
    const cleaned = note.trim() || null;
    engine?.updateCardNote(selectedRect.card.id, cleaned);
    if (!isTauri) return;
    const res = await commands.updateBoardNodeNote(selectedRect.card.id, cleaned);
    if (res.status === "error") errorMessage = res.error;
  }

  async function removeSelected() {
    if (!selectedRect) return;
    const nodeId = selectedRect.card.id;
    engine?.removeCard(nodeId);
    if (!isTauri) {
      showToast("Removed from preview board");
      return;
    }
    const res = await commands.removeBoardNode(nodeId);
    if (res.status === "error") errorMessage = res.error;
  }

  function destroyEngineSync() {
    flushPendingMoves();
    engine?.destroy();
    engine = null;
  }

  async function openSpotlightWindow() {
    if (!isTauri) {
      window.location.href = "/";
      return;
    }
    const res = await commands.openSpotlight();
    if (res.status === "error") {
      errorMessage = res.error;
    }
  }

  function isEditableElement(el: Element | null): boolean {
    if (!el) return false;
    const tag = el.tagName;
    return (
      tag === "INPUT" ||
      tag === "TEXTAREA" ||
      tag === "SELECT" ||
      (el as HTMLElement).isContentEditable
    );
  }

  function handleKeydown(ev: KeyboardEvent) {
    if (ev.key.toLowerCase() === "q" && (ev.ctrlKey || ev.metaKey)) {
      ev.preventDefault();
      if (isTauri) {
        destroyEngineSync();
        void commands.quitApp();
      }
      return;
    }

    if (
      ev.key.toLowerCase() === "d" &&
      (ev.ctrlKey || ev.metaKey) &&
      ev.shiftKey
    ) {
      ev.preventDefault();
      showDiagnostics = !showDiagnostics;
      return;
    }

    if (creatingBoard || renamingBoard || isEditableElement(document.activeElement)) return;

    if (ev.key.toLowerCase() === "g" && !ev.ctrlKey && !ev.metaKey && !ev.altKey) {
      if (telemetry.selectedCount >= 2) {
        ev.preventDefault();
        alignSelectedCards();
      }
      return;
    }

    if (ev.key.toLowerCase() === "v" && (ev.ctrlKey || ev.metaKey)) {
      ev.preventDefault();
      void handleBoardPaste();
      return;
    }

    if (ev.key === "Escape") {
      ev.preventDefault();
      if (showMergeBoardsModal) {
        showMergeBoardsModal = false;
      } else if (showShortcutsPopover) {
        showShortcutsPopover = false;
      } else if (showBoardMenu) {
        showBoardMenu = false;
        showFolderPickerInMenu = false;
        creatingBoard = false;
        renamingBoard = false;
        confirmingDeleteBoard = false;
      } else if (selectedRect) {
        engine?.selectCard(null);
      } else if (isTauri) {
        destroyEngineSync();
        void commands.dismissCanvas();
      }
    } else if ((ev.key === "+" || ev.key === "=") && !ev.ctrlKey) {
      engine?.setZoom(engine.getZoom() * 1.25);
    } else if (ev.key === "-" && !ev.ctrlKey) {
      engine?.setZoom(engine.getZoom() * 0.8);
    } else if (ev.key === "0") {
      engine?.fitToBounds();
    }
  }

  function handleBeforeUnload() {
    destroyEngineSync();
  }

  onMount(() => {
    applyTheme(loadSavedTheme(), false);

    const route = parseRouteParams();
    if (!isTauri) {
      const sp = new URLSearchParams(window.location.search);
      const qTheme = parsePreviewThemeParam(window.location.search);
      if (qTheme) applyTheme(qTheme, false);
      const qLang = sp.get("lang");
      if (qLang === "en" || qLang === "es") {
        setLang(qLang);
      }
      if (sp.get("diag") === "1") {
        showDiagnostics = true;
      }
      if (sp.get("boardMenu") === "1") {
        showBoardMenu = true;
        showFolderPickerInMenu = true;
      }
      if (sp.get("mergeBoard") === "1") {
        showMergeBoardsModal = true;
      }
      if (sp.get("shortcuts") === "1") {
        showShortcutsPopover = true;
      }
    }
    let lastSelectedId: number | null = null;
    let unlistenBoard: (() => void) | null = null;
    let unlistenCollections: (() => void) | null = null;
    let unlistenProgress: (() => void) | null = null;
    let unlistenDrag: (() => void) | null = null;

    const initAsync = async () => {
      if (!stageEl) return;
      const stressFixture =
        !isTauri && route.stressCount > 0
          ? createStressFixture(Math.min(5000, Math.max(10, route.stressCount)))
          : !isTauri
            ? createStressFixture(24)
            : null;

      const created = new SpatialCanvasEngine({
        host: stageEl,
        palette: resolvePaletteFromCss(),
        provider: stressFixture?.provider,
        callbacks: {
          onTelemetry: (t) => {
            telemetry = t;
          },
          onSelectionChange: (rect) => {
            selectedRect = rect;
            const nextId = rect?.card.id ?? null;
            if (nextId !== lastSelectedId) {
              lastSelectedId = nextId;
              void loadUnitDetailForSelection(rect?.card ?? null);
            }
          },
          onCardMoved: queueCardMove,
          onCardsMoved: queueCardsMove,
          onCameraChange: scheduleSaveCamera,
          onCardOpen: (card) => {
            if (isTauri) {
              void commands.openUnit(card.unitId);
            } else {
              showToast(`Preview open: ${card.title}`);
            }
          },
        },
      });
      engine = created;
      await created.init();

      // Expose deterministic benchmark hook for Gate 4 verification.
      (window as unknown as Record<string, unknown>).__FOVEA_CANVAS_BENCH__ = {
        setCamera: (x: number, y: number, z: number) => engine?.setCamera(x, y, z),
        fitToBounds: () => engine?.fitToBounds(),
        resetMetrics: () => engine?.resetFrameMetrics(),
        getTelemetry: () => engine?.getTelemetry() ?? telemetry,
        selectCardByIndex: (idx: number) => engine?.selectCardByIndex(idx) ?? null,
        setTheme: (next: ThemeChoice) => applyTheme(next),
        runSweep: async (params: {
          zoom: number;
          frames: number;
          startX: number;
          startY: number;
          dx: number;
          dy: number;
        }) => {
          if (!engine) return null;
          engine.setCamera(params.startX, params.startY, params.zoom);
          engine.resetFrameMetrics();
          for (let i = 0; i < params.frames; i++) {
            engine.setCamera(
              params.startX + params.dx * (i / Math.max(1, params.frames - 1)),
              params.startY + params.dy * (i / Math.max(1, params.frames - 1)),
              params.zoom,
            );
            await new Promise<void>((r) => requestAnimationFrame(() => r()));
          }
          await new Promise((r) => setTimeout(r, 250));
          return engine.getTelemetry();
        },
        triggerDestroy: () => {
          destroyEngineSync();
          return telemetry;
        },
      };

      if (stressFixture) {
        const now = Date.now();
        boards = [
          {
            id: 1,
            name: stressFixture.cards.length >= 100 ? "Stress Board" : "Preview Board",
            updated_ms: now,
            node_count: stressFixture.cards.length,
          },
          {
            id: 2,
            name: "Architecture Notes",
            updated_ms: now - 1000,
            node_count: 8,
          },
        ];
        collections = [
          { id: 1, name: "Arquitectura Core", color_tag: "emerald", asset_count: 3, created_ms: now, updated_ms: now },
          { id: 2, name: "Referencias SQL", color_tag: "cobalt", asset_count: 3, created_ms: now, updated_ms: now },
          { id: 3, name: "Benchmarks RAM", color_tag: "ochre", asset_count: 2, created_ms: now, updated_ms: now },
        ];
        activeBoardId = 1;
        created.setCards(stressFixture.cards, true);
        boardLoaded = true;
      } else {
        await Promise.all([loadBoard(route.boardId, true), refreshCollections()]);
        boardLoaded = true;
        unlistenBoard = await events.boardUpdatedEvent.listen((ev) => {
          if (activeBoardId === null || ev.payload.board_id === activeBoardId) {
            void loadBoard(ev.payload.board_id, false);
          }
        });
        unlistenCollections = await events.collectionsUpdatedEvent.listen(() => {
          void refreshCollections();
        });
        unlistenProgress = await events.indexingProgressEvent.listen((ev) => {
          progress = ev.payload;
        });
        try {
          const { getCurrentWebview } = await import("@tauri-apps/api/webview");
          unlistenDrag = await getCurrentWebview().onDragDropEvent((ev) => {
            if (ev.payload.type === "enter" || ev.payload.type === "over") {
              isDraggingOver = true;
            } else if (ev.payload.type === "leave") {
              isDraggingOver = false;
            } else if (ev.payload.type === "drop") {
              isDraggingOver = false;
              void importToBoard(ev.payload.paths);
            }
          });
        } catch {
          // ignore if drag-drop listener unavailable
        }
      }
    };

    void initAsync();

    const onStorage = (ev: StorageEvent) => {
      if (ev.key === "fovea-lang" && (ev.newValue === "en" || ev.newValue === "es")) {
        lang = ev.newValue;
      } else if (ev.key === THEME_STORAGE_KEY) {
        const next = normalizeTheme(ev.newValue);
        if (next) applyTheme(next, false);
      }
    };
    const onDocClick = (ev: MouseEvent) => {
      const target = ev.target as HTMLElement | null;
      if (showBoardMenu && !target?.closest(".board-menu-wrap")) {
        showBoardMenu = false;
        creatingBoard = false;
        renamingBoard = false;
        confirmingDeleteBoard = false;
      }
      if (
        showShortcutsPopover &&
        !target?.closest(".shortcuts-popover") &&
        !target?.closest(".shortcuts-toggle-btn")
      ) {
        showShortcutsPopover = false;
      }
    };
    window.addEventListener("storage", onStorage);
    window.addEventListener("mousedown", onDocClick);
    document.documentElement.lang = lang;

    window.addEventListener("beforeunload", handleBeforeUnload);
    window.addEventListener("pagehide", handleBeforeUnload);

    return () => {
      window.removeEventListener("storage", onStorage);
      window.removeEventListener("mousedown", onDocClick);
      window.removeEventListener("beforeunload", handleBeforeUnload);
      window.removeEventListener("pagehide", handleBeforeUnload);
      if (unlistenBoard) unlistenBoard();
      if (unlistenCollections) unlistenCollections();
      if (unlistenProgress) unlistenProgress();
      if (unlistenDrag) unlistenDrag();
    };
  });

  onDestroy(() => {
    if (toastTimer) clearTimeout(toastTimer);
    if (moveTimer) clearTimeout(moveTimer);
    if (cameraSaveTimer) clearTimeout(cameraSaveTimer);
    destroyEngineSync();
  });

  const vramMb = $derived(telemetry.vramBytes / (1024 * 1024));
  const vramBudgetMb = $derived(telemetry.vramBudgetBytes / (1024 * 1024));
  const zoomPct = $derived(Math.round(telemetry.zoom * 100));
</script>

<svelte:window onkeydown={handleKeydown} />

<div class="canvas-shell">
  <header class="canvas-bar">
    <div class="bar-left">
      <BrandMark />

      <div class="board-menu-wrap">
        <button
          type="button"
          class="board-menu-trigger"
          aria-label={t.boardMenuAria}
          aria-expanded={showBoardMenu}
          onclick={() => {
            showBoardMenu = !showBoardMenu;
            if (!showBoardMenu) {
              creatingBoard = false;
              renamingBoard = false;
              confirmingDeleteBoard = false;
            }
          }}
        >
          <span>{activeBoard?.name ?? "Fovea"}</span>
          {#if activeBoard}
            <span class="board-menu-count">({activeBoard.node_count})</span>
          {/if}
          <span class="board-menu-caret" aria-hidden="true">▾</span>
        </button>

        {#if showBoardMenu}
          <div class="board-menu-popover" role="menu" aria-label={t.boardMenuAria}>
            <span class="menu-section-label">{t.boardsListLabel}</span>
            {#each boards as b (b.id)}
              <button
                type="button"
                role="menuitem"
                class={["menu-item", b.id === activeBoardId && "active"]}
                onclick={() => {
                  renamingBoard = false;
                  confirmingDeleteBoard = false;
                  showBoardMenu = false;
                  void loadBoard(b.id, true);
                }}
              >
                <span>{b.name}</span>
                <span class="menu-count">{b.node_count}</span>
              </button>
            {/each}

            <div class="menu-divider"></div>
            <span class="menu-section-label">{t.boardActionsLabel}</span>

            {#if creatingBoard}
              <form
                class="menu-inline-form"
                onsubmit={(e) => {
                  e.preventDefault();
                  void submitNewBoard();
                  showBoardMenu = false;
                }}
              >
                <input
                  class="new-board-input"
                  type="text"
                  placeholder={t.boardNamePlaceholder}
                  bind:value={newBoardName}
                />
                <div class="menu-form-actions">
                  <button type="submit" class="primary-action">{t.createBtn}</button>
                  <button type="button" class="text-action" onclick={() => (creatingBoard = false)}>
                    {t.cancelBtn}
                  </button>
                </div>
              </form>
            {:else if renamingBoard}
              <form
                class="menu-inline-form"
                onsubmit={(e) => {
                  e.preventDefault();
                  void submitRenameBoard();
                  showBoardMenu = false;
                }}
              >
                <input
                  class="new-board-input"
                  type="text"
                  placeholder={t.boardNamePlaceholder}
                  bind:value={renameBoardName}
                />
                <div class="menu-form-actions">
                  <button type="submit" class="primary-action">{t.saveBtn}</button>
                  <button type="button" class="text-action" onclick={() => (renamingBoard = false)}>
                    {t.cancelBtn}
                  </button>
                </div>
              </form>
            {:else}
              <button
                type="button"
                role="menuitem"
                class="menu-item"
                onclick={() => {
                  renamingBoard = false;
                  confirmingDeleteBoard = false;
                  creatingBoard = true;
                }}
              >
                <span>{t.newBoardBtn}</span>
              </button>
              {#if activeBoard}
                <button
                  type="button"
                  role="menuitem"
                  class="menu-item"
                  onclick={startRenameBoard}
                >
                  <span>{t.renameBoardBtn}</span>
                </button>
              {/if}
              <button
                type="button"
                role="menuitem"
                class="menu-item"
                onclick={() => {
                  showBoardMenu = false;
                  void populateCurrentBoard();
                }}
              >
                <span>{t.addAllIndexed}</span>
              </button>
              <button
                type="button"
                role="menuitem"
                class="menu-item"
                onclick={() => {
                  showFolderPickerInMenu = !showFolderPickerInMenu;
                }}
              >
                <span>{t.addFromFolderAction}</span>
                <span class="menu-count">{showFolderPickerInMenu ? "▾" : "▸"}</span>
              </button>
              {#if showFolderPickerInMenu}
                <div class="menu-sublist">
                  {#if collections.length === 0}
                    <span class="menu-empty-note">{t.noFoveaFoldersYet}</span>
                  {:else}
                    {#each collections as col (col.id)}
                      <button
                        type="button"
                        role="menuitem"
                        class="menu-item menu-subitem"
                        onclick={() => void addFromCollection(col)}
                      >
                        <span class="menu-folder-left">
                          <span class="menu-folder-dot" style:background={lacquerVar(col.color_tag)}></span>
                          <span>{col.name}</span>
                        </span>
                        <span class="menu-count">{col.asset_count}</span>
                      </button>
                    {/each}
                  {/if}
                </div>
              {/if}
              {#if (boards.length > 1 && activeBoard) || activeBoard}
                <div class="menu-divider"></div>
              {/if}
              {#if boards.length > 1 && activeBoard}
                <button
                  type="button"
                  role="menuitem"
                  class="menu-item"
                  onclick={() => {
                    showBoardMenu = false;
                    showFolderPickerInMenu = false;
                    showShortcutsPopover = false;
                    engine?.selectCard(null);
                    showMergeBoardsModal = true;
                  }}
                >
                  <span>{t.mergeWithBoardAction}</span>
                </button>
              {/if}
              {#if activeBoard}
                <button
                  type="button"
                  role="menuitem"
                  class="menu-item"
                  onclick={() => {
                    showBoardMenu = false;
                    showFolderPickerInMenu = false;
                    void exportBoardMarkdownAction();
                  }}
                >
                  <span>{t.exportBoardMarkdownAction}</span>
                </button>
              {/if}
              {#if boards.length > 1 && activeBoard}
                <div class="menu-divider"></div>
                <button
                  type="button"
                  role="menuitem"
                  class="menu-item danger"
                  onblur={() => (confirmingDeleteBoard = false)}
                  onclick={() => void handleDeleteBoard()}
                >
                  <span>{confirmingDeleteBoard ? t.confirmDeleteBoard : t.deleteBoardBtn}</span>
                </button>
              {/if}
            {/if}
          </div>
        {/if}
      </div>

      {#if telemetry.selectedCount >= 2}
        <button
          type="button"
          class="selection-pill"
          title={t.alignGridTitle}
          onclick={alignSelectedCards}
        >
          {t.selectedCardsCount(telemetry.selectedCount)} · {t.alignGridBtn}
        </button>
      {/if}
    </div>

    <div class="bar-right">
      <button type="button" class="ghost-link" onclick={() => void openSpotlightWindow()}>
        {t.searchBtn}
      </button>
      <button
        type="button"
        class="primary-action"
        disabled={pickingFiles}
        onclick={() => void addFilesToBoard()}
      >
        {pickingFiles ? t.addFilesOpening : `+ ${t.addFiles}`}
      </button>
    </div>
  </header>

  <main class="canvas-stage-wrap">
    <div class="canvas-stage" bind:this={stageEl}></div>

    <div
      class="floating-zoom"
      role="group"
      aria-label="Zoom controls"
      onpointerdown={(e) => e.stopPropagation()}
      onwheel={(e) => e.stopPropagation()}
    >
      <button type="button" class="zoom-btn" onclick={() => engine?.setZoom(engine.getZoom() * 0.8)}>−</button>
      <button type="button" class="zoom-btn zoom-readout" onclick={() => engine?.setZoom(1)}>{zoomPct}%</button>
      <button type="button" class="zoom-btn" onclick={() => engine?.setZoom(engine.getZoom() * 1.25)}>+</button>
      <button type="button" class="zoom-btn" onclick={() => engine?.fitToBounds()}>{t.fitBtn}</button>
    </div>

    {#if !boardLoaded && !telemetry.destroyed}
      <div class="canvas-loading" aria-busy="true" aria-label={t.loadingLabel}>
        <div class="canvas-loading-grid">
          {#each [0, 1, 2, 3, 4, 5] as s (s)}
            <div class="skeleton-block canvas-loading-card"></div>
          {/each}
        </div>
      </div>
    {:else if telemetry.totalCards === 0 && !telemetry.destroyed}
      <div class="canvas-empty">
        <div class="canvas-empty-hero">
          <h2>{t.boardEmptyTitle}</h2>
          <p>{t.boardEmptyBody}</p>
          <div class="canvas-empty-actions">
            <button
              type="button"
              class="primary-action"
              disabled={pickingFiles}
              onclick={() => void addFilesToBoard()}
            >
              {pickingFiles ? t.addFilesOpening : t.addFiles}
            </button>
            <button type="button" class="bar-btn" onclick={() => void populateCurrentBoard()}>
              {t.addAllFromLibrary}
            </button>
          </div>
        </div>
        <div class="canvas-empty-strip" role="list">
          <div class="canvas-empty-col" role="listitem">
            <strong>{t.boardEmptyCol1Title}</strong>
            <span>{t.boardEmptyCol1Body}</span>
          </div>
          <div class="canvas-empty-col" role="listitem">
            <strong>{t.boardEmptyCol2Title}</strong>
            <span>{t.boardEmptyCol2Body}</span>
          </div>
          <div class="canvas-empty-col" role="listitem">
            <strong>{t.boardEmptyCol3Title}</strong>
            <span>{t.boardEmptyCol3Body}</span>
          </div>
        </div>
      </div>
    {/if}

    {#if selectedRect}
      <ActiveCardOverlay
        selection={selectedRect}
        detail={selectedDetail}
        {lang}
        onOpen={() => void openSelected()}
        onCopy={() => void copySelected()}
        onReveal={() => void revealSelected()}
        onSaveNote={(note) => void saveSelectedNote(note)}
        onRemove={() => void removeSelected()}
        onClose={() => engine?.selectCard(null)}
      />
    {/if}

    {#if showMergeBoardsModal && boards.length >= 2 && activeBoardId !== null}
      <MergeDialog
        mode="boards"
        options={boardMergeOptions}
        initialSourceId={boards.find((b) => b.id !== activeBoardId)?.id ?? activeBoardId}
        initialTargetId={activeBoardId}
        {lang}
        busy={mergeBusy}
        onConfirm={(src, dst, keep) => void confirmMergeBoards(src, dst, keep)}
        onClose={() => {
          if (!mergeBusy) showMergeBoardsModal = false;
        }}
      />
    {/if}

    {#if isDraggingOver}
      <div class="drop-overlay" aria-live="polite">
        <div class="drop-overlay-box">
          <strong>{t.dropBoardTitle}</strong>
          <span>{t.dropBoardSub}</span>
        </div>
      </div>
    {/if}

    {#if errorMessage}
      <p class="canvas-error">{errorMessage}</p>
    {:else if visibleIndexingError}
      <div class="canvas-error canvas-error-row" role="alert">
        <span>{t.indexingErrorPrefix} {visibleIndexingError}</span>
        <button
          type="button"
          class="canvas-error-dismiss"
          onclick={() => (dismissedIndexingError = visibleIndexingError)}
        >
          {t.dismiss}
        </button>
      </div>
    {/if}
  </main>

  <footer class="status-footer">
    <div class="footer-left">
      <span>
        {telemetry.totalCards} {telemetry.totalCards === 1 ? t.cardSingular : t.cardPlural} · {telemetry.visibleCards} {t.visibleWord}{#if showDiagnostics} · LOD {telemetry.lodTier} ({telemetry.lodLabel}) · {vramMb.toFixed(1)} / {vramBudgetMb.toFixed(0)} MB VRAM · {Math.round(telemetry.fps)} FPS{/if}
      </span>
      {#if progress?.active}
        <span class="footer-indexing">
          {t.boardIndexing(progress.queued, progress.current_file)}
        </span>
      {/if}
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
          if (next) {
            showBoardMenu = false;
            showFolderPickerInMenu = false;
          }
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
          if (val) applyTheme(val);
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
            onclick={() => (showShortcutsPopover = false)}
          >
            ×
          </button>
        </div>

        <div class="shortcut-group">
          <span class="shortcut-group-label">{t.scGroupCanvas}</span>
          <div class="shortcut-row">
            <span>{t.scPanCanvas}</span>
            <span class="shortcut-keys"><kbd class="keycap">Drag</kbd></span>
          </div>
          <div class="shortcut-row">
            <span>{t.scZoomCanvas}</span>
            <span class="shortcut-keys"><kbd class="keycap">Wheel</kbd><kbd class="keycap">+</kbd><kbd class="keycap">−</kbd></span>
          </div>
          <div class="shortcut-row">
            <span>{t.scFitCanvas}</span>
            <span class="shortcut-keys"><kbd class="keycap">0</kbd></span>
          </div>
          <div class="shortcut-row">
            <span>{t.scPasteItem}</span>
            <span class="shortcut-keys"><kbd class="keycap">Ctrl</kbd><kbd class="keycap">V</kbd></span>
          </div>
        </div>

        <div class="shortcut-group">
          <span class="shortcut-group-label">{t.scGroupSelection}</span>
          <div class="shortcut-row">
            <span>{t.scMarqueeSelect}</span>
            <span class="shortcut-keys"><kbd class="keycap">Shift</kbd><kbd class="keycap">Drag</kbd></span>
          </div>
          <div class="shortcut-row">
            <span>{t.scAlignGrid}</span>
            <span class="shortcut-keys"><kbd class="keycap">G</kbd></span>
          </div>
        </div>

        <div class="shortcut-group">
          <span class="shortcut-group-label">{t.scGroupWindow}</span>
          <div class="shortcut-row">
            <span>{t.scToggleDiag}</span>
            <span class="shortcut-keys"><kbd class="keycap">Ctrl</kbd><kbd class="keycap">Shift</kbd><kbd class="keycap">D</kbd></span>
          </div>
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

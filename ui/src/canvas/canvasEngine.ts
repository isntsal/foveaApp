import "pixi.js/unsafe-eval";
import {
  Application,
  BitmapFont,
  BitmapText,
  Container,
  ImageSource,
  Sprite,
  Texture,
  TilingSprite,
} from "pixi.js";
import { computeAlignedGridPositions, SpatialIndex } from "./spatialIndex.ts";
import {
  DEFAULT_VRAM_BUDGET_BYTES,
  DefaultThumbProvider,
  TextureCache,
  thumbCacheKey,
} from "./textureCache.ts";
import type {
  CanvasCard,
  CanvasTelemetry,
  CardTextureProvider,
  LodTier,
  SelectedCardRect,
  ThemePalette,
  ThumbSize,
} from "./types.ts";

const MIN_ZOOM = 0.06;
const MAX_ZOOM = 3.0;
const LOD1_THRESHOLD = 0.25;
const LOD2_THRESHOLD = 0.85;
const CAPTION_BAR_H = 28;
const MAT_PAD = 7;
const DOT_GRID_SIZE = 32;
const DOT_GRID_VRAM_BYTES = DOT_GRID_SIZE * DOT_GRID_SIZE * 4;
const SHADOW_TEX_SIZE = 64;
const SHADOW_VRAM_BYTES = SHADOW_TEX_SIZE * SHADOW_TEX_SIZE * 4;
const FRAME_SAMPLES = 90;
const FONT_NAME = "FoveaEditorial";

function computeLod(zoom: number): { tier: LodTier; label: string; size: ThumbSize | null } {
  if (zoom < LOD1_THRESHOLD) {
    return { tier: 0, label: "color", size: null };
  }
  if (zoom < LOD2_THRESHOLD) {
    return { tier: 1, label: "256px", size: 256 };
  }
  return { tier: 2, label: "640px", size: 640 };
}

function truncateLabel(text: string, maxChars: number): string {
  if (text.length <= maxChars) return text;
  return `${text.slice(0, Math.max(1, maxChars - 1))}…`;
}

function percentile(sorted: number[], p: number): number {
  if (sorted.length === 0) return 0;
  const idx = Math.min(sorted.length - 1, Math.floor((sorted.length - 1) * p));
  return sorted[idx];
}

class CardSlot {
  readonly root = new Container();
  readonly shadow: Sprite;
  readonly frame = new Sprite(Texture.WHITE);
  readonly plate = new Sprite(Texture.WHITE);
  readonly mediaBg = new Sprite(Texture.WHITE);
  readonly media = new Sprite(Texture.EMPTY);
  readonly divider = new Sprite(Texture.WHITE);
  readonly noteBadge = new Sprite(Texture.WHITE);
  readonly textLines: Sprite[] = [];
  readonly caption: BitmapText;

  cardId: number | null = null;
  boundTexKey: string | null = null;
  lastWidth = -1;
  lastHeight = -1;
  lastTitle = "";
  lastKind = "";
  lastHasNote = false;

  constructor(shadowTexture: Texture) {
    this.shadow = new Sprite(shadowTexture);
    this.shadow.tint = 0x000000;
    this.shadow.visible = false;
    this.root.addChild(
      this.shadow,
      this.frame,
      this.plate,
      this.mediaBg,
      this.media,
      this.divider,
      this.noteBadge,
    );
    this.noteBadge.visible = false;
    for (let i = 0; i < 4; i++) {
      const bar = new Sprite(Texture.WHITE);
      bar.visible = false;
      this.textLines.push(bar);
      this.root.addChild(bar);
    }
    this.caption = new BitmapText({
      text: "",
      style: {
        fontFamily: FONT_NAME,
        fontSize: 13,
        fill: 0xffffff,
      },
    });
    this.caption.roundPixels = true;
    this.root.addChild(this.caption);
    this.media.visible = false;
  }

  unbindTexture(): void {
    if (this.boundTexKey !== null) {
      this.media.texture = Texture.EMPTY;
      this.media.visible = false;
      this.boundTexKey = null;
    }
  }
}

export interface CanvasEngineCallbacks {
  onTelemetry: (t: CanvasTelemetry) => void;
  onSelectionChange: (rect: SelectedCardRect | null) => void;
  onCardMoved: (card: CanvasCard) => void;
  onCardsMoved?: (cards: CanvasCard[]) => void;
  onCameraChange?: (cam: { cameraX: number; cameraY: number; zoom: number }) => void;
  onCardOpen: (card: CanvasCard) => void;
}

export interface CanvasEngineOptions {
  host: HTMLElement;
  palette: ThemePalette;
  provider?: CardTextureProvider;
  vramBudgetBytes?: number;
  callbacks: CanvasEngineCallbacks;
}

export class SpatialCanvasEngine {
  private app: Application | null = null;
  private readonly host: HTMLElement;
  private palette: ThemePalette;
  private readonly callbacks: CanvasEngineCallbacks;
  private readonly index = new SpatialIndex();
  private readonly world = new Container();
  private readonly marqueeLayer = new Container();
  private readonly marqueeFill = new Sprite(Texture.WHITE);
  private readonly marqueeEdges: Sprite[] = [];
  private dotGrid: TilingSprite | null = null;
  private dotGridTexture: Texture | null = null;
  private shadowTexture: Texture | null = null;
  private hoveredCardId: number | null = null;
  private readonly textureCache: TextureCache<Texture>;

  private readonly freeSlots: CardSlot[] = [];
  private readonly activeSlots = new Map<number, CardSlot>();
  private readonly keyToSlots = new Map<string, Set<CardSlot>>();
  private readonly keepKeysScratch = new Set<string>();
  private readonly visibleIdsScratch = new Set<number>();

  // Camera state: screen = world * zoom + (cameraX, cameraY)
  private cameraX = 40;
  private cameraY = 40;
  private zoom = 0.55;
  private selectedCardId: number | null = null;
  private readonly selectedCardIds = new Set<number>();

  // Interaction state
  private draggingMode: "none" | "pan" | "card" | "marquee" = "none";
  private dragStartX = 0;
  private dragStartY = 0;
  private dragOriginX = 0;
  private dragOriginY = 0;
  private dragCard: CanvasCard | null = null;
  private readonly dragMultiOrigins = new Map<number, { x: number; y: number }>();
  private marqueeRect = { x0: 0, y0: 0, x1: 0, y1: 0 };
  private dragMoved = false;
  private spaceHeld = false;
  private lastClickTime = 0;
  private lastClickCardId: number | null = null;

  // Frame telemetry ring buffer
  private readonly frameSamples = new Float64Array(FRAME_SAMPLES);
  private frameCursor = 0;
  private frameCount = 0;
  private lastFrameTs = 0;
  private lastTelemetryTs = 0;

  private dirty = true;
  private destroyed = false;
  private contextLost = false;
  private lastVisibleCount = 0;
  private boundEl: HTMLCanvasElement | null = null;
  private fontInstalled = false;

  constructor(options: CanvasEngineOptions) {
    this.host = options.host;
    this.palette = options.palette;
    this.callbacks = options.callbacks;

    const provider = options.provider ?? new DefaultThumbProvider();
    this.textureCache = new TextureCache<Texture>({
      budgetBytes: options.vramBudgetBytes ?? DEFAULT_VRAM_BUDGET_BYTES,
      provider,
      factory: {
        createFromBitmap: (bitmap: ImageBitmap) => {
          const source = new ImageSource({
            resource: bitmap,
            autoGenerateMipmaps: false,
            scaleMode: "linear",
          });
          return new Texture({ source });
        },
      },
      onReady: (key) => {
        if (this.destroyed) return;
        this.dirty = true;
        // Force immediate re-bind for visible card using this key.
        void key;
      },
      onEvict: (key) => {
        const slots = this.keyToSlots.get(key);
        if (slots) {
          for (const slot of slots) {
            slot.unbindTexture();
          }
          this.keyToSlots.delete(key);
        }
      },
    });
  }

  async init(): Promise<void> {
    if (this.destroyed) return;

    const app = new Application();
    await app.init({
      preference: "webgl",
      antialias: false,
      resolution: Math.min(window.devicePixelRatio || 1, 2),
      autoDensity: true,
      backgroundColor: this.palette.bg,
      resizeTo: this.host,
      powerPreference: "high-performance",
      preserveDrawingBuffer: false,
    });

    if (this.destroyed) {
      app.destroy(true, { children: true, texture: true, textureSource: true });
      return;
    }

    this.app = app;
    this.host.appendChild(app.canvas);
    this.boundEl = app.canvas;
    app.canvas.style.display = "block";
    app.canvas.style.width = "100%";
    app.canvas.style.height = "100%";

    app.canvas.addEventListener("webglcontextlost", this.handleContextLost, false);

    BitmapFont.install({
      name: FONT_NAME,
      style: {
        fontFamily: "Segoe UI Variable Text, Segoe UI, system-ui, sans-serif",
        fontSize: 13,
        fill: "#ffffff",
      },
      resolution: 2,
      chars: [
        [" ", "~"],
        ["\u00a0", "\u00ff"],
        ["\u2010", "\u2027"],
        ["\u20ac", "\u20ac"],
      ],
    });
    this.fontInstalled = true;

    // Shared 64x64 soft rounded shadow texture (16 KB VRAM total across all cards).
    const shadowCanvas = document.createElement("canvas");
    shadowCanvas.width = SHADOW_TEX_SIZE;
    shadowCanvas.height = SHADOW_TEX_SIZE;
    const sctx = shadowCanvas.getContext("2d");
    if (sctx) {
      sctx.clearRect(0, 0, SHADOW_TEX_SIZE, SHADOW_TEX_SIZE);
      sctx.shadowColor = "rgba(0, 0, 0, 1)";
      sctx.shadowBlur = 10;
      sctx.fillStyle = "rgba(0, 0, 0, 0.9)";
      sctx.beginPath();
      sctx.roundRect(12, 12, SHADOW_TEX_SIZE - 24, SHADOW_TEX_SIZE - 24, 4);
      sctx.fill();
    }
    const shadowSrc = new ImageSource({
      resource: shadowCanvas,
      autoGenerateMipmaps: false,
      scaleMode: "linear",
    });
    this.shadowTexture = new Texture({ source: shadowSrc });

    // 32x32 editorial dot grid tile (4 KB VRAM total, single TilingSprite behind world).
    const dotCanvas = document.createElement("canvas");
    dotCanvas.width = DOT_GRID_SIZE;
    dotCanvas.height = DOT_GRID_SIZE;
    const dctx = dotCanvas.getContext("2d");
    if (dctx) {
      dctx.clearRect(0, 0, DOT_GRID_SIZE, DOT_GRID_SIZE);
      dctx.fillStyle = "#ffffff";
      dctx.fillRect(15, 15, 2, 2);
    }
    const dotSrc = new ImageSource({
      resource: dotCanvas,
      autoGenerateMipmaps: false,
      scaleMode: "nearest",
    });
    const dotTex = new Texture({ source: dotSrc });
    this.dotGridTexture = dotTex;
    const grid = new TilingSprite({
      texture: dotTex,
      width: this.viewportSize().w,
      height: this.viewportSize().h,
    });
    grid.tint = this.palette.border;
    grid.alpha = 0.5;
    this.dotGrid = grid;

    // Marquee overlay (reused pure-white sprites, 0 extra VRAM).
    this.marqueeLayer.visible = false;
    this.marqueeFill.alpha = 0.12;
    this.marqueeLayer.addChild(this.marqueeFill);
    for (let i = 0; i < 4; i++) {
      const edge = new Sprite(Texture.WHITE);
      this.marqueeEdges.push(edge);
      this.marqueeLayer.addChild(edge);
    }

    app.stage.addChild(grid, this.world, this.marqueeLayer);
    this.attachListeners(app.canvas);

    this.lastFrameTs = performance.now();
    this.lastTelemetryTs = this.lastFrameTs;
    app.ticker.add(this.tick);
    this.dirty = true;
    this.syncViewport();
    this.emitTelemetry();
  }

  setCards(cards: CanvasCard[], fitView = true): void {
    this.releaseAllSlots();
    this.index.load(cards);
    for (const id of Array.from(this.selectedCardIds)) {
      if (!this.index.getCard(id)) this.selectedCardIds.delete(id);
    }
    if (this.selectedCardId !== null && !this.index.getCard(this.selectedCardId)) {
      this.selectedCardId = null;
      this.callbacks.onSelectionChange(null);
    }
    if (fitView && cards.length > 0) {
      this.fitToBounds();
    }
    this.dirty = true;
    this.syncViewport();
    this.emitTelemetry();
  }

  removeCard(cardId: number): void {
    this.index.removeCard(cardId);
    this.selectedCardIds.delete(cardId);
    const slot = this.activeSlots.get(cardId);
    if (slot) {
      this.recycleSlot(slot);
      this.activeSlots.delete(cardId);
    }
    if (this.selectedCardId === cardId) {
      this.selectedCardId = null;
      this.callbacks.onSelectionChange(null);
    }
    this.dirty = true;
    this.emitTelemetry();
  }

  updateCardNote(cardId: number, note: string | null): void {
    const card = this.index.getCard(cardId);
    if (card) {
      card.note = note;
      this.dirty = true;
    }
  }

  getCamera(): { cameraX: number; cameraY: number; zoom: number } {
    return { cameraX: this.cameraX, cameraY: this.cameraY, zoom: this.zoom };
  }

  getViewportCenterWorld(): { x: number; y: number } {
    const vp = this.viewportSize();
    return this.screenToWorld(vp.w * 0.5, vp.h * 0.5);
  }

  getSelectedCount(): number {
    return this.selectedCardIds.size;
  }

  alignSelectedToGrid(): CanvasCard[] {
    if (this.selectedCardIds.size < 2) return [];
    const selected: CanvasCard[] = [];
    for (const id of this.selectedCardIds) {
      const card = this.index.getCard(id);
      if (card) selected.push(card);
    }
    if (selected.length < 2) return [];

    const positions = computeAlignedGridPositions(selected, 24);
    const moved: CanvasCard[] = [];
    for (const pos of positions) {
      const card = this.index.getCard(pos.id);
      if (!card) continue;
      card.x = pos.x;
      card.y = pos.y;
      this.index.updateCard(card);
      moved.push({ ...card });
    }
    this.dirty = true;
    this.syncViewport();
    this.syncSelectionRect();
    this.emitTelemetry();
    return moved;
  }

  setTheme(palette: ThemePalette): void {
    this.palette = palette;
    if (this.app && !this.destroyed) {
      this.app.renderer.background.color = palette.bg;
    }
    this.dirty = true;
  }

  getZoom(): number {
    return this.zoom;
  }

  setZoom(nextZoom: number, centerScreenX?: number, centerScreenY?: number): void {
    const clamped = Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, nextZoom));
    const rect = this.viewportSize();
    const cx = centerScreenX ?? rect.w * 0.5;
    const cy = centerScreenY ?? rect.h * 0.5;

    const worldX = (cx - this.cameraX) / this.zoom;
    const worldY = (cy - this.cameraY) / this.zoom;
    this.zoom = clamped;
    this.cameraX = cx - worldX * this.zoom;
    this.cameraY = cy - worldY * this.zoom;
    this.dirty = true;
    this.syncSelectionRect();
    this.callbacks.onCameraChange?.(this.getCamera());
  }

  setCamera(cameraX: number, cameraY: number, zoom: number): void {
    this.cameraX = cameraX;
    this.cameraY = cameraY;
    this.zoom = Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, zoom));
    this.dirty = true;
    this.syncViewport();
    this.syncSelectionRect();
    this.callbacks.onCameraChange?.(this.getCamera());
    this.emitTelemetry();
  }

  fitToBounds(): void {
    const bounds = this.index.computeBounds();
    const vp = this.viewportSize();
    if (!bounds || vp.w <= 0 || vp.h <= 0) {
      this.cameraX = 40;
      this.cameraY = 40;
      this.zoom = 0.7;
      this.dirty = true;
      this.callbacks.onCameraChange?.(this.getCamera());
      return;
    }
    const pad = 44;
    const contentW = Math.max(1, bounds.maxX - bounds.minX);
    const contentH = Math.max(1, bounds.maxY - bounds.minY);
    const fitZoom = Math.min((vp.w - pad * 2) / contentW, (vp.h - pad * 2) / contentH, 1.0);
    this.zoom = Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, fitZoom));
    const cx = (bounds.minX + bounds.maxX) * 0.5;
    const cy = (bounds.minY + bounds.maxY) * 0.5;
    this.cameraX = vp.w * 0.5 - cx * this.zoom;
    this.cameraY = vp.h * 0.5 - cy * this.zoom;
    this.dirty = true;
    this.syncSelectionRect();
    this.callbacks.onCameraChange?.(this.getCamera());
  }

  selectCard(cardId: number | null): void {
    this.selectedCardIds.clear();
    this.selectedCardId = cardId;
    if (cardId !== null) {
      this.selectedCardIds.add(cardId);
      this.index.bringToFront(cardId);
      const slot = this.activeSlots.get(cardId);
      if (slot) {
        this.world.addChild(slot.root);
      }
    }
    this.dirty = true;
    this.syncSelectionRect();
    this.emitTelemetry();
  }

  selectCardByIndex(idx: number): CanvasCard | null {
    const cards = this.index.allCards();
    if (idx < 0 || idx >= cards.length) return null;
    const target = cards[idx];
    const vp = this.viewportSize();
    this.zoom = Math.max(0.95, this.zoom);
    this.cameraX = vp.w * 0.36 - (target.x + target.w * 0.5) * this.zoom;
    this.cameraY = vp.h * 0.5 - (target.y + target.h * 0.5) * this.zoom;
    this.selectCard(target.id);
    this.syncViewport();
    this.emitTelemetry();
    return target;
  }

  getTelemetry(): CanvasTelemetry {
    const lod = computeLod(this.zoom);
    const cacheStats = this.textureCache.stats();
    const sorted = this.frameCount > 0
      ? Array.from(this.frameSamples.subarray(0, this.frameCount)).sort((a, b) => a - b)
      : [];
    const meanMs =
      sorted.length > 0 ? sorted.reduce((acc, v) => acc + v, 0) / sorted.length : 16.67;
    const fps = meanMs > 0 ? Math.min(240, 1000 / meanMs) : 0;

    return {
      totalCards: this.index.size(),
      visibleCards: this.lastVisibleCount,
      zoom: this.zoom,
      lodTier: lod.tier,
      lodLabel: lod.label,
      fps,
      frameTimeP50Ms: percentile(sorted, 0.5),
      frameTimeP95Ms: percentile(sorted, 0.95),
      frameTimeMaxMs: sorted.length > 0 ? sorted[sorted.length - 1] : 0,
      vramBytes: cacheStats.currentBytes,
      vramPeakBytes: cacheStats.peakBytes,
      vramBudgetBytes: cacheStats.budgetBytes,
      dotGridVramBytes: this.dotGridTexture ? DOT_GRID_VRAM_BYTES : 0,
      shadowVramBytes: this.shadowTexture ? SHADOW_VRAM_BYTES : 0,
      cachedTextures: cacheStats.cachedCount,
      evictionCount: cacheStats.evictionCount,
      inFlightLoads: cacheStats.inFlightCount,
      totalLoads: cacheStats.totalLoads,
      poolActive: this.activeSlots.size,
      poolFree: this.freeSlots.length,
      cameraX: this.cameraX,
      cameraY: this.cameraY,
      selectedCardId: this.selectedCardId,
      selectedCount: this.selectedCardIds.size,
      destroyed: this.destroyed,
      contextLost: this.contextLost,
    };
  }

  resetFrameMetrics(): void {
    this.frameCount = 0;
    this.frameCursor = 0;
  }

  destroy(): void {
    if (this.destroyed) return;
    this.destroyed = true;

    this.callbacks.onSelectionChange(null);

    if (this.boundEl) {
      this.detachListeners(this.boundEl);
      this.boundEl.removeEventListener("webglcontextlost", this.handleContextLost, false);
    }

    this.releaseAllSlots();
    this.freeSlots.length = 0;
    this.keyToSlots.clear();
    this.index.clear();

    // Unload + destroy all cached GPU textures and ImageBitmaps first.
    this.textureCache.clearAndDestroyAll();

    if (this.dotGrid) {
      this.dotGrid.removeFromParent();
      this.dotGrid.destroy();
      this.dotGrid = null;
    }
    if (this.dotGridTexture) {
      this.dotGridTexture.source.unload();
      this.dotGridTexture.destroy(true);
      this.dotGridTexture = null;
    }
    if (this.shadowTexture) {
      this.shadowTexture.source.unload();
      this.shadowTexture.destroy(true);
      this.shadowTexture = null;
    }

    if (this.fontInstalled) {
      try {
        BitmapFont.uninstall(FONT_NAME);
      } catch {
        // Ignore if already removed.
      }
      this.fontInstalled = false;
    }

    const app = this.app;
    this.app = null;
    if (app) {
      app.ticker.remove(this.tick);
      let gl: WebGLRenderingContext | WebGL2RenderingContext | null = null;
      try {
        const renderer = app.renderer as unknown as { gl?: WebGL2RenderingContext };
        gl = renderer?.gl ?? null;
      } catch {
        gl = null;
      }

      try {
        app.destroy(true, {
          children: true,
          texture: true,
          textureSource: true,
        });
      } catch {
        // Ignore partial destroy when context already lost.
      }

      if (gl) {
        try {
          gl.getExtension("WEBGL_lose_context")?.loseContext();
          this.contextLost = true;
        } catch {
          // Ignore environments without WEBGL_lose_context.
        }
      }
    }

    this.boundEl = null;
    this.emitTelemetry();
  }

  private viewportSize(): { w: number; h: number } {
    return {
      w: this.host.clientWidth || 1280,
      h: this.host.clientHeight || 820,
    };
  }

  private tick = (): void => {
    if (this.destroyed || !this.app) return;
    const now = performance.now();
    const dt = now - this.lastFrameTs;
    this.lastFrameTs = now;
    if (dt > 0 && dt < 500) {
      this.frameSamples[this.frameCursor] = dt;
      this.frameCursor = (this.frameCursor + 1) % FRAME_SAMPLES;
      if (this.frameCount < FRAME_SAMPLES) this.frameCount++;
    }

    if (this.dirty) {
      this.syncViewport();
      this.dirty = false;
    }

    if (now - this.lastTelemetryTs >= 180) {
      this.lastTelemetryTs = now;
      this.emitTelemetry();
    }
  };

  private emitTelemetry(): void {
    const t = this.getTelemetry();
    (window as unknown as Record<string, unknown>).__FOVEA_CANVAS_TELEMETRY__ = t;
    this.callbacks.onTelemetry(t);
  }

  private syncViewport(): void {
    if (this.destroyed || !this.app) return;
    const vp = this.viewportSize();
    this.world.position.set(this.cameraX, this.cameraY);
    this.world.scale.set(this.zoom);

    if (this.dotGrid) {
      this.dotGrid.width = vp.w;
      this.dotGrid.height = vp.h;
      this.dotGrid.tint = this.palette.border;
      if (this.zoom < 0.22) {
        this.dotGrid.visible = false;
      } else {
        this.dotGrid.visible = true;
        const step = this.zoom < 0.45 ? 2 : 1;
        this.dotGrid.tileScale.set(this.zoom * step);
        this.dotGrid.tilePosition.set(this.cameraX, this.cameraY);
        this.dotGrid.alpha = Math.min(0.55, ((this.zoom - 0.22) / 0.23) * 0.55);
      }
    }

    const invZoom = 1 / this.zoom;
    const padWorld = 80 * invZoom;
    const minX = -this.cameraX * invZoom - padWorld;
    const minY = -this.cameraY * invZoom - padWorld;
    const maxX = (vp.w - this.cameraX) * invZoom + padWorld;
    const maxY = (vp.h - this.cameraY) * invZoom + padWorld;

    const visible = this.index.queryViewport(minX, minY, maxX, maxY);
    this.lastVisibleCount = visible.length;

    const lod = computeLod(this.zoom);
    const keepKeys = this.keepKeysScratch;
    keepKeys.clear();
    const visibleIds = this.visibleIdsScratch;
    visibleIds.clear();

    for (let i = 0; i < visible.length; i++) {
      visibleIds.add(visible[i].id);
    }

    // Recycle slots that left viewport.
    for (const [cardId, slot] of this.activeSlots.entries()) {
      if (!visibleIds.has(cardId)) {
        this.recycleSlot(slot);
        this.activeSlots.delete(cardId);
      }
    }

    const vCenterX = (minX + maxX) * 0.5;
    const vCenterY = (minY + maxY) * 0.5;
    const borderPx = Math.max(1, 1.0 * invZoom);
    const selBorderPx = Math.max(2, 2.5 * invZoom);

    for (let i = 0; i < visible.length; i++) {
      const card = visible[i];
      let slot = this.activeSlots.get(card.id);
      if (!slot) {
        slot = this.acquireSlot();
        this.activeSlots.set(card.id, slot);
        this.world.addChild(slot.root);
      }
      slot.cardId = card.id;
      const isSelected = this.selectedCardIds.has(card.id) || card.id === this.selectedCardId;
      const isHovered = this.hoveredCardId === card.id;
      const isDraggingThis =
        this.draggingMode === "card" &&
        (this.dragCard?.id === card.id || this.dragMultiOrigins.has(card.id));

      const liftY = isDraggingThis ? -3 : isHovered && !isSelected ? -1.5 : 0;
      slot.root.position.set(card.x, card.y + liftY);

      const bw = isSelected ? selBorderPx : borderPx;
      const frameColor = isSelected
        ? this.palette.accent
        : isHovered
          ? this.palette.borderStrong
          : this.palette.border;
      const dominantColor =
        card.dominantRgb !== null ? card.dominantRgb & 0xffffff : this.palette.surfaceTint;

      slot.frame.position.set(-bw, -bw);
      slot.frame.width = card.w + bw * 2;
      slot.frame.height = card.h + bw * 2;
      slot.frame.tint = frameColor;

      if (lod.tier === 0) {
        // LOD 0: pure color block with 0 MB textures and no shadows.
        this.unbindSlotKey(slot);
        slot.shadow.visible = false;
        slot.plate.visible = true;
        slot.plate.position.set(0, 0);
        slot.plate.width = card.w;
        slot.plate.height = card.h;
        slot.plate.tint = dominantColor;
        slot.mediaBg.visible = false;
        slot.divider.visible = false;
        slot.noteBadge.visible = false;
        slot.caption.visible = false;
        for (let l = 0; l < 4; l++) slot.textLines[l].visible = false;
        continue;
      }

      // Tactile WebGL2 soft drop shadow (3 elevation levels: rest, hover, selected/dragging).
      slot.shadow.visible = true;
      const shadowSpread = isDraggingThis || isSelected ? 18 : isHovered ? 14 : 10;
      const shadowOffsetY = isDraggingThis || isSelected ? 9 : isHovered ? 6 : 3;
      const shadowAlpha = this.palette.isDark
        ? isDraggingThis || isSelected
          ? 0.72
          : isHovered
            ? 0.56
            : 0.42
        : isDraggingThis || isSelected
          ? 0.28
          : isHovered
            ? 0.20
            : 0.13;
      slot.shadow.position.set(-shadowSpread, -shadowSpread + shadowOffsetY);
      slot.shadow.width = card.w + shadowSpread * 2;
      slot.shadow.height = card.h + shadowSpread * 2;
      slot.shadow.alpha = shadowAlpha;

      // LOD 1 (256px) and LOD 2 (640px) tactile plate (clean surface tint, zero harsh inner boxes).
      const hasNote = Boolean(card.note && card.note.trim());
      const mediaX = MAT_PAD;
      const mediaY = MAT_PAD;
      const mediaW = Math.max(24, card.w - MAT_PAD * 2);
      const mediaH = Math.max(32, card.h - CAPTION_BAR_H - MAT_PAD * 2);
      const dividerY = card.h - CAPTION_BAR_H;

      slot.plate.visible = true;
      slot.plate.position.set(0, 0);
      slot.plate.width = card.w;
      slot.plate.height = card.h;
      slot.plate.tint = this.palette.surface;

      slot.mediaBg.visible = true;
      slot.mediaBg.position.set(mediaX, mediaY);
      slot.mediaBg.width = mediaW;
      slot.mediaBg.height = mediaH;
      slot.mediaBg.tint = this.palette.surfaceTint;

      slot.divider.visible = false;

      if (hasNote) {
        slot.noteBadge.visible = true;
        slot.noteBadge.position.set(card.w - MAT_PAD - 8, dividerY + 11);
        slot.noteBadge.width = 6;
        slot.noteBadge.height = 6;
        slot.noteBadge.tint = this.palette.accent;
      } else {
        slot.noteBadge.visible = false;
      }

      if (
        slot.lastTitle !== card.title ||
        slot.lastWidth !== card.w ||
        slot.lastHasNote !== hasNote
      ) {
        const usableW = card.w - MAT_PAD * 2 - (hasNote ? 18 : 6);
        const maxChars = Math.max(8, Math.floor(usableW / 7.2));
        const suffix = card.kind === "pdf" ? ` p.${card.unitIndex + 1}` : "";
        slot.caption.text = truncateLabel(card.title, Math.max(4, maxChars - suffix.length)) + suffix;
        slot.lastTitle = card.title;
        slot.lastWidth = card.w;
        slot.lastHeight = card.h;
        slot.lastKind = card.kind;
        slot.lastHasNote = hasNote;
      }
      slot.caption.visible = true;
      slot.caption.position.set(MAT_PAD + 2, dividerY + 6);
      slot.caption.tint = this.palette.ink;

      if (card.thumbKey && lod.size) {
        for (let l = 0; l < 4; l++) slot.textLines[l].visible = false;
        const wantKey = thumbCacheKey(card.thumbKey, lod.size);
        const fallbackKey = lod.size === 640 ? thumbCacheKey(card.thumbKey, 256) : null;
        keepKeys.add(wantKey);

        const exactTex = this.textureCache.get(wantKey);
        if (exactTex) {
          this.bindSlotTexture(slot, wantKey, exactTex, mediaX, mediaY, mediaW, mediaH);
        } else {
          // Request missing LOD texture prioritized by distance to viewport center.
          const dx = card.x + card.w * 0.5 - vCenterX;
          const dy = card.y + card.h * 0.5 - vCenterY;
          this.textureCache.request(card.thumbKey, lod.size, dx * dx + dy * dy);

          const fbTex = fallbackKey ? this.textureCache.get(fallbackKey) : null;
          if (fbTex && fallbackKey) {
            keepKeys.add(fallbackKey);
            this.bindSlotTexture(slot, fallbackKey, fbTex, mediaX, mediaY, mediaW, mediaH);
          } else {
            this.unbindSlotKey(slot);
          }
        }
      } else {
        // Text note plate: subtle horizontal hairline rows inset inside passe-partout.
        this.unbindSlotKey(slot);
        const lineWidths = [0.78, 0.66, 0.72, 0.44];
        for (let l = 0; l < 4; l++) {
          const bar = slot.textLines[l];
          bar.visible = true;
          bar.position.set(mediaX + 10, mediaY + 22 + l * 22);
          bar.width = Math.max(20, (mediaW - 20) * lineWidths[l]);
          bar.height = 4;
          bar.tint = l === 0 ? this.palette.inkMuted : this.palette.border;
        }
      }
    }

    if (lod.tier === 0) {
      // Cancel pending thumbnail decodes when zoomed all the way out.
      this.textureCache.prunePending(keepKeys);
    } else {
      this.textureCache.prunePending(keepKeys);
    }

    if (this.hoveredCardId !== null) {
      const hovSlot = this.activeSlots.get(this.hoveredCardId);
      if (hovSlot && this.hoveredCardId !== this.selectedCardId) {
        this.world.addChild(hovSlot.root);
      }
    }
    if (this.selectedCardId !== null) {
      const selSlot = this.activeSlots.get(this.selectedCardId);
      if (selSlot) {
        this.world.addChild(selSlot.root);
      }
    }
  }

  private bindSlotTexture(
    slot: CardSlot,
    key: string,
    texture: Texture,
    offsetX: number,
    offsetY: number,
    boxW: number,
    boxH: number,
  ): void {
    if (slot.boundTexKey !== key) {
      this.unbindSlotKey(slot);
      slot.boundTexKey = key;
      slot.media.texture = texture;
      let set = this.keyToSlots.get(key);
      if (!set) {
        set = new Set();
        this.keyToSlots.set(key, set);
      }
      set.add(slot);
    }
    // Fit media into passe-partout well with exact RGB untouched (tint = 0xffffff).
    const texW = texture.width || boxW;
    const texH = texture.height || boxH;
    const scale = Math.min(boxW / texW, boxH / texH);
    const drawW = texW * scale;
    const drawH = texH * scale;
    slot.media.visible = true;
    slot.media.tint = 0xffffff;
    slot.media.position.set(offsetX + (boxW - drawW) * 0.5, offsetY + (boxH - drawH) * 0.5);
    slot.media.width = drawW;
    slot.media.height = drawH;
  }

  private unbindSlotKey(slot: CardSlot): void {
    const prev = slot.boundTexKey;
    if (prev !== null) {
      const set = this.keyToSlots.get(prev);
      if (set) {
        set.delete(slot);
        if (set.size === 0) this.keyToSlots.delete(prev);
      }
      slot.unbindTexture();
    }
  }

  private acquireSlot(): CardSlot {
    const recycled = this.freeSlots.pop();
    if (recycled) {
      recycled.root.visible = true;
      return recycled;
    }
    return new CardSlot(this.shadowTexture ?? Texture.EMPTY);
  }

  private recycleSlot(slot: CardSlot): void {
    this.unbindSlotKey(slot);
    slot.cardId = null;
    slot.root.visible = false;
    slot.root.removeFromParent();
    this.freeSlots.push(slot);
  }

  private releaseAllSlots(): void {
    for (const slot of this.activeSlots.values()) {
      this.recycleSlot(slot);
    }
    this.activeSlots.clear();
  }

  private screenToWorld(screenX: number, screenY: number): { x: number; y: number } {
    return {
      x: (screenX - this.cameraX) / this.zoom,
      y: (screenY - this.cameraY) / this.zoom,
    };
  }

  private syncSelectionRect(): void {
    if (this.selectedCardId === null) {
      this.callbacks.onSelectionChange(null);
      return;
    }
    const card = this.index.getCard(this.selectedCardId);
    if (!card) {
      this.selectedCardId = null;
      this.callbacks.onSelectionChange(null);
      return;
    }
    const vp = this.viewportSize();
    this.callbacks.onSelectionChange({
      card,
      screenX: card.x * this.zoom + this.cameraX,
      screenY: card.y * this.zoom + this.cameraY,
      screenW: card.w * this.zoom,
      screenH: card.h * this.zoom,
      viewportW: vp.w,
      viewportH: vp.h,
    });
  }

  private handleContextLost = (ev: Event): void => {
    ev.preventDefault();
    this.contextLost = true;
    this.emitTelemetry();
  };

  private updateMarqueeVisual(): void {
    const x = Math.min(this.marqueeRect.x0, this.marqueeRect.x1);
    const y = Math.min(this.marqueeRect.y0, this.marqueeRect.y1);
    const w = Math.max(0, Math.abs(this.marqueeRect.x1 - this.marqueeRect.x0));
    const h = Math.max(0, Math.abs(this.marqueeRect.y1 - this.marqueeRect.y0));
    this.marqueeFill.position.set(x, y);
    this.marqueeFill.width = w;
    this.marqueeFill.height = h;
    this.marqueeFill.tint = this.palette.accent;
    const [top, bottom, left, right] = this.marqueeEdges;
    top.position.set(x, y);
    top.width = w;
    top.height = 1;
    top.tint = this.palette.accent;
    bottom.position.set(x, y + h);
    bottom.width = w;
    bottom.height = 1;
    bottom.tint = this.palette.accent;
    left.position.set(x, y);
    left.width = 1;
    left.height = h;
    left.tint = this.palette.accent;
    right.position.set(x + w, y);
    right.width = 1;
    right.height = h;
    right.tint = this.palette.accent;
  }

  private handlePointerDown = (ev: PointerEvent): void => {
    if (!this.boundEl || this.destroyed) return;
    const rect = this.boundEl.getBoundingClientRect();
    const sx = ev.clientX - rect.left;
    const sy = ev.clientY - rect.top;
    const worldPt = this.screenToWorld(sx, sy);

    this.dragStartX = sx;
    this.dragStartY = sy;
    this.dragMoved = false;

    if (ev.button === 1 || this.spaceHeld) {
      this.draggingMode = "pan";
      this.dragOriginX = this.cameraX;
      this.dragOriginY = this.cameraY;
      this.boundEl.setPointerCapture(ev.pointerId);
      return;
    }

    if (ev.button !== 0) return;

    const hit = this.index.hitTest(worldPt.x, worldPt.y);
    if (hit) {
      const now = performance.now();
      if (!ev.shiftKey && this.lastClickCardId === hit.id && now - this.lastClickTime < 320) {
        this.lastClickCardId = null;
        this.callbacks.onCardOpen(hit);
        return;
      }
      this.lastClickCardId = hit.id;
      this.lastClickTime = now;

      if (ev.shiftKey) {
        if (this.selectedCardIds.has(hit.id)) {
          this.selectedCardIds.delete(hit.id);
        } else {
          this.selectedCardIds.add(hit.id);
        }
        this.selectedCardId =
          this.selectedCardIds.size === 1
            ? Array.from(this.selectedCardIds)[0]
            : null;
        this.dirty = true;
        this.syncSelectionRect();
        this.emitTelemetry();
        return;
      }

      this.draggingMode = "card";
      this.dragCard = hit;
      this.dragOriginX = hit.x;
      this.dragOriginY = hit.y;
      this.dragMultiOrigins.clear();
      if (this.selectedCardIds.size > 1 && this.selectedCardIds.has(hit.id)) {
        for (const id of this.selectedCardIds) {
          const c = this.index.getCard(id);
          if (c) this.dragMultiOrigins.set(id, { x: c.x, y: c.y });
        }
      } else {
        this.selectCard(hit.id);
      }
      this.boundEl.setPointerCapture(ev.pointerId);
    } else if (ev.shiftKey) {
      this.draggingMode = "marquee";
      this.marqueeRect = { x0: sx, y0: sy, x1: sx, y1: sy };
      this.marqueeLayer.visible = true;
      this.updateMarqueeVisual();
      this.boundEl.setPointerCapture(ev.pointerId);
    } else {
      this.draggingMode = "pan";
      this.dragOriginX = this.cameraX;
      this.dragOriginY = this.cameraY;
      this.boundEl.setPointerCapture(ev.pointerId);
    }
  };

  private handlePointerMove = (ev: PointerEvent): void => {
    if (!this.boundEl || this.destroyed) return;
    const rect = this.boundEl.getBoundingClientRect();
    const sx = ev.clientX - rect.left;
    const sy = ev.clientY - rect.top;

    if (this.draggingMode === "none") {
      const worldPt = this.screenToWorld(sx, sy);
      const hit = this.index.hitTest(worldPt.x, worldPt.y);
      const nextHover = hit ? hit.id : null;
      this.boundEl.style.cursor = nextHover !== null ? "pointer" : "grab";
      if (nextHover !== this.hoveredCardId) {
        this.hoveredCardId = nextHover;
        this.dirty = true;
      }
      return;
    }

    this.boundEl.style.cursor = this.draggingMode === "marquee" ? "crosshair" : "grabbing";
    const dx = sx - this.dragStartX;
    const dy = sy - this.dragStartY;
    if (Math.abs(dx) > 2 || Math.abs(dy) > 2) {
      this.dragMoved = true;
    }

    if (this.draggingMode === "pan") {
      this.cameraX = this.dragOriginX + dx;
      this.cameraY = this.dragOriginY + dy;
      this.dirty = true;
      this.syncSelectionRect();
      this.callbacks.onCameraChange?.(this.getCamera());
    } else if (this.draggingMode === "marquee") {
      this.marqueeRect.x1 = sx;
      this.marqueeRect.y1 = sy;
      this.updateMarqueeVisual();
    } else if (this.draggingMode === "card" && this.dragCard) {
      if (this.dragMultiOrigins.size > 1) {
        const wdx = dx / this.zoom;
        const wdy = dy / this.zoom;
        for (const [id, orig] of this.dragMultiOrigins.entries()) {
          const c = this.index.getCard(id);
          if (!c) continue;
          c.x = orig.x + wdx;
          c.y = orig.y + wdy;
          this.index.updateCard(c);
        }
      } else {
        this.dragCard.x = this.dragOriginX + dx / this.zoom;
        this.dragCard.y = this.dragOriginY + dy / this.zoom;
        this.index.updateCard(this.dragCard);
      }
      this.dirty = true;
      this.syncSelectionRect();
    }
  };

  private handlePointerUp = (ev: PointerEvent): void => {
    if (!this.boundEl) return;
    if (this.boundEl.hasPointerCapture(ev.pointerId)) {
      this.boundEl.releasePointerCapture(ev.pointerId);
    }
    if (this.draggingMode === "marquee") {
      this.marqueeLayer.visible = false;
      const p0 = this.screenToWorld(
        Math.min(this.marqueeRect.x0, this.marqueeRect.x1),
        Math.min(this.marqueeRect.y0, this.marqueeRect.y1),
      );
      const p1 = this.screenToWorld(
        Math.max(this.marqueeRect.x0, this.marqueeRect.x1),
        Math.max(this.marqueeRect.y0, this.marqueeRect.y1),
      );
      const found = this.index.queryViewport(p0.x, p0.y, p1.x, p1.y);
      this.selectedCardIds.clear();
      for (const c of found) {
        this.selectedCardIds.add(c.id);
      }
      this.selectedCardId =
        this.selectedCardIds.size === 1
          ? Array.from(this.selectedCardIds)[0]
          : null;
      this.dirty = true;
      this.syncSelectionRect();
      this.emitTelemetry();
    } else if (this.draggingMode === "pan" && !this.dragMoved) {
      this.selectCard(null);
    } else if (this.draggingMode === "card" && this.dragCard && this.dragMoved) {
      if (this.dragMultiOrigins.size > 1) {
        const moved: CanvasCard[] = [];
        for (const id of this.dragMultiOrigins.keys()) {
          const c = this.index.getCard(id);
          if (c) moved.push({ ...c });
        }
        if (this.callbacks.onCardsMoved) {
          this.callbacks.onCardsMoved(moved);
        } else {
          for (const c of moved) this.callbacks.onCardMoved(c);
        }
      } else {
        this.callbacks.onCardMoved({ ...this.dragCard });
      }
    }
    this.dragMultiOrigins.clear();
    this.draggingMode = "none";
    this.dragCard = null;
    this.boundEl.style.cursor = this.hoveredCardId !== null ? "pointer" : "grab";
    this.dirty = true;
  };

  private handleWheel = (ev: WheelEvent): void => {
    if (!this.boundEl || this.destroyed) return;
    ev.preventDefault();
    const rect = this.boundEl.getBoundingClientRect();
    const sx = ev.clientX - rect.left;
    const sy = ev.clientY - rect.top;
    const factor = Math.exp(-ev.deltaY * 0.0014);
    this.setZoom(this.zoom * factor, sx, sy);
  };

  private handleKeyDown = (ev: KeyboardEvent): void => {
    if (ev.code === "Space") {
      this.spaceHeld = true;
    }
  };

  private handleKeyUp = (ev: KeyboardEvent): void => {
    if (ev.code === "Space") {
      this.spaceHeld = false;
    }
  };

  private attachListeners(el: HTMLCanvasElement): void {
    el.addEventListener("pointerdown", this.handlePointerDown);
    el.addEventListener("pointermove", this.handlePointerMove);
    el.addEventListener("pointerup", this.handlePointerUp);
    el.addEventListener("pointercancel", this.handlePointerUp);
    el.addEventListener("wheel", this.handleWheel, { passive: false });
    window.addEventListener("keydown", this.handleKeyDown);
    window.addEventListener("keyup", this.handleKeyUp);
  }

  private detachListeners(el: HTMLCanvasElement): void {
    el.removeEventListener("pointerdown", this.handlePointerDown);
    el.removeEventListener("pointermove", this.handlePointerMove);
    el.removeEventListener("pointerup", this.handlePointerUp);
    el.removeEventListener("pointercancel", this.handlePointerUp);
    el.removeEventListener("wheel", this.handleWheel);
    window.removeEventListener("keydown", this.handleKeyDown);
    window.removeEventListener("keyup", this.handleKeyUp);
  }
}

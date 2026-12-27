import "pixi.js/unsafe-eval";
import {
  Application,
  BitmapFont,
  BitmapText,
  Container,
  ImageSource,
  Sprite,
  Texture,
} from "pixi.js";
import { SpatialIndex } from "./spatialIndex.ts";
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
const CAPTION_BAR_H = 26;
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
  readonly frame = new Sprite(Texture.WHITE);
  readonly plate = new Sprite(Texture.WHITE);
  readonly mediaBg = new Sprite(Texture.WHITE);
  readonly media = new Sprite(Texture.EMPTY);
  readonly divider = new Sprite(Texture.WHITE);
  readonly textLines: Sprite[] = [];
  readonly caption: BitmapText;

  cardId: number | null = null;
  boundTexKey: string | null = null;
  lastWidth = -1;
  lastHeight = -1;
  lastTitle = "";
  lastKind = "";

  constructor() {
    this.root.addChild(this.frame, this.plate, this.mediaBg, this.media, this.divider);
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

  // Interaction state
  private draggingMode: "none" | "pan" | "card" = "none";
  private dragStartX = 0;
  private dragStartY = 0;
  private dragOriginX = 0;
  private dragOriginY = 0;
  private dragCard: CanvasCard | null = null;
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
        fontFamily: "Cascadia Mono, Consolas, ui-monospace, monospace",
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

    app.stage.addChild(this.world);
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
    }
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
  }

  setCamera(cameraX: number, cameraY: number, zoom: number): void {
    this.cameraX = cameraX;
    this.cameraY = cameraY;
    this.zoom = Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, zoom));
    this.dirty = true;
    this.syncViewport();
    this.syncSelectionRect();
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
  }

  selectCard(cardId: number | null): void {
    this.selectedCardId = cardId;
    if (cardId !== null) {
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
      cachedTextures: cacheStats.cachedCount,
      evictionCount: cacheStats.evictionCount,
      inFlightLoads: cacheStats.inFlightCount,
      totalLoads: cacheStats.totalLoads,
      poolActive: this.activeSlots.size,
      poolFree: this.freeSlots.length,
      cameraX: this.cameraX,
      cameraY: this.cameraY,
      selectedCardId: this.selectedCardId,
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
      slot.root.position.set(card.x, card.y);

      const isSelected = card.id === this.selectedCardId;
      const bw = isSelected ? selBorderPx : borderPx;
      const frameColor = isSelected ? this.palette.accent : this.palette.border;
      const dominantColor =
        card.dominantRgb !== null ? card.dominantRgb & 0xffffff : this.palette.surfaceSubtle;

      slot.frame.position.set(-bw, -bw);
      slot.frame.width = card.w + bw * 2;
      slot.frame.height = card.h + bw * 2;
      slot.frame.tint = frameColor;

      if (lod.tier === 0) {
        // LOD 0: pure color block with 0 MB textures.
        this.unbindSlotKey(slot);
        slot.plate.visible = true;
        slot.plate.position.set(0, 0);
        slot.plate.width = card.w;
        slot.plate.height = card.h;
        slot.plate.tint = dominantColor;
        slot.mediaBg.visible = false;
        slot.divider.visible = false;
        slot.caption.visible = false;
        for (let l = 0; l < 4; l++) slot.textLines[l].visible = false;
        continue;
      }

      // LOD 1 (256px) and LOD 2 (640px) editorial plate.
      const mediaH = Math.max(40, card.h - CAPTION_BAR_H);
      slot.plate.visible = true;
      slot.plate.position.set(0, 0);
      slot.plate.width = card.w;
      slot.plate.height = card.h;
      slot.plate.tint = this.palette.surface;

      slot.mediaBg.visible = true;
      slot.mediaBg.position.set(0, 0);
      slot.mediaBg.width = card.w;
      slot.mediaBg.height = mediaH;
      slot.mediaBg.tint =
        card.kind === "text"
          ? this.palette.surface
          : this.palette.surfaceSubtle;

      slot.divider.visible = true;
      slot.divider.position.set(0, mediaH);
      slot.divider.width = card.w;
      slot.divider.height = Math.max(1, borderPx * 0.75);
      slot.divider.tint = this.palette.border;

      if (slot.lastTitle !== card.title || slot.lastWidth !== card.w) {
        const maxChars = Math.max(10, Math.floor((card.w - 16) / 8.1));
        const suffix = card.kind === "pdf" ? ` p.${card.unitIndex + 1}` : "";
        slot.caption.text = truncateLabel(card.title, Math.max(4, maxChars - suffix.length)) + suffix;
        slot.lastTitle = card.title;
        slot.lastWidth = card.w;
        slot.lastHeight = card.h;
        slot.lastKind = card.kind;
      }
      slot.caption.visible = true;
      slot.caption.position.set(8, mediaH + 5);
      slot.caption.tint = this.palette.ink;

      if (card.thumbKey && lod.size) {
        for (let l = 0; l < 4; l++) slot.textLines[l].visible = false;
        const wantKey = thumbCacheKey(card.thumbKey, lod.size);
        const fallbackKey = lod.size === 640 ? thumbCacheKey(card.thumbKey, 256) : null;
        keepKeys.add(wantKey);

        const exactTex = this.textureCache.get(wantKey);
        if (exactTex) {
          this.bindSlotTexture(slot, wantKey, exactTex, card.w, mediaH);
        } else {
          // Request missing LOD texture prioritized by distance to viewport center.
          const dx = card.x + card.w * 0.5 - vCenterX;
          const dy = card.y + card.h * 0.5 - vCenterY;
          this.textureCache.request(card.thumbKey, lod.size, dx * dx + dy * dy);

          const fbTex = fallbackKey ? this.textureCache.get(fallbackKey) : null;
          if (fbTex && fallbackKey) {
            keepKeys.add(fallbackKey);
            this.bindSlotTexture(slot, fallbackKey, fbTex, card.w, mediaH);
          } else {
            this.unbindSlotKey(slot);
          }
        }
      } else {
        // Text note plate: subtle horizontal hairline rows representing text lines.
        this.unbindSlotKey(slot);
        const lineWidths = [0.78, 0.66, 0.72, 0.44];
        for (let l = 0; l < 4; l++) {
          const bar = slot.textLines[l];
          bar.visible = true;
          bar.position.set(16, 28 + l * 22);
          bar.width = Math.max(24, (card.w - 32) * lineWidths[l]);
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
        // Fit media into (boxW, boxH) with cover crop / contain so ultrawide never overflows.
        const texW = texture.width || boxW;
        const texH = texture.height || boxH;
        const scale = Math.min(boxW / texW, boxH / texH);
        const drawW = texW * scale;
        const drawH = texH * scale;
        slot.media.visible = true;
        slot.media.position.set((boxW - drawW) * 0.5, (boxH - drawH) * 0.5);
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
    return new CardSlot();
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
      if (this.lastClickCardId === hit.id && now - this.lastClickTime < 320) {
        this.lastClickCardId = null;
        this.callbacks.onCardOpen(hit);
        return;
      }
      this.lastClickCardId = hit.id;
      this.lastClickTime = now;

      this.draggingMode = "card";
      this.dragCard = hit;
      this.dragOriginX = hit.x;
      this.dragOriginY = hit.y;
      this.selectCard(hit.id);
      this.boundEl.setPointerCapture(ev.pointerId);
    } else {
      this.draggingMode = "pan";
      this.dragOriginX = this.cameraX;
      this.dragOriginY = this.cameraY;
      this.boundEl.setPointerCapture(ev.pointerId);
    }
  };

  private handlePointerMove = (ev: PointerEvent): void => {
    if (!this.boundEl || this.destroyed || this.draggingMode === "none") return;
    const rect = this.boundEl.getBoundingClientRect();
    const sx = ev.clientX - rect.left;
    const sy = ev.clientY - rect.top;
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
    } else if (this.draggingMode === "card" && this.dragCard) {
      this.dragCard.x = this.dragOriginX + dx / this.zoom;
      this.dragCard.y = this.dragOriginY + dy / this.zoom;
      this.index.updateCard(this.dragCard);
      this.dirty = true;
      this.syncSelectionRect();
    }
  };

  private handlePointerUp = (ev: PointerEvent): void => {
    if (!this.boundEl) return;
    if (this.boundEl.hasPointerCapture(ev.pointerId)) {
      this.boundEl.releasePointerCapture(ev.pointerId);
    }
    if (this.draggingMode === "pan" && !this.dragMoved) {
      this.selectCard(null);
    } else if (this.draggingMode === "card" && this.dragCard && this.dragMoved) {
      this.callbacks.onCardMoved({ ...this.dragCard });
    }
    this.draggingMode = "none";
    this.dragCard = null;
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

export type AssetKind = "image" | "pdf" | "text";

export type ThemeChoice = "paper" | "charcoal" | "auto";

export type LodTier = 0 | 1 | 2;

export type ThumbSize = 256 | 640;

export interface CanvasCard {
  id: number;
  boardId: number;
  unitId: number;
  assetId: number;
  relPath: string;
  title: string;
  kind: AssetKind;
  unitIndex: number;
  pageCount: number | null;
  width: number | null;
  height: number | null;
  thumbKey: string | null;
  dominantRgb: number | null;
  snippet: string;
  x: number;
  y: number;
  w: number;
  h: number;
  note: string | null;
}

export interface ThemePalette {
  bg: number;
  surface: number;
  surfaceSubtle: number;
  border: number;
  ink: number;
  inkMuted: number;
  accent: number;
  lacquerAmber: number;
}

export interface SelectedCardRect {
  card: CanvasCard;
  screenX: number;
  screenY: number;
  screenW: number;
  screenH: number;
  viewportW: number;
  viewportH: number;
}

export interface CanvasTelemetry {
  totalCards: number;
  visibleCards: number;
  zoom: number;
  lodTier: LodTier;
  lodLabel: string;
  fps: number;
  frameTimeP50Ms: number;
  frameTimeP95Ms: number;
  frameTimeMaxMs: number;
  vramBytes: number;
  vramPeakBytes: number;
  vramBudgetBytes: number;
  dotGridVramBytes: number;
  cachedTextures: number;
  evictionCount: number;
  inFlightLoads: number;
  totalLoads: number;
  poolActive: number;
  poolFree: number;
  cameraX: number;
  cameraY: number;
  selectedCardId: number | null;
  selectedCount: number;
  destroyed: boolean;
  contextLost: boolean;
}

export interface CardTextureProvider {
  loadBitmap(
    thumbKey: string,
    size: ThumbSize,
    signal: AbortSignal,
  ): Promise<ImageBitmap>;
}

export function resolvePaletteFromCss(): ThemePalette {
  const styles = getComputedStyle(document.documentElement);
  const readHex = (name: string, fallback: number): number => {
    const raw = styles.getPropertyValue(name).trim();
    if (!raw.startsWith("#")) return fallback;
    const hex = raw.slice(1);
    const full =
      hex.length === 3
        ? hex
            .split("")
            .map((c) => c + c)
            .join("")
        : hex;
    const parsed = Number.parseInt(full, 16);
    return Number.isFinite(parsed) ? parsed : fallback;
  };
  return {
    bg: readHex("--bg", 0xefeae0),
    surface: readHex("--surface", 0xfaf8f3),
    surfaceSubtle: readHex("--surface-subtle", 0xe5dfd3),
    border: readHex("--border", 0xcfc8b8),
    ink: readHex("--ink", 0x171816),
    inkMuted: readHex("--ink-muted", 0x525049),
    accent: readHex("--accent", 0x1b5e49),
    lacquerAmber: readHex("--lacquer-amber", 0x8a5e14),
  };
}

export type { ThemeChoice } from "../theme.ts";

export type AssetKind = "image" | "pdf" | "text";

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
  elevated: number;
  surfaceTint: number;
  border: number;
  borderStrong: number;
  ink: number;
  inkMuted: number;
  accent: number;
  isDark: boolean;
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
  shadowVramBytes: number;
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

function isColorDark(rgb: number): boolean {
  const r = (rgb >> 16) & 0xff;
  const g = (rgb >> 8) & 0xff;
  const b = rgb & 0xff;
  return (r * 0.299 + g * 0.587 + b * 0.114) < 128;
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
  const bg = readHex("--bg-base", 0xf2f4f5);
  return {
    bg,
    surface: readHex("--bg-surface", 0xffffff),
    elevated: readHex("--bg-elevated", 0xffffff),
    surfaceTint: readHex("--surface-tint", 0xeef1f3),
    border: readHex("--border-subtle", 0xdde2e6),
    borderStrong: readHex("--border-strong", 0xbfc7ce),
    ink: readHex("--ink", 0x121619),
    inkMuted: readHex("--ink-muted", 0x525c65),
    accent: readHex("--accent", 0x185e4b),
    isDark: isColorDark(bg),
  };
}

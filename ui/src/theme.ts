export type ThemeChoice = "gallery" | "paper" | "charcoal";

export const THEME_STORAGE_KEY = "fovea-theme";

export function normalizeTheme(raw: string | null | undefined): ThemeChoice | null {
  if (raw === "gallery" || raw === "paper" || raw === "charcoal") return raw;
  if (raw === "auto") {
    if (
      typeof window !== "undefined" &&
      window.matchMedia?.("(prefers-color-scheme: dark)").matches
    ) {
      return "charcoal";
    }
    return "gallery";
  }
  return null;
}

export function loadSavedTheme(): ThemeChoice {
  try {
    const raw =
      localStorage.getItem(THEME_STORAGE_KEY) ??
      localStorage.getItem("memex-theme");
    return normalizeTheme(raw) ?? "gallery";
  } catch {
    return "gallery";
  }
}

export function applyThemeChoice(next: ThemeChoice, persist = true): void {
  if (persist) {
    try {
      localStorage.setItem(THEME_STORAGE_KEY, next);
    } catch {
      // ignore storage errors
    }
  }
  if (typeof document !== "undefined") {
    document.documentElement.setAttribute("data-theme", next);
  }
}

export function parsePreviewThemeParam(search: string): ThemeChoice | null {
  const params = new URLSearchParams(search);
  return normalizeTheme(params.get("theme"));
}

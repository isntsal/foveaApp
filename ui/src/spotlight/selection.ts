export type LacquerColor = "emerald" | "cobalt" | "ochre" | "carmine";

export const LACQUER_COLORS: readonly LacquerColor[] = [
  "emerald",
  "cobalt",
  "ochre",
  "carmine",
] as const;

export function lacquerVar(color: LacquerColor): string {
  switch (color) {
    case "cobalt":
      return "var(--lacquer-cobalt)";
    case "ochre":
      return "var(--lacquer-ochre)";
    case "carmine":
      return "var(--lacquer-carmine)";
    default:
      return "var(--lacquer-emerald)";
  }
}

export function nextLacquerColor(current: LacquerColor): LacquerColor {
  const idx = LACQUER_COLORS.indexOf(current);
  return LACQUER_COLORS[(idx + 1) % LACQUER_COLORS.length];
}

export function toggleMultiSelect(
  current: ReadonlySet<number>,
  unitId: number,
  fallbackActiveUnitId?: number | null,
): Set<number> {
  const next = new Set(current);
  if (
    next.size === 0 &&
    fallbackActiveUnitId !== null &&
    fallbackActiveUnitId !== undefined &&
    fallbackActiveUnitId !== unitId
  ) {
    next.add(fallbackActiveUnitId);
  }
  if (next.has(unitId)) {
    next.delete(unitId);
  } else {
    next.add(unitId);
  }
  return next;
}

export function rangeMultiSelect(
  orderedUnitIds: readonly number[],
  anchorIdx: number,
  targetIdx: number,
): Set<number> {
  const next = new Set<number>();
  if (orderedUnitIds.length === 0) return next;
  const lo = Math.max(0, Math.min(anchorIdx, targetIdx));
  const hi = Math.min(orderedUnitIds.length - 1, Math.max(anchorIdx, targetIdx));
  for (let i = lo; i <= hi; i++) {
    next.add(orderedUnitIds[i]);
  }
  return next;
}

export function uniqueAssetIdsFromSelection(
  hits: ReadonlyArray<{ unit_id: number; asset_id: number }>,
  selectedUnitIds: ReadonlySet<number>,
): number[] {
  const seen = new Set<number>();
  const out: number[] = [];
  for (const h of hits) {
    if (selectedUnitIds.has(h.unit_id) && !seen.has(h.asset_id)) {
      seen.add(h.asset_id);
      out.push(h.asset_id);
    }
  }
  return out;
}

export function resolveMergeTargetId(
  allIds: readonly number[],
  sourceId: number,
  preferredTargetId?: number | null,
): number | null {
  if (
    preferredTargetId !== null &&
    preferredTargetId !== undefined &&
    preferredTargetId !== sourceId &&
    allIds.includes(preferredTargetId)
  ) {
    return preferredTargetId;
  }
  for (const id of allIds) {
    if (id !== sourceId) return id;
  }
  return null;
}

export interface HighlightSegment {
  text: string;
  match: boolean;
}

export type MatchSignalKind = "both" | "ocr" | "visual" | "index";

const MAX_TOKENS = 12;

function stripDiacriticsChar(ch: string): string {
  return ch
    .normalize("NFD")
    .replace(/\p{Diacritic}/gu, "")
    .toLowerCase();
}

function normalizeWithMap(input: string): { folded: string; origStarts: number[]; origEnds: number[] } {
  const origStarts: number[] = [];
  const origEnds: number[] = [];
  let folded = "";
  let offset = 0;
  for (const ch of input) {
    const start = offset;
    const end = offset + ch.length;
    offset = end;
    const norm = stripDiacriticsChar(ch);
    for (let i = 0; i < norm.length; i++) {
      folded += norm[i];
      origStarts.push(start);
      origEnds.push(end);
    }
  }
  return { folded, origStarts, origEnds };
}

function tokenizeQuery(query: string): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const raw of query.split(/[\s,.;:!?()[\]{}"'`]+/)) {
    const folded = stripDiacriticsChar(raw.trim());
    if (folded.length < 2) continue;
    if (seen.has(folded)) continue;
    seen.add(folded);
    out.push(folded);
    if (out.length >= MAX_TOKENS) break;
  }
  return out;
}

/**
 * Splits `text` into plain/matched segments for `<mark>` rendering without `{@html}`.
 * Matches case- and diacritic-insensitively (`codigo` highlights `código`) while
 * preserving exact original UTF-16 character offsets.
 */
export function splitHighlightSegments(text: string, query: string): HighlightSegment[] {
  if (!text) return [];
  const tokens = tokenizeQuery(query);
  if (tokens.length === 0) return [{ text, match: false }];

  const { folded, origStarts, origEnds } = normalizeWithMap(text);
  const ranges: Array<[number, number]> = [];

  for (const tok of tokens) {
    let from = 0;
    while (from <= folded.length - tok.length) {
      const idx = folded.indexOf(tok, from);
      if (idx < 0) break;
      const start = origStarts[idx];
      const end = origEnds[idx + tok.length - 1];
      if (start !== undefined && end !== undefined && end > start) {
        ranges.push([start, end]);
      }
      from = idx + tok.length;
    }
  }

  if (ranges.length === 0) return [{ text, match: false }];

  ranges.sort((a, b) => a[0] - b[0] || b[1] - a[1]);
  const merged: Array<[number, number]> = [ranges[0]];
  for (let i = 1; i < ranges.length; i++) {
    const [s, e] = ranges[i];
    const last = merged[merged.length - 1];
    if (s <= last[1]) {
      last[1] = Math.max(last[1], e);
    } else {
      merged.push([s, e]);
    }
  }

  const segments: HighlightSegment[] = [];
  let cursor = 0;
  for (const [s, e] of merged) {
    if (s > cursor) {
      segments.push({ text: text.slice(cursor, s), match: false });
    }
    segments.push({ text: text.slice(s, e), match: true });
    cursor = e;
  }
  if (cursor < text.length) {
    segments.push({ text: text.slice(cursor), match: false });
  }
  return segments;
}

export function classifyMatchSignal(hit: {
  rank_lex: number | null;
  rank_vec: number | null;
}): MatchSignalKind {
  const hasLex = hit.rank_lex !== null && hit.rank_lex !== undefined;
  const hasVec = hit.rank_vec !== null && hit.rank_vec !== undefined;
  if (hasLex && hasVec) return "both";
  if (hasLex) return "ocr";
  if (hasVec) return "visual";
  return "index";
}

export type CardExceptionIndicator =
  | { kind: "page"; label: string }
  | { kind: "pending" }
  | { kind: "missing_preview" };

export function formatDetailMetaSuffix(item: {
  kind: "image" | "pdf" | "text";
  unit_index: number;
  page_count?: number | null;
  width?: number | null;
  height?: number | null;
}): string | null {
  if (item.kind === "pdf") {
    return item.page_count
      ? `p. ${item.unit_index + 1}/${item.page_count}`
      : `p. ${item.unit_index + 1}`;
  }
  if (item.kind === "image" && item.width && item.height) {
    return `${item.width} × ${item.height}`;
  }
  return null;
}

export function getCardExceptionIndicator(
  hit: {
    kind: "image" | "pdf" | "text";
    unit_index: number;
    thumb_key: string | null;
    rel_path: string;
  },
  activeIndexingFile: string | null,
): CardExceptionIndicator | null {
  if (activeIndexingFile) {
    const base = hit.rel_path.split(/[\\/]/).filter(Boolean).pop() ?? hit.rel_path;
    if (base === activeIndexingFile) {
      return { kind: "pending" };
    }
  }
  if (hit.kind === "pdf") {
    return { kind: "page", label: `p. ${hit.unit_index + 1}` };
  }
  if (hit.kind === "image" && !hit.thumb_key) {
    return { kind: "missing_preview" };
  }
  return null;
}

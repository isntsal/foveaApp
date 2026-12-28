import assert from "node:assert/strict";
import test from "node:test";
import {
  classifyMatchSignal,
  formatDetailMetaSuffix,
  getCardExceptionIndicator,
  splitHighlightSegments,
} from "./highlight.ts";

test("splitHighlightSegments highlights ASCII and Spanish diacritics with exact offsets", () => {
  const text = "Revisa el código fuente en la página 2 de DirectML.";
  const segs = splitHighlightSegments(text, "codigo pagina directml");
  assert.equal(segs.map((s) => s.text).join(""), text);
  assert.deepEqual(
    segs.filter((s) => s.match).map((s) => s.text),
    ["código", "página", "DirectML"],
  );
});

test("splitHighlightSegments merges overlapping tokens and handles empty or short queries", () => {
  assert.deepEqual(splitHighlightSegments("hola mundo", ""), [
    { text: "hola mundo", match: false },
  ]);
  assert.deepEqual(splitHighlightSegments("a b c", "a"), [
    { text: "a b c", match: false },
  ]);
  const overlap = splitHighlightSegments("DirectML session builder", "Direct directml");
  assert.deepEqual(overlap, [
    { text: "DirectML", match: true },
    { text: " session builder", match: false },
  ]);
});

test("classifyMatchSignal distinguishes OCR, Visual, both, and index", () => {
  assert.equal(classifyMatchSignal({ rank_lex: 1, rank_vec: 2 }), "both");
  assert.equal(classifyMatchSignal({ rank_lex: 1, rank_vec: null }), "ocr");
  assert.equal(classifyMatchSignal({ rank_lex: null, rank_vec: 3 }), "visual");
  assert.equal(classifyMatchSignal({ rank_lex: null, rank_vec: null }), "index");
});

test("formatDetailMetaSuffix returns only non-obvious metadata", () => {
  assert.equal(
    formatDetailMetaSuffix({ kind: "image", unit_index: 0, width: 1280, height: 720 }),
    "1280 × 720",
  );
  assert.equal(
    formatDetailMetaSuffix({ kind: "image", unit_index: 0, width: null, height: null }),
    null,
  );
  assert.equal(
    formatDetailMetaSuffix({ kind: "pdf", unit_index: 1, page_count: 5 }),
    "p. 2/5",
  );
  assert.equal(
    formatDetailMetaSuffix({ kind: "pdf", unit_index: 0, page_count: null }),
    "p. 1",
  );
  assert.equal(
    formatDetailMetaSuffix({ kind: "text", unit_index: 0, width: 800, height: 600 }),
    null,
  );
});

test("getCardExceptionIndicator shows badges only for pages or real exceptions", () => {
  assert.equal(
    getCardExceptionIndicator(
      { kind: "image", unit_index: 0, thumb_key: "abc", rel_path: "shots/ok.png" },
      null,
    ),
    null,
  );
  assert.equal(
    getCardExceptionIndicator(
      { kind: "text", unit_index: 0, thumb_key: null, rel_path: "notes/ok.md" },
      null,
    ),
    null,
  );
  assert.deepEqual(
    getCardExceptionIndicator(
      { kind: "pdf", unit_index: 1, thumb_key: "p2", rel_path: "specs/doc.pdf" },
      null,
    ),
    { kind: "page", label: "p. 2" },
  );
  assert.deepEqual(
    getCardExceptionIndicator(
      { kind: "image", unit_index: 0, thumb_key: null, rel_path: "shots/broken.png" },
      null,
    ),
    { kind: "missing_preview" },
  );
  assert.deepEqual(
    getCardExceptionIndicator(
      { kind: "image", unit_index: 0, thumb_key: "abc", rel_path: "shots/live.png" },
      "live.png",
    ),
    { kind: "pending" },
  );
});

import assert from "node:assert/strict";
import test from "node:test";
import { classifyMatchSignal, splitHighlightSegments } from "./highlight.ts";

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

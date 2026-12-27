import assert from "node:assert/strict";
import test from "node:test";
import {
  nextLacquerColor,
  rangeMultiSelect,
  resolveMergeTargetId,
  toggleMultiSelect,
  uniqueAssetIdsFromSelection,
} from "./selection.ts";

test("toggleMultiSelect seeds active item and toggles cleanly", () => {
  const seeded = toggleMultiSelect(new Set(), 20, 10);
  assert.deepEqual(Array.from(seeded).sort((a, b) => a - b), [10, 20]);

  const removed = toggleMultiSelect(seeded, 10, 20);
  assert.deepEqual(Array.from(removed), [20]);

  const emptied = toggleMultiSelect(removed, 20, 20);
  assert.equal(emptied.size, 0);
});

test("rangeMultiSelect handles forward and reverse ranges within bounds", () => {
  const ids = [100, 101, 102, 103, 104];
  assert.deepEqual(Array.from(rangeMultiSelect(ids, 1, 3)), [101, 102, 103]);
  assert.deepEqual(Array.from(rangeMultiSelect(ids, 4, 2)), [102, 103, 104]);
  assert.deepEqual(Array.from(rangeMultiSelect([], 0, 2)), []);
});

test("uniqueAssetIdsFromSelection deduplicates multi-page PDF units", () => {
  const hits = [
    { unit_id: 1, asset_id: 10 },
    { unit_id: 2, asset_id: 10 },
    { unit_id: 3, asset_id: 20 },
    { unit_id: 4, asset_id: 30 },
  ];
  const selected = new Set([1, 2, 3]);
  assert.deepEqual(uniqueAssetIdsFromSelection(hits, selected), [10, 20]);
});

test("resolveMergeTargetId prevents self-merge and prefers explicit valid target", () => {
  assert.equal(resolveMergeTargetId([1, 2, 3], 2, 3), 3);
  assert.equal(resolveMergeTargetId([1, 2, 3], 2, 2), 1);
  assert.equal(resolveMergeTargetId([5], 5, null), null);
});

test("nextLacquerColor cycles all four mid-century lacquers", () => {
  assert.equal(nextLacquerColor("emerald"), "cobalt");
  assert.equal(nextLacquerColor("cobalt"), "ochre");
  assert.equal(nextLacquerColor("ochre"), "carmine");
  assert.equal(nextLacquerColor("carmine"), "emerald");
});

import assert from "node:assert/strict";
import test from "node:test";
import { computeAlignedGridPositions, SpatialIndex } from "./spatialIndex.ts";
import { TextureCache, type ManagedTexture } from "./textureCache.ts";
import type { CanvasCard } from "./types.ts";

function makeCard(id: number, x: number, y: number, w = 260, h = 210): CanvasCard {
  return {
    id,
    boardId: 1,
    unitId: id,
    assetId: id,
    relPath: `shots/card_${id}.png`,
    title: `card_${id}.png`,
    kind: "image",
    unitIndex: 0,
    pageCount: null,
    width: 640,
    height: 480,
    thumbKey: `k_${id}`,
    dominantRgb: 0x1f5e4b,
    snippet: `snippet ${id}`,
    x,
    y,
    w,
    h,
    note: null,
  };
}

function makeFakeBitmap(width: number, height: number, log: { closed: number }) {
  return {
    width,
    height,
    close() {
      log.closed++;
    },
  } as unknown as ImageBitmap;
}

test("TextureCache enforces strict 128 MB LRU ceiling and unloads on eviction", () => {
  const budget = 128 * 1024 * 1024;
  const log = { unloaded: 0, destroyed: 0, closed: 0, evictedKeys: [] as string[] };

  const cache = new TextureCache<ManagedTexture>({
    budgetBytes: budget,
    provider: {
      async loadBitmap() {
        throw new Error("not used");
      },
    },
    factory: {
      createFromBitmap() {
        return {
          source: {
            unload() {
              log.unloaded++;
            },
          },
          destroy() {
            log.destroyed++;
          },
        };
      },
    },
    onReady() {},
    onEvict(key) {
      log.evictedKeys.push(key);
    },
  });

  // Each 640x480 RGBA texture = 1,228,800 bytes (~1.17 MiB).
  // Insert 220 distinct textures (~258 MiB cumulative > 2x budget!).
  for (let i = 0; i < 220; i++) {
    cache.insertBitmap(`640:k_${i}`, makeFakeBitmap(640, 480, log));
    const st = cache.stats();
    assert.ok(
      st.currentBytes <= budget,
      `currentBytes ${st.currentBytes} exceeded budget ${budget} at i=${i}`,
    );
    assert.ok(
      st.peakBytes <= budget,
      `peakBytes ${st.peakBytes} exceeded budget ${budget} at i=${i}`,
    );
  }

  const mid = cache.stats();
  assert.ok(mid.evictionCount > 100, `expected >100 evictions, got ${mid.evictionCount}`);
  assert.equal(log.unloaded, mid.evictionCount);
  assert.equal(log.destroyed, mid.evictionCount);
  assert.equal(log.closed, mid.evictionCount);

  // Oldest keys must be evicted; newest key must remain.
  assert.equal(cache.has("640:k_0"), false);
  assert.equal(cache.has("640:k_219"), true);

  // Full destruction drops VRAM to 0 and unloads/destroys every remaining texture.
  const remainingBefore = mid.cachedCount;
  cache.clearAndDestroyAll();
  const after = cache.stats();
  assert.equal(after.currentBytes, 0);
  assert.equal(after.cachedCount, 0);
  assert.equal(log.unloaded, mid.evictionCount + remainingBefore);
  assert.equal(log.destroyed, mid.evictionCount + remainingBefore);
  assert.equal(log.closed, mid.evictionCount + remainingBefore);
});

test("SpatialIndex handles 1,000 cards queryViewport, hitTest, move, and remove", () => {
  const index = new SpatialIndex();
  const cards: CanvasCard[] = [];
  for (let i = 0; i < 1000; i++) {
    const col = i % 25;
    const row = Math.floor(i / 25);
    cards.push(makeCard(i + 1, col * 300, row * 240));
  }
  index.load(cards);
  assert.equal(index.size(), 1000);

  // Query top-left 2x2 grid window (0..580, 0..460).
  const hits = index.queryViewport(0, 0, 580, 460);
  const ids = hits.map((c) => c.id).sort((a, b) => a - b);
  assert.deepEqual(ids, [1, 2, 26, 27]);

  // Hit test card #2 (x=300..560, y=0..210).
  assert.equal(index.hitTest(320, 40)?.id, 2);
  assert.equal(index.hitTest(280, 40), null);

  // Move card #2 to far coordinate and verify R-Tree reflects it immediately.
  const moved = { ...cards[1], x: 50000, y: 50000 };
  index.updateCard(moved);
  assert.equal(index.hitTest(320, 40), null);
  assert.equal(index.hitTest(50020, 50020)?.id, 2);

  // Remove card #2.
  index.removeCard(2);
  assert.equal(index.size(), 999);
  assert.equal(index.hitTest(50020, 50020), null);
});

test("TextureCache dispatches lowest distance priority first and promotes re-requested keys", async () => {
  const started: string[] = [];
  const resolvers = new Map<string, () => void>();
  const log = { closed: 0 };

  const cache = new TextureCache<ManagedTexture>({
    budgetBytes: 16 * 1024 * 1024,
    maxConcurrent: 1,
    provider: {
      loadBitmap(thumbKey) {
        started.push(thumbKey);
        return new Promise<ImageBitmap>((resolve) => {
          resolvers.set(thumbKey, () => resolve(makeFakeBitmap(64, 64, log)));
        });
      },
    },
    factory: {
      createFromBitmap() {
        return {
          source: { unload() {} },
          destroy() {},
        };
      },
    },
    onReady() {},
    onEvict() {},
  });

  // First request starts immediately (maxConcurrent = 1), blocking the queue.
  cache.request("initial", 256, 5000);
  // Queue three items: far (5000), medium (900), and promote far -> center (10).
  cache.request("far_orig", 256, 5000);
  cache.request("mid", 256, 900);
  cache.request("far_orig", 256, 10);

  // Release tasks sequentially and verify dispatch order: initial -> far_orig (10) -> mid (900).
  for (let i = 0; i < 3; i++) {
    const key = started[started.length - 1];
    resolvers.get(key)?.();
    await new Promise((r) => setTimeout(r, 0));
  }

  assert.deepEqual(started, ["initial", "far_orig", "mid"]);
  cache.clearAndDestroyAll();
});

test("computeAlignedGridPositions produces non-overlapping grid anchored at min corner", () => {
  const cards = [
    makeCard(10, 420, 310, 260, 210),
    makeCard(11, 100, 120, 260, 210),
    makeCard(12, 180, 140, 260, 210),
    makeCard(13, 500, 130, 260, 210),
  ];
  const aligned = computeAlignedGridPositions(cards, 24);
  assert.equal(aligned.length, 4);
  assert.equal(Math.min(...aligned.map((p) => p.x)), 100);
  assert.equal(Math.min(...aligned.map((p) => p.y)), 120);

  for (let i = 0; i < aligned.length; i++) {
    for (let j = i + 1; j < aligned.length; j++) {
      const a = aligned[i];
      const b = aligned[j];
      const overlapX = a.x < b.x + 260 && a.x + 260 > b.x;
      const overlapY = a.y < b.y + 210 && a.y + 210 > b.y;
      assert.equal(overlapX && overlapY, false, `cards ${a.id} and ${b.id} overlap`);
    }
  }
});

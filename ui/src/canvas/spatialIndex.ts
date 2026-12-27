import RBush from "rbush";
import type { CanvasCard } from "./types.ts";

export interface SpatialItem {
  minX: number;
  minY: number;
  maxX: number;
  maxY: number;
  id: number;
  order: number;
}

export class SpatialIndex {
  private readonly tree = new RBush<SpatialItem>();
  private readonly items = new Map<number, SpatialItem>();
  private readonly cards = new Map<number, CanvasCard>();
  private nextOrder = 1;

  load(cards: CanvasCard[]): void {
    this.tree.clear();
    this.items.clear();
    this.cards.clear();
    this.nextOrder = 1;

    const batch: SpatialItem[] = new Array(cards.length);
    for (let i = 0; i < cards.length; i++) {
      const c = cards[i];
      const item: SpatialItem = {
        minX: c.x,
        minY: c.y,
        maxX: c.x + c.w,
        maxY: c.y + c.h,
        id: c.id,
        order: this.nextOrder++,
      };
      batch[i] = item;
      this.items.set(c.id, item);
      this.cards.set(c.id, c);
    }
    this.tree.load(batch);
  }

  getCard(id: number): CanvasCard | undefined {
    return this.cards.get(id);
  }

  allCards(): CanvasCard[] {
    return Array.from(this.cards.values());
  }

  size(): number {
    return this.cards.size;
  }

  queryViewport(
    minX: number,
    minY: number,
    maxX: number,
    maxY: number,
  ): CanvasCard[] {
    const found = this.tree.search({ minX, minY, maxX, maxY });
    if (found.length === 0) return [];
    const out: CanvasCard[] = new Array(found.length);
    for (let i = 0; i < found.length; i++) {
      out[i] = this.cards.get(found[i].id)!;
    }
    return out;
  }

  hitTest(worldX: number, worldY: number): CanvasCard | null {
    const found = this.tree.search({
      minX: worldX,
      minY: worldY,
      maxX: worldX,
      maxY: worldY,
    });
    if (found.length === 0) return null;
    let best = found[0];
    for (let i = 1; i < found.length; i++) {
      if (found[i].order > best.order) {
        best = found[i];
      }
    }
    return this.cards.get(best.id) ?? null;
  }

  bringToFront(id: number): void {
    const item = this.items.get(id);
    if (!item) return;
    item.order = this.nextOrder++;
  }

  updateCard(card: CanvasCard): void {
    const existing = this.items.get(card.id);
    const order = existing ? existing.order : this.nextOrder++;
    if (existing) {
      this.tree.remove(existing);
    }
    const next: SpatialItem = {
      minX: card.x,
      minY: card.y,
      maxX: card.x + card.w,
      maxY: card.y + card.h,
      id: card.id,
      order,
    };
    this.items.set(card.id, next);
    this.cards.set(card.id, card);
    this.tree.insert(next);
  }

  removeCard(id: number): void {
    const existing = this.items.get(id);
    if (existing) {
      this.tree.remove(existing);
      this.items.delete(id);
    }
    this.cards.delete(id);
  }

  computeBounds(): { minX: number; minY: number; maxX: number; maxY: number } | null {
    if (this.items.size === 0) return null;
    let minX = Number.POSITIVE_INFINITY;
    let minY = Number.POSITIVE_INFINITY;
    let maxX = Number.NEGATIVE_INFINITY;
    let maxY = Number.NEGATIVE_INFINITY;
    for (const item of this.items.values()) {
      if (item.minX < minX) minX = item.minX;
      if (item.minY < minY) minY = item.minY;
      if (item.maxX > maxX) maxX = item.maxX;
      if (item.maxY > maxY) maxY = item.maxY;
    }
    return { minX, minY, maxX, maxY };
  }

  clear(): void {
    this.tree.clear();
    this.items.clear();
    this.cards.clear();
    this.nextOrder = 1;
  }
}

/**
 * Pure helper that arranges a group of cards into a non-overlapping contact-sheet grid
 * anchored at the selection's `(minX, minY)` bounding corner.
 */
export function computeAlignedGridPositions(
  cards: ReadonlyArray<CanvasCard>,
  gap = 24,
): Array<{ id: number; x: number; y: number }> {
  if (cards.length === 0) return [];
  const minX = Math.min(...cards.map((c) => c.x));
  const minY = Math.min(...cards.map((c) => c.y));
  const cellW = Math.max(...cards.map((c) => c.w)) + gap;
  const cellH = Math.max(...cards.map((c) => c.h)) + gap;
  const cols = Math.max(1, Math.ceil(Math.sqrt(cards.length * 1.25)));

  const sorted = [...cards].sort((a, b) => {
    const rowDiff = Math.round(a.y / 80) - Math.round(b.y / 80);
    return rowDiff !== 0 ? rowDiff : a.x - b.x || a.id - b.id;
  });

  return sorted.map((c, idx) => ({
    id: c.id,
    x: minX + (idx % cols) * cellW,
    y: minY + Math.floor(idx / cols) * cellH,
  }));
}

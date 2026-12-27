import type { CardTextureProvider, ThumbSize } from "./types.ts";

export const DEFAULT_VRAM_BUDGET_BYTES = 128 * 1024 * 1024; // 128 MiB strict ceiling
export const DEFAULT_MAX_CONCURRENT_LOADS = 12; // Safely under thumb:// semaphore (16)

export interface ManagedTexture {
  source: {
    unload: () => void;
  };
  destroy: (destroySource?: boolean) => void;
}

export interface TextureFactory<T extends ManagedTexture> {
  createFromBitmap: (bitmap: ImageBitmap) => T;
}

interface CacheEntry<T extends ManagedTexture> {
  key: string;
  texture: T;
  bitmap: ImageBitmap | null;
  bytes: number;
}

export interface TextureCacheStats {
  currentBytes: number;
  peakBytes: number;
  budgetBytes: number;
  cachedCount: number;
  evictionCount: number;
  inFlightCount: number;
  totalLoads: number;
}

interface LoadTask {
  key: string;
  thumbKey: string;
  size: ThumbSize;
  priority: number;
  controller: AbortController;
}

export function thumbCacheKey(thumbKey: string, size: ThumbSize): string {
  return `${size}:${thumbKey}`;
}

export function buildThumbUrl(thumbKey: string, size: ThumbSize): string {
  return `http://thumb.localhost/${size}/${thumbKey}.webp`;
}

export class DefaultThumbProvider implements CardTextureProvider {
  async loadBitmap(
    thumbKey: string,
    size: ThumbSize,
    signal: AbortSignal,
  ): Promise<ImageBitmap> {
    const res = await fetch(buildThumbUrl(thumbKey, size), {
      signal,
      mode: "cors",
    });
    if (!res.ok) {
      throw new Error(`thumb://${size}/${thumbKey}.webp returned ${res.status}`);
    }
    const blob = await res.blob();
    return await createImageBitmap(blob);
  }
}

export class TextureCache<T extends ManagedTexture> {
  private readonly entries = new Map<string, CacheEntry<T>>();
  private readonly queue: LoadTask[] = [];
  private readonly active = new Map<string, LoadTask>();
  private readonly pendingKeys = new Map<string, LoadTask>();

  private readonly budgetBytes: number;
  private readonly maxConcurrent: number;
  private readonly provider: CardTextureProvider;
  private readonly factory: TextureFactory<T>;
  private readonly onReady: (key: string, texture: T) => void;
  private readonly onEvict: (key: string) => void;

  private currentBytes = 0;
  private peakBytes = 0;
  private evictionCount = 0;
  private totalLoads = 0;
  private disposed = false;

  constructor(options: {
    budgetBytes?: number;
    maxConcurrent?: number;
    provider: CardTextureProvider;
    factory: TextureFactory<T>;
    onReady: (key: string, texture: T) => void;
    onEvict: (key: string) => void;
  }) {
    this.budgetBytes = options.budgetBytes ?? DEFAULT_VRAM_BUDGET_BYTES;
    this.maxConcurrent = options.maxConcurrent ?? DEFAULT_MAX_CONCURRENT_LOADS;
    this.provider = options.provider;
    this.factory = options.factory;
    this.onReady = options.onReady;
    this.onEvict = options.onEvict;
  }

  /** Retrieve texture and promote to MRU. Returns null if not yet cached. */
  get(key: string): T | null {
    const entry = this.entries.get(key);
    if (!entry) return null;
    this.entries.delete(key);
    this.entries.set(key, entry);
    return entry.texture;
  }

  has(key: string): boolean {
    return this.entries.has(key);
  }

  /** Queue an async bitmap decode/upload if not cached or already in-flight. */
  request(thumbKey: string, size: ThumbSize, priority = 0): void {
    if (this.disposed) return;
    const key = thumbCacheKey(thumbKey, size);
    if (this.entries.has(key)) {
      this.get(key);
      return;
    }
    const existing = this.pendingKeys.get(key);
    if (existing) {
      existing.priority = Math.min(existing.priority, priority);
      return;
    }
    const task: LoadTask = {
      key,
      thumbKey,
      size,
      priority,
      controller: new AbortController(),
    };
    this.pendingKeys.set(key, task);
    this.queue.push(task);
    this.pump();
  }

  /** Insert a decoded texture directly (useful for deterministic unit tests). */
  insertBitmap(key: string, bitmap: ImageBitmap): T | null {
    if (this.disposed) {
      bitmap.close();
      return null;
    }
    const bytes = Math.max(bitmap.width * bitmap.height * 4, 4096);
    if (bytes > this.budgetBytes) {
      bitmap.close();
      return null;
    }

    const existing = this.entries.get(key);
    if (existing) {
      this.destroyEntry(existing, true);
    }

    this.evictToFit(bytes);

    const texture = this.factory.createFromBitmap(bitmap);
    const entry: CacheEntry<T> = {
      key,
      texture,
      bitmap,
      bytes,
    };
    this.entries.set(key, entry);
    this.currentBytes += bytes;
    if (this.currentBytes > this.peakBytes) {
      this.peakBytes = this.currentBytes;
    }
    return texture;
  }

  /** Abort queued/in-flight loads that are no longer visible in the viewport. */
  prunePending(keepKeys: Set<string>): void {
    for (let i = this.queue.length - 1; i >= 0; i--) {
      const task = this.queue[i];
      if (!keepKeys.has(task.key)) {
        this.queue.splice(i, 1);
        this.pendingKeys.delete(task.key);
        task.controller.abort();
      }
    }
    for (const [key, task] of this.active.entries()) {
      if (!keepKeys.has(key)) {
        task.controller.abort();
        this.active.delete(key);
        this.pendingKeys.delete(key);
      }
    }
  }

  /** Force-evict all textures from GPU VRAM and cancel all pending loads. */
  clearAndDestroyAll(): void {
    this.disposed = true;
    for (const task of this.queue) {
      task.controller.abort();
    }
    this.queue.length = 0;
    for (const task of this.active.values()) {
      task.controller.abort();
    }
    this.active.clear();
    this.pendingKeys.clear();

    const snapshot = Array.from(this.entries.values());
    for (const entry of snapshot) {
      this.destroyEntry(entry, false);
    }
    this.entries.clear();
    this.currentBytes = 0;
  }

  /** Evict textures down to zero without permanently disposing the cache. */
  evictAllToZero(): void {
    const snapshot = Array.from(this.entries.values());
    for (const entry of snapshot) {
      this.destroyEntry(entry, true);
    }
    this.entries.clear();
    this.currentBytes = 0;
  }

  stats(): TextureCacheStats {
    return {
      currentBytes: this.currentBytes,
      peakBytes: this.peakBytes,
      budgetBytes: this.budgetBytes,
      cachedCount: this.entries.size,
      evictionCount: this.evictionCount,
      inFlightCount: this.active.size + this.queue.length,
      totalLoads: this.totalLoads,
    };
  }

  private evictToFit(neededBytes: number): void {
    while (this.currentBytes + neededBytes > this.budgetBytes) {
      const oldestIter = this.entries.values().next();
      if (oldestIter.done) break;
      this.destroyEntry(oldestIter.value, true);
    }
  }

  private destroyEntry(entry: CacheEntry<T>, countAsEviction: boolean): void {
    this.entries.delete(entry.key);
    this.currentBytes = Math.max(0, this.currentBytes - entry.bytes);
    if (countAsEviction) {
      this.evictionCount++;
    }
    // Detach texture from any bound Sprite BEFORE unloading so Pixi will not re-upload it.
    this.onEvict(entry.key);
    try {
      entry.texture.source.unload();
    } catch {
      // Ignore if GL context already lost.
    }
    try {
      entry.texture.destroy(true);
    } catch {
      // Ignore if already destroyed.
    }
    try {
      entry.bitmap?.close();
    } catch {
      // Ignore if already closed.
    }
  }

  private pump(): void {
    if (this.disposed) return;
    if (this.queue.length > 1) {
      // Sort descending so `pop()` dispatches the smallest priority (closest to center) in O(1).
      this.queue.sort((a, b) => b.priority - a.priority);
    }
    while (this.active.size < this.maxConcurrent && this.queue.length > 0) {
      const task = this.queue.pop()!;
      if (task.controller.signal.aborted) {
        this.pendingKeys.delete(task.key);
        continue;
      }
      this.active.set(task.key, task);
      void this.runTask(task);
    }
  }

  private async runTask(task: LoadTask): Promise<void> {
    try {
      const bitmap = await this.provider.loadBitmap(
        task.thumbKey,
        task.size,
        task.controller.signal,
      );
      if (this.disposed || task.controller.signal.aborted) {
        bitmap.close();
        return;
      }
      this.totalLoads++;
      const texture = this.insertBitmap(task.key, bitmap);
      if (texture) {
        this.onReady(task.key, texture);
      }
    } catch {
      // Aborted or missing thumbnail; leave card on dominant_rgb fallback cleanly.
    } finally {
      this.active.delete(task.key);
      this.pendingKeys.delete(task.key);
      this.pump();
    }
  }
}

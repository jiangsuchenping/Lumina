/**
 * P0-4 缩略图 LRU 缓存（DESIGN §4.1）。
 *
 * 为什么用 Map 而不是 Record<string, string>：
 * JS 对象对"整数样式键"会按数值升序重排，ULID 理论上可能全数字，
 * 一旦出现 `Object.keys()` 顺序就不再是插入顺序，LRU 会淘汰错项。
 * Map 保持插入顺序，零成本规避。
 *
 * 注意：`get` 会把命中项提升为最新（改变顺序），所以**渲染读缓存也要走 get**，
 * 不能只用 `has`，否则读过的项不会被保鲜。
 */
export class LruCache<V> {
  private map = new Map<string, V>();
  private readonly capacity: number;

  constructor(capacity: number) {
    this.capacity = capacity;
  }

  get(key: string): V | undefined {
    const v = this.map.get(key);
    if (v !== undefined) {
      // 命中：提升为最新（先删再插到末尾）
      this.map.delete(key);
      this.map.set(key, v);
    }
    return v;
  }

  set(key: string, value: V): void {
    if (this.map.has(key)) {
      this.map.delete(key);
    }
    this.map.set(key, value);
    while (this.map.size > this.capacity) {
      const oldest = this.map.keys().next().value;
      if (oldest === undefined) break;
      this.map.delete(oldest);
    }
  }

  has(key: string): boolean {
    return this.map.has(key);
  }

  delete(key: string): boolean {
    return this.map.delete(key);
  }

  clear(): void {
    this.map.clear();
  }

  get size(): number {
    return this.map.size;
  }

  /** 返回最旧的 count 个 key（用于渲染源同步淘汰，SPEC 目标 D3）。 */
  oldest(count: number): string[] {
    return Array.from(this.map.keys()).slice(0, count);
  }
}

export default LruCache;

import { shouldAutoLoad } from "./autoLoad.ts";

/** Dữ liệu cũ hơn mức này thì mở trang vẫn hiện ngay, nhưng tự đọc lại phía sau. */
const FRESH_MS = 5 * 60_000;

export interface CacheEntry<T> {
  data: T | null;
  measuredAt: number;
  loading: boolean;
  error: string | null;
  stale: boolean;
}

const EMPTY: CacheEntry<never> = {
  data: null,
  measuredAt: 0,
  loading: false,
  error: null,
  stale: false,
};

/** Giữ kết quả đo của từng trang trong bộ nhớ, để đổi trang rồi quay lại không phải chờ quét lại. */
export class PageCache {
  private entries = new Map<string, CacheEntry<unknown>>();
  private runs = new Map<string, number>();
  private listeners = new Set<() => void>();
  private describeError: (err: unknown) => string;

  constructor(describeError: (err: unknown) => string) {
    this.describeError = describeError;
  }

  get<T>(key: string): CacheEntry<T> {
    return (this.entries.get(key) as CacheEntry<T> | undefined) ?? EMPTY;
  }

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  needsLoad(key: string, now = Date.now()): boolean {
    const e = this.get(key);
    const isFresh = !e.stale && now - e.measuredAt <= FRESH_MS;
    return shouldAutoLoad({ ...e, data: isFresh ? e.data : null });
  }

  /** Lượt đọc bị lượt mới hơn, một thao tác thay đổi hay `set` vượt qua thì bỏ kết quả. */
  async load<T>(key: string, fetch: () => Promise<T>): Promise<void> {
    const run = this.nextRun(key);
    this.patch(key, { loading: true, error: null, stale: false });
    try {
      const data = await fetch();
      if (this.runs.get(key) === run) {
        this.patch(key, { data, measuredAt: Date.now(), loading: false });
      }
    } catch (err) {
      if (this.runs.get(key) === run) {
        this.patch(key, { loading: false, error: this.describeError(err), stale: true });
      }
    }
  }

  set<T>(key: string, update: (prev: T) => T): void {
    const e = this.get<T>(key);
    if (e.data === null) return;
    const interrupted = e.loading;
    if (interrupted) this.nextRun(key);
    this.patch(key, { data: update(e.data), loading: false, stale: e.stale || interrupted });
  }

  clearError(key: string): void {
    if (this.get(key).error) this.patch(key, { error: null });
  }

  /** Trang đang mở mục này sẽ tự đọc lại. */
  markStale(key: string): void {
    this.patch(key, { stale: true, error: null });
  }

  /** Gọi sau mọi thao tác làm thay đổi máy: trang nào mở ra cũng phải đọc lại. */
  markAllStale(): void {
    for (const [key, e] of [...this.entries]) {
      // Việc dài đang chạy chứ không phải số đo: bỏ đi thì mất luôn trạng thái đang chạy
      if (key.startsWith("work.")) continue;
      if (e.loading) this.nextRun(key);
      this.entries.set(key, { ...e, loading: false, error: null, stale: true });
    }
    this.notify();
  }

  private nextRun(key: string): number {
    const run = (this.runs.get(key) ?? 0) + 1;
    this.runs.set(key, run);
    return run;
  }

  private patch(key: string, change: Partial<CacheEntry<unknown>>): void {
    this.entries.set(key, { ...this.get(key), ...change });
    this.notify();
  }

  private notify(): void {
    for (const listener of [...this.listeners]) listener();
  }
}

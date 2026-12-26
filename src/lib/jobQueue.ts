export interface JobResult {
  ok: boolean;
  message: string;
}

export interface JobState {
  running: string | null;
  waiting: readonly string[];
  /** Số việc đã xong và tổng số của lượt này. */
  finished: number;
  total: number;
  stopping: boolean;
  results: Readonly<Record<string, JobResult>>;
}

export interface JobSummary {
  ok: number;
  failed: number;
  left: number;
}

const IDLE: JobState = { running: null, waiting: [], finished: 0, total: 0, stopping: false, results: {} };

/** Chạy lần lượt từng việc. Nằm ngoài trang nên đổi trang rồi quay lại vẫn thấy việc đang chạy. */
export class JobQueue {
  private state = IDLE;
  private listeners = new Set<() => void>();
  private describeError: (err: unknown) => string;

  constructor(describeError: (err: unknown) => string) {
    this.describeError = describeError;
  }

  get = (): JobState => this.state;

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  /** Trả `null` khi đang có lượt khác chạy hoặc không có việc nào. Việc lỗi không chặn việc sau. */
  async start(ids: readonly string[], run: (id: string) => Promise<JobResult>): Promise<JobSummary | null> {
    if (this.state.running !== null || ids.length === 0) return null;
    const results = { ...this.state.results };
    for (const id of ids) delete results[id];
    this.patch({ results, finished: 0, total: ids.length, stopping: false });

    const summary = { ok: 0, failed: 0, left: 0 };
    for (const [at, id] of ids.entries()) {
      if (this.state.stopping) {
        summary.left = ids.length - at;
        break;
      }
      this.patch({ running: id, waiting: ids.slice(at + 1), finished: at });
      const result = await run(id).catch((err: unknown) => ({ ok: false, message: this.describeError(err) }));
      if (result.ok) summary.ok += 1;
      else summary.failed += 1;
      this.patch({ results: { ...this.state.results, [id]: result } });
    }
    this.patch({ running: null, waiting: [], finished: 0, total: 0, stopping: false });
    return summary;
  }

  stopAfterCurrent(): void {
    if (this.state.running !== null) this.patch({ stopping: true });
  }

  /** Bỏ kết quả cũ, ví dụ khi người dùng bấm Làm mới. */
  clear(): void {
    if (this.state.running === null) this.patch({ results: {} });
  }

  private patch(change: Partial<JobState>): void {
    this.state = { ...this.state, ...change };
    for (const listener of [...this.listeners]) listener();
  }
}

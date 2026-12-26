import type { MonitorApp, MonitorReading } from "../types/api";

export const MONITOR_STEP_MS = 1000;
export const MONITOR_WINDOW_MS = 60_000;

export interface MonitorSample extends MonitorReading {
  at: number;
}

export const keepRecent = (list: readonly MonitorSample[], sample: MonitorSample): MonitorSample[] => [
  ...list.filter((s) => sample.at - s.at <= MONITOR_WINDOW_MS),
  sample,
];

/** Đỉnh trục của biểu đồ tốc độ: lũy thừa của 2 nên nhãn luôn tròn. Ít nhất 64 KB để lúc rảnh không nhảy loạn. */
export const rateTop = (values: number[]): number => 2 ** Math.ceil(Math.log2(Math.max(64 * 1024, ...values)));

export type AppSort = "cpu" | "ram" | "io";

const KEY: Record<AppSort, (app: MonitorApp) => number> = {
  cpu: (app) => app.cpuPercent,
  ram: (app) => app.ramMb,
  io: (app) => app.ioBytes,
};

export const topApps = (apps: MonitorApp[], sort: AppSort): MonitorApp[] =>
  [...apps].sort((a, b) => KEY[sort](b) - KEY[sort](a) || b.ramMb - a.ramMb).slice(0, 10);

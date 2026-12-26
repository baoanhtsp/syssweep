import type { LiveLoad } from "../types/api";

export const LIVE_STEP_MS = 1500;
export const LIVE_WINDOW_MS = 90_000;

export interface LiveSample extends LiveLoad {
  at: number;
}

export function addSample(list: readonly LiveSample[], sample: LiveSample): LiveSample[] {
  return [...list.filter((s) => sample.at - s.at <= LIVE_WINDOW_MS), sample];
}

/**
 * Đường vẽ trong khung 100 × 100, mép phải là lúc `now`. Quãng không đo (cửa sổ bị ẩn, đang ở
 * trang khác) để hở chứ không nối thẳng qua.
 */
export function linePaths(
  points: { at: number; percent: number }[],
  now: number,
  windowMs = LIVE_WINDOW_MS,
  stepMs = LIVE_STEP_MS
): { line: string; area: string } {
  const runs: { x: number; y: number }[][] = [];
  let last = -Infinity;
  for (const p of points) {
    if (p.at - last > stepMs * 4) runs.push([]);
    last = p.at;
    const x = 100 - ((now - p.at) / windowMs) * 100;
    runs.at(-1)!.push({ x, y: 100 - Math.min(100, Math.max(0, p.percent)) });
  }
  const draw = (run: { x: number; y: number }[]) => run.map((p) => `${p.x.toFixed(2)},${p.y.toFixed(2)}`).join(" L");
  const long = runs.filter((r) => r.length > 1);
  return {
    line: long.map((r) => `M${draw(r)}`).join(" "),
    area: long.map((r) => `M${r[0].x.toFixed(2)},100 L${draw(r)} L${r.at(-1)!.x.toFixed(2)},100 Z`).join(" "),
  };
}

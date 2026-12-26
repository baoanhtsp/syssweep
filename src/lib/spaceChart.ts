import type { SpaceHistory } from "../types/api";

const DAY = 86_400_000;
const at = (day: string): number => Date.parse(`${day}T00:00:00Z`);

export interface ChartPoint {
  /** 0–1 từ trái sang phải theo ngày thật, ngày không mở máy để trống đúng chỗ. */
  x: number;
  /** 0–1 từ trên xuống dưới. */
  y: number;
  day: string;
  freeBytes: number;
}

/** Trục dọc phóng vào khoảng dao động nhưng không hẹp hơn 5% ổ, để vài MB không trông như tụt mạnh. */
export function chartPoints({ points, totalBytes }: SpaceHistory): ChartPoint[] {
  if (points.length === 0) return [];
  const free = points.map((p) => p.freeBytes);
  const low = Math.min(...free);
  const high = Math.max(...free);
  const span = Math.max(high - low, totalBytes * 0.05);
  const top = (high + low) / 2 + span / 2;
  const first = at(points[0].day);
  const width = Math.max(DAY, at(points[points.length - 1].day) - first);
  return points.map((p) => ({
    x: (at(p.day) - first) / width,
    y: (top - p.freeBytes) / span,
    day: p.day,
    freeBytes: p.freeBytes,
  }));
}

/** Chênh lệch dung lượng trống so với khoảng `days` ngày trước; null khi chưa có số đo cũ tới vậy. */
export function freeChange({ points }: SpaceHistory, days: number): number | null {
  const last = points[points.length - 1];
  const old = points.filter((p) => at(last.day) - at(p.day) >= days * DAY).pop();
  return old ? last.freeBytes - old.freeBytes : null;
}

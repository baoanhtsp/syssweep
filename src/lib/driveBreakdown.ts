import type { DriveBreakdown } from "../types/api";

const KEY = "syssweep.driveBreakdown";

/** Lần đếm trước, để mở phần mềm là thấy ngay biểu đồ; bản ghi hỏng hoặc của phiên bản khác thì bỏ. */
export function savedBreakdown(storage: Pick<Storage, "getItem">): DriveBreakdown | null {
  try {
    const saved = JSON.parse(storage.getItem(KEY) ?? "null") as DriveBreakdown | null;
    const numbers = saved && [
      saved.totalBytes, saved.freeBytes, saved.windowsBytes, saved.appsBytes,
      saved.mediaBytes, saved.tempBytes, saved.otherBytes,
    ];
    return numbers?.every(Number.isFinite) && saved!.totalBytes > 0 ? saved : null;
  } catch {
    return null;
  }
}

export const saveBreakdown = (storage: Pick<Storage, "setItem">, value: DriveBreakdown): void =>
  storage.setItem(KEY, JSON.stringify(value));

export interface Slice {
  id: "apps" | "media" | "windows" | "other" | "temp" | "used" | "free";
  bytes: number;
  /** Phần của vòng tròn, 0–1. */
  from: number;
  to: number;
}

/** Chưa đếm thì chỉ chia đã dùng và còn trống. */
export function slices(b: DriveBreakdown | null, drive: { totalBytes: number; freeBytes: number }): Slice[] {
  const parts: [Slice["id"], number][] = b
    ? [
        ["apps", b.appsBytes],
        ["media", b.mediaBytes],
        ["windows", b.windowsBytes],
        ["other", b.otherBytes],
        ["temp", b.tempBytes],
        ["free", b.freeBytes],
      ]
    : [
        ["used", Math.max(0, drive.totalBytes - drive.freeBytes)],
        ["free", drive.freeBytes],
      ];
  const total = parts.reduce((sum, [, bytes]) => sum + bytes, 0) || 1;
  let at = 0;
  return parts.map(([id, bytes]) => {
    const from = at / total;
    at += bytes;
    return { id, bytes, from, to: at / total };
  });
}

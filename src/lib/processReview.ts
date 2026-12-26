import type { ProcessSecurityEntry } from "../types/api";

export type ProcessNote = "known" | "tampered" | "distrusted" | "impostor" | "loose" | "unknown";

/** Một câu giải thích cho mỗi tiến trình chưa ký tên; chữ ký hỏng nói trước, rồi mới tới nguồn gốc. */
export function processNote(p: ProcessSecurityEntry): ProcessNote {
  if (p.status === "HashMismatch") return "tampered";
  if (p.status === "NotTrusted") return "distrusted";
  if (p.isImpostor) return "impostor";
  if (!p.needsReview) return "known";
  return p.appName ? "loose" : "unknown";
}

export const openReviews = (list: ProcessSecurityEntry[]): number =>
  list.filter((p) => p.needsReview && !p.isTrusted).length;

import type { CleanCategory, QuickCleanReport } from "../types/api";

/** Làm rỗng Thùng rác không hoàn tác được, nên phải bấm chọn riêng chứ không theo nhóm hay tích sẵn. */
export const RECYCLE_BIN_ID = "recycle_bin";

export const groupIds = (cat: CleanCategory): string[] =>
  cat.items.map((i) => i.id).filter((id) => id !== RECYCLE_BIN_ID);

export function defaultSelection(report: QuickCleanReport): Set<string> {
  return new Set(
    report.categories
      .flatMap((c) => c.items)
      .filter((i) => i.recommended && i.sizeBytes > 0 && i.id !== RECYCLE_BIN_ID)
      .map((i) => i.id)
  );
}

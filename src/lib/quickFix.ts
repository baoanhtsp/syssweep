/** Cảnh báo xử lý được ngay tại Tổng quan, không cần mở trang khác. */
export type QuickFix = "temp" | "sids";

const FIX_OF: Record<string, QuickFix | undefined> = {
  "temp-heavy": "temp",
  "temp-moderate": "temp",
  "temp-orphaned-sids": "sids",
};

export const quickFixOf = (alertId: string): QuickFix | undefined =>
  Object.hasOwn(FIX_OF, alertId) ? FIX_OF[alertId] : undefined;

/** Dọn tệp trước: Windows ghi lại quyền cho từng tệp, ít tệp hơn thì gỡ quyền nhanh hơn. */
export function quickFixes(alerts: { id: string }[]): QuickFix[] {
  const found = new Set(alerts.map((a) => quickFixOf(a.id)));
  return (["temp", "sids"] as const).filter((fix) => found.has(fix));
}

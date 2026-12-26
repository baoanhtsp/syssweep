export interface MonthTotal {
  /** Ngày đầu tháng, giờ máy. */
  month: Date;
  bytes: number;
}

/** Dung lượng đã xóa hẳn của `count` tháng gần nhất, tháng cũ đứng trước. */
export function freedByMonth(
  entries: { timestamp: string; freedBytes: number }[],
  now: Date,
  count = 6
): MonthTotal[] {
  const months = Array.from({ length: count }, (_, i) => ({
    month: new Date(now.getFullYear(), now.getMonth() - (count - 1 - i), 1),
    bytes: 0,
  }));
  for (const e of entries) {
    const at = new Date(e.timestamp);
    const slot = months.find((m) => m.month.getFullYear() === at.getFullYear() && m.month.getMonth() === at.getMonth());
    if (slot) slot.bytes += e.freedBytes;
  }
  return months;
}

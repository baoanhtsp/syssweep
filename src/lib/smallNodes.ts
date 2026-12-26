/** Ít hơn chừng này mục thì cứ để nguyên, gom lại chỉ thêm một lần bấm. */
const MIN_FOLDED = 5;

/** Tách những mục chưa tới 1% thư mục đang xem. Cả thư mục toàn mục nhỏ thì không tách. */
export function splitSmall<T extends { percentOfParent: number }>(nodes: T[]): { main: T[]; small: T[] } {
  const small = nodes.filter((n) => n.percentOfParent < 1);
  if (small.length < MIN_FOLDED || small.length === nodes.length) return { main: nodes, small: [] };
  return { main: nodes.filter((n) => n.percentOfParent >= 1), small };
}

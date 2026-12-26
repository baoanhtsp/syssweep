/** Chọn hết `ids`; đã chọn hết rồi thì bỏ chọn. Mục ngoài `ids` giữ nguyên. */
export function toggleAll(selected: ReadonlySet<string>, ids: readonly string[]): Set<string> {
  const next = new Set(selected);
  const all = ids.every((id) => next.has(id));
  for (const id of ids) {
    if (all) next.delete(id);
    else next.add(id);
  }
  return next;
}

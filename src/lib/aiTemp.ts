import type { AiTempItem } from "../types/api";

export interface AiTempGroup {
  project: string | null;
  items: AiTempItem[];
  bytes: number;
}

/** Gom mục xóa được theo dự án, nhóm nặng nhất trước. */
export function groupByProject(items: AiTempItem[]): AiTempGroup[] {
  const groups = new Map<string | null, AiTempGroup>();
  for (const item of items) {
    const group = groups.get(item.project) ?? { project: item.project, items: [], bytes: 0 };
    group.items.push(item);
    group.bytes += item.sizeBytes;
    groups.set(item.project, group);
  }
  return [...groups.values()].sort((a, b) => b.bytes - a.bytes);
}

/** Chọn hết nhóm; đã chọn hết rồi thì bỏ chọn. */
export function toggleGroup(selected: ReadonlySet<string>, group: AiTempGroup): Set<string> {
  const next = new Set(selected);
  const all = group.items.every((i) => next.has(i.path));
  for (const { path } of group.items) {
    if (all) next.delete(path);
    else next.add(path);
  }
  return next;
}

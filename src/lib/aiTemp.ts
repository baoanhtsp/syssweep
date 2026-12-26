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

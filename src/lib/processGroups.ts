import type { LiveProcessItem } from "../types/api";

export interface ProcessGroup {
  key: string;
  cpuPercent: number;
  ramMb: number;
  items: LiveProcessItem[];
}

/**
 * Gom các tiến trình của cùng một tệp chương trình. Tiến trình giả danh Windows đứng riêng
 * để lời cảnh báo không bị giấu trong nhóm.
 */
export function groupProcesses(processes: LiveProcessItem[]): ProcessGroup[] {
  const groups = new Map<string, ProcessGroup>();
  for (const p of processes) {
    const key = p.isImpostor ? `pid:${p.pid}` : `${p.name}|${p.path}`.toLowerCase();
    const group = groups.get(key);
    if (group) {
      group.cpuPercent += p.cpuPercent;
      group.ramMb += p.ramMb;
      group.items.push(p);
    } else {
      groups.set(key, { key, cpuPercent: p.cpuPercent, ramMb: p.ramMb, items: [p] });
    }
  }
  const tenth = (n: number) => Math.round(n * 10);
  return [...groups.values()].sort((a, b) => tenth(b.cpuPercent) - tenth(a.cpuPercent) || b.ramMb - a.ramMb);
}

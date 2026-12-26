import type { GrowthNode, SnapshotInfo } from "../types/api";

export type GrowthFilter = "all" | "grew" | "shrank" | "new" | "gone";

export const delta = (n: Pick<GrowthNode, "before" | "after">): number => n.after - n.before;

const matches = (n: GrowthNode, filter: GrowthFilter): boolean =>
  filter === "all" ||
  (filter === "grew" && delta(n) > 0) ||
  (filter === "shrank" && delta(n) < 0) ||
  filter === n.status;

/** Giữ cả thư mục cha của mục khớp, để người xem biết nó nằm ở đâu. */
export function filterGrowth(nodes: GrowthNode[], filter: GrowthFilter): GrowthNode[] {
  if (filter === "all") return nodes;
  return nodes.flatMap((n) => {
    const children = filterGrowth(n.children, filter);
    return matches(n, filter) || children.length > 0 ? [{ ...n, children }] : [];
  });
}

export const sameRoot = (a: string, b: string): boolean =>
  a.replace(/[\\/]+$/, "").toLowerCase() === b.replace(/[\\/]+$/, "").toLowerCase();

export interface SnapshotPick {
  before: string;
  after: string;
}

/** Mặc định so bản mới nhất với bản liền trước cách ít nhất nửa ngày; không có thì lấy bản liền trước. */
export function defaultPick(newestFirst: SnapshotInfo[]): SnapshotPick | null {
  const [latest, ...older] = newestFirst;
  if (!latest || older.length === 0) return null;
  const at = new Date(latest.takenAt).getTime();
  const earlier = older.find((s) => at - new Date(s.takenAt).getTime() >= 12 * 3600_000) ?? older[0];
  return { before: earlier.id, after: latest.id };
}

const KEY = "syssweep.rememberScans";

export const remembersScans = (store: Pick<Storage, "getItem">): boolean => store.getItem(KEY) !== "0";
export const setRemembersScans = (store: Pick<Storage, "setItem">, on: boolean): void =>
  store.setItem(KEY, on ? "1" : "0");

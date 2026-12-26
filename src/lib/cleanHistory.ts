import type { CleanHistoryEntry, CleanHistorySource } from "../types/api";
import { knownSource } from "./cleanSources.ts";

/** Nhóm dùng để tô màu và chia thanh dung lượng: ít màu thì mới phân biệt được. */
export type CleanFamily = "ai" | "clean" | "files" | "windows";

const FAMILY: Record<CleanHistorySource, CleanFamily> = {
  quick_clean: "clean",
  dism: "windows",
  ai_temp: "ai",
  ai_store: "ai",
  ai_compress: "ai",
  ai_models: "ai",
  wsl_compact: "ai",
  disk_delete: "files",
  duplicates: "files",
  leftovers: "files",
};

export const familyOf = (source: string): CleanFamily => {
  const known = knownSource(source);
  return known ? FAMILY[known] : "files";
};

export type DayPart = "morning" | "afternoon" | "evening";

/** Các lượt cùng loại, liền nhau trong một buổi. Lượt mới đứng trước. */
export interface HistoryGroup {
  source: string;
  freedBytes: number;
  trashedBytes: number;
  files: number;
  entries: CleanHistoryEntry[];
}

export interface HistorySession {
  key: string;
  /** Nửa đêm của ngày đó, giờ máy; null khi giờ ghi trong nhật ký không đọc được. */
  day: Date | null;
  part: DayPart;
  freedBytes: number;
  groups: HistoryGroup[];
}

const partOf = (hour: number): DayPart => (hour < 12 ? "morning" : hour < 18 ? "afternoon" : "evening");

export function groupHistory(entries: CleanHistoryEntry[]): HistorySession[] {
  const sessions: HistorySession[] = [];
  for (const e of entries) {
    const at = new Date(e.timestamp);
    const readable = !Number.isNaN(at.getTime());
    const day = readable ? new Date(at.getFullYear(), at.getMonth(), at.getDate()) : null;
    const part = partOf(readable ? at.getHours() : 0);
    const key = `${day?.getTime() ?? "?"}-${part}`;
    let session = sessions.at(-1);
    if (session?.key !== key) {
      session = { key, day, part, freedBytes: 0, groups: [] };
      sessions.push(session);
    }
    session.freedBytes += e.freedBytes;
    const last = session.groups.at(-1);
    if (last?.source === e.source) {
      last.freedBytes += e.freedBytes;
      last.trashedBytes += e.trashedBytes;
      last.files += e.deletedFiles;
      last.entries.push(e);
    } else {
      session.groups.push({
        source: e.source,
        freedBytes: e.freedBytes,
        trashedBytes: e.trashedBytes,
        files: e.deletedFiles,
        entries: [e],
      });
    }
  }
  return sessions;
}

/** Thứ tự cố định: màu của hai nhóm cạnh nhau trên thanh luôn phân biệt được, kể cả với người mù màu. */
const FAMILIES: CleanFamily[] = ["ai", "clean", "files", "windows"];

/** Phần đã giải phóng của từng nhóm. Tệp còn trong Thùng rác chưa tính. */
export const freedByFamily = (entries: CleanHistoryEntry[]): { family: CleanFamily; bytes: number }[] =>
  FAMILIES.map((family) => ({
    family,
    bytes: entries.reduce((sum, e) => (familyOf(e.source) === family ? sum + e.freedBytes : sum), 0),
  })).filter((x) => x.bytes > 0);

/** Tóm tắt trong nhật ký hay mở đầu bằng tên chức năng ("Dọn rác nhanh: …"), tiêu đề hàng đã nói rồi. */
export const summaryBody = (summary: string): string => summary.replace(/^[^:\\/]{3,40}:\s+(?=\S)/, "");

/** Tên các thứ đã dọn, gọn trong một dòng: bỏ phần trong ngoặc và tên trùng. */
export function summaryNames(entries: CleanHistoryEntry[]): string[] {
  const names = entries.flatMap((e) =>
    summaryBody(e.summary)
      .split(", ")
      .map((name) => name.replace(/\s*\([^()]*\)\s*$/, "").trim())
  );
  return [...new Set(names.filter(Boolean))];
}

import type { BlackBoxEntry } from "../types/api";

/** Tệp trong một kho git khác thường là nháp của AI và lấy lại được bằng git, nên mặc định ẩn. */
export function visibleEntries(
  entries: BlackBoxEntry[],
  show: { onlyRestorable: boolean; withRepos: boolean }
): BlackBoxEntry[] {
  return entries.filter((e) => (show.withRepos || !e.inRepo) && (!show.onlyRestorable || e.restorable));
}

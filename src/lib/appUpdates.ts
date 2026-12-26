import type { AppUpdate } from "../types/api";

export type UpdateGroup = "normal" | "work" | "held";

/** Công cụ của dự án đứng riêng để "Chọn tất cả" phần mềm thường không kéo theo nó. */
export function groupUpdates(updates: readonly AppUpdate[]): Record<UpdateGroup, AppUpdate[]> {
  const groups: Record<UpdateGroup, AppUpdate[]> = { normal: [], work: [], held: [] };
  for (const u of updates) groups[u.workRelated ? "work" : u.heldBack ? "held" : "normal"].push(u);
  return groups;
}

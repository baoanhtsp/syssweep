import type { CheckState } from "../types/api";

export type StatusTone = "good" | "bad" | "neutral";

/** Không kiểm được thì không tô xanh cũng không tô đỏ. */
export function checkTone(state: CheckState): StatusTone {
  if (state === "on") return "good";
  return state === "off" ? "bad" : "neutral";
}

/** Defender tắt là bình thường khi phần mềm diệt virus khác đang giữ máy. */
export function shieldTone(ok: boolean, otherAntivirus: string[]): StatusTone {
  if (ok) return "good";
  return otherAntivirus.length > 0 ? "neutral" : "bad";
}

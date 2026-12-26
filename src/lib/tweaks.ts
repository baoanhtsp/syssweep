import type { TweakChange, TweakItem } from "../types/api";

export type PendingStep = Exclude<TweakItem["takes"], "now">;

const ORDER: PendingStep[] = ["explorer", "signOut", "restart"];

/** Bỏ dấu để gõ "quang cao" cũng tìm ra "Quảng cáo". */
const plain = (text: string): string =>
  text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase().replace(/\u0111/g, "d");

export const contains = (text: string, search: string): boolean => plain(text).includes(plain(search.trim()));

export const matches = (item: TweakItem, search: string): boolean => contains(`${item.name} ${item.note}`, search);

export const suggestedLeft = (items: TweakItem[]): TweakItem[] =>
  items.filter((item) => item.suggested && !item.on && !item.requiresAdmin);

/** Việc người dùng còn phải làm để thấy các mục vừa đổi, cộng với việc chưa làm từ trước. */
export function pendingSteps(
  items: Pick<TweakItem, "id" | "takes">[],
  changes: TweakChange[],
  before: PendingStep[]
): PendingStep[] {
  const steps = new Set<string>(before);
  for (const { id } of changes) {
    const takes = items.find((item) => item.id === id)?.takes;
    if (takes && takes !== "now") steps.add(takes);
  }
  return ORDER.filter((step) => steps.has(step));
}

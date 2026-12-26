/**
 * Câu mà từ nửa số mục trở lên cùng mang (và ít nhất hai mục): nói một lần ở đầu nhóm,
 * còn ở hàng chỉ hiện câu nào khác câu này.
 */
export function commonText(texts: (string | null | undefined)[]): string | null {
  const count = new Map<string, number>();
  for (const text of texts) if (text) count.set(text, (count.get(text) ?? 0) + 1);
  let best: string | null = null;
  for (const [text, n] of count) {
    if (n >= 2 && n * 2 >= texts.length && n > (best ? count.get(best)! : 0)) best = text;
  }
  return best;
}

import type { PrivacyTrace } from "../types/api";

/** Mục xóa được: có gì để xóa và trình duyệt đã đóng. */
export const canClear = (trace: PrivacyTrace): boolean => trace.count !== 0 && !trace.openApp;

export const traceName = (trace: PrivacyTrace): string =>
  trace.profile ? `${trace.name} (${trace.profile})` : trace.name;

/** Từng dòng cho hộp xác nhận: tên và điều mất. Trình duyệt mất cùng một thứ nên gộp thành một dòng. */
export function lossLines(traces: PrivacyTrace[]): string[] {
  const byLoss = new Map<string, string[]>();
  for (const trace of traces) byLoss.set(trace.loses, [...(byLoss.get(trace.loses) ?? []), traceName(trace)]);
  return [...byLoss].map(([loses, names]) => `${names.join(", ")}: ${loses}`);
}

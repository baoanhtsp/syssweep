import type { ExclusionKind, ExclusionRule, ExclusionsReport } from "../types/api";

export function groupRules(report: ExclusionsReport): Record<ExclusionKind, ExclusionRule[]> {
  const groups: Record<ExclusionKind, ExclusionRule[]> = { user: [], project: [], ai: [], system: [] };
  for (const rule of report.userRules) groups.user.push(rule);
  for (const rule of report.builtinRules) {
    // Quy tắc khóa sẵn không bao giờ rơi vào nhóm có nút gỡ
    groups[rule.kind && rule.kind !== "user" ? rule.kind : "system"].push(rule);
  }
  return groups;
}

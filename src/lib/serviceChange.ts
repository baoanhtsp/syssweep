export type ServiceMode = "Auto" | "Manual" | "Disabled";

/** Các điều cần nói trước khi đổi chế độ một dịch vụ, theo thứ tự quan trọng. */
export function serviceChangeWarnings(change: {
  mode: ServiceMode;
  isRunning: boolean;
  dependentCount: number;
  isAdmin: boolean;
}): Array<"disable" | "stopNow" | "dependents" | "admin"> {
  const stops = change.mode === "Disabled" && change.isRunning;
  const warnings: ReturnType<typeof serviceChangeWarnings> = [];
  if (!change.isAdmin) warnings.push("admin");
  if (change.mode === "Disabled") warnings.push("disable");
  if (stops) warnings.push("stopNow");
  if (stops && change.dependentCount > 0) warnings.push("dependents");
  return warnings;
}

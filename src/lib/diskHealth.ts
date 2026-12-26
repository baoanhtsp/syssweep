export type DiskHealthLevel = "healthy" | "warning" | "failing" | "unknown";

/** Windows trả về Healthy, Warning, Unhealthy hoặc Unknown. So đúng cả chữ: "unhealthy" cũng chứa "health". */
export function diskHealthLevel(status: string | null | undefined): DiskHealthLevel {
  switch ((status ?? "").trim().toLowerCase()) {
    case "healthy":
      return "healthy";
    case "warning":
      return "warning";
    case "unhealthy":
      return "failing";
    default:
      return "unknown";
  }
}

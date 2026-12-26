import type { OverviewAlert, SystemOverview } from "../types/api";

const SEVERITY_ORDER: Record<OverviewAlert["severity"], number> = { danger: 0, warn: 1, info: 2 };

export function healthScore(alerts: Pick<OverviewAlert, "points">[]): number {
  const lost = alerts.reduce((sum, a) => sum + a.points, 0);
  return Math.max(0, Math.min(100, 100 - lost));
}

/** Việc nguy hiểm nhất đứng đầu. */
export const sortAlerts = (alerts: OverviewAlert[]): OverviewAlert[] =>
  [...alerts].sort(
    (a, b) => SEVERITY_ORDER[a.severity] - SEVERITY_ORDER[b.severity] || b.points - a.points
  );

/** Chuyển cảnh báo giữa hai danh sách và tính lại điểm, khỏi phải đo lại cả máy. */
export function moveAlert(data: SystemOverview, id: string, ignored: boolean): SystemOverview {
  const from = ignored ? data.alerts : data.ignoredAlerts;
  const alert = from.find((a) => a.id === id);
  if (!alert) return data;
  const without = from.filter((a) => a.id !== id);
  const alerts = ignored ? without : [...data.alerts, alert];
  return {
    ...data,
    alerts,
    ignoredAlerts: ignored ? [...data.ignoredAlerts, alert] : without,
    healthScore: healthScore(alerts),
  };
}

import React from "react";
import { useI18n } from "../i18n";
import { linePaths } from "../lib/liveLoad";
import { MONITOR_STEP_MS, MONITOR_WINDOW_MS } from "../lib/monitor";
import { CARD, MUTED, STRONG } from "./ui";

export interface Series {
  label: string;
  color: string;
  /** Số hiện lúc này, đã kèm đơn vị. */
  value: string;
  points: { at: number; value: number }[];
}

/** Biểu đồ 60 giây, tối đa hai đường chung một trục. `top` là giá trị ở vạch trên cùng. */
export const MonitorChart: React.FC<{
  title: string;
  note?: string;
  series: Series[];
  top: number;
  topLabel: string;
  children?: React.ReactNode;
}> = ({ title, note, series, top, topLabel, children }) => {
  const { t } = useI18n();
  const now = series[0].points.at(-1)?.at ?? 0;
  return (
    <section className={`${CARD} p-4 min-w-0 flex flex-col`}>
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0">
          <h2 className={`text-sm font-semibold truncate ${STRONG}`} title={title}>
            {title}
          </h2>
          <p className={`text-xs truncate ${MUTED}`} title={note}>
            {note ?? " "}
          </p>
        </div>
        <dl className="shrink-0 text-right">
          {series.map((s) => (
            <div key={s.label} className="flex items-baseline justify-end gap-1.5 whitespace-nowrap">
              {series.length > 1 && (
                <dt className={`flex items-center gap-1 text-xs ${MUTED}`}>
                  <span className="w-2 h-2 rounded-full" style={{ backgroundColor: s.color }} />
                  {s.label}
                </dt>
              )}
              <dd className={`tabular-nums font-semibold ${series.length > 1 ? "text-sm" : "text-xl"} ${STRONG}`}>{s.value}</dd>
            </div>
          ))}
        </dl>
      </div>
      <div className="relative flex-1 min-h-20 mt-2">
        <svg viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true" className="absolute inset-0 w-full h-full">
          {[0, 50, 100].map((y) => (
            <line
              key={y}
              x1="0"
              x2="100"
              y1={y}
              y2={y}
              vectorEffect="non-scaling-stroke"
              className="stroke-slate-200 dark:stroke-zinc-800"
            />
          ))}
          {series.map((s, i) => {
            const points = s.points.map((p) => ({ at: p.at, percent: (p.value / top) * 100 }));
            const { line, area } = linePaths(points, now, MONITOR_WINDOW_MS, MONITOR_STEP_MS);
            return (
              <g key={s.label}>
                {i === 0 && <path d={area} fill={s.color} fillOpacity="0.12" />}
                <path d={line} fill="none" stroke={s.color} strokeWidth="2" strokeLinejoin="round" vectorEffect="non-scaling-stroke" />
              </g>
            );
          })}
        </svg>
      </div>
      <p className={`mt-1 flex justify-between gap-2 text-[11px] ${MUTED}`}>
        <span>{t("mon.start")}</span>
        <span className="truncate">{t("mon.top").replace("{v}", topLabel)}</span>
      </p>
      {children}
    </section>
  );
};

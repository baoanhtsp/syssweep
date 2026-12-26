import React from "react";
import { ArrowRight } from "lucide-react";
import { useI18n } from "../../i18n";
import { fmtBytes, fmtNumber } from "../../lib/api";
import { freedByMonth } from "../../lib/freedByMonth";
import { locale, pick } from "../../lib/lang";
import { useCountUp } from "../../lib/useCountUp";
import type { CleanHistoryReport } from "../../types/api";
import { LINK, MUTED, STRONG } from "../ui";

export const FreedByMonth: React.FC<{ history: CleanHistoryReport | null; onOpen: () => void }> = ({
  history,
  onOpen,
}) => {
  const { t } = useI18n();
  const total = useCountUp(history?.totalFreedBytesAllTime ?? 0);
  const months = freedByMonth(history?.entries ?? [], new Date());
  const top = Math.max(1, ...months.map((m) => m.bytes));
  const name = (month: Date, style: "short" | "long") =>
    style === "short"
      ? pick(`T${month.getMonth() + 1}`, month.toLocaleString("en-GB", { month: "short" }))
      : new Intl.DateTimeFormat(locale(), { month: "long", year: "numeric" }).format(month);

  return (
    <div className="min-w-0 flex flex-col">
      <p className={`text-sm ${MUTED}`}>{t("dash.allTimeFreed")}</p>
      <p className={`text-3xl font-bold tracking-tight tabular-nums ${STRONG}`}>{history ? fmtBytes(total) : "—"}</p>
      <div className="mt-3 flex items-end gap-2 h-20 border-b border-slate-200 dark:border-zinc-700">
        {months.map((m, i) => {
          const isLabelled = m.bytes > 0 && (m.bytes === top || i === months.length - 1);
          return (
            <div
              key={m.month.getTime()}
              title={`${name(m.month, "long")}: ${fmtBytes(m.bytes)}`}
              className="flex-1 h-full flex flex-col items-center justify-end min-w-0"
            >
              {isLabelled && (
                <span className={`text-[11px] font-semibold tabular-nums whitespace-nowrap ${STRONG}`}>{fmtBytes(m.bytes)}</span>
              )}
              {m.bytes > 0 && (
                <span
                  className="w-full max-w-6 rounded-t bg-emerald-600 dark:bg-emerald-500"
                  style={{ height: `${Math.max(4, (m.bytes / top) * 75)}%` }}
                />
              )}
            </div>
          );
        })}
      </div>
      <div className={`mt-1 flex gap-2 text-[11px] ${MUTED}`} aria-hidden="true">
        {months.map((m) => (
          <span key={m.month.getTime()} className="flex-1 text-center truncate">
            {name(m.month, "short")}
          </span>
        ))}
      </div>
      <div className="mt-2 flex items-center justify-between gap-3">
        <span className={`text-xs tabular-nums ${MUTED}`}>
          {history && `${fmtNumber(history.entries.length)} ${t("dash.allTimeRuns", history.entries.length)}`}
        </span>
        <button type="button" onClick={onOpen} className={LINK}>
          {t("dash.viewHistory")}
          <ArrowRight className="w-3.5 h-3.5" />
        </button>
      </div>
    </div>
  );
};

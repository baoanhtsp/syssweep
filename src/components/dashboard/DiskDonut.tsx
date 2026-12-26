import React, { useState } from "react";
import { HardDrive, Loader2, PieChart, RefreshCw } from "lucide-react";
import { useI18n } from "../../i18n";
import { fmtBytes, fmtDateTime, getDriveBreakdown } from "../../lib/api";
import { savedBreakdown, saveBreakdown, slices, type Slice } from "../../lib/driveBreakdown";
import { usePageData } from "../../lib/usePageData";
import { IconTile } from "../IconTile";
import { CARD, IconButton, LINK, MUTED, SECONDARY, STRONG, WARN } from "../ui";

const COLOR: Record<Slice["id"], string> = {
  apps: "var(--viz-1)",
  media: "var(--viz-2)",
  windows: "var(--viz-3)",
  other: "var(--viz-4)",
  temp: "var(--viz-5)",
  used: "var(--viz-1)",
  free: "var(--viz-free)",
};

const R = 46;
const LENGTH = 2 * Math.PI * R;
const GAP = 1.6;

const loadBreakdown = async () => {
  const result = await getDriveBreakdown();
  saveBreakdown(localStorage, result);
  return result;
};

export const DiskDonut: React.FC<{ totalBytes: number; freeBytes: number; onOpen: () => void }> = ({
  totalBytes,
  freeBytes,
  onOpen,
}) => {
  const { t } = useI18n();
  const [saved] = useState(() => savedBreakdown(localStorage));
  const count = usePageData("work.breakdown", loadBreakdown, false);
  const breakdown = count.data ?? saved;
  const parts = slices(breakdown, { totalBytes, freeBytes });
  const [active, setActive] = useState<Slice["id"] | null>(null);
  const shown = parts.find((p) => p.id === active) ?? parts.at(-1)!;

  return (
    <section className={`md:col-span-2 lg:col-span-1 ${CARD} p-4 flex flex-col min-w-0`}>
      <div className="flex items-center gap-3">
        <IconTile icon={HardDrive} tile="from-fuchsia-500 to-purple-500" />
        <div className="min-w-0 flex-1">
          <h2 className={`text-sm font-medium ${MUTED}`}>{t("dash.systemDrive")}</h2>
          <p className={`text-xs truncate ${count.error ? WARN : MUTED}`} title={count.error ?? undefined}>
            {count.loading
              ? t("dash.drive.counting")
              : count.error
              ? count.error
              : breakdown
              ? t("dash.drive.countedAt").replace("{time}", fmtDateTime(breakdown.measuredAt))
              : t("dash.drive.notCounted")}
          </p>
        </div>
        {breakdown && (
          <IconButton label={t("dash.drive.recount")} onClick={count.reload} disabled={count.loading}>
            <RefreshCw className={`w-4 h-4 ${count.loading ? "animate-spin" : ""}`} />
          </IconButton>
        )}
      </div>

      <div className="mt-3 flex-1 flex items-center gap-3">
        <div className="relative w-[7.5rem] h-[7.5rem] shrink-0">
          <svg viewBox="0 0 110 110" aria-hidden="true" className="w-full h-full -rotate-90">
            {parts.map((p) => {
              const length = Math.max(0.5, (p.to - p.from) * LENGTH - GAP);
              return (
                <circle
                  key={p.id}
                  cx="55"
                  cy="55"
                  r={R}
                  fill="none"
                  stroke={COLOR[p.id]}
                  strokeWidth={active === p.id ? 17 : 14}
                  strokeDasharray={`${length} ${LENGTH - length}`}
                  strokeDashoffset={-p.from * LENGTH}
                  className="transition-[stroke-width] duration-150"
                  onPointerEnter={() => setActive(p.id)}
                  onPointerLeave={() => setActive(null)}
                />
              );
            })}
          </svg>
          <div className="absolute inset-0 flex flex-col items-center justify-center pointer-events-none">
            <span className={`text-base font-bold tabular-nums leading-tight ${STRONG}`}>{fmtBytes(shown.bytes)}</span>
            <span className={`text-[11px] leading-tight text-center px-6 ${MUTED}`}>{t(`dash.drive.${shown.id}`)}</span>
          </div>
        </div>
        <ul className="min-w-0 flex-1 text-xs">
          {parts.map((p) => (
            <li
              key={p.id}
              onPointerEnter={() => setActive(p.id)}
              onPointerLeave={() => setActive(null)}
              className={`-mx-1.5 px-1.5 py-[3px] rounded-md flex items-center gap-2 ${
                active === p.id ? "bg-slate-100 dark:bg-zinc-800" : ""
              }`}
            >
              <span className="w-2.5 h-2.5 rounded-[3px] shrink-0" style={{ backgroundColor: COLOR[p.id] }} />
              <span className={`min-w-0 flex-1 truncate ${MUTED}`}>{t(`dash.drive.${p.id}`)}</span>
              <span className={`tabular-nums font-semibold ${STRONG}`}>{fmtBytes(p.bytes)}</span>
            </li>
          ))}
        </ul>
      </div>
      <div className="mt-2">
        {breakdown ? (
          <button type="button" onClick={onOpen} className={LINK}>
            {t("dash.drive.open")}
          </button>
        ) : (
          <button type="button" onClick={count.reload} disabled={count.loading} className={SECONDARY}>
            {count.loading ? <Loader2 className="w-4 h-4 animate-spin" /> : <PieChart className="w-4 h-4" />}
            {t("dash.drive.count")}
          </button>
        )}
      </div>
    </section>
  );
};

import React, { useState } from "react";
import { useI18n } from "../../i18n";
import { fmtBytes, fmtDate, spaceHistory } from "../../lib/api";
import { chartPoints, freeChange } from "../../lib/spaceChart";
import { usePageData } from "../../lib/usePageData";
import type { SpaceHistory } from "../../types/api";
import { MUTED, STRONG, Section, WARN } from "../ui";

const W = 300;
const H = 56;
const PAD = 5;

const DriveLine: React.FC<{ drive: SpaceHistory }> = ({ drive }) => {
  const { t } = useI18n();
  const [hover, setHover] = useState<number | null>(null);
  const points = chartPoints(drive).map((p) => ({ ...p, px: PAD + p.x * (W - 2 * PAD), py: PAD + p.y * (H - 2 * PAD) }));
  const last = points[points.length - 1];
  if (!last) return null;
  const shown = points[hover ?? points.length - 1] ?? last;
  const week = freeChange(drive, 7);

  const pickNearest = (e: React.PointerEvent<SVGSVGElement>) => {
    const box = e.currentTarget.getBoundingClientRect();
    const x = ((e.clientX - box.left) / box.width) * W;
    setHover(points.reduce((best, p, i) => (Math.abs(p.px - x) < Math.abs(points[best].px - x) ? i : best), 0));
  };

  return (
    <div className="px-4 py-3 flex flex-wrap items-center gap-x-6 gap-y-2">
      <div className="w-44 shrink-0">
        <p className={`text-sm font-semibold ${STRONG}`}>{t("disk.space.drive").replace("{drive}", drive.drive)}</p>
        <p className={`text-[13px] tabular-nums ${MUTED}`}>
          {t("disk.space.free").replace("{free}", fmtBytes(shown.freeBytes)).replace("{total}", fmtBytes(drive.totalBytes))}
        </p>
        <p className={`text-xs tabular-nums ${MUTED}`}>{fmtDate(shown.day)}</p>
      </div>
      {points.length < 2 ? (
        <p className={`flex-1 text-[13px] ${MUTED}`}>{t("disk.space.started")}</p>
      ) : (
        <svg
          viewBox={`0 0 ${W} ${H}`}
          preserveAspectRatio="none"
          role="img"
          aria-label={t("disk.space.label").replace("{drive}", drive.drive)}
          onPointerMove={pickNearest}
          onPointerLeave={() => setHover(null)}
          className="flex-1 min-w-48 h-16 text-violet-600 dark:text-violet-400"
        >
          <polyline
            points={points.map((p) => `${p.px},${p.py}`).join(" ")}
            fill="none"
            stroke="currentColor"
            strokeWidth={2}
            strokeLinejoin="round"
            strokeLinecap="round"
            vectorEffect="non-scaling-stroke"
          />
          {/* Khung bị kéo giãn theo chiều ngang nên chấm vẽ bằng nét tròn thay vì hình tròn */}
          <path
            d={`M${shown.px},${shown.py}h0`}
            stroke="currentColor"
            strokeWidth={8}
            strokeLinecap="round"
            vectorEffect="non-scaling-stroke"
          />
        </svg>
      )}
      <div className="w-44 shrink-0 text-right text-[13px]">
        {week !== null && (
          <p className={`tabular-nums ${MUTED}`}>
            {t(week < 0 ? "disk.space.weekLess" : "disk.space.weekMore").replace("{size}", fmtBytes(Math.abs(week)))}
          </p>
        )}
        {drive.fullInDays !== null && (
          <p className={`font-semibold ${WARN}`}>{t("disk.space.fullIn").replace("{n}", String(drive.fullInDays))}</p>
        )}
      </div>
    </div>
  );
};

/** Dung lượng trống của từng ổ, mỗi ngày mở SysSweep thêm một số đo. */
export const SpaceHistoryPanel: React.FC = () => {
  const { t } = useI18n();
  const { data } = usePageData("disk.space", spaceHistory);
  if (!data || data.length === 0) return null;
  return (
    <Section title={t("disk.space.title")} hint={t("disk.space.hint")}>
      {data.map((drive) => (
        <DriveLine key={drive.drive} drive={drive} />
      ))}
    </Section>
  );
};

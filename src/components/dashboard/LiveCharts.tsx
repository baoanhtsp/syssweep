import React, { useEffect, useRef, useState } from "react";
import { Cpu, MemoryStick, type LucideIcon } from "lucide-react";
import { useI18n } from "../../i18n";
import { fmtDecimal, getLiveLoad } from "../../lib/api";
import { addSample, linePaths, LIVE_STEP_MS, LIVE_WINDOW_MS, type LiveSample } from "../../lib/liveLoad";
import { IconTile } from "../IconTile";
import { CARD, MUTED, RAISE, STRONG } from "../ui";

/** Giữ khi đổi trang để quay lại vẫn thấy đoạn vừa đo. */
let kept: LiveSample[] = [];

/** Chỉ hỏi khi biểu đồ đang ở trước mắt: cửa sổ ẩn hoặc sang trang khác thì ngừng hẳn. */
function useLiveLoad(): LiveSample[] {
  const [samples, setSamples] = useState(kept);
  useEffect(() => {
    let timer = 0;
    let gone = false;
    const tick = async () => {
      if (!document.hidden) {
        const load = await getLiveLoad().catch(() => null);
        if (gone) return;
        if (load) setSamples((kept = addSample(kept, { ...load, at: Date.now() })));
      }
      timer = window.setTimeout(tick, LIVE_STEP_MS);
    };
    void tick();
    return () => {
      gone = true;
      window.clearTimeout(timer);
    };
  }, []);
  return samples;
}

const LiveChart: React.FC<{
  id: string;
  title: string;
  icon: LucideIcon;
  tile: string;
  color: string;
  points: { at: number; percent: number }[];
  value: string;
  note: string;
  onClick: () => void;
}> = ({ id, title, icon, tile, color, points, value, note, onClick }) => {
  const { t } = useI18n();
  const plot = useRef<HTMLDivElement>(null);
  const [hover, setHover] = useState<number | null>(null);
  const now = points.at(-1)?.at ?? 0;
  const { line, area } = linePaths(points, now);

  // Điểm đo gần con trỏ nhất
  const target = hover === null ? 0 : now - (1 - hover) * LIVE_WINDOW_MS;
  const near =
    hover === null
      ? undefined
      : points.reduce<(typeof points)[number] | undefined>(
          (best, p) => (!best || Math.abs(p.at - target) < Math.abs(best.at - target) ? p : best),
          undefined
        );
  const nearX = near ? 100 - ((now - near.at) / LIVE_WINDOW_MS) * 100 : 0;

  return (
    <button type="button" onClick={onClick} className={`${CARD} ${RAISE} p-4 flex flex-col text-left min-w-0`}>
      <span className="w-full flex items-center gap-3">
        <IconTile icon={icon} tile={tile} />
        <span className="min-w-0 flex-1">
          <span className={`block text-sm font-medium ${MUTED}`}>{title}</span>
          <span className={`block text-xs truncate ${MUTED}`}>{note}</span>
        </span>
        <span className={`text-3xl font-bold tabular-nums tracking-tight ${STRONG}`}>{value}</span>
      </span>
      <div
        ref={plot}
        className="relative w-full flex-1 min-h-28 mt-3"
        onPointerMove={(e) => {
          const box = plot.current!.getBoundingClientRect();
          setHover(Math.min(1, Math.max(0, (e.clientX - box.left) / box.width)));
        }}
        onPointerLeave={() => setHover(null)}
      >
        <svg viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true" className="absolute inset-0 w-full h-full">
          <defs>
            <linearGradient id={id} x1="0" y1="0" x2="0" y2="1">
              <stop offset="0" stopColor={color} stopOpacity="0.28" />
              <stop offset="1" stopColor={color} stopOpacity="0.02" />
            </linearGradient>
          </defs>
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
          <path d={area} fill={`url(#${id})`} />
          <path d={line} fill="none" stroke={color} strokeWidth="2" strokeLinejoin="round" vectorEffect="non-scaling-stroke" />
        </svg>
        {near && (
          <>
            <span className="absolute inset-y-0 w-px bg-slate-400 dark:bg-zinc-500" style={{ left: `${nearX}%` }} />
            <span
              className="absolute w-2.5 h-2.5 -ml-[5px] -mt-[5px] rounded-full ring-2 ring-white dark:ring-zinc-900"
              style={{ left: `${nearX}%`, top: `${100 - near.percent}%`, backgroundColor: color }}
            />
            <span
              className={`absolute -top-1 px-2 py-1 rounded-lg text-xs tabular-nums whitespace-nowrap bg-slate-900 text-white dark:bg-zinc-100 dark:text-zinc-900 ${
                nearX > 50 ? "-translate-x-full -ml-2" : "ml-2"
              }`}
              style={{ left: `${nearX}%` }}
            >
              {fmtDecimal(near.percent, 0)}% · {t("dash.live.ago").replace("{n}", String(Math.round((now - near.at) / 1000)))}
            </span>
          </>
        )}
      </div>
      <span className={`w-full mt-1.5 flex justify-between text-[11px] ${MUTED}`}>
        <span>{t("dash.live.start")}</span>
        <span>{t("dash.live.now")}</span>
      </span>
    </button>
  );
};

/** Hai ô nằm cạnh nhau trong lưới của trang; tách khỏi trang để mỗi nhịp đo chỉ vẽ lại chỗ này. */
export const LiveCharts: React.FC<{ cpuNote: string; onOpen: () => void }> = ({ cpuNote, onOpen }) => {
  const { t } = useI18n();
  const samples = useLiveLoad();
  const last = samples.at(-1);
  const ram = (s: LiveSample) => (s.ramTotalGb > 0 ? (s.ramUsedGb / s.ramTotalGb) * 100 : 0);
  return (
    <>
      <LiveChart
        id="live-cpu"
        title={t("dash.cpu")}
        icon={Cpu}
        tile="from-blue-500 to-sky-500"
        color="var(--viz-1)"
        points={samples.map((s) => ({ at: s.at, percent: s.cpuPercent }))}
        value={last ? `${Math.round(last.cpuPercent)}%` : "—"}
        note={cpuNote}
        onClick={onOpen}
      />
      <LiveChart
        id="live-ram"
        title={t("dash.ramUsage")}
        icon={MemoryStick}
        tile="from-violet-500 to-purple-500"
        color="var(--viz-7)"
        points={samples.map((s) => ({ at: s.at, percent: ram(s) }))}
        value={last ? `${Math.round(ram(last))}%` : "—"}
        note={
          last
            ? t("dash.live.ram")
                .replace("{used}", fmtDecimal(last.ramUsedGb, 1))
                .replace("{total}", fmtDecimal(last.ramTotalGb, 0))
            : " "
        }
        onClick={onOpen}
      />
    </>
  );
};

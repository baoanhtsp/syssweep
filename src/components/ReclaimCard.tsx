import React from "react";
import { ArrowRight, ChevronRight, Loader2, Search } from "lucide-react";
import { useI18n } from "../i18n";
import {
  fmtBytes,
  fmtNumber,
  fmtTime,
  isScanCancelled,
  scanAiModels,
  scanAiStore,
  scanAiTemp,
  scanAppLeftovers,
  scanQuickClean,
} from "../lib/api";
import { reclaim, type ReclaimPart } from "../lib/reclaim";
import { pageCache, recall, remember, usePageData } from "../lib/usePageData";
import type {
  AiModelsReport,
  AiStoreReport,
  AiTempReport,
  CleanHistoryReport,
  LeftoverScanResult,
  PageId,
  QuickCleanReport,
} from "../types/api";
import { CARD, LINES, LINK, MUTED, PRIMARY, SECONDARY, STRONG, WARN } from "./ui";

/** Chỉ xem bộ nhớ đệm của trang khác; lượt quét do nút "Quét tất cả" gọi. */
const never = () => Promise.reject(new Error());

type Source = "clean" | "aiStore" | "aiTemp" | "aiModels" | "leftovers";

/** Mỗi dòng lấy số từ lượt quét nào, bấm vào thì mở trang và thẻ nào. */
interface Line {
  part: ReclaimPart;
  source: Source;
  page: PageId;
  tab?: [key: string, id: string];
}

const SAFE: Line[] = [
  { part: "clean", source: "clean", page: "clean" },
  { part: "aiCache", source: "aiStore", page: "ai", tab: ["ai.tab", "store"] },
];

/** Không cộng vào số lớn: phải có người xem rồi mới quyết được. */
const MORE: Line[] = [
  { part: "compress", source: "aiStore", page: "ai", tab: ["ai.tab", "store"] },
  { part: "aiTemp", source: "aiTemp", page: "ai", tab: ["ai.tab", "store"] },
  { part: "leftovers", source: "leftovers", page: "apps", tab: ["apps.tab", "leftovers"] },
  { part: "models", source: "aiModels", page: "ai", tab: ["ai.tab", "models"] },
];

export const ReclaimCard: React.FC<{
  history: CleanHistoryReport | null;
  onNavigate: (page: PageId) => void;
}> = ({ history, onNavigate }) => {
  const { t } = useI18n();
  const minAge = recall("clean.minAge", 24);
  const sources = {
    clean: usePageData<QuickCleanReport>(`clean.${minAge}`, never, false),
    aiStore: usePageData<AiStoreReport>("aiStore", never, false),
    aiTemp: usePageData<AiTempReport>("aiTemp", never, false),
    aiModels: usePageData<AiModelsReport>("aiModels", never, false),
    leftovers: usePageData<LeftoverScanResult>("leftovers", never, false),
  };
  const all = Object.values(sources);
  // Chỉ quét lẻ một trang thì chưa đủ để nói tổng, nên thẻ này chờ đủ cả năm phần
  const complete = all.every((s) => s.data || s.error);
  const running = usePageData<void>("work.scanAll", never, false).loading;
  const finished = all.filter((s) => !s.loading).length;
  const measuredAt = Math.min(...all.filter((s) => s.data).map((s) => s.measuredAt));
  const { bytes, safeBytes } = reclaim({
    clean: sources.clean.data,
    aiStore: sources.aiStore.data,
    aiTemp: sources.aiTemp.data,
    aiModels: sources.aiModels.data,
    leftovers: sources.leftovers.data,
  });

  // Dùng đúng mốc tuổi đang chọn ở từng trang để số ở đây khớp với số ở trang đó
  const scanAll = () =>
    void pageCache.load("work.scanAll", async () => {
      await Promise.all([
        pageCache.load(`clean.${minAge}`, () => scanQuickClean(minAge)),
        pageCache.load("aiStore", () => scanAiStore(recall("ai.idleDays", 7))),
        pageCache.load("aiTemp", () => scanAiTemp(recall("disk.aiIdle", 24))),
        pageCache.load("aiModels", scanAiModels),
        pageCache.load("leftovers", scanAppLeftovers),
      ]);
    });

  const open = (line: Line) => {
    if (line.tab) remember(...line.tab);
    onNavigate(line.page);
  };

  const row = (line: Line) => {
    const source = sources[line.source];
    const size = bytes[line.part];
    return (
      <button
        key={line.part}
        type="button"
        onClick={() => open(line)}
        className="w-full px-5 py-2 flex items-center gap-4 text-left hover:bg-slate-50/80 dark:hover:bg-zinc-800/40 cursor-pointer"
      >
        <span className="min-w-0 flex-1">
          <span className={`block text-sm font-medium truncate ${STRONG}`}>{t(`dash.sum.${line.part}`)}</span>
          <span className={`block text-xs truncate ${source.error ? WARN : MUTED}`}>
            {!source.error
              ? t(`dash.sum.${line.part}.note`)
              : isScanCancelled(source.error)
              ? t("dash.sum.failed")
              : `${t("dash.sum.failed")}: ${source.error}`}
          </span>
        </span>
        <span className={`text-sm font-semibold tabular-nums ${size ? STRONG : MUTED}`}>
          {source.loading ? (
            <Loader2 className="w-4 h-4 animate-spin" />
          ) : size === null ? (
            "—"
          ) : (
            fmtBytes(size)
          )}
        </span>
        <ChevronRight className={`w-4 h-4 shrink-0 ${MUTED}`} />
      </button>
    );
  };

  return (
    <section className={`${CARD} flex flex-col`}>
      <div className="p-5 flex flex-wrap items-center justify-between gap-4">
        <div className="min-w-0 flex-1">
          {complete ? (
            <>
              <p className={`text-sm ${MUTED}`}>{t("dash.scanTotal")}</p>
              <p className="text-4xl font-bold tracking-tight tabular-nums text-slate-900 dark:text-zinc-50">
                {fmtBytes(safeBytes)}
              </p>
            </>
          ) : (
            <h2 className="text-xl font-bold text-slate-900 dark:text-zinc-50">{t("dash.scanTitle")}</h2>
          )}
          <p role="status" className={`mt-1 text-sm ${MUTED}`}>
            {running
              ? t("dash.scanRunning").replace("{n}", String(finished)).replace("{total}", String(all.length))
              : !complete
              ? t("dash.scanHint")
              : all.some((s) => s.stale && !s.error)
              ? t("dash.scanStale")
              : t("dash.scanDone").replace("{time}", fmtTime(measuredAt))}
          </p>
        </div>
        <button type="button" onClick={scanAll} disabled={running} className={complete ? SECONDARY : `${PRIMARY} py-2.5 px-5`}>
          {running ? <Loader2 className="w-4 h-4 animate-spin" /> : <Search className="w-4 h-4" />}
          {t(complete ? "dash.scanAgain" : "dash.scanAll")}
        </button>
      </div>

      <div className={`${LINES} border-t border-slate-100 dark:border-zinc-800`}>{SAFE.map(row)}</div>
      <h3 className={`px-5 pt-3 pb-1 text-xs font-semibold border-t border-slate-100 dark:border-zinc-800 ${MUTED}`}>
        {t("dash.sum.more")}
      </h3>
      <div className={LINES}>{MORE.map(row)}</div>

      <div className="mt-auto px-5 py-3 border-t border-slate-100 dark:border-zinc-800 flex flex-wrap items-center justify-between gap-3">
        <p className={`text-sm tabular-nums ${MUTED}`}>
          {t("dash.allTimeFreed")}:{" "}
          <strong className={STRONG}>{history ? fmtBytes(history.totalFreedBytesAllTime) : "—"}</strong>
          {history && ` · ${fmtNumber(history.entries.length)} ${t("dash.allTimeRuns", history.entries.length)}`}
        </p>
        <button type="button" onClick={() => onNavigate("exclusions")} className={LINK}>
          {t("dash.viewHistory")}
          <ArrowRight className="w-3.5 h-3.5" />
        </button>
      </div>
    </section>
  );
};

import React, { useMemo, useState } from "react";
import { AppWindow, Bot, Copy, FolderX, HardDrive, RefreshCw, Sparkles, Trash2, type LucideIcon } from "lucide-react";
import { useI18n } from "../i18n";
import { fmtBytes, fmtDate, fmtNumber, fmtTime } from "../lib/api";
import {
  familyOf,
  freedByFamily,
  groupHistory,
  summaryBody,
  summaryNames,
  type CleanFamily,
  type HistoryGroup,
  type HistorySession,
} from "../lib/cleanHistory";
import { knownSource } from "../lib/cleanSources";
import type { CacheEntry } from "../lib/pageCache";
import type { CleanHistoryEntry, CleanHistoryReport, CleanHistorySource } from "../types/api";
import { ErrorBanner } from "./ErrorBanner";
import { useShowMore } from "./ShowMore";
import { Busy, CARD, LINES, MUTED, Row, STRONG, StartHere, SubHead } from "./ui";

const COLOR: Record<CleanFamily, string> = {
  ai: "var(--viz-7)",
  clean: "var(--viz-3)",
  files: "var(--viz-2)",
  windows: "var(--viz-1)",
};

const ICON: Partial<Record<CleanHistorySource, LucideIcon>> = {
  quick_clean: Sparkles,
  dism: RefreshCw,
  disk_delete: HardDrive,
  duplicates: Copy,
  leftovers: FolderX,
  wsl_compact: AppWindow,
};

/** Bao nhiêu tên thì vừa một dòng, còn lại đếm số. */
const NAMES_SHOWN = 3;

const sourceIcon = (source: string): LucideIcon => {
  const known = knownSource(source);
  return (known && ICON[known]) ?? (familyOf(source) === "ai" ? Bot : Trash2);
};

export const CleanHistoryPanel: React.FC<{ data: CacheEntry<CleanHistoryReport> & { reload: () => void } }> = ({
  data,
}) => {
  const { t } = useI18n();
  const report = data.data;
  const sessions = useMemo(() => groupHistory(report?.entries ?? []), [report]);
  const families = useMemo(() => freedByFamily(report?.entries ?? []), [report]);
  const { shown, more } = useShowMore(sessions);

  if (!report) {
    return data.error ? (
      <ErrorBanner message={data.error} onRetry={data.reload} />
    ) : (
      <Busy label={t("common.loading")} />
    );
  }
  if (report.entries.length === 0) {
    return (
      <div className={CARD}>
        <StartHere title={t("excl.historyEmpty")} />
      </div>
    );
  }

  const trashed = report.entries.reduce((sum, e) => sum + e.trashedBytes, 0);
  const known = families.reduce((sum, f) => sum + f.bytes, 0);

  return (
    <div className="space-y-4">
      {data.error && <ErrorBanner message={data.error} onRetry={data.reload} />}
      <div className={`${CARD} px-5 py-4`}>
        <div className="flex flex-wrap items-end justify-between gap-x-6 gap-y-1">
          <div>
            <p className={`text-sm ${MUTED}`}>{t("excl.statTotalFreed")}</p>
            <p className={`text-3xl font-bold tracking-tight tabular-nums ${STRONG}`}>
              {fmtBytes(report.totalFreedBytesAllTime)}
            </p>
          </div>
          <p className={`text-sm tabular-nums ${MUTED}`}>
            {fmtNumber(report.entries.length)} {t("dash.allTimeRuns", report.entries.length)}
            {trashed > 0 && ` · ${t("hist.trashedTotal").replace("{size}", fmtBytes(trashed))}`}
          </p>
        </div>
        {known > 0 && (
          <>
            <div className="mt-3 flex gap-0.5 h-3 rounded overflow-hidden" aria-hidden="true">
              {families.map((f) => (
                <span
                  key={f.family}
                  title={`${t(`hist.family.${f.family}`)}: ${fmtBytes(f.bytes)}`}
                  className="min-w-1"
                  style={{ flexGrow: f.bytes / known, flexBasis: 0, background: COLOR[f.family] }}
                />
              ))}
            </div>
            <ul className={`mt-2.5 flex flex-wrap gap-x-6 gap-y-1 text-sm ${MUTED}`}>
              {families.map((f) => (
                <li key={f.family} className="inline-flex items-center gap-2 tabular-nums">
                  <span className="w-2.5 h-2.5 rounded-[3px]" style={{ background: COLOR[f.family] }} />
                  {t(`hist.family.${f.family}`)}
                  <span className={`font-semibold ${STRONG}`}>{fmtBytes(f.bytes)}</span>
                </li>
              ))}
            </ul>
          </>
        )}
      </div>

      <div className={`${CARD} ${LINES}`}>
        {shown.map((s, i) => (
          <Session key={`${s.key}-${i}`} session={s} />
        ))}
        {more}
      </div>
    </div>
  );
};

const Session: React.FC<{ session: HistorySession }> = ({ session }) => {
  const { t } = useI18n();
  const { day } = session;
  const today = new Date();
  // Trừ theo ngày trên lịch: ngày đổi giờ mùa hè không đủ 24 giờ
  const ago = (days: number) =>
    day?.getTime() === new Date(today.getFullYear(), today.getMonth(), today.getDate() - days).getTime();
  const pad = (n: number) => String(n).padStart(2, "0");
  const name = !day
    ? "—"
    : ago(0)
    ? t("hist.today")
    : ago(1)
    ? t("hist.yesterday")
    : fmtDate(`${day.getFullYear()}-${pad(day.getMonth() + 1)}-${pad(day.getDate())}`);
  return (
    <div className={LINES}>
      <SubHead
        title={day ? `${name}, ${t(`hist.part.${session.part}`)}` : name}
        value={session.freedBytes > 0 && fmtBytes(session.freedBytes)}
      />
      {session.groups.map((g) => (
        <Group key={g.entries[0].id} group={g} />
      ))}
    </div>
  );
};

const timeOf = (e: CleanHistoryEntry) => {
  const at = Date.parse(e.timestamp);
  return Number.isNaN(at) ? "—" : fmtTime(at);
};

const Group: React.FC<{ group: HistoryGroup }> = ({ group }) => {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const { entries, source } = group;
  const known = knownSource(source);
  const Icon = sourceIcon(source);
  const names = summaryNames(entries);
  const files = group.files > 0 && `${fmtNumber(group.files)} ${t("common.files", group.files)}`;
  const list = () =>
    names.slice(0, NAMES_SHOWN).join(", ") +
    (names.length > NAMES_SHOWN ? ` ${t("hist.moreNames").replace("{n}", fmtNumber(names.length - NAMES_SHOWN))}` : "");
  // Tệp trùng chỉ ghi số tệp, đã hiện riêng; tên tệp tạm của AI là mã ngẫu nhiên nên chỉ đếm
  const what =
    source === "duplicates"
      ? ""
      : source === "ai_temp"
      ? t("hist.items", names.length).replace("{n}", fmtNumber(names.length))
      : list();
  const onlyTrash = group.freedBytes === 0 && group.trashedBytes > 0;
  const tags = [
    entries.length > 1 && t("hist.runs").replace("{n}", fmtNumber(entries.length)),
    onlyTrash
      ? t("hist.inTrash")
      : group.trashedBytes > 0 && t("hist.plusTrash").replace("{size}", fmtBytes(group.trashedBytes)),
  ].filter(Boolean);
  const times = [...new Set([timeOf(entries.at(-1)!), timeOf(entries[0])])];

  return (
    <div>
      <Row
        icon={
          <span
            aria-hidden="true"
            className="w-9 h-9 rounded-xl shrink-0 grid place-items-center text-white"
            style={{ background: COLOR[familyOf(source)] }}
          >
            <Icon className="w-4.5 h-4.5" />
          </span>
        }
        title={known ? t(`excl.src.${known}`) : source}
        tag={tags.join(" · ")}
        detail={[what, files].filter(Boolean).join(" · ")}
        value={
          <span className={onlyTrash ? `font-medium ${MUTED}` : ""}>
            {fmtBytes(onlyTrash ? group.trashedBytes : group.freedBytes)}
          </span>
        }
        date={times.join(" – ")}
        expanded={open}
        onExpand={() => setOpen(!open)}
      />
      {open && (
        <ul className={`pb-3 pl-16 pr-12 space-y-2 text-xs ${MUTED}`}>
          {entries.map((e) => (
            <li key={e.id} className="flex items-baseline justify-between gap-6">
              <span className="min-w-0 break-words">
                <span className={`font-medium tabular-nums ${STRONG}`}>{timeOf(e)}</span> · {summaryBody(e.summary)}
              </span>
              <span className="shrink-0 tabular-nums">
                {[
                  e.deletedFiles > 0 && `${fmtNumber(e.deletedFiles)} ${t("common.files", e.deletedFiles)}`,
                  e.freedBytes > 0 && `${t("hist.freed")} ${fmtBytes(e.freedBytes)}`,
                  e.trashedBytes > 0 && `${t("hist.toTrash")} ${fmtBytes(e.trashedBytes)}`,
                ]
                  .filter(Boolean)
                  .join(" · ")}
              </span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
};

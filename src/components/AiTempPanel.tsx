import React, { useMemo, useState } from "react";
import { Search, Trash2 } from "lucide-react";
import { useI18n } from "../i18n";
import { groupByProject, toggleGroup } from "../lib/aiTemp";
import {
  deleteAiTemp,
  extractErrorMessage,
  fmtBytes,
  fmtDateTime,
  fmtNumber,
  isScanCancelled,
  scanAiTemp,
} from "../lib/api";
import { pageCache, usePageData, useRemembered } from "../lib/usePageData";
import type { AiTempItem, AiTempReport } from "../types/api";
import type { PanelProps } from "./ai/parts";
import { ErrorBanner } from "./ErrorBanner";
import { ScanProgress } from "./ScanProgress";
import { CARD, CHECKBOX, DANGER, Empty, FIELD, LINES, MUTED, Row, SECONDARY, Section } from "./ui";

const IDLE_OPTIONS = [12, 24, 72, 168] as const;

export const AiTempPanel: React.FC<PanelProps> = ({ onConfirm, onToast, onDeleted, onOpen }) => {
  const { t } = useI18n();
  const [idleHours, setIdleHours] = useRemembered<number>("disk.aiIdle", 24);
  const entry = usePageData<AiTempReport>("aiTemp", () => scanAiTemp(idleHours), false);
  // Hủy hoặc quét lỗi thì vẫn hiện kết quả trước; tệp trên máy đã đổi thì phải quét lại
  const outdated = entry.stale && !entry.error;
  const report = outdated ? null : entry.data;
  const [selected, setSelected] = useState<Set<string>>(new Set());

  const groups = useMemo(
    () => groupByProject((report?.items ?? []).filter((i) => !i.lockedReason)),
    [report]
  );
  const locked = useMemo(() => (report?.items ?? []).filter((i) => i.lockedReason), [report]);
  const chosen = groups.flatMap((g) => g.items).filter((i) => selected.has(i.path));
  const chosenBytes = chosen.reduce((sum, i) => sum + i.sizeBytes, 0);

  const scan = (hours: number) => {
    setSelected(new Set());
    void pageCache.load("aiTemp", () => scanAiTemp(hours));
  };

  const changeIdle = (hours: number) => {
    setIdleHours(hours);
    if (report || entry.loading) scan(hours);
  };

  const confirmDelete = () => {
    const paths = chosen.map((i) => i.path);
    onConfirm({
      title: t("ai.confirmTitle"),
      description: t("ai.confirmPerm"),
      items: paths,
      warningNote: t("ai.confirmNote"),
      confirmLabel: `${t("common.delete")} (${fmtBytes(chosenBytes)})`,
      tone: "danger",
      onConfirm: async () => {
        try {
          onDeleted(await deleteAiTemp(paths, idleHours));
          scan(idleHours);
        } catch (err) {
          onToast("error", t("common.delete"), extractErrorMessage(err));
        }
      },
    });
  };

  const relative = (path: string) => {
    const root = report?.rootPaths.find((r) => path.startsWith(`${r}\\`));
    return root ? path.slice(root.length + 1) : path;
  };

  const row = (item: AiTempItem) => (
    <Row
      key={item.path}
      title={item.name}
      tag={item.lockedReason ? item.project : undefined}
      warn={item.lockedReason ? undefined : item.note}
      detail={item.lockedReason ?? relative(item.path)}
      detailTitle={item.path}
      locked={!!item.lockedReason}
      checked={selected.has(item.path)}
      onToggle={
        item.lockedReason
          ? undefined
          : () => {
              const next = new Set(selected);
              if (!next.delete(item.path)) next.add(item.path);
              setSelected(next);
            }
      }
      value={fmtBytes(item.sizeBytes)}
      date={<span title={t("ai.lastUsed")}>{fmtDateTime(item.lastUsed)}</span>}
      onOpen={() => onOpen(item.path)}
    />
  );

  return (
    <div className="space-y-4">
      <Section
        title={t("disk.tabAi")}
        hint={t("ai.intro")}
        actions={
          <>
            <select
              aria-label={t("ai.idle")}
              title={t("ai.idle")}
              value={idleHours}
              onChange={(e) => changeIdle(Number(e.target.value))}
              className={`${FIELD} cursor-pointer`}
            >
              {IDLE_OPTIONS.map((h) => (
                <option key={h} value={h}>
                  {t("ai.idle")} {t(`ai.idle${h}`)}
                </option>
              ))}
            </select>
            <button type="button" disabled={entry.loading} onClick={() => scan(idleHours)} className={SECONDARY}>
              <Search className="w-4 h-4" />
              {t(report ? "common.rescan" : "ai.scan")}
            </button>
            {chosen.length > 0 && !entry.loading && (
              <button type="button" onClick={confirmDelete} className={DANGER}>
                <Trash2 className="w-4 h-4" />
                {t("common.delete")} {fmtNumber(chosen.length)} ({fmtBytes(chosenBytes)})
              </button>
            )}
          </>
        }
      >
        {entry.loading ? (
          <ScanProgress kind="aiTemp" path="%LOCALAPPDATA%\Temp\claude" />
        ) : outdated && entry.data ? (
          <Empty>{t("disk.deletedStale")}</Empty>
        ) : report?.items.length === 0 ? (
          <Empty>{t("ai.empty")}</Empty>
        ) : report ? (
          <p className="px-4 py-2.5 text-sm">
            <strong className="font-semibold">
              {t("ai.summary")
                .replace("{free}", fmtBytes(report.deletableBytes))
                .replace("{total}", fmtBytes(report.totalBytes))}
            </strong>{" "}
            <span className={MUTED}>
              {groups.length === 0 && `${t("ai.noFree")} `}
              {t("ai.other").replace("{n}", fmtBytes(report.otherBytes))}
            </span>
          </p>
        ) : null}
      </Section>

      {entry.error && !isScanCancelled(entry.error) && (
        <ErrorBanner message={entry.error} onRetry={() => scan(idleHours)} />
      )}

      {report && !entry.loading && (
        <>
          {groups.map((group) => {
            const name = group.project ?? t("ai.unknownProject");
            const picked = group.items.filter((i) => selected.has(i.path)).length;
            return (
              <Section
                key={name}
                title={name}
                lead={
                  <input
                    type="checkbox"
                    aria-label={t("ai.selectGroup").replace("{name}", name)}
                    checked={picked === group.items.length}
                    ref={(el) => {
                      if (el) el.indeterminate = picked > 0 && picked < group.items.length;
                    }}
                    onChange={() => setSelected(toggleGroup(selected, group))}
                    className={CHECKBOX}
                  />
                }
                actions={<span className="text-sm font-semibold tabular-nums">{fmtBytes(group.bytes)}</span>}
              >
                {group.items.map(row)}
              </Section>
            );
          })}
          {locked.length > 0 && (
            <details className={CARD} open={groups.length === 0}>
              <summary className={`px-4 py-3 text-sm font-semibold cursor-pointer ${MUTED}`}>
                {t("ai.locked")} ({fmtNumber(locked.length)} · {fmtBytes(locked.reduce((sum, i) => sum + i.sizeBytes, 0))})
              </summary>
              <div className={`${LINES} border-t border-slate-100 dark:border-zinc-800`}>{locked.map(row)}</div>
            </details>
          )}
        </>
      )}
    </div>
  );
};

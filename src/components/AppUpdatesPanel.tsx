import React, { useMemo, useState, useSyncExternalStore } from "react";
import { CheckCircle2, Download, Loader2 } from "lucide-react";
import { useI18n } from "../i18n";
import { extractErrorMessage, fmtNumber, updateApp } from "../lib/api";
import { groupUpdates, type UpdateGroup } from "../lib/appUpdates";
import { JobQueue } from "../lib/jobQueue";
import { pageCache } from "../lib/usePageData";
import type { AppUpdate, AppUpdateReport, ConfirmOptions, ToastKind } from "../types/api";
import { AppIcon } from "./AppIcon";
import { Empty, LINK, MUTED, PRIMARY, Row, SECONDARY, SearchBox, Section, SelectAll, SubHead, WARN } from "./ui";

export const updateQueue = new JobQueue(extractErrorMessage);

interface Props {
  report: AppUpdateReport;
  onConfirm: (opts: ConfirmOptions) => void;
  onToast: (kind: ToastKind, title: string, detail?: string) => void;
}

export const AppUpdatesPanel: React.FC<Props> = ({ report, onConfirm, onToast }) => {
  const { t } = useI18n();
  const queue = useSyncExternalStore(updateQueue.subscribe, updateQueue.get);
  const [search, setSearch] = useState("");
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const busy = queue.running !== null;

  const open = (u: AppUpdate) => !queue.results[u.id]?.ok;
  const selected = report.updates.filter((u) => picked.has(u.id) && open(u));

  const groups = useMemo(() => {
    const q = search.trim().toLowerCase();
    return groupUpdates(report.updates.filter((u) => !q || `${u.name}\n${u.id}`.toLowerCase().includes(q)));
  }, [report, search]);
  const found = groups.normal.length + groups.work.length + groups.held.length;

  const toggle = (id: string) => {
    const next = new Set(picked);
    if (!next.delete(id)) next.add(id);
    setPicked(next);
  };

  const run = async (ids: string[]) => {
    const summary = await updateQueue.start(ids, async (id) => ({ ok: true, message: await updateApp(id) }));
    if (!summary) return;
    pageCache.markStale("win32");
    const { ok, failed, left } = summary;
    onToast(
      failed > 0 ? "warning" : ok > 0 ? "success" : "info",
      t(failed > 0 ? "upd.doneMixed" : "upd.doneOk", ok).replace("{n}", fmtNumber(ok)).replace("{failed}", fmtNumber(failed)),
      [failed > 0 && t("upd.doneFailed"), left > 0 && t("upd.doneLeft").replace("{n}", fmtNumber(left))]
        .filter(Boolean)
        .join(" ")
    );
  };

  const askToUpdate = () => {
    const ids = selected.map((u) => u.id);
    onConfirm({
      title: t("upd.confirmTitle", ids.length).replace("{n}", fmtNumber(ids.length)),
      description: t("upd.confirmDesc"),
      items: selected.map((u) => `${u.name}: ${u.installedVersion} → ${u.availableVersion}`),
      warningNote: t("upd.confirmNote"),
      workRelated: selected.some((u) => u.workRelated),
      workNote: t("upd.confirmWork"),
      confirmLabel: t("upd.confirmBtn"),
      tone: "warning",
      onConfirm: () => {
        setPicked(new Set());
        void run(ids);
      },
    });
  };

  const status = (u: AppUpdate) => {
    if (queue.running === u.id)
      return (
        <span role="status" className={`flex items-center gap-1.5 text-xs shrink-0 ${MUTED}`}>
          <Loader2 className="w-4 h-4 animate-spin text-sky-500" />
          {t("upd.running")}
        </span>
      );
    if (queue.waiting.includes(u.id)) return <span className={`text-xs shrink-0 ${MUTED}`}>{t("upd.waiting")}</span>;
    if (queue.results[u.id]?.ok)
      return (
        <span className="flex items-center gap-1.5 text-xs shrink-0 text-emerald-700 dark:text-emerald-400">
          <CheckCircle2 className="w-4 h-4" />
          {t("upd.updated")}
        </span>
      );
    return null;
  };

  const group = (key: UpdateGroup, note?: React.ReactNode) => {
    const list = groups[key];
    if (list.length === 0) return null;
    const title = t(`upd.${key}`);
    return (
      <React.Fragment key={key}>
        <SubHead
          title={`${title} (${fmtNumber(list.length)})`}
          note={note}
          lead={
            <SelectAll
              ids={busy ? [] : list.filter(open).map((u) => u.id)}
              selected={picked}
              onChange={setPicked}
              label={`${t("common.selectAll")}: ${title}`}
              text={t("common.selectAll")}
            />
          }
        />
        {list.map((u) => {
          const result = queue.results[u.id];
          return (
            <Row
              key={u.id}
              icon={<AppIcon name={u.name} source={u.iconSource} />}
              title={u.name}
              titleHint={u.name}
              tag={`${u.installedVersion} → ${u.availableVersion}`}
              warn={result && !result.ok ? result.message : undefined}
              detail={
                // Câu "Đã cập nhật" đứng ở cuối hàng rồi, chỉ hiện khi có thêm lời dặn
                !result || result.message === `${t("upd.updated")}.` ? u.id : result.ok ? result.message : undefined
              }
              detailTitle={u.id}
              wrap={!!result}
              checked={picked.has(u.id) && open(u)}
              frozen={busy ? t("upd.locked") : open(u) ? undefined : t("upd.updated")}
              onToggle={() => toggle(u.id)}
              trailing={status(u)}
            />
          );
        })}
      </React.Fragment>
    );
  };

  if (!report.available) {
    return (
      <Section title={t("upd.tab")}>
        <Empty>{t("upd.noWinget")}</Empty>
      </Section>
    );
  }

  return (
    <Section
      title={t("upd.tab")}
      hint={t("upd.hint")}
      actions={
        <>
          {busy ? (
            <>
              <span role="status" className={`text-sm tabular-nums ${MUTED}`}>
                {t("upd.progress").replace("{n}", fmtNumber(queue.finished + 1)).replace("{total}", fmtNumber(queue.total))}
              </span>
              {queue.waiting.length > 0 && (
                <button
                  type="button"
                  disabled={queue.stopping}
                  onClick={() => updateQueue.stopAfterCurrent()}
                  className={SECONDARY}
                >
                  {t(queue.stopping ? "upd.stopping" : "upd.stop")}
                </button>
              )}
            </>
          ) : (
            selected.length > 0 && (
              <>
                <button type="button" onClick={() => setPicked(new Set())} className={`${LINK} mr-2`}>
                  {t("apps.uwpClearSelection")}
                </button>
                <button type="button" onClick={askToUpdate} className={PRIMARY}>
                  <Download className="w-4 h-4" />
                  {t("upd.run").replace("{n}", fmtNumber(selected.length))}
                </button>
              </>
            )
          )}
          {report.updates.length > 0 && (
            <SearchBox value={search} onChange={setSearch} placeholder={t("common.search")} />
          )}
        </>
      }
    >
      {found === 0 ? (
        <Empty>{t(report.updates.length > 0 ? "common.noData" : "upd.none")}</Empty>
      ) : (
        [
          group("normal"),
          group("work", <span className={WARN}>{t("upd.workNote")}</span>),
          group("held", t("upd.heldNote")),
        ]
      )}
    </Section>
  );
};

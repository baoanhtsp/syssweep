import React from "react";
import { AppIcon } from "../AppIcon";
import { aiToolIcon } from "../../lib/appIcons";
import { Archive, Trash2, Undo2 } from "lucide-react";
import { useI18n } from "../../i18n";
import {
  compressAiConversations,
  deleteAiStoreItems,
  expandAiConversations,
  extractErrorMessage,
  fmtBytes,
  fmtDateTime,
  fmtNumber,
  isScanCancelled,
  scanAiStore,
} from "../../lib/api";
import { pageCache, usePageData, useRemembered } from "../../lib/usePageData";
import type { AiStoreItem, CompressResult } from "../../types/api";
import { AiTempPanel } from "../AiTempPanel";
import { ErrorBanner } from "../ErrorBanner";
import { ScanProgress } from "../ScanProgress";
import { CARD, DANGER, Empty, Fold, PRIMARY, Row, SECONDARY, Section, SelectAll, SubHead } from "../ui";
import { useSelection, type PanelProps } from "./parts";

const IDLE_DAYS = [3, 7, 30, 90] as const;

export const AiStorePanel: React.FC<PanelProps> = (props) => {
  const { onConfirm, onToast, onDeleted, onOpen } = props;
  const { t } = useI18n();
  const [days, setDays] = useRemembered<number>("ai.idleDays", 7);
  const store = usePageData("aiStore", () => scanAiStore(days));
  // Nén chạy nhiều phút: giữ trong bộ nhớ đệm để đổi trang rồi quay lại vẫn thấy đang chạy
  const work = usePageData<CompressResult>("work.aiCompress", () => Promise.reject(new Error()), false);
  const items = store.data?.items ?? [];
  const { selected, setSelected, toggle, chosen } = useSelection(items);
  const free = items.filter((i) => !i.lockedReason);

  const groups = store.data?.conversations ?? [];
  const ready = groups.filter((g) => g.compressibleFiles > 0);
  const readyBytes = ready.reduce((sum, g) => sum + g.compressibleBytes, 0);
  const compressed = groups.filter((g) => g.compressedFiles > 0);

  const rewrite = async (title: string, run: () => Promise<CompressResult>) => {
    await pageCache.load("work.aiCompress", run);
    const { data, error } = pageCache.get<CompressResult>("work.aiCompress");
    if (error) return onToast("error", title, error);
    if (!data) return;
    const detail = t("aid.rewritten", data.files)
      .replace("{n}", fmtNumber(data.files))
      .replace("{before}", fmtBytes(data.beforeBytes))
      .replace("{after}", fmtBytes(data.afterBytes));
    const skipped = data.skipped > 0 ? ` ${t("aid.skipped").replace("{n}", fmtNumber(data.skipped))}` : "";
    onToast(data.cancelled ? "warning" : "success", data.cancelled ? t("aid.stopped") : title, detail + skipped);
    void pageCache.load("aiStore", () => scanAiStore(days));
  };

  const compress = () =>
    onConfirm({
      title: t("aid.compressTitle"),
      description: t("aid.compressDesc").replace("{size}", fmtBytes(readyBytes)),
      warningNote: t("aid.compressNote"),
      confirmLabel: t("aid.compress"),
      tone: "primary",
      onConfirm: () =>
        void rewrite(t("aid.compressDone"), () => compressAiConversations(ready.map((g) => g.id), days)),
    });

  const expand = (id: string, tool: string) =>
    onConfirm({
      title: t("aid.expandTitle").replace("{tool}", tool),
      description: t("aid.expandDesc"),
      confirmLabel: t("aid.expand"),
      tone: "warning",
      onConfirm: () => void rewrite(t("aid.expandDone"), () => expandAiConversations([id])),
    });

  const remove = () =>
    onConfirm({
      title: t("aid.itemsTitle"),
      description: t("ai.confirmPerm"),
      items: chosen.map((i) => i.path),
      warningNote: t("aid.itemsNote"),
      confirmLabel: `${t("common.delete")} (${fmtBytes(chosen.reduce((s, i) => s + i.sizeBytes, 0))})`,
      tone: "danger",
      onConfirm: async () => {
        try {
          onDeleted(await deleteAiStoreItems(chosen.map((i) => i.path)));
          store.reload();
        } catch (err) {
          onToast("error", t("common.delete"), extractErrorMessage(err));
        }
      },
    });

  const locked = items.filter((i) => i.lockedReason !== null);
  const itemRow = (i: AiStoreItem) => (
    <Row
      key={i.path}
      icon={<AppIcon name={i.tool} source={aiToolIcon(i.tool)} />}
      title={i.name}
      detail={i.lockedReason ?? t(`aid.kind.${i.kind}`)}
      detailTitle={i.path}
      locked={i.lockedReason !== null}
      checked={selected.has(i.path)}
      onToggle={i.lockedReason ? undefined : () => toggle(i.path)}
      value={fmtBytes(i.sizeBytes)}
      date={fmtDateTime(i.lastUsed)}
      onOpen={() => onOpen(i.path)}
    />
  );

  if (work.loading) {
    return (
      <div className={CARD}>
        <ScanProgress kind="aiCompress" path={t("aid.compressing")} />
      </div>
    );
  }

  return (
    <div className="space-y-4">
      {store.error && !isScanCancelled(store.error) && <ErrorBanner message={store.error} onRetry={store.reload} />}
      {store.loading && !store.data ? (
        <div className={CARD}>
          <ScanProgress kind="aiStore" path="~\.claude, ~\.codex, ~\.gemini" />
        </div>
      ) : store.data ? (
        <>
          <Section
            title={t("aid.chatTitle")}
            hint={t("aid.chatHint")}
            actions={
              <>
                <select
                  aria-label={t("ai.idle")}
                  value={days}
                  onChange={(e) => {
                    const next = Number(e.target.value);
                    setDays(next);
                    void pageCache.load("aiStore", () => scanAiStore(next));
                  }}
                  className="px-2.5 py-2 rounded-xl text-sm bg-white dark:bg-zinc-900 border border-slate-200 dark:border-zinc-700 cursor-pointer"
                >
                  {IDLE_DAYS.map((d) => (
                    <option key={d} value={d}>
                      {t("aid.idleDays").replace("{n}", String(d))}
                    </option>
                  ))}
                </select>
                <button type="button" className={PRIMARY} disabled={readyBytes === 0 || store.loading} onClick={compress}>
                  <Archive className="w-4 h-4" />
                  {t("aid.compress")}
                </button>
              </>
            }
          >
            {groups.length === 0 && <Empty>{t("aid.chatEmpty")}</Empty>}
            {groups.map((g) => (
              <Row
                key={g.id}
                icon={<AppIcon name={g.tool} source={aiToolIcon(g.tool)} />}
                title={g.tool}
                tag={`${fmtNumber(g.fileCount)} ${t("common.files", g.fileCount)}`}
                detail={
                  g.compressibleFiles > 0
                    ? t("aid.canCompress").replace("{size}", fmtBytes(g.compressibleBytes))
                    : t("aid.nothingToCompress")
                }
                detailTitle={g.path}
                value={fmtBytes(g.diskBytes)}
                date={g.diskBytes < g.totalBytes ? t("aid.realSize").replace("{size}", fmtBytes(g.totalBytes)) : undefined}
                onOpen={() => onOpen(g.path)}
              >
                {compressed.includes(g) && (
                  <button type="button" className={SECONDARY} onClick={() => expand(g.id, g.tool)}>
                    <Undo2 className="w-3.5 h-3.5" />
                    {t("aid.expand")}
                  </button>
                )}
              </Row>
            ))}
          </Section>

          <Section
            title={t("aid.itemsHead")}
            hint={t("aid.itemsHint")}
            actions={
              chosen.length > 0 && (
                <button type="button" className={DANGER} onClick={remove}>
                  <Trash2 className="w-4 h-4" />
                  {t("ai.delete")} ({chosen.length})
                </button>
              )
            }
          >
            {items.length === 0 && <Empty>{t("aid.itemsEmpty")}</Empty>}
            {free.length > 1 && (
            <SubHead
              lead={
                <SelectAll
                  ids={free.map((i) => i.path)}
                  selected={selected}
                  onChange={setSelected}
                  label={t("common.selectAll")}
                  text={t("common.selectAll")}
                />
              }
              title={`${t("aid.freeGroup")} (${fmtNumber(free.length)})`}
              value={fmtBytes(free.reduce((sum, i) => sum + i.sizeBytes, 0))}
            />
            )}
            {free.map(itemRow)}
            {locked.length > 0 && (
              <Fold
                title={`${t("aid.lockedGroup")} (${fmtNumber(locked.length)})`}
                note={t("aid.lockedNote")}
                value={fmtBytes(locked.reduce((sum, i) => sum + i.sizeBytes, 0))}
              >
                {locked.map(itemRow)}
              </Fold>
            )}
          </Section>
        </>
      ) : null}

      <AiTempPanel {...props} />
    </div>
  );
};

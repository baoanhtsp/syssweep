import React, { useEffect, useMemo, useState } from "react";
import {
  ExternalLink,
  Eye,
  File,
  Folder,
  Layers,
  Loader2,
  ShieldAlert,
  Trash2,
  X,
} from "lucide-react";
import { DeleteModeSwitch } from "../components/DeleteModeSwitch";
import { Dialog } from "../components/Dialog";
import { CleanHistoryPanel } from "../components/CleanHistoryPanel";
import { CleanItemIcon } from "../components/CleanItemIcon";
import { ErrorBanner } from "../components/ErrorBanner";
import { PageHeader } from "../components/PageHeader";
import {
  BAD,
  Busy,
  CARD,
  DANGER,
  Empty,
  FIELD,
  IconButton,
  LINES,
  LINK,
  MUTED,
  PRIMARY,
  Row,
  SECONDARY,
  STRONG,
  Section,
  SelectAll,
  Switch,
  Tabs,
  WARN,
} from "../components/ui";
import { useI18n } from "../i18n";
import {
  addExclusion,
  extractErrorMessage,
  fmtAgeHours,
  fmtBytes,
  fmtDateTime,
  fmtMs,
  fmtNumber,
  getCleanHistory,
  openInExplorer,
  previewCleanItem,
  runDismCleanup,
  closeItemApp,
  runQuickClean,
  scanQuickClean,
  setAutoTempSchedule,
} from "../lib/api";
import type {
  CleanCategory,
  CleanItem,
  CleanPreviewResult,
  CleanResult,
  CleanTab,
  ConfirmOptions,
  DismCleanupResult,
  QuickCleanReport,
  ToastAction,
  ToastKind,
} from "../types/api";
import { cleanSummary, junkOutcome } from "../lib/cleanResult";
import { commonText } from "../lib/commonText";
import { defaultSelection, groupIds, RECYCLE_BIN_ID } from "../lib/cleanSelection";
import { markFilesChanged, pageCache, usePageData, useRemembered } from "../lib/usePageData";

interface QuickCleanPageProps {
  tab: CleanTab;
  onTabChange: (tab: CleanTab) => void;
  isAdmin: boolean;
  onRequestElevate: () => void;
  onConfirm: (opts: ConfirmOptions) => void;
  onToast: (
    kind: ToastKind,
    title: string,
    detail?: string,
    action?: ToastAction
  ) => void;
}

/** Để ngoài trang: sang trang khác rồi quay lại vẫn thấy DISM đang chạy từ lúc nào. */
let dismJob: { startedAt: number; done: Promise<DismCleanupResult> } | null = null;

const DAY_OPTIONS = [1, 2, 3, 7, 14, 30];
const AGE_OPTIONS = [24, 48, 12, 0] as const;

export const QuickCleanPage: React.FC<QuickCleanPageProps> = ({
  tab,
  onTabChange,
  isAdmin,
  onRequestElevate,
  onConfirm,
  onToast,
}) => {
  const { t } = useI18n();
  const [tempMinAgeHours, setTempMinAgeHours] = useRemembered("clean.minAge", 24);
  const scanKey = `clean.${tempMinAgeHours}`;
  const scan = usePageData(scanKey, () => scanQuickClean(tempMinAgeHours), tab === "clean");
  const history = usePageData("history", getCleanHistory, tab === "history");
  const { loading, error, reload } = scan;
  // Đổi độ tuổi tệp thì tạm hiện số cũ, nút dọn khóa tới khi có số mới
  const [lastReport, setLastReport] = useState<QuickCleanReport | null>(scan.data);
  const report = scan.data ?? lastReport;
  useEffect(() => {
    if (scan.data) setLastReport(scan.data);
  }, [scan.data]);
  const canClean = scan.data !== null && !loading;

  // null: người dùng chưa đổi gì, dùng các mục được khuyên
  const [pickedIds, setPickedIds] = useState<Set<string> | null>(null);
  const selectedIds = useMemo(
    () => pickedIds ?? (report ? defaultSelection(report) : new Set<string>()),
    [pickedIds, report]
  );
  const [permanent, setPermanent] = useState(false);
  const [cleanResult, setCleanResult] = useState<CleanResult | null>(null);

  const [previewOpen, setPreviewOpen] = useState(false);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [previewError, setPreviewError] = useState<string | null>(null);
  const [previewData, setPreviewData] = useState<CleanPreviewResult | null>(null);
  const [previewTargetName, setPreviewTargetName] = useState("");
  const [protectedPaths, setProtectedPaths] = useState<Set<string>>(new Set());

  const [dismRunning, setDismRunning] = useState(dismJob !== null);
  const [dismResult, setDismResult] = useState<DismCleanupResult | null>(null);

  const [dismSeconds, setDismSeconds] = useState(0);

  useEffect(() => {
    if (!dismRunning || !dismJob) return;
    const { startedAt, done } = dismJob;
    const tick = () => setDismSeconds(Math.floor((Date.now() - startedAt) / 1000));
    tick();
    const timer = window.setInterval(tick, 1000);
    let left = false;
    done
      .then((res) => !left && setDismResult(res), () => undefined)
      .finally(() => !left && setDismRunning(false));
    return () => {
      left = true;
      window.clearInterval(timer);
    };
  }, [dismRunning]);

  const [autoDraft, setAutoDraft] = useState<{ enabled: boolean; days: number } | null>(null);
  const [savingAuto, setSavingAuto] = useState(false);
  const autoEnabled = autoDraft?.enabled ?? report?.autoTempTask.enabled ?? false;
  const autoDays = autoDraft?.days ?? (report?.autoTempTask.olderThanDays || 2);

  const allItems = useMemo(() => {
    if (!report) return [];
    return report.categories.flatMap((c) => c.items);
  }, [report]);

  const selectedItems = useMemo(
    () => allItems.filter((item) => selectedIds.has(item.id) && !item.openApp),
    [allItems, selectedIds]
  );

  const selectedBytes = useMemo(
    () => selectedItems.reduce((sum, item) => sum + item.sizeBytes, 0),
    [selectedItems]
  );

  // "" là xem mọi nhóm; nhóm đang xem mà hết rác thì cũng về mọi nhóm
  const [group, setGroup] = useRemembered("clean.group", "");

  const toggleItem = (id: string) => {
    const next = new Set(selectedIds);
    if (!next.delete(id)) next.add(id);
    setPickedIds(next);
  };

  /** Mục đang trống chỉ ghi tên ở cuối nhóm; chưa có quyền Admin thì số 0 có thể là chưa đọc được. */
  const hasContent = (item: CleanItem) => item.sizeBytes > 0 || (item.requiresAdmin && !isAdmin);

  const handlePreviewItem = async (item: CleanItem) => {
    setPreviewOpen(true);
    setPreviewLoading(true);
    setPreviewError(null);
    setPreviewData(null);
    setPreviewTargetName(item.name);
    try {
      const res = await previewCleanItem(item.id, tempMinAgeHours, 100);
      setPreviewData(res);
    } catch (err) {
      setPreviewError(extractErrorMessage(err));
    } finally {
      setPreviewLoading(false);
    }
  };

  const handleProtectPreviewPath = async (path: string) => {
    try {
      await addExclusion(path, t("clean.exclusionReason").replace("{name}", previewTargetName));
      setProtectedPaths((prev) => {
        const next = new Set(prev);
        next.add(path);
        return next;
      });
      markFilesChanged();
      onToast("success", t("clean.previewProtectedAdded"), path);
    } catch (err) {
      onToast("error", t("common.protect"), extractErrorMessage(err));
    }
  };

  /** Nói rõ còn lại những gì và vì sao, để không ai tưởng là lỗi. */
  const resultText = (res: CleanResult) => {
    const kept = res.details.filter((d) => d.skipped > 0 && !d.error).map((d) => `${d.name} ${fmtNumber(d.skipped)}`);
    return [
      cleanSummary(res, t, fmtBytes, fmtNumber),
      kept.length > 0 &&
        `${t("care.skipped", res.skippedCount).replace("{n}", fmtNumber(res.skippedCount))}: ${kept.join(", ")}`,
      `${t("clean.duration")} ${fmtMs(res.durationMs)}`,
    ]
      .filter(Boolean)
      .join(". ");
  };

  const [closing, setClosing] = useState<string | null>(null);
  const askToClose = (item: CleanItem) =>
    onConfirm({
      title: t("clean.closeTitle").replace("{app}", item.openApp ?? ""),
      description: t("clean.closeDesc"),
      confirmLabel: t("clean.closeBtn"),
      tone: "warning",
      onConfirm: async () => {
        setClosing(item.id);
        try {
          await closeItemApp(item.id);
          scan.reload();
        } catch (err) {
          onToast("warning", item.name, extractErrorMessage(err));
        } finally {
          setClosing(null);
        }
      },
    });

  const confirmClean = (items: CleanItem[], deleteForever: boolean) => {
    if (items.length === 0) return;
    const emptiesBin = items.some((i) => i.id === RECYCLE_BIN_ID);
    const onlyBin = emptiesBin && items.length === 1;
    const bytes = items.reduce((sum, i) => sum + i.sizeBytes, 0);
    onConfirm({
      title: onlyBin ? t("clean.emptyBin") : t("clean.confirmTitle"),
      description: onlyBin
        ? t("clean.binWarning")
        : deleteForever
        ? t("clean.confirmPerm")
        : t("clean.confirmTrash"),
      items: items.map(
        (i) => `${i.name} — ${fmtBytes(i.sizeBytes)} (${fmtNumber(i.fileCount)} ${t("common.files", i.fileCount)})`
      ),
      warningNote: emptiesBin && !onlyBin ? t("clean.binWarning") : undefined,
      confirmLabel: `${onlyBin ? t("clean.emptyBin") : t("clean.cleanNow")} (${fmtBytes(bytes)})`,
      tone: deleteForever || emptiesBin ? "danger" : "primary",
      onConfirm: async () => {
        try {
          const result = await runQuickClean(items.map((i) => i.id), deleteForever, tempMinAgeHours);
          setCleanResult(result);
          setPickedIds(null);
          const outcome = junkOutcome(result);
          onToast(outcome.kind, t(outcome.titleKey), resultText(result));
        } catch (err) {
          onToast("error", t("clean.cleanNow"), extractErrorMessage(err));
        } finally {
          markFilesChanged();
        }
      },
    });
  };

  const recycleBin = allItems.find((i) => i.id === RECYCLE_BIN_ID);
  const outcome = cleanResult ? junkOutcome(cleanResult) : null;

  const handleRunDism = () => {
    onConfirm({
      title: t("clean.dismConfirmTitle"),
      description: t("clean.dismConfirmDesc"),
      warningNote: !isAdmin ? t("common.adminRequired") : undefined,
      confirmLabel: t("clean.dismRun"),
      tone: "primary",
      // Không chờ ở đây: DISM chạy nhiều phút, hộp thoại đóng ngay và thẻ bên dưới hiện tiến trình
      onConfirm: () => void runDism(),
    });
  };

  const runDism = async () => {
    const done = runDismCleanup();
    dismJob = { startedAt: Date.now(), done };
    setDismResult(null);
    setDismRunning(true);
    try {
      const res = await done;
      onToast(
        res.success ? "success" : "warning",
        res.success ? t("clean.dismSuccess") : t("clean.dismFailed"),
        `${t("clean.dismEstimate")}: ${fmtBytes(res.freedBytesEstimate)} (${fmtMs(res.durationMs)})`
      );
    } catch (err) {
      onToast("error", t("clean.dismTitle"), extractErrorMessage(err));
    } finally {
      markFilesChanged();
      dismJob = null;
    }
  };

  const handleSaveAutoSchedule = () => {
    onConfirm({
      title: t("clean.autoTitle"),
      description: autoEnabled
        ? `${t("clean.autoEnable")}. ${t("clean.autoDays")}: ${autoDays} ${t("clean.days", autoDays)}.`
        : t("clean.autoOffDesc"),
      confirmLabel: t("common.save"),
      tone: autoEnabled ? "primary" : "warning",
      onConfirm: async () => {
        setSavingAuto(true);
        try {
          const updated = await setAutoTempSchedule(autoEnabled, autoDays);
          setAutoDraft(null);
          pageCache.set<QuickCleanReport>(scanKey, (prev) => ({ ...prev, autoTempTask: updated }));
          pageCache.markAllStale();
          onToast(
            "success",
            t("clean.autoTitle"),
            updated.enabled
              ? `${t("common.enabled")}. ${t("clean.autoDays")}: ${updated.olderThanDays} ${t("clean.days", updated.olderThanDays)}.`
              : t("common.disabled")
          );
        } catch (err) {
          onToast("error", t("clean.autoTitle"), extractErrorMessage(err));
        } finally {
          setSavingAuto(false);
        }
      },
    });
  };

  const categoryTitle = (cat: CleanCategory) => {
    if (cat.id === "system") return t("clean.cat.system");
    if (cat.id === "browsers") return t("clean.cat.browsers");
    if (cat.id === "apps") return t("clean.cat.apps");
    if (cat.id === "dev_ai") return t("clean.cat.dev_ai");
    if (cat.id === "windows_deep") return t("clean.cat.windows_deep");
    return cat.name;
  };

  const renderCategory = (cat: CleanCategory) => {
    const items = cat.items.filter(hasContent);
    const empty = cat.items.filter((i) => !hasContent(i));
    const ids = groupIds(cat).filter((id) => items.some((i) => i.id === id));
    const shared = commonText(cat.items.map((i) => i.warningNote));
    return (
      <Section
        key={cat.id}
        title={categoryTitle(cat)}
        hint={shared}
        lead={
          ids.length > 0 && (
            <SelectAll
              ids={ids}
              selected={selectedIds}
              onChange={setPickedIds}
              label={`${t("clean.selectGroup")} ${categoryTitle(cat)}`}
            />
          )
        }
        actions={
          <span className={`text-sm font-semibold tabular-nums ${STRONG}`}>
            {fmtBytes(cat.items.reduce((sum, i) => sum + i.sizeBytes, 0))}
          </span>
        }
      >
        {items.map((item) => {
          const note = item.warningNote === shared ? null : item.warningNote;
          return (
            <Row
              key={item.id}
              icon={<CleanItemIcon item={item} />}
              title={item.name}
              tag={item.requiresAdmin && !isAdmin ? t("common.adminRequired") : undefined}
              warn={
                item.openApp
                  ? t("clean.openApp").replace("{app}", item.openApp)
                  : note && (item.id === RECYCLE_BIN_ID ? <span className={BAD}>{note}</span> : note)
              }
              detail={item.description}
              detailTitle={[note, item.description, ...item.paths].filter(Boolean).join("\n")}
              checked={selectedIds.has(item.id) && !item.openApp}
              frozen={item.openApp ? t("clean.openApp").replace("{app}", item.openApp) : undefined}
              onToggle={() => toggleItem(item.id)}
              // Số 0 ở mục cần quyền Admin là chưa đọc được, không phải đang trống
              value={item.sizeBytes > 0 ? fmtBytes(item.sizeBytes) : "—"}
              date={item.sizeBytes > 0 && `${fmtNumber(item.fileCount)} ${t("common.files", item.fileCount)}`}
            >
              {item.openApp && item.categoryId !== "dev_ai" && (
                <button
                  type="button"
                  disabled={closing !== null}
                  onClick={() => askToClose(item)}
                  aria-label={`${t("clean.closeBtn")}: ${item.openApp}`}
                  className={`${SECONDARY} shrink-0`}
                >
                  {closing === item.id && <Loader2 className="w-4 h-4 animate-spin" />}
                  {t("clean.closeBtn")}
                </button>
              )}
              <IconButton label={t("clean.previewBtn")} onClick={() => void handlePreviewItem(item)}>
                <Eye className="w-4 h-4" />
              </IconButton>
            </Row>
          );
        })}
        {empty.length > 0 && (
          <p className={`px-4 py-2 text-xs ${MUTED}`}>
            {t("clean.emptyItems")}: {empty.map((i) => i.name).join(", ")}
          </p>
        )}
      </Section>
    );
  };

  const emptyCategories = report?.categories.filter((c) => !c.items.some(hasContent)) ?? [];
  const filled = report?.categories.filter((c) => c.items.some(hasContent)) ?? [];
  const shownGroup = filled.some((c) => c.id === group) ? group : "";
  const sizeOf = (items: CleanItem[]) => items.reduce((sum, i) => sum + i.sizeBytes, 0);
  const groupButton = (id: string, title: string, items: CleanItem[]) => {
    const picked = sizeOf(items.filter((i) => selectedIds.has(i.id) && !i.openApp));
    return (
      <button
        key={id}
        type="button"
        aria-pressed={shownGroup === id}
        onClick={() => setGroup(id)}
        className={`w-full px-3 py-2 rounded-xl text-left cursor-pointer ${
          shownGroup === id ? "bg-sky-50 dark:bg-[#0c2733]" : "hover:bg-slate-50 dark:hover:bg-zinc-800/50"
        }`}
      >
        <span className="flex items-baseline justify-between gap-2 text-sm">
          <span className={`truncate font-medium ${STRONG}`}>{title}</span>
          <span className={`shrink-0 tabular-nums ${MUTED}`}>{fmtBytes(sizeOf(items))}</span>
        </span>
        <span className={`block text-xs tabular-nums ${MUTED}`}>
          {t("clean.selected")} {fmtBytes(picked)}
        </span>
      </button>
    );
  };
  const active = tab === "clean" ? scan : history;
  const header = (
    <>
      <PageHeader
        title={t("clean.title")}
        subtitle={t("clean.subtitle")}
        loading={active.loading}
        measuredAt={active.measuredAt}
        onRefresh={active.reload}
      />
      <Tabs<CleanTab>
        active={tab}
        onChange={onTabChange}
        tabs={[
          { id: "clean", label: t("clean.tabClean") },
          { id: "history", label: t("excl.historyTitle") },
        ]}
      />
    </>
  );

  if (tab === "history") {
    return (
      <div className="space-y-4">
        {header}
        <CleanHistoryPanel data={history} />
      </div>
    );
  }

  return (
    <div className="space-y-4">
      {header}

      {error && (
        <ErrorBanner
          message={error}
          onRetry={reload}
          showElevate={!isAdmin}
          onElevate={onRequestElevate}
        />
      )}

      <div className={`${CARD} px-5 py-4 flex flex-wrap items-center justify-between gap-4`}>
        <div>
          <p className={`text-sm ${MUTED}`}>{t("clean.selected")}</p>
          <p className="text-3xl font-bold tracking-tight tabular-nums text-slate-900 dark:text-zinc-50">
            {report ? fmtBytes(selectedBytes) : "—"}
          </p>
          {report && (
            <p className={`text-sm tabular-nums ${MUTED}`}>
              {t("clean.ofTotal")
                .replace("{size}", fmtBytes(report.totalBytes))
                // Tệp 0 byte nằm ở mục ghi "đang trống", đếm vào thì lệch với các hàng bên dưới
                .replace("{n}", fmtNumber(allItems.reduce((sum, i) => sum + (i.sizeBytes > 0 ? i.fileCount : 0), 0)))}
            </p>
          )}
        </div>
        <div className="flex flex-wrap items-center gap-3">
          <select
            aria-label={t("clean.minAgeLabel")}
            value={tempMinAgeHours}
            onChange={(e) => setTempMinAgeHours(Number(e.target.value))}
            className={`${FIELD} py-2 cursor-pointer`}
          >
            {AGE_OPTIONS.map((h) => (
              <option key={h} value={h}>
                {h === 0 ? t("clean.minAge0") : `${t("clean.minAgeLabel")} ${t(`clean.minAge${h}`)}`}
              </option>
            ))}
          </select>
          <DeleteModeSwitch permanent={permanent} onChange={setPermanent} />
          <button
            type="button"
            disabled={!canClean || selectedItems.length === 0}
            onClick={() => confirmClean(selectedItems, permanent)}
            className={permanent ? DANGER : PRIMARY}
          >
            <Trash2 className="w-4 h-4" />
            {t("clean.cleanNow")}
          </button>
        </div>
      </div>

      {cleanResult && outcome && (
        <Section
          title={<span className={outcome.kind === "error" ? BAD : outcome.kind === "warning" ? WARN : ""}>{t(outcome.titleKey)}</span>}
          hint={`${resultText(cleanResult)}.`}
          actions={
            <IconButton label={t("common.close")} onClick={() => setCleanResult(null)}>
              <X className="w-4 h-4" />
            </IconButton>
          }
        >
          {cleanResult.trashedBytes > 0 && recycleBin && recycleBin.sizeBytes > 0 && (
            <div className={`px-4 py-2 flex flex-wrap items-center justify-between gap-2 text-sm ${MUTED}`}>
              {t("clean.trashedHint")}
              <button
                type="button"
                disabled={!canClean}
                onClick={() => confirmClean([recycleBin], true)}
                className={SECONDARY}
              >
                {t("clean.emptyBin")} ({fmtBytes(recycleBin.sizeBytes)})
              </button>
            </div>
          )}
          {cleanResult.details
            .filter((d) => d.error)
            .map((d) => (
              <Row key={d.id} title={d.name} warn={d.error} detailTitle={d.error ?? undefined} />
            ))}
        </Section>
      )}

      {loading && !report ? (
        <Busy label={t("common.scanning")} />
      ) : (
        <div className="grid gap-4 lg:grid-cols-[14rem_minmax(0,1fr)] items-start">
          <nav aria-label={t("clean.groups")} className={`${CARD} p-1.5 lg:sticky lg:top-4`}>
            {groupButton("", t("clean.allGroups"), filled.flatMap((c) => c.items))}
            {filled.map((c) => groupButton(c.id, categoryTitle(c), c.items))}
            {emptyCategories.length > 0 && (
              <p className={`px-3 py-2 text-xs ${MUTED}`}>
                {t("clean.emptyGroups")}: {emptyCategories.map(categoryTitle).join(", ")}
              </p>
            )}
          </nav>
          <div className="space-y-4 min-w-0">
            {filled.filter((c) => !shownGroup || c.id === shownGroup).map(renderCategory)}
          </div>
        </div>
      )}

      <Section
        title={t("clean.autoTitle")}
        hint={`${t("clean.autoDesc")} ${t("clean.lastRun")}: ${
          report?.autoTempTask.lastRunTime ? fmtDateTime(report.autoTempTask.lastRunTime) : t("clean.neverRun")
        }.`}
        actions={
          <>
            <select
              aria-label={t("clean.autoDays")}
              value={autoDays}
              onChange={(e) => setAutoDraft({ enabled: autoEnabled, days: Number(e.target.value) })}
              className={`${FIELD} cursor-pointer`}
            >
              {DAY_OPTIONS.map((d) => (
                <option key={d} value={d}>
                  {t("clean.autoDays")} {d} {t("clean.days", d)}
                </option>
              ))}
            </select>
            <Switch
              on={autoEnabled}
              label={t("clean.autoEnable")}
              onClick={() => setAutoDraft({ enabled: !autoEnabled, days: autoDays })}
            />
            <button
              type="button"
              disabled={savingAuto || !report || !autoDraft}
              onClick={handleSaveAutoSchedule}
              className={SECONDARY}
            >
              {savingAuto && <Loader2 className="w-4 h-4 animate-spin" />}
              {savingAuto ? t("common.saving") : t("common.save")}
            </button>
          </>
        }
      />

      <Section
        title={t("clean.dismTitle")}
        hint={t("clean.dismDesc")}
        actions={
          isAdmin ? (
            <button type="button" disabled={dismRunning} onClick={handleRunDism} className={SECONDARY}>
              {dismRunning ? <Loader2 className="w-4 h-4 animate-spin" /> : <Layers className="w-4 h-4" />}
              {dismRunning ? t("clean.dismRunning") : t("clean.dismRun")}
            </button>
          ) : (
            <button type="button" onClick={onRequestElevate} className={SECONDARY}>
              <ShieldAlert className="w-4 h-4" />
              {t("sidebar.elevate")}
            </button>
          )
        }
      >
        {dismRunning && (
          <p role="status" className={`px-4 py-2.5 text-sm tabular-nums ${MUTED}`}>
            {t("clean.dismWait")} {fmtMs(dismSeconds * 1000)}
          </p>
        )}
        {dismResult && (
          <div className="px-4 py-2.5 text-sm">
            <p className={`font-medium ${dismResult.success ? STRONG : WARN}`}>
              {dismResult.success ? t("clean.dismSuccess") : t("clean.dismFailed")} · {t("clean.dismEstimate")}:{" "}
              {fmtBytes(dismResult.freedBytesEstimate)} · {fmtMs(dismResult.durationMs)}
            </p>
            {dismResult.outputSummary && (
              <p className={`mt-1 font-mono text-xs whitespace-pre-wrap break-words ${MUTED}`}>
                {dismResult.outputSummary}
              </p>
            )}
          </div>
        )}
      </Section>

      {previewOpen && (
        <Dialog
          labelledBy="preview-modal-title"
          onClose={() => setPreviewOpen(false)}
          className="max-w-3xl max-h-[85vh]"
        >
          <div className="max-h-[85vh] flex flex-col">
            <div className="px-5 py-4 border-b border-slate-200/80 dark:border-zinc-800 flex items-center justify-between gap-3">
              <div className="min-w-0">
                <div className="flex items-center gap-2">
                  <Eye className="w-4 h-4 text-sky-500 shrink-0" />
                  <h3 id="preview-modal-title" className="text-base font-semibold text-slate-900 dark:text-zinc-50 truncate">
                    {t("clean.previewTitle")}: {previewData?.itemName || previewTargetName}
                  </h3>
                </div>
                {previewData && (
                  <p className="mt-0.5 text-xs text-slate-600 dark:text-zinc-400 tabular-nums">
                    {t("clean.previewMatched")}: {fmtNumber(previewData.totalMatchedFiles)}{" "}
                    {t("common.files", previewData.totalMatchedFiles)} • {fmtBytes(previewData.totalMatchedBytes)}
                  </p>
                )}
              </div>
              <button
                type="button"
                onClick={() => setPreviewOpen(false)}
                className="p-1.5 rounded-lg text-slate-600 dark:text-zinc-400 hover:text-slate-900 dark:hover:text-zinc-200 hover:bg-slate-100 dark:hover:bg-zinc-800 cursor-pointer"
                aria-label={t("common.close")}
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            <div className="flex-1 overflow-y-auto p-5">
              {previewLoading ? (
                <Busy label={t("common.scanning")} />
              ) : previewError ? (
                <ErrorBanner message={previewError} />
              ) : !previewData || previewData.entries.length === 0 ? (
                <Empty>{t("clean.previewEmpty")}</Empty>
              ) : (
                <div className={`${CARD} ${LINES} shadow-none`}>
                  {previewData.entries.map((entry) => {
                    const Icon = entry.isDir ? Folder : File;
                    return (
                      <Row
                        key={entry.path}
                        icon={<Icon className={`w-4 h-4 shrink-0 ${MUTED}`} />}
                        title={entry.name}
                        detail={entry.path}
                        detailTitle={entry.path}
                        value={fmtBytes(entry.sizeBytes)}
                        date={fmtAgeHours(entry.ageHours)}
                      >
                        <IconButton label={t("common.openExplorer")} onClick={() => void openInExplorer(entry.path)}>
                          <ExternalLink className="w-4 h-4" />
                        </IconButton>
                        {protectedPaths.has(entry.path) ? (
                          <span className={`text-sm ${MUTED}`}>{t("common.protected")}</span>
                        ) : (
                          <button
                            type="button"
                            onClick={() => void handleProtectPreviewPath(entry.path)}
                            className={LINK}
                          >
                            {t("common.protect")}
                          </button>
                        )}
                      </Row>
                    );
                  })}
                </div>
              )}
            </div>

            <div className="px-5 py-3 bg-slate-50/80 dark:bg-zinc-900/80 border-t border-slate-200/80 dark:border-zinc-800 flex justify-end">
              <button
                type="button"
                onClick={() => setPreviewOpen(false)}
                className="px-4 py-1.5 rounded-xl text-xs font-semibold bg-white dark:bg-zinc-800 border border-slate-200 dark:border-zinc-700 text-slate-700 dark:text-zinc-200 hover:bg-slate-100 dark:hover:bg-zinc-700 cursor-pointer"
              >
                {t("common.close")}
              </button>
            </div>
          </div>
        </Dialog>
      )}
    </div>
  );
};

import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { documentDir, downloadDir, pictureDir } from "@tauri-apps/api/path";
import {
  ArrowLeft,
  ChevronRight,
  ExternalLink,
  File,
  Folder,
  Loader2,
  Lock,
  RefreshCw,
  Search,
  Trash2,
} from "lucide-react";
import { AskAiButton } from "../components/AskAiButton";
import { DeleteModeSwitch } from "../components/DeleteModeSwitch";
import { DiskMap } from "../components/disk/DiskMap";
import { GrowthPanel } from "../components/disk/GrowthPanel";
import { SpaceHistoryPanel } from "../components/disk/SpaceHistoryPanel";
import { ErrorBanner } from "../components/ErrorBanner";
import { PageHeader } from "../components/PageHeader";
import { ScanProgress } from "../components/ScanProgress";
import { useShowMore } from "../components/ShowMore";
import {
  Bar,
  CARD,
  DANGER,
  Empty,
  FIELD,
  Fold,
  IconButton,
  LINES,
  MUTED,
  PRIMARY,
  Row,
  SECONDARY,
  STRONG,
  Section,
  SelectAll,
  SubHead,
  StartHere,
  Tabs,
  WARN,
} from "../components/ui";
import { useI18n } from "../i18n";
import {
  cancelScan,
  deleteDuplicates,
  deletePaths,
  extractErrorMessage,
  fmtBytes,
  fmtDateTime,
  fmtMs,
  fmtNumber,
  isScanCancelled,
  listDrives,
  openInExplorer,
  scanDirectory,
  scanDuplicates,
} from "../lib/api";
import { cleanOutcome, cleanSummary, firstProblem } from "../lib/cleanResult";
import { remembersScans } from "../lib/growth";
import { splitSmall } from "../lib/smallNodes";
import {
  markFilesChanged,
  usePageData,
  useRemembered,
  type ScanMemory,
} from "../lib/usePageData";
import type {
  CleanResult,
  ConfirmOptions,
  DiskNode,
  DevJunkEntry,
  DiskScanResult,
  DuplicateScanResult,
  ToastAction,
  ToastKind,
} from "../types/api";

interface DiskAnalyzerPageProps {
  onConfirm: (opts: ConfirmOptions) => void;
  onToast: (
    kind: ToastKind,
    title: string,
    detail?: string,
    action?: ToastAction
  ) => void;
}

type DiskSubTab = "tree" | "growth" | "large" | "dev" | "duplicates";

type TreeView = "list" | "tiles" | "rings";
const TREE_VIEWS: TreeView[] = ["list", "tiles", "rings"];

const MIN_SIZE_OPTIONS = [1, 5, 10, 50];
const count = (n?: number) => (n === undefined ? undefined : fmtNumber(n));

/** Máy chủ quyết định bản nào tích sẵn: không bao giờ là bản gốc hay tệp của chương trình. */
const autoSelectedPaths = (res: DuplicateScanResult | null): Set<string> =>
  new Set(res?.groups.flatMap((g) => g.files.filter((f) => f.autoSelect).map((f) => f.path)));

function splitBreadcrumbs(path: string): { label: string; fullPath: string }[] {
  const normalized = path.replace(/\//g, "\\").replace(/\\+$/, "");
  const parts = normalized.split("\\").filter(Boolean);
  const crumbs: { label: string; fullPath: string }[] = [];
  parts.forEach((part, idx) => {
    const joined = parts.slice(0, idx + 1).join("\\");
    crumbs.push({
      label: idx === 0 ? `${part}\\` : part,
      fullPath: idx === 0 ? `${part}\\` : joined,
    });
  });
  return crumbs;
}

function parentPathOf(path: string): string | null {
  const normalized = path.replace(/\//g, "\\").replace(/\\+$/, "");
  const idx = normalized.lastIndexOf("\\");
  if (idx <= 0) return null;
  const parent = normalized.slice(0, idx);
  return parent.endsWith(":") ? `${parent}\\` : parent;
}

export const DiskAnalyzerPage: React.FC<DiskAnalyzerPageProps> = ({
  onConfirm,
  onToast,
}) => {
  const { t } = useI18n();
  const { data: drives, error: drivesError, reload: loadDrives } = usePageData("drives", listDrives);
  const [currentPath, setCurrentPath] = useRemembered("disk.path", "");
  const [scanMemory, setScanMemory] = useRemembered<ScanMemory<DiskScanResult>>("disk.scan", null);
  const scanResult = scanMemory === "dropped" ? null : scanMemory;
  const [scanning, setScanning] = useState(false);
  const [scanPath, setScanPath] = useState("");
  const [scanCount, setScanCount] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [subTab, setSubTab] = useRemembered<DiskSubTab>("disk.tab", "tree");
  const [treeView, setTreeView] = useRemembered<TreeView>("disk.view", "list");
  const [permanent, setPermanent] = useState(false);
  const [selectedDevPaths, setSelectedDevPaths] = useState<Set<string>>(new Set());

  const [dupPath, setDupPath] = useRemembered("disk.dupPath", "");
  const [dupMinSizeMb, setDupMinSizeMb] = useRemembered("disk.dupMinSize", 1);
  const [dupScanning, setDupScanning] = useState(false);
  const [dupError, setDupError] = useState<string | null>(null);
  const [dupMemory, setDupMemory] = useRemembered<ScanMemory<DuplicateScanResult>>(
    "disk.duplicates",
    null
  );
  const dupResult = dupMemory === "dropped" ? null : dupMemory;
  const [selectedDupPaths, setSelectedDupPaths] = useState(() => autoSelectedPaths(dupResult));
  const [presets, setPresets] = useState<{ label: string; path: string }[]>([]);
  const nodes = useMemo(() => splitSmall(scanResult?.children ?? []), [scanResult]);
  const { shown: shownNodes, more: moreNodes } = useShowMore(nodes.main);
  const { shown: shownSmall, more: moreSmall } = useShowMore(nodes.small);

  // Bấm quét lần nữa thì máy chủ tự hủy lượt cũ; chỉ lượt mới nhất được đổi màn hình
  const scanRun = useRef(0);
  const dupRun = useRef(0);

  const leaving = useRef({ scanning, onToast, t });
  leaving.current = { scanning, onToast, t };

  useEffect(
    () => () => {
      const { scanning: busy, onToast: toast, t: text } = leaving.current;
      if (busy) toast("info", text("disk.scanLeft"), text("disk.scanLeftDetail"));
      void cancelScan("disk");
      void cancelScan("duplicates");
    },
    []
  );

  const runScan = useCallback(async (targetPath: string) => {
    const run = ++scanRun.current;
    setScanning(true);
    setScanPath(targetPath);
    setError(null);
    setSelectedDevPaths(new Set());
    try {
      const res = await scanDirectory(targetPath, remembersScans(localStorage));
      if (run !== scanRun.current) return;
      setScanMemory(res);
      setCurrentPath(res.rootPath);
      setScanCount(run);
    } catch (err) {
      if (run === scanRun.current && !isScanCancelled(err)) setError(extractErrorMessage(err));
    } finally {
      if (run === scanRun.current) setScanning(false);
    }
  }, [setCurrentPath, setScanMemory]);

  useEffect(() => {
    let active = true;
    const loadPresets = async () => {
      const found = await Promise.allSettled([downloadDir(), pictureDir(), documentDir()]);
      if (!active) return;
      const labels = [t("disk.folder.downloads"), t("disk.folder.pictures"), t("disk.folder.documents")];
      setPresets(
        found.flatMap((res, i) =>
          res.status === "fulfilled" && res.value ? [{ label: labels[i], path: res.value }] : []
        )
      );
    };
    void loadPresets();
    return () => {
      active = false;
    };
  }, [t]);

  useEffect(() => {
    if (!dupPath && presets.length > 0) setDupPath(presets[0].path);
  }, [dupPath, presets, setDupPath]);

  const breadcrumbs = useMemo(() => splitBreadcrumbs(currentPath), [currentPath]);
  const parent = useMemo(() => parentPathOf(currentPath), [currentPath]);

  const handleOpenExplorer = async (path: string) => {
    try {
      await openInExplorer(path);
    } catch (err) {
      onToast("error", t("common.openExplorer"), extractErrorMessage(err));
    }
  };

  const reportClean = (res: CleanResult) => {
    const outcome = cleanOutcome(res);
    const problem = firstProblem(res);
    const parts = [cleanSummary(res, t, fmtBytes, fmtNumber)];
    if (res.skippedCount > 0) {
      parts.push(`${t("disk.skipped")}: ${fmtNumber(res.skippedCount)}${problem ? ` (${problem})` : ""}`);
    }
    onToast(outcome.kind, t(outcome.titleKey), parts.join(". "));
  };

  const dropOldResults = () => {
    markFilesChanged();
    if (scanMemory) setScanMemory("dropped");
    if (dupMemory) setDupMemory("dropped");
    setSelectedDevPaths(new Set());
    setSelectedDupPaths(new Set());
  };

  const confirmDelete = (paths: string[], labelSummary?: string) => {
    if (paths.length === 0) return;
    onConfirm({
      title: t("disk.deleteConfirmTitle"),
      description: permanent ? t("clean.confirmPerm") : t("clean.confirmTrash"),
      items: paths,
      confirmLabel: labelSummary ?? t("common.delete"),
      tone: permanent ? "danger" : "warning",
      onConfirm: async () => {
        try {
          reportClean(await deletePaths(paths, permanent));
          dropOldResults();
          // Không chờ: hộp thoại đóng ngay, tiến trình quét hiện trên trang
          if (currentPath) void runScan(currentPath);
        } catch (err) {
          onToast("error", t("common.delete"), extractErrorMessage(err));
        }
      },
    });
  };

  const toggleDevSelect = (path: string) => {
    setSelectedDevPaths((prev) => {
      const next = new Set(prev);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  };

  const runDuplicateScan = async (targetPath?: string) => {
    const pathToScan = (targetPath ?? dupPath).trim() || currentPath;
    if (!pathToScan) return;
    const run = ++dupRun.current;
    setDupPath(pathToScan);
    setDupScanning(true);
    setDupError(null);
    setSelectedDupPaths(new Set());
    try {
      const res = await scanDuplicates(pathToScan, dupMinSizeMb);
      if (run !== dupRun.current) return;
      setDupMemory(res);
      setSelectedDupPaths(autoSelectedPaths(res));
    } catch (err) {
      if (run === dupRun.current && !isScanCancelled(err)) setDupError(extractErrorMessage(err));
    } finally {
      if (run === dupRun.current) setDupScanning(false);
    }
  };

  const toggleDupSelect = (path: string) => {
    setSelectedDupPaths((prev) => {
      const next = new Set(prev);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  };

  const handleDeleteDuplicates = () => {
    const groups = (dupResult?.groups ?? [])
      .map((g) => ({
        sha256: g.sha256,
        paths: g.files.map((f) => f.path),
        deletePaths: g.files.map((f) => f.path).filter((p) => selectedDupPaths.has(p)),
      }))
      .filter((g) => g.deletePaths.length > 0);
    const paths = groups.flatMap((g) => g.deletePaths);
    if (paths.length === 0) return;
    onConfirm({
      title: t("disk.dup.confirmTitle"),
      description: t("disk.dup.confirmDesc"),
      items: paths,
      confirmLabel: `${t("disk.dup.deleteBtn")} (${paths.length})`,
      tone: "warning",
      onConfirm: async () => {
        try {
          reportClean(await deleteDuplicates(groups));
          dropOldResults();
          void runDuplicateScan(dupPath);
        } catch (err) {
          onToast("error", t("common.delete"), extractErrorMessage(err));
        }
      },
    });
  };

  const activeDriveLetter = currentPath.slice(0, 2).toUpperCase();

  const deleteButton = (path: string, size: number, locked?: boolean) => (
    <span className="flex items-center gap-1 shrink-0">
      <AskAiButton path={path} size={fmtBytes(size)} />
      {locked ? (
        <span className="w-7 shrink-0" />
      ) : (
        <IconButton danger label={t("common.delete")} onClick={() => confirmDelete([path])}>
          <Trash2 className="w-4 h-4" />
        </IconButton>
      )}
    </span>
  );

  const lockNote = (text: string) => (
    <p className={`px-4 py-2 flex items-center gap-2 text-xs ${MUTED}`}>
      <Lock className="w-3.5 h-3.5 shrink-0" />
      {text}
    </p>
  );

  const fileIcon = <File className={`w-4 h-4 shrink-0 ${MUTED}`} />;
  const lockIcon = <Lock className="w-4 h-4 shrink-0 text-slate-400 dark:text-zinc-500" />;

  const treeRow = (node: DiskNode) => {
        const pct = Math.max(0, Math.min(100, node.percentOfParent));
        return (
          <Row
            key={node.path}
            icon={node.isProtected ? lockIcon : node.isDir ? <Folder className={`w-4 h-4 shrink-0 ${MUTED}`} /> : fileIcon}
            titleHint={node.isProtected ? t("disk.protectedTooltip") : undefined}
            title={
              node.isDir ? (
                <button
                  type="button"
                  title={t("disk.clickToDrill")}
                  onClick={() => void runScan(node.path)}
                  className="hover:text-sky-700 dark:hover:text-sky-400 hover:underline cursor-pointer"
                >
                  {node.name}
                </button>
              ) : (
                node.name
              )
            }
            detail={node.isDir ? `${fmtNumber(node.fileCount)} ${t("common.files", node.fileCount)}` : undefined}
            value={fmtBytes(node.sizeBytes)}
            date={fmtDateTime(node.lastModified)}
            onOpen={() => void handleOpenExplorer(node.path)}
            trailing={deleteButton(node.path, node.sizeBytes, node.isProtected)}
          >
            <span className="hidden md:flex items-center gap-2 w-48 shrink-0" title={t("disk.share")}>
              <span className="flex-1">
                <Bar percent={pct} />
              </span>
              <span className={`w-10 text-right text-xs tabular-nums ${MUTED}`}>
                {pct > 0 && pct < 1 ? "<1" : pct.toFixed(0)}%
              </span>
            </span>
          </Row>
        );
  };

  const renderTree = (scan: DiskScanResult) => (
    <>
      {scan.children.some((node) => node.isProtected) && lockNote(t("disk.protectedInfo"))}
      {shownNodes.map(treeRow)}
      {moreNodes}
      {nodes.small.length > 0 && (
        <Fold
          key={scan.rootPath}
          title={`${t("disk.smallItems")} (${fmtNumber(nodes.small.length)})`}
          note={t("disk.smallItemsNote")}
          value={fmtBytes(nodes.small.reduce((sum, node) => sum + node.sizeBytes, 0))}
        >
          {shownSmall.map(treeRow)}
          {moreSmall}
        </Fold>
      )}
    </>
  );

  const renderLarge = (scan: DiskScanResult) => (
    <>
      {scan.largeFiles.some((file) => file.isProtected) && lockNote(t("disk.protectedInfo"))}
      {scan.largeFiles.map((file) => (
        <Row
          key={file.path}
          icon={file.isProtected ? lockIcon : fileIcon}
          title={file.name}
          detail={file.path}
          detailTitle={file.path}
          value={fmtBytes(file.sizeBytes)}
          date={fmtDateTime(file.lastModified)}
          onOpen={() => void handleOpenExplorer(file.path)}
          trailing={deleteButton(file.path, file.sizeBytes, file.isProtected)}
        />
      ))}
    </>
  );

  const renderDev = (scan: DiskScanResult) => {
    const daysOf = (entry: DevJunkEntry) => Math.max(0, Math.round(entry.daysSinceModified ?? 0));
    const free = scan.devJunkFolders.filter((entry) => !entry.isProtected);
    const locked = scan.devJunkFolders.filter((entry) => entry.isProtected);
    const group = (title: string, entries: DevJunkEntry[], note?: string) =>
      entries.length > 0 && (
        <React.Fragment key={title}>
          <SubHead
            lead={
              <SelectAll
                ids={entries.map((entry) => entry.path)}
                selected={selectedDevPaths}
                onChange={setSelectedDevPaths}
                label={`${t("common.selectAll")}: ${title}`}
                text={t("common.selectAll")}
              />
            }
            title={`${title} (${fmtNumber(entries.length)})`}
            note={note}
            value={fmtBytes(entries.reduce((sum, entry) => sum + entry.sizeBytes, 0))}
          />
          {entries.map(row)}
        </React.Fragment>
      );
    const row = (entry: DevJunkEntry) => {
      const days = daysOf(entry);
      const age =
        days === 0
          ? t("disk.devToday")
          : (days >= 30 ? t("disk.devOldDays") : t("disk.devRecentDays", days)).replace("{n}", String(days));
      return (
        <Row
          key={entry.path}
          locked={entry.isProtected}
          title={entry.path.split("\\").slice(-2).join("\\")}
          tag={entry.kind}
          // Vừa dùng thì xóa đi phải dựng lại ngay, nên nhắc; mục đã khóa thì không cần
          warn={days < 30 && !entry.isProtected ? age : undefined}
          detail={days < 30 && !entry.isProtected ? entry.path : `${age} · ${entry.path}`}
          detailTitle={entry.path}
          checked={selectedDevPaths.has(entry.path)}
          onToggle={entry.isProtected ? undefined : () => toggleDevSelect(entry.path)}
          value={fmtBytes(entry.sizeBytes)}
          date={`${fmtNumber(entry.fileCount)} ${t("common.files", entry.fileCount)}`}
          onOpen={() => void handleOpenExplorer(entry.path)}
          trailing={deleteButton(entry.path, entry.sizeBytes, entry.isProtected)}
        />
      );
    };
    return (
      <>
        {group(t("apps.leftovers.old"), free.filter((entry) => daysOf(entry) >= 30))}
        {group(t("apps.leftovers.recent"), free.filter((entry) => daysOf(entry) < 30), t("disk.devRecentNote"))}
        {locked.length > 0 && lockNote(t("disk.devProtected"))}
        {locked.map(row)}
      </>
    );
  };

  const renderDuplicates = () => (
    <>
      <Section
        title={t("disk.tabDup")}
        hint={
          dupResult
            ? t("disk.dup.summary")
                .replace("{n}", fmtNumber(dupResult.duplicateGroupCount))
                .replace("{size}", fmtBytes(dupResult.wastedBytes))
                .replace("{files}", fmtNumber(dupResult.scannedFiles))
                .replace("{time}", fmtMs(dupResult.durationMs))
            : t("disk.dup.emptyPrompt")
        }
      >
        <div className="px-4 py-3 flex flex-wrap items-center gap-2">
          <input
            type="text"
            value={dupPath}
            onChange={(e) => setDupPath(e.target.value)}
            placeholder={t("disk.dup.pathPlaceholder")}
            aria-label={t("disk.dup.pathPlaceholder")}
            className={`${FIELD} flex-1 min-w-60`}
          />
          {[...presets, ...(currentPath ? [{ label: t("disk.dup.presetCurrent"), path: currentPath }] : [])].map(
            (preset) => (
              <button
                key={preset.label}
                type="button"
                title={preset.path}
                aria-pressed={dupPath === preset.path}
                onClick={() => setDupPath(preset.path)}
                className={`${SECONDARY} ${dupPath === preset.path ? "!border-sky-600 text-sky-700 dark:text-sky-300" : ""}`}
              >
                {preset.label}
              </button>
            )
          )}
          <select
            aria-label={t("disk.dup.minSize")}
            value={dupMinSizeMb}
            onChange={(e) => setDupMinSizeMb(Number(e.target.value))}
            className={`${FIELD} cursor-pointer`}
          >
            {MIN_SIZE_OPTIONS.map((mb) => (
              <option key={mb} value={mb}>
                {t("disk.dup.minSize")} {mb} MB
              </option>
            ))}
          </select>
          <button
            type="button"
            disabled={dupScanning || !(dupPath.trim() || currentPath)}
            onClick={() => void runDuplicateScan()}
            className={PRIMARY}
          >
            {dupScanning ? <Loader2 className="w-4 h-4 animate-spin" /> : <Search className="w-4 h-4" />}
            {dupScanning ? t("common.scanning") : t("disk.dup.scanBtn")}
          </button>
        </div>
      </Section>

      {dupError && <ErrorBanner message={dupError} onRetry={() => void runDuplicateScan()} />}

      {dupScanning ? (
        <div className={CARD}>
          <ScanProgress kind="duplicates" path={dupPath} />
        </div>
      ) : dupMemory === "dropped" || dupResult?.groups.length === 0 ? (
        <div className={CARD}>
          <Empty>{t(dupMemory === "dropped" ? "disk.deletedStale" : "disk.dup.noneFound")}</Empty>
        </div>
      ) : (
        dupResult && (
          <div className={CARD}>
            {dupResult.groups.map((grp) => (
              <div key={grp.sha256} className="border-t first:border-t-0 border-slate-200 dark:border-zinc-700">
                <p className={`px-4 pt-2.5 pb-1 text-xs font-semibold tabular-nums ${MUTED}`}>
                  {t("disk.dup.group")
                    .replace("{n}", fmtNumber(grp.files.length))
                    .replace("{size}", fmtBytes(grp.sizeBytes))
                    .replace("{wasted}", fmtBytes(grp.wastedBytes))}
                </p>
                <div className={LINES}>
                  {grp.files.map((file) => {
                    const checked = selectedDupPaths.has(file.path);
                    const isLastKept =
                      !checked && grp.files.every((f) => f.path === file.path || selectedDupPaths.has(f.path));
                    const isProgramFile = !file.keepRecommended && !file.autoSelect;
                    return (
                      <Row
                        key={file.path}
                        title={file.name}
                        tag={file.keepRecommended ? t("disk.dup.keepOriginal") : undefined}
                        warn={
                          isProgramFile && <span title={t("disk.dup.programHint")}>{t("disk.dup.programFile")}</span>
                        }
                        detail={file.path}
                        detailTitle={file.path}
                        checked={checked}
                        frozen={isLastKept ? t("disk.dup.lastCopy") : undefined}
                        onToggle={() => toggleDupSelect(file.path)}
                        date={fmtDateTime(file.lastModified)}
                        onOpen={() => void handleOpenExplorer(file.path)}
                      />
                    );
                  })}
                </div>
              </div>
            ))}
          </div>
        )
      )}
    </>
  );

  return (
    <div className="space-y-4">
      <PageHeader title={t("disk.title")} subtitle={t("disk.subtitle")}>
        <span className="text-xs text-slate-600 dark:text-zinc-400">{t("disk.whenDelete")}</span>
        <DeleteModeSwitch permanent={permanent} onChange={setPermanent} />
      </PageHeader>

      {drivesError && <ErrorBanner message={drivesError} onRetry={loadDrives} />}
      {error && (
        <ErrorBanner
          message={error}
          onRetry={scanPath ? () => void runScan(scanPath) : undefined}
        />
      )}

      <div className={`${CARD} grid grid-cols-[repeat(auto-fit,minmax(13rem,1fr))] gap-px !bg-slate-100 dark:!bg-zinc-800`}>
        {!drives
          ? !drivesError && <div className="h-20 bg-white dark:bg-zinc-900 animate-pulse" />
          : drives.map((d) => {
              const pct = d.totalBytes > 0 ? Math.min(100, Math.round((d.usedBytes / d.totalBytes) * 100)) : 0;
              const isSelected = activeDriveLetter === d.letter.slice(0, 2).toUpperCase();
              return (
                <button
                  key={d.letter}
                  type="button"
                  aria-pressed={isSelected}
                  onClick={() => void runScan(d.letter.endsWith("\\") ? d.letter : `${d.letter}\\`)}
                  className={`px-4 py-3 min-w-0 text-left cursor-pointer ${
                    isSelected
                      ? "bg-sky-50 dark:bg-[#0c2733]"
                      : "bg-white dark:bg-zinc-900 hover:bg-slate-50 dark:hover:bg-zinc-800"
                  }`}
                >
                  <span className="flex items-baseline gap-2">
                    <span className={`text-sm font-semibold ${STRONG}`}>{d.letter}</span>
                    <span className={`text-xs truncate ${MUTED}`}>{d.label}</span>
                  </span>
                  <span className="block my-1.5">
                    <Bar percent={pct} color={pct > 90 ? "bg-rose-500" : pct > 80 ? "bg-amber-500" : "bg-sky-500"} />
                  </span>
                  <span className={`block text-xs tabular-nums truncate ${MUTED}`}>
                    {t("dash.free")} {fmtBytes(d.freeBytes)} / {fmtBytes(d.totalBytes)}
                  </span>
                </button>
              );
            })}
      </div>

      <div className="flex flex-wrap items-center justify-between gap-3">
        <Tabs<DiskSubTab>
          active={subTab}
          onChange={setSubTab}
          tabs={[
            { id: "tree", label: t("disk.tabTree"), count: count(scanResult?.children.length) },
            { id: "growth", label: t("disk.tabGrowth") },
            { id: "large", label: t("disk.tabLarge"), count: count(scanResult?.largeFiles.length) },
            { id: "dev", label: t("disk.tabDev"), count: count(scanResult?.devJunkFolders.length) },
            { id: "duplicates", label: t("disk.tabDup"), count: count(dupResult?.duplicateGroupCount) },
          ]}
        />
        {subTab === "dev" && selectedDevPaths.size > 0 && (
          <button
            type="button"
            onClick={() => confirmDelete([...selectedDevPaths], `${t("common.delete")} (${selectedDevPaths.size})`)}
            className={DANGER}
          >
            <Trash2 className="w-4 h-4" />
            {t("disk.deleteSelectedDev")} ({selectedDevPaths.size})
          </button>
        )}
        {subTab === "duplicates" && selectedDupPaths.size > 0 && (
          <button type="button" onClick={handleDeleteDuplicates} className={DANGER}>
            <Trash2 className="w-4 h-4" />
            {t("disk.dup.deleteBtn")} ({selectedDupPaths.size})
          </button>
        )}
      </div>

      {subTab === "duplicates" ? (
        renderDuplicates()
      ) : subTab === "growth" ? (
        <>
          {scanning && (
            <div className={CARD}>
              <ScanProgress kind="disk" path={scanPath} />
            </div>
          )}
          <GrowthPanel
            currentPath={currentPath}
            scanStamp={scanResult ? String(scanCount) : ""}
            onScan={(path) => void runScan(path)}
            onOpen={(path) => void handleOpenExplorer(path)}
            onConfirm={onConfirm}
            onToast={onToast}
          />
          <SpaceHistoryPanel />
        </>
      ) : (
        <section className={CARD}>
          {currentPath && (
            <div className="px-3 py-2 flex flex-wrap items-center justify-between gap-3 border-b border-slate-100 dark:border-zinc-800">
              <div className="flex items-center gap-1 min-w-0 flex-1 overflow-x-auto">
                <IconButton
                  label={t("common.back")}
                  disabled={!parent || scanning}
                  onClick={() => parent && void runScan(parent)}
                >
                  <ArrowLeft className="w-4 h-4" />
                </IconButton>
                {breadcrumbs.map((crumb, idx) => (
                  <React.Fragment key={crumb.fullPath}>
                    {idx > 0 && <ChevronRight className={`w-3.5 h-3.5 shrink-0 ${MUTED}`} />}
                    <button
                      type="button"
                      disabled={scanning}
                      onClick={() => void runScan(crumb.fullPath)}
                      className={`px-1.5 py-1 rounded-md text-sm whitespace-nowrap cursor-pointer hover:bg-slate-100 dark:hover:bg-zinc-800 ${
                        idx === breadcrumbs.length - 1 ? `font-semibold ${STRONG}` : MUTED
                      }`}
                    >
                      {crumb.label}
                    </button>
                  </React.Fragment>
                ))}
              </div>
              <div className="flex items-center gap-2 shrink-0">
                {scanResult && (
                  <span className={`text-xs tabular-nums ${MUTED}`}>
                    {fmtBytes(scanResult.totalBytes)} · {fmtNumber(scanResult.totalFiles)}{" "}
                    {t("common.files", scanResult.totalFiles)}
                  </span>
                )}
                <IconButton label={t("common.openExplorer")} onClick={() => void handleOpenExplorer(currentPath)}>
                  <ExternalLink className="w-4 h-4" />
                </IconButton>
                <button
                  type="button"
                  disabled={scanning}
                  onClick={() => void runScan(currentPath)}
                  className={SECONDARY}
                >
                  <RefreshCw className={`w-4 h-4 ${scanning ? "animate-spin" : ""}`} />
                  {scanning ? t("common.scanning") : t("common.rescan")}
                </button>
              </div>
            </div>
          )}
          {scanning ? (
            <ScanProgress kind="disk" path={scanPath} />
          ) : !scanResult ? (
            <StartHere title={t(scanMemory === "dropped" ? "disk.deletedStale" : "disk.pickToScan")} />
          ) : (
            <div className={LINES}>
              {scanResult.unreadableDirs > 0 && (
                <p className={`px-4 py-2 text-xs ${WARN}`}>
                  {t("disk.unreadable", scanResult.unreadableDirs).replace(
                    "{n}",
                    fmtNumber(scanResult.unreadableDirs)
                  )}
                </p>
              )}
              {subTab === "tree" && (
                <div className="px-4 py-2 flex gap-1">
                  {TREE_VIEWS.map((view) => (
                    <button
                      key={view}
                      type="button"
                      aria-pressed={treeView === view}
                      onClick={() => setTreeView(view)}
                      className={`px-3 py-1 rounded-lg text-sm cursor-pointer ${
                        treeView === view
                          ? `bg-slate-100 dark:bg-zinc-800 font-semibold ${STRONG}`
                          : `${MUTED} hover:bg-slate-50 dark:hover:bg-zinc-800/50`
                      }`}
                    >
                      {t(`disk.map.${view}`)}
                    </button>
                  ))}
                </div>
              )}
              {subTab === "tree" && treeView !== "list" ? (
                <DiskMap
                  path={scanResult.rootPath}
                  stamp={String(scanCount)}
                  shape={treeView}
                  onOpen={(path) => void runScan(path)}
                />
              ) : subTab === "tree" ? (
                scanResult.children.length > 0 ? renderTree(scanResult) : <Empty>{t("disk.emptyTree")}</Empty>
              ) : subTab === "large" ? (
                scanResult.largeFiles.length > 0 ? renderLarge(scanResult) : <Empty>{t("disk.emptyLarge")}</Empty>
              ) : scanResult.devJunkFolders.length > 0 ? (
                renderDev(scanResult)
              ) : (
                <Empty>{t("disk.emptyDev")}</Empty>
              )}
            </div>
          )}
        </section>
      )}
    </div>
  );
};

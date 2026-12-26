import React, { useMemo, useState } from "react";
import { Sparkles, Trash2 } from "lucide-react";
import { AppIcon } from "../components/AppIcon";
import { ErrorBanner } from "../components/ErrorBanner";
import { PageHeader } from "../components/PageHeader";
import { WorkBadge } from "../components/WorkBadge";
import {
  Busy,
  DANGER,
  Empty,
  FIELD,
  LINK,
  Row,
  SECONDARY,
  SearchBox,
  Section,
  SelectAll,
  SubHead,
  Tabs,
  WARN,
} from "../components/ui";
import { useI18n } from "../i18n";
import {
  deletePaths,
  extractErrorMessage,
  fmtBytes,
  fmtDate,
  fmtDateTime,
  fmtNumber,
  listUwpApps,
  listWin32Apps,
  openInExplorer,
  removeUwpApps,
  scanAppLeftovers,
  uninstallWin32App,
} from "../lib/api";
import { cleanOutcome, cleanSummary, firstProblem } from "../lib/cleanResult";
import { commonText } from "../lib/commonText";
import { storeAppName, storePublisher, versionBeside } from "../lib/displayNames";
import { markFilesChanged, pageCache, usePageData, useRemembered } from "../lib/usePageData";
import type {
  ConfirmOptions,
  LeftoverItem,
  ToastAction,
  ToastKind,
  UwpApp,
  Win32App,
} from "../types/api";

interface AppsPageProps {
  onConfirm: (opts: ConfirmOptions) => void;
  onToast: (
    kind: ToastKind,
    title: string,
    detail?: string,
    action?: ToastAction
  ) => void;
}

type AppsTab = "win32" | "uwp" | "leftovers";
type Win32Filter = "all" | "rgb_hardware" | "old_or_heavy" | "conflict";
type Win32Sort = "size" | "name" | "date";

export const AppsPage: React.FC<AppsPageProps> = ({ onConfirm, onToast }) => {
  const { t } = useI18n();
  const [tab, setTab] = useRemembered<AppsTab>("apps.tab", "win32");

  const win32 = usePageData("win32", listWin32Apps, tab === "win32");
  const win32Apps = win32.data;
  const [win32Search, setWin32Search] = useState("");
  const [win32Filter, setWin32Filter] = useState<Win32Filter>("all");
  const [win32Sort, setWin32Sort] = useState<Win32Sort>("size");

  const uwp = usePageData("uwp", listUwpApps, tab === "uwp");
  const uwpApps = uwp.data;
  const [uwpSearch, setUwpSearch] = useState("");
  const [selectedUwp, setSelectedUwp] = useState<Set<string>>(new Set());

  const leftoverScan = usePageData("leftovers", scanAppLeftovers, tab === "leftovers");
  const leftovers = leftoverScan.data;
  const [leftoversSearch, setLeftoversSearch] = useState("");
  const [selectedLeftovers, setSelectedLeftovers] = useState<Set<string>>(new Set());

  const active = { win32, uwp, leftovers: leftoverScan }[tab];

  const filteredWin32 = useMemo(() => {
    if (!win32Apps) return [];
    const q = win32Search.trim().toLowerCase();
    const list = win32Apps.filter((app) => {
      if (win32Filter !== "all" && app.tag !== win32Filter) return false;
      if (!q) return true;
      return (
        app.name.toLowerCase().includes(q) ||
        app.publisher.toLowerCase().includes(q) ||
        (app.tagReason ?? "").toLowerCase().includes(q)
      );
    });
    return [...list].sort((a, b) => {
      if (win32Sort === "size") return b.sizeBytes - a.sizeBytes;
      if (win32Sort === "date") {
        return (b.installDate ?? "").localeCompare(a.installDate ?? "");
      }
      return a.name.localeCompare(b.name);
    });
  }, [win32Apps, win32Search, win32Filter, win32Sort]);

  const filteredUwp = useMemo(() => {
    if (!uwpApps) return [];
    const q = uwpSearch.trim().toLowerCase();
    const list = !q
      ? uwpApps
      : uwpApps.filter(
          (app) =>
            app.friendlyLabel.toLowerCase().includes(q) ||
            app.name.toLowerCase().includes(q) ||
            storeAppName(app.name, app.friendlyLabel).toLowerCase().includes(q) ||
            app.publisher.toLowerCase().includes(q) ||
            (app.bloatReason ?? "").toLowerCase().includes(q)
        );
    return [...list].sort(
      (a, b) => Number(b.isRecommendedBloat) - Number(a.isRecommendedBloat)
    );
  }, [uwpApps, uwpSearch]);

  const filteredLeftovers = useMemo(() => {
    if (!leftovers) return [];
    const q = leftoversSearch.trim().toLowerCase();
    if (!q) return leftovers.items;
    return leftovers.items.filter(
      (item) =>
        item.folderName.toLowerCase().includes(q) ||
        item.path.toLowerCase().includes(q) ||
        item.location.toLowerCase().includes(q) ||
        item.reason.toLowerCase().includes(q)
    );
  }, [leftovers, leftoversSearch]);

  const selectedLeftoverBytes = useMemo(() => {
    if (!leftovers) return 0;
    return leftovers.items
      .filter((i) => selectedLeftovers.has(i.path))
      .reduce((sum, i) => sum + i.sizeBytes, 0);
  }, [leftovers, selectedLeftovers]);

  const handleUninstallWin32 = (app: Win32App) => {
    onConfirm({
      title: t("apps.uninstallConfirmTitle"),
      description: t("apps.uninstallConfirmDesc"),
      items: [
        `${app.name}${app.version ? ` v${app.version}` : ""}${
          app.publisher ? ` — ${app.publisher}` : ""
        }`,
        `${t("apps.uninstallCommand")}: ${app.uninstallString}`,
        `${t("apps.uninstallSource")}: ${app.id.replace("::", "\\…\\Uninstall\\")}`,
      ],
      warningNote: app.id.startsWith("HKCU::") ? t("apps.uninstallUserNote") : undefined,
      workRelated: app.workRelated,
      workNote: t("work.uninstall"),
      confirmLabel: t("apps.uninstall"),
      tone: "warning",
      onConfirm: async () => {
        try {
          const msg = await uninstallWin32App(app);
          onToast("info", app.name, msg || t("apps.uninstall"));
          // Trình gỡ chạy ở cửa sổ riêng: người dùng quay lại SysSweep thì đọc lại danh sách
          window.addEventListener("focus", markFilesChanged, { once: true });
        } catch (err) {
          onToast("error", app.name, extractErrorMessage(err));
        }
      },
    });
  };

  const toggleUwp = (pkgFullName: string) => {
    setSelectedUwp((prev) => {
      const next = new Set(prev);
      if (next.has(pkgFullName)) next.delete(pkgFullName);
      else next.add(pkgFullName);
      return next;
    });
  };

  const selectRecommendedBloat = () => {
    if (!uwpApps) return;
    const next = new Set<string>();
    for (const app of uwpApps) {
      if (app.isRecommendedBloat) next.add(app.packageFullName);
    }
    setSelectedUwp(next);
  };

  const handleRemoveUwp = () => {
    if (!uwpApps || selectedUwp.size === 0) return;
    const targets = uwpApps.filter((a) => selectedUwp.has(a.packageFullName));
    const names = targets.map((a) => a.packageFullName);
    onConfirm({
      title: t("apps.uwpRemoveConfirmTitle"),
      description: t("apps.uwpRemoveConfirmDesc"),
      items: targets.map((a) => `${a.friendlyLabel} (${a.name})`),
      warningNote: t("apps.uwpDataWarn"),
      confirmLabel: `${t("apps.uwpRemoveSelected")} (${names.length})`,
      tone: "danger",
      onConfirm: async () => {
        try {
          const res = await removeUwpApps(names);
          if (res.removed.length > 0) {
            onToast(
              "success",
              t("apps.tabUwp"),
              t(res.failed.length > 0 ? "apps.removedPartly" : "apps.removedAll", res.removed.length)
                .replace("{n}", String(res.removed.length))
                .replace("{failed}", String(res.failed.length))
            );
          }
          if (res.failed.length > 0) {
            onToast(
              "warning",
              t("apps.removeFailed", res.failed.length).replace("{n}", String(res.failed.length)),
              res.failed.map((f) => `${f.name}: ${f.error}`).join("; ")
            );
          }
          setSelectedUwp(new Set());
          pageCache.set<UwpApp[]>("uwp", (prev) =>
            prev.filter((a) => !res.removed.includes(a.packageFullName))
          );
        } catch (err) {
          onToast("error", t("apps.uwpRemoveSelected"), extractErrorMessage(err));
        } finally {
          markFilesChanged();
        }
      },
    });
  };

  const toggleLeftover = (path: string) => {
    setSelectedLeftovers((prev) => {
      const next = new Set(prev);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  };

  const handleDeleteLeftovers = () => {
    const targets = (leftovers?.items ?? []).filter((i) => selectedLeftovers.has(i.path));
    const paths = targets.map((i) => i.path);
    if (paths.length === 0) return;
    const hasRecent = targets.some((i) => i.recentlyUsed);
    onConfirm({
      title: t("apps.leftovers.confirmTitle"),
      description: t("apps.leftovers.confirmDesc"),
      items: paths,
      confirmLabel: `${t("apps.leftovers.deleteSelected")} (${fmtBytes(selectedLeftoverBytes)})`,
      warningNote: hasRecent ? t("apps.leftovers.recentWarn") : undefined,
      tone: hasRecent ? "danger" : "warning",
      onConfirm: async () => {
        try {
          const res = await deletePaths(paths, false, true);
          const outcome = cleanOutcome(res);
          const problem = firstProblem(res);
          const summary = cleanSummary(res, t, fmtBytes, fmtNumber);
          onToast(outcome.kind, t(outcome.titleKey), problem ? `${summary}. ${problem}` : summary);
          setSelectedLeftovers(new Set());
        } catch (err) {
          onToast("error", t("apps.tabLeftovers"), extractErrorMessage(err));
        } finally {
          markFilesChanged();
        }
      },
    });
  };

  const handleOpenExplorer = async (path: string) => {
    try {
      await openInExplorer(path);
    } catch (err) {
      onToast("error", t("common.openExplorer"), extractErrorMessage(err));
    }
  };

  const headed = <T,>(
    title: string,
    items: T[],
    row: (item: T) => React.ReactNode,
    note?: React.ReactNode,
    value?: string,
    lead?: React.ReactNode
  ) =>
    items.length > 0 && (
      <React.Fragment key={title}>
        <SubHead title={`${title} (${fmtNumber(items.length)})`} note={note} value={value} lead={lead} />
        {items.map(row)}
      </React.Fragment>
    );

  /** Xếp theo dung lượng thì phần mềm không ghi dung lượng đứng riêng một nhóm ở cuối. */
  const win32Groups = (apps: Win32App[], row: (app: Win32App) => React.ReactNode) => {
    const sized = apps.filter((a) => a.sizeBytes > 0);
    if (win32Sort !== "size" || sized.length === apps.length) return apps.map(row);
    return [
      sized.map(row),
      headed(t("apps.sizeUnknown"), apps.filter((a) => a.sizeBytes === 0), row, t("apps.sizeUnknownNote")),
    ];
  };

  const leftoverGroups = (items: LeftoverItem[], row: (item: LeftoverItem) => React.ReactNode) => {
    const total = (list: LeftoverItem[]) => fmtBytes(list.reduce((sum, i) => sum + i.sizeBytes, 0));
    const all = (title: string, list: LeftoverItem[]) => (
      <SelectAll
        ids={list.map((i) => i.path)}
        selected={selectedLeftovers}
        onChange={setSelectedLeftovers}
        label={`${t("common.selectAll")}: ${title}`}
        text={t("common.selectAll")}
      />
    );
    const recent = items.filter((i) => i.recentlyUsed);
    const old = items.filter((i) => !i.recentlyUsed);
    return [
      headed(t("apps.leftovers.old"), old, row, undefined, total(old), all(t("apps.leftovers.old"), old)),
      headed(
        t("apps.leftovers.recent"),
        recent,
        row,
        <span className={WARN}>{t("apps.leftovers.recentNote")}</span>,
        total(recent),
        all(t("apps.leftovers.recent"), recent)
      ),
    ];
  };

  const count = (n?: number) => (n === undefined ? undefined : fmtNumber(n));
  const spinner = !active.error && <Busy label={t("common.loading")} />;
  const commonReason = useMemo(
    () => commonText((leftovers?.items ?? []).map((i) => i.reason)),
    [leftovers]
  );

  return (
    <div className="space-y-4">
      <PageHeader
        title={t("apps.title")}
        subtitle={t("apps.subtitle")}
        loading={active.loading}
        measuredAt={active.measuredAt}
        onRefresh={active.reload}
      />

      <Tabs<AppsTab>
        active={tab}
        onChange={setTab}
        tabs={[
          { id: "win32", label: t("apps.tabWin32"), count: count(win32Apps?.length) },
          { id: "uwp", label: t("apps.tabUwp"), count: count(uwpApps?.length) },
          { id: "leftovers", label: t("apps.tabLeftovers"), count: count(leftovers?.items.length) },
        ]}
      />

      {active.error && <ErrorBanner message={active.error} onRetry={active.reload} />}

      {tab === "win32" &&
        (!win32Apps ? (
          spinner
        ) : (
          <Section
            title={t("apps.tabWin32")}
            hint={t("apps.win32Hint")}
            actions={
              <>
                <select
                  aria-label={t("apps.filterAll")}
                  value={win32Filter}
                  onChange={(e) => setWin32Filter(e.target.value as Win32Filter)}
                  className={`${FIELD} cursor-pointer`}
                >
                  <option value="all">{t("apps.filterAll")}</option>
                  <option value="rgb_hardware">{t("apps.filterRgb")}</option>
                  <option value="old_or_heavy">{t("apps.filterHeavy")}</option>
                  <option value="conflict">{t("apps.filterConflict")}</option>
                </select>
                <select
                  aria-label={t("apps.sortSize")}
                  value={win32Sort}
                  onChange={(e) => setWin32Sort(e.target.value as Win32Sort)}
                  className={`${FIELD} cursor-pointer`}
                >
                  <option value="size">{t("apps.sortSize")}</option>
                  <option value="name">{t("apps.sortName")}</option>
                  <option value="date">{t("apps.sortDate")}</option>
                </select>
                <SearchBox value={win32Search} onChange={setWin32Search} placeholder={t("common.search")} />
              </>
            }
          >
            {filteredWin32.length === 0 ? (
              <Empty>{t("common.noData")}</Empty>
            ) : (
              win32Groups(filteredWin32, (app) => (
                <Row
                  key={app.id}
                  icon={<AppIcon name={app.name} source={app.iconSource} />}
                  title={app.name}
                  titleHint={app.name}
                  tag={
                    <>
                      {versionBeside(app.name, app.version) && `v${app.version}`}
                      {versionBeside(app.name, app.version) && app.workRelated && " · "}
                      {app.workRelated && <WorkBadge />}
                    </>
                  }
                  warn={app.tag === "conflict" ? app.tagReason : undefined}
                  detail={[
                    app.publisher !== app.name && app.publisher,
                    app.tag !== "conflict" && app.tagReason,
                  ]
                    .filter(Boolean)
                    .join(" · ")}
                  value={app.sizeBytes > 0 && fmtBytes(app.sizeBytes)}
                  date={fmtDate(app.installDate)}
                  trailing={
                    <button
                      type="button"
                      disabled={!app.uninstallString}
                      onClick={() => handleUninstallWin32(app)}
                      className={SECONDARY}
                    >
                      {t("apps.uninstall")}
                    </button>
                  }
                />
              ))
            )}
          </Section>
        ))}

      {tab === "uwp" &&
        (!uwpApps ? (
          spinner
        ) : (
          <Section
            title={t("apps.tabUwp")}
            hint={t("apps.uwpHint")}
            actions={
              <>
                {selectedUwp.size > 0 ? (
                  <>
                    <button type="button" onClick={() => setSelectedUwp(new Set())} className={`${LINK} mr-2`}>
                      {t("apps.uwpClearSelection")}
                    </button>
                    <button type="button" onClick={handleRemoveUwp} className={DANGER}>
                      <Trash2 className="w-4 h-4" />
                      {t("apps.uwpRemoveSelected")} ({selectedUwp.size})
                    </button>
                  </>
                ) : (
                  uwpApps.some((a) => a.isRecommendedBloat) && (
                    <button type="button" onClick={selectRecommendedBloat} className={SECONDARY}>
                      <Sparkles className="w-4 h-4" />
                      {t("apps.uwpSelectBloat")}
                    </button>
                  )
                )}
                <SearchBox value={uwpSearch} onChange={setUwpSearch} placeholder={t("common.search")} />
              </>
            }
          >
            {filteredUwp.length === 0 ? (
              <Empty>{t("common.noData")}</Empty>
            ) : (
              filteredUwp.map((app) => (
                <Row
                  key={app.packageFullName}
                  icon={<AppIcon name={app.friendlyLabel || app.name} source={app.iconSource} background={app.iconColor} />}
                  title={storeAppName(app.name, app.friendlyLabel || app.name)}
                  titleHint={app.name}
                  tag={`v${app.version}`}
                  warn={app.isRecommendedBloat && (app.bloatReason ?? t("apps.uwpBloatBadge"))}
                  detail={storePublisher(app.publisher, app.name)}
                  detailTitle={app.name}
                  checked={selectedUwp.has(app.packageFullName)}
                  onToggle={() => toggleUwp(app.packageFullName)}
                />
              ))
            )}
          </Section>
        ))}

      {tab === "leftovers" &&
        (!leftovers ? (
          spinner
        ) : (
          <Section
            title={`${t("apps.tabLeftovers")} (${fmtBytes(leftovers.totalBytes)})`}
            hint={t("apps.leftovers.banner")}
            actions={
              <>
                {selectedLeftovers.size > 0 && (
                  <>
                    <button type="button" onClick={() => setSelectedLeftovers(new Set())} className={`${LINK} mr-2`}>
                      {t("apps.uwpClearSelection")}
                    </button>
                    <button type="button" onClick={handleDeleteLeftovers} className={DANGER}>
                      <Trash2 className="w-4 h-4" />
                      {t("apps.leftovers.deleteSelected")} ({selectedLeftovers.size} · {fmtBytes(selectedLeftoverBytes)})
                    </button>
                  </>
                )}
                <SearchBox value={leftoversSearch} onChange={setLeftoversSearch} placeholder={t("common.search")} />
              </>
            }
          >
            {filteredLeftovers.length === 0 ? (
              <Empty>{t(leftoversSearch.trim() ? "common.noData" : "apps.leftovers.empty")}</Empty>
            ) : (
              leftoverGroups(filteredLeftovers, (item) => (
                <Row
                  key={item.id}
                  icon={<AppIcon name={item.folderName} source={""} />}
                  title={item.folderName}
                  tag={`${fmtNumber(item.fileCount)} ${t("common.files", item.fileCount)}`}
                  // Lý do giống nhau ở phần lớn hàng thì lời giới thiệu phía trên đã nói rồi
                  detail={item.reason === commonReason ? item.path : `${item.path} · ${item.reason}`}
                  detailTitle={`${item.path}\n${item.reason}`}
                  checked={selectedLeftovers.has(item.path)}
                  onToggle={() => toggleLeftover(item.path)}
                  value={fmtBytes(item.sizeBytes)}
                  date={fmtDateTime(item.lastModified)}
                  onOpen={() => void handleOpenExplorer(item.path)}
                />
              ))
            )}
          </Section>
        ))}
    </div>
  );
};

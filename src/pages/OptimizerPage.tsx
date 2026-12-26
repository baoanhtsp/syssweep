import React, { useMemo, useState } from "react";
import { ExternalLink, Lock, Shield, Trash2 } from "lucide-react";
import { AppIcon } from "../components/AppIcon";
import { ErrorBanner } from "../components/ErrorBanner";
import { PageHeader } from "../components/PageHeader";
import { useShowMore } from "../components/ShowMore";
import { WorkBadge } from "../components/WorkBadge";
import {
  BAD,
  Busy,
  Empty,
  FIELD,
  IconButton,
  LINES,
  MUTED,
  Note,
  Row,
  SECONDARY,
  STRONG,
  SearchBox,
  Section,
  SubHead,
  Switch,
  Tabs,
  WARN,
} from "../components/ui";
import { useI18n } from "../i18n";
import {
  cleanTempOrphanedSids,
  extractErrorMessage,
  fmtBytes,
  fmtDateTime,
  fmtDayMonth,
  fmtDecimal,
  fmtDurationSec,
  fmtNumber,
  fmtTime,
  getBootDiagnostics,
  listPowerPlans,
  listStartupItems,
  listThirdPartyServices,
  listThirdPartyTasks,
  listTopProcesses,
  manageScheduledTask,
  openInExplorer,
  setPowerPlan,
  setServiceStartMode,
  terminateProcess,
  toggleStartupItem,
} from "../lib/api";
import { plainName, programPath, serviceTitles } from "../lib/displayNames";
import { groupProcesses } from "../lib/processGroups";
import { serviceChangeWarnings, type ServiceMode } from "../lib/serviceChange";
import { pageCache, usePageData } from "../lib/usePageData";
import type {
  BootErrorEntry,
  ConfirmOptions,
  LiveProcessItem,
  OptimizerTab,
  PowerPlanReport,
  ScheduledTaskItem,
  ServiceItem,
  StartupItem,
  ToastAction,
  ToastKind,
} from "../types/api";

interface OptimizerPageProps {
  tab: OptimizerTab;
  onTabChange: (tab: OptimizerTab) => void;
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

const STARTUP_SCOPES = [
  "HKCU",
  "HKLM",
  "HKLM32",
  "StartupFolder",
  "CommonStartup",
  "RunOnce",
  "StoreApp",
] as const satisfies readonly StartupItem["scope"][];

const NeedsAdmin: React.FC = () => {
  const { t } = useI18n();
  return (
    <span role="img" title={t("common.adminRequired")} aria-label={t("common.adminRequired")} className="shrink-0">
      <Shield className={`w-4 h-4 ${MUTED}`} />
    </span>
  );
};

const BootEvents: React.FC<{
  title: string;
  events: BootErrorEntry[];
  readable: boolean;
}> = ({ title, events, readable }) => {
  const { t } = useI18n();
  return (
    <Section
      title={readable || events.length > 0 ? `${title} (${events.length})` : title}
      hint={
        !readable ? (
          <span className={WARN}>{t("opt.boot.eventsUnreadable")}</span>
        ) : events.length === 0 ? (
          t("opt.boot.noErrors")
        ) : undefined
      }
    >
      {events.map((err, idx) => (
        <Row
          key={`${err.eventId}-${err.timestamp}-${idx}`}
          title={err.relatedService ? `${err.provider} (${err.relatedService})` : err.provider}
          tag={`${t("opt.colEvent")} ${err.eventId}`}
          detail={err.message}
          wrap
          date={fmtDateTime(err.timestamp)}
        />
      ))}
    </Section>
  );
};

export const OptimizerPage: React.FC<OptimizerPageProps> = ({
  tab,
  onTabChange,
  isAdmin,
  onRequestElevate,
  onConfirm,
  onToast,
}) => {
  const { t } = useI18n();

  const bootData = usePageData("boot", getBootDiagnostics, tab === "boot");
  const { data: boot } = bootData;

  const startupData = usePageData("startup", listStartupItems, tab === "startup");
  const { data: startup, error: startupError } = startupData;
  const [startupSearch, setStartupSearch] = useState("");
  const [startupScope, setStartupScope] = useState<string>("all");

  const tasksData = usePageData("tasks", listThirdPartyTasks, tab === "tasks");
  const { data: tasks, error: tasksError } = tasksData;
  const [tasksSearch, setTasksSearch] = useState("");

  const servicesData = usePageData("services", listThirdPartyServices, tab === "services");
  const { data: services, error: servicesError } = servicesData;
  const [servicesSearch, setServicesSearch] = useState("");

  const powerData = usePageData("power", listPowerPlans, tab === "power");
  const { data: power } = powerData;

  const processesData = usePageData("processes", listTopProcesses, tab === "processes");
  const { data: procReport, error: procError } = processesData;
  const [procSearch, setProcSearch] = useState("");

  const active = {
    boot: bootData,
    startup: startupData,
    tasks: tasksData,
    services: servicesData,
    power: powerData,
    processes: processesData,
  }[tab];

  // Filtered lists
  const filteredStartup = useMemo(() => {
    if (!startup) return [];
    const q = startupSearch.trim().toLowerCase();
    return startup.filter((item) => {
      if (startupScope !== "all" && item.scope !== startupScope) return false;
      if (!q) return true;
      return (
        item.name.toLowerCase().includes(q) ||
        item.command.toLowerCase().includes(q) ||
        item.scope.toLowerCase().includes(q)
      );
    });
  }, [startup, startupSearch, startupScope]);

  const filteredTasks = useMemo(() => {
    if (!tasks) return [];
    const q = tasksSearch.trim().toLowerCase();
    if (!q) return tasks;
    return tasks.filter(
      (item) =>
        item.taskName.toLowerCase().includes(q) ||
        item.taskPath.toLowerCase().includes(q) ||
        item.author.toLowerCase().includes(q) ||
        item.action.toLowerCase().includes(q)
    );
  }, [tasks, tasksSearch]);

  const filteredServices = useMemo(() => {
    if (!services) return [];
    const q = servicesSearch.trim().toLowerCase();
    return services.filter(
      (svc) =>
        !q ||
        svc.name.toLowerCase().includes(q) ||
        svc.displayName.toLowerCase().includes(q) ||
        svc.pathName.toLowerCase().includes(q)
    );
  }, [services, servicesSearch]);

  const filteredProcesses = useMemo(() => {
    if (!procReport) return [];
    const q = procSearch.trim().toLowerCase();
    if (!q) return procReport.processes;
    return procReport.processes.filter(
      (p) =>
        p.name.toLowerCase().includes(q) ||
        String(p.pid).includes(q) ||
        p.path.toLowerCase().includes(q)
    );
  }, [procReport, procSearch]);

  const serviceNames = useMemo(() => serviceTitles(services ?? []), [services]);
  const processGroups = useMemo(() => groupProcesses(filteredProcesses), [filteredProcesses]);
  const { shown: shownGroups, more: moreProcesses } = useShowMore(processGroups);
  const [openPrograms, setOpenPrograms] = useState<Set<string>>(new Set());
  const toggleProgram = (key: string) => {
    const next = new Set(openPrograms);
    if (!next.delete(key)) next.add(key);
    setOpenPrograms(next);
  };

  // Actions
  const handleCleanOrphanedSids = () => {
    if (!boot || boot.tempOrphanedSids.length === 0) return;
    onConfirm({
      title: t("opt.boot.cleanSidsConfirm"),
      description: t("opt.boot.cleanSidsDesc"),
      items: boot.tempOrphanedSids,
      confirmLabel: t("opt.boot.cleanSids"),
      tone: "warning",
      onConfirm: async () => {
        try {
          const res = await cleanTempOrphanedSids();
          onToast("success", t("opt.boot.cleanSids"), res.message);
          pageCache.markAllStale();
        } catch (err) {
          onToast("error", t("opt.boot.cleanSids"), extractErrorMessage(err));
        }
      },
    });
  };

  const startupScopeLabel = (scope: StartupItem["scope"]) => t(`opt.startup.scope.${scope}`);

  const handleToggleStartup = (item: StartupItem) => {
    const nextEnabled = !item.enabled;
    onConfirm({
      title: t("opt.startup.confirmToggle"),
      description: `${item.name} (${startupScopeLabel(item.scope)}) → ${
        nextEnabled ? t("common.enabled") : t("common.disabled")
      }`,
      items: [item.command],
      warningNote:
        item.requiresAdmin && !isAdmin ? t("common.adminRequired") : undefined,
      workRelated: item.workRelated && !nextEnabled,
      confirmLabel: nextEnabled ? t("opt.tasks.enable") : t("opt.tasks.disable"),
      tone: nextEnabled ? "primary" : "warning",
      onConfirm: async () => {
        try {
          const updated = await toggleStartupItem(item.id, nextEnabled);
          pageCache.set<StartupItem[]>("startup", (prev) =>
            prev.map((s) => (s.id === updated.id ? updated : s))
          );
          pageCache.markAllStale();
          onToast(
            "success",
            updated.name,
            updated.enabled ? t("common.enabled") : t("common.disabled")
          );
        } catch (err) {
          onToast("error", item.name, extractErrorMessage(err));
        }
      },
    });
  };

  const handleTaskAction = (
    task: ScheduledTaskItem,
    action: "disable" | "enable" | "delete"
  ) => {
    const label =
      action === "delete"
        ? t("common.delete")
        : action === "enable"
        ? t("opt.tasks.enable")
        : t("opt.tasks.disable");
    const isDelete = action === "delete";
    onConfirm({
      title: isDelete ? t("opt.tasks.confirmDelete") : t("opt.tasks.confirmAction"),
      description: `${label}: ${task.taskName}`,
      items: [`${task.taskPath}${task.taskName}`, task.action].filter(Boolean),
      warningNote: !isDelete
        ? undefined
        : task.needsPassword
        ? t("opt.tasks.deletePasswordNote")
        : t("opt.tasks.deleteNote"),
      workRelated: task.workRelated && action !== "enable",
      confirmLabel: label,
      tone: action === "delete" ? "danger" : action === "disable" ? "warning" : "primary",
      onConfirm: async () => {
        try {
          const msg = await manageScheduledTask(task.taskPath, task.taskName, action);
          onToast("success", task.taskName, msg || label);
          if (isDelete) {
            pageCache.set<ScheduledTaskItem[]>("tasks", (prev) =>
              prev.filter((x) => x.taskPath !== task.taskPath || x.taskName !== task.taskName)
            );
          }
          pageCache.markAllStale();
        } catch (err) {
          onToast("error", task.taskName, extractErrorMessage(err));
        }
      },
    });
  };

  const taskStateLabel = ({ state }: ScheduledTaskItem) =>
    state === "Ready" || state === "Running" || state === "Disabled" || state === "Queued"
      ? t(`opt.task.state.${state}`)
      : state;

  const serviceModeLabel = (mode: string) =>
    mode === "Auto" || mode === "Manual" || mode === "Disabled"
      ? t(`opt.svc.mode.${mode}`)
      : mode;

  const serviceStateLabel = (state: string) =>
    state === "Running" || state === "Stopped" ? t(`opt.svc.state.${state}`) : state;

  const handleServiceMode = (svc: ServiceItem, startMode: ServiceMode) => {
    const stopNow = startMode === "Disabled" && svc.state === "Running";
    const notes = {
      admin: `${t("common.adminRequired")}.`,
      disable: t("opt.svc.disableNote"),
      stopNow: t("opt.svc.stopNowLabel"),
      dependents: t("opt.svc.dependentsNote"),
    };
    const warnings = serviceChangeWarnings({
      mode: startMode,
      isRunning: svc.state === "Running",
      dependentCount: svc.runningDependents.length,
      isAdmin,
    });
    const newMode = serviceModeLabel(startMode);
    const stopsWork =
      stopNow &&
      (services ?? []).some(
        (s) =>
          s.workRelated &&
          (svc.runningDependents.includes(s.name) || svc.runningDependents.includes(s.displayName))
      );
    onConfirm({
      title: t("opt.svc.confirmTitle"),
      description: `${svc.displayName} (${svc.name}): ${serviceModeLabel(svc.startMode)} → ${newMode}`,
      items: [
        svc.pathName,
        ...(stopNow
          ? svc.runningDependents.map((name) => `${t("opt.svc.dependentsItem")}: ${name}`)
          : []),
      ].filter(Boolean),
      warningNote: warnings.map((w) => notes[w]).join(" ") || undefined,
      workRelated: (svc.workRelated && startMode !== "Auto") || stopsWork,
      confirmLabel: stopNow ? `${newMode} ${t("opt.svc.andStop")}` : newMode,
      tone: startMode === "Disabled" ? "danger" : "warning",
      onConfirm: async () => {
        try {
          const updated = await setServiceStartMode(svc.name, startMode, stopNow);
          pageCache.set<ServiceItem[]>("services", (prev) =>
            prev.map((s) => (s.name === updated.name ? updated : s))
          );
          pageCache.markAllStale();
          if (updated.stopError) {
            onToast(
              "warning",
              updated.displayName,
              `${t("opt.svc.stopFailed")}: ${updated.stopError}`
            );
          } else {
            onToast(
              "success",
              updated.displayName,
              `${serviceModeLabel(updated.startMode)} (${serviceStateLabel(updated.state)})`
            );
          }
        } catch (err) {
          onToast("error", svc.displayName, extractErrorMessage(err));
        }
      },
    });
  };

  const handleSwitchPowerPlan = (guid: string, name: string) => {
    onConfirm({
      title: t("opt.power.confirmSwitch"),
      description: name,
      confirmLabel: t("common.confirm"),
      tone: "primary",
      onConfirm: async () => {
        try {
          const updated = await setPowerPlan(guid);
          pageCache.set<PowerPlanReport>("power", () => updated);
          pageCache.markAllStale();
          onToast("success", t("dash.powerPlan"), name);
        } catch (err) {
          onToast("error", t("dash.powerPlan"), extractErrorMessage(err));
        }
      },
    });
  };

  const handleTerminateProcess = (proc: LiveProcessItem) => {
    if (proc.isProtectedSystem || !proc.startedAt) return;
    onConfirm({
      title: t("opt.proc.confirmKillTitle"),
      description: t("opt.proc.confirmKillDesc"),
      items: [
        `${proc.name} (PID ${proc.pid}) — CPU ${fmtDecimal(proc.cpuPercent, 1)}% • RAM ${fmtNumber(proc.ramMb)} MB`,
        proc.path,
      ].filter(Boolean),
      workRelated: proc.workRelated,
      confirmLabel: t("opt.proc.terminate"),
      tone: "danger",
      onConfirm: async () => {
        try {
          const msg = await terminateProcess(proc);
          onToast("success", `${proc.name} (#${proc.pid})`, msg || t("opt.proc.terminate"));
          pageCache.markAllStale();
        } catch (err) {
          onToast("error", proc.name, extractErrorMessage(err));
        }
      },
    });
  };

  const handleOpenProcessLocation = async (path: string) => {
    if (!path) return;
    try {
      await openInExplorer(path);
    } catch (err) {
      onToast("error", t("opt.proc.openLocation"), extractErrorMessage(err));
    }
  };

  const maxWelcome = useMemo(() => {
    if (!boot || boot.welcomeHistory.length === 0) return 30;
    return Math.max(
      15,
      ...boot.welcomeHistory.map((w) => w.durationSeconds)
    );
  }, [boot]);

  const loadCells = ({ cpuPercent, ramMb }: { cpuPercent: number; ramMb: number }) => (
    <>
      <span className={`w-24 shrink-0 text-right text-sm tabular-nums ${cpuPercent >= 10 ? `font-semibold ${WARN}` : MUTED}`}>
        CPU {fmtDecimal(cpuPercent, 1)}%
      </span>
      <span className={`w-20 shrink-0 text-right text-sm tabular-nums ${MUTED}`}>{fmtBytes(ramMb * 1024 * 1024)}</span>
    </>
  );

  /** `nested`: nằm trong nhóm cùng chương trình, tên và đường dẫn đã có ở hàng của nhóm. */
  const processRow = (proc: LiveProcessItem, nested = false) => {
  const locked = proc.isProtectedSystem || !proc.startedAt;
  return (
    <Row
      key={`${proc.pid}-${proc.name}`}
      icon={!nested && <AppIcon name={proc.name} source={proc.path} />}
      title={nested ? `PID ${proc.pid}` : proc.name}
      tag={!nested && proc.workRelated && <WorkBadge />}
      warn={
        proc.isImpostor && (
          <span title={t("opt.proc.impostorTip")} className={`font-semibold ${BAD}`}>
            {t("opt.proc.impostor")}
          </span>
        )
      }
      detail={!nested && `PID ${proc.pid}${proc.path && ` · ${proc.path}`}`}
      detailTitle={proc.path}
    >
      {loadCells(proc)}
      <IconButton
        label={t("opt.proc.openLocation")}
        disabled={!proc.path}
        onClick={() => void handleOpenProcessLocation(proc.path)}
      >
        <ExternalLink className="w-4 h-4" />
      </IconButton>
      <span className="w-16 shrink-0 flex justify-center">
        {locked ? (
          <span
            role="img"
            title={t(proc.isProtectedSystem ? "opt.proc.protectedTip" : "opt.proc.noAccessTip")}
            aria-label={t(proc.isProtectedSystem ? "opt.proc.protectedTip" : "opt.proc.noAccessTip")}
          >
            <Lock className="w-4 h-4 text-slate-400 dark:text-zinc-500" />
          </span>
        ) : (
          <button type="button" onClick={() => handleTerminateProcess(proc)} className={SECONDARY}>
            {t("opt.proc.terminate")}
          </button>
        )}
      </span>
    </Row>
  );
  };

  const headed = <T,>(title: string, items: T[], row: (item: T) => React.ReactNode) =>
    items.length > 0 && (
      <React.Fragment key={title}>
        <SubHead title={`${title} (${fmtNumber(items.length)})`} />
        {items.map(row)}
      </React.Fragment>
    );

  const onOffGroups = <T extends { enabled: boolean }>(items: T[], row: (item: T) => React.ReactNode) => [
    headed(t("common.enabled"), items.filter((x) => x.enabled), row),
    headed(t("common.disabled"), items.filter((x) => !x.enabled), row),
  ];

  const serviceGroups = (items: ServiceItem[], row: (svc: ServiceItem) => React.ReactNode) => {
    const normal = items.filter((x) => !x.isErrorProne);
    return [
      headed(t("opt.svc.groupHeavy"), items.filter((x) => x.isErrorProne), row),
      headed(t("opt.svc.groupRunning"), normal.filter((x) => x.state === "Running"), row),
      headed(t("opt.svc.groupStopped"), normal.filter((x) => x.state !== "Running"), row),
    ];
  };

  const spinner = <Busy label={t("common.loading")} />;
  const errorBanner = active.error && (
    <ErrorBanner
      message={active.error}
      onRetry={active.reload}
      showElevate={!isAdmin}
      onElevate={onRequestElevate}
    />
  );
  /** Danh sách trống: chưa đọc được thì nói rõ, đừng để người dùng tưởng là không có gì. */
  const emptyList = (loaded: boolean, key: "opt.startup.empty" | "opt.tasks.empty" | "opt.svc.empty" | "opt.proc.empty") => (
    <Empty>{t(loaded ? key : "common.unchecked")}</Empty>
  );

  return (
    <div className="space-y-4">
      <PageHeader
        title={t("opt.title")}
        subtitle={t("opt.subtitle")}
        loading={active.loading}
        measuredAt={active.measuredAt}
        onRefresh={active.reload}
      />

      <Tabs<OptimizerTab>
        active={tab}
        onChange={onTabChange}
        tabs={[
          { id: "boot", label: t("opt.tabBoot") },
          { id: "startup", label: t("opt.tabStartup") },
          { id: "tasks", label: t("opt.tabTasks") },
          { id: "services", label: t("opt.tabServices") },
          { id: "power", label: t("opt.tabPower") },
          { id: "processes", label: t("opt.tabProcesses") },
        ]}
      />

      {errorBanner}

      {tab === "boot" &&
        (boot ? (
          <>
            <Section
              title={
                <>
                  {t("opt.boot.latestWelcome")}:{" "}
                  <span
                    className={
                      boot.latestWelcomeSeconds === null || boot.latestWelcomeSeconds < 10
                        ? ""
                        : boot.latestWelcomeSeconds <= 30
                        ? WARN
                        : BAD
                    }
                  >
                    {fmtDurationSec(boot.latestWelcomeSeconds)}
                  </span>
                </>
              }
              hint={t("opt.boot.hint")
                .replace("{time}", fmtDateTime(boot.lastBootTime))
                .replace("{legend}", t("opt.boot.chartLegend"))}
            >
              {boot.welcomeHistory.length === 0 ? (
                <Empty>{t("common.noData")}</Empty>
              ) : (
                <div className="px-4 pt-4 pb-3" role="img" aria-label={t("opt.boot.chartTitle")}>
                  <div className="flex items-end gap-3">
                    {boot.welcomeHistory.slice(-12).map((entry, idx) => (
                      <div
                        key={`${entry.timestamp}-${idx}`}
                        title={`${fmtDateTime(entry.timestamp)} — ${fmtDurationSec(entry.durationSeconds)}`}
                        className={`flex-1 min-w-0 text-center text-xs tabular-nums ${MUTED}`}
                      >
                        {fmtDecimal(entry.durationSeconds, entry.durationSeconds < 10 ? 1 : 0)}
                        <div className="mt-1 h-20 flex items-end border-b border-slate-200 dark:border-zinc-800">
                          <div
                            className={`mx-auto w-full max-w-10 rounded-t-md ${
                              entry.status === "fast" || entry.durationSeconds < 10
                                ? "bg-emerald-500"
                                : entry.status === "warn" || entry.durationSeconds <= 30
                                ? "bg-amber-500"
                                : "bg-rose-500"
                            }`}
                            style={{ height: `${Math.max(6, Math.min(100, (entry.durationSeconds / maxWelcome) * 100))}%` }}
                          />
                        </div>
                        <div className="mt-1 truncate">{fmtDayMonth(entry.timestamp)}</div>
                        <div className="truncate">{fmtTime(Date.parse(entry.timestamp))}</div>
                      </div>
                    ))}
                  </div>
                </div>
              )}
            </Section>

            <Section
              title={t("opt.boot.aclTitle")}
              hint={t("opt.boot.tempAcl")
                .replace("{n}", fmtNumber(boot.tempAclCount))
                .replace("{path}", boot.tempPath)
                .replace("{m}", fmtNumber(boot.tempOrphanedSids.length))}
              actions={
                boot.tempOrphanedSids.length > 0 && (
                  <button type="button" onClick={handleCleanOrphanedSids} className={SECONDARY}>
                    <Trash2 className="w-4 h-4" />
                    {t("opt.boot.cleanSids")}
                  </button>
                )
              }
            >
              {boot.tempOrphanedSids.length > 0 && (
                <p className={`px-4 py-2 text-xs font-mono break-all max-h-32 overflow-y-auto ${MUTED}`}>
                  {boot.tempOrphanedSids.join(", ")}
                </p>
              )}
            </Section>

            <BootEvents title={t("opt.boot.errorsTitle")} events={boot.bootErrors} readable={boot.eventsReadable} />
            {boot.runtimeErrors.length > 0 && (
              <BootEvents
                title={t("opt.boot.runtimeTitle")}
                events={boot.runtimeErrors}
                readable={boot.eventsReadable}
              />
            )}
          </>
        ) : (
          active.loading && spinner
        ))}

      {tab === "startup" &&
        (!startup && !startupError ? (
          spinner
        ) : (
          <Section
            title={t("opt.tabStartup")}
            hint={t("opt.startup.hint")}
            actions={
              <>
                <select
                  aria-label={t("common.all")}
                  value={startupScope}
                  onChange={(e) => setStartupScope(e.target.value)}
                  className={`${FIELD} cursor-pointer`}
                >
                  {["all" as const, ...STARTUP_SCOPES.filter((sc) => startup?.some((s) => s.scope === sc))].map((sc) => (
                    <option key={sc} value={sc}>
                      {sc === "all" ? t("common.all") : startupScopeLabel(sc)}
                    </option>
                  ))}
                </select>
                <SearchBox value={startupSearch} onChange={setStartupSearch} placeholder={t("common.search")} />
              </>
            }
          >
            {filteredStartup.length === 0
              ? emptyList(!!startup, "opt.startup.empty")
              : onOffGroups(filteredStartup, (item) => (
                  <Row
                    key={item.id}
                    icon={<AppIcon name={item.name} source={item.command} />}
                    title={plainName(item.name)}
                    titleHint={item.name}
                    tag={
                      <>
                        {item.category !== "app" && `${t(`opt.startup.cat.${item.category}`)} · `}
                        {startupScopeLabel(item.scope)}
                        {item.workRelated && (
                          <>
                            {" · "}
                            <WorkBadge />
                          </>
                        )}
                      </>
                    }
                    warn={item.missing && t("opt.missing")}
                    detail={programPath(item.command)}
                    detailTitle={item.command}
                  >
                    {item.canToggle && item.requiresAdmin && !isAdmin && <NeedsAdmin />}
                    {item.canToggle ? (
                      <Switch on={item.enabled} label={item.name} onClick={() => handleToggleStartup(item)} />
                    ) : (
                      <span
                        title={t(item.scope === "RunOnce" ? "opt.startup.viewOnlyRunOnce" : "opt.startup.viewOnlyStore")}
                        className={`shrink-0 text-xs ${MUTED}`}
                      >
                        {t("opt.startup.viewOnly")}
                      </span>
                    )}
                  </Row>
                ))}
          </Section>
        ))}

      {tab === "tasks" &&
        (!tasks && !tasksError ? (
          spinner
        ) : (
          <Section
            title={t("opt.tabTasks")}
            hint={t("opt.tasks.hint")}
            actions={<SearchBox value={tasksSearch} onChange={setTasksSearch} placeholder={t("common.search")} />}
          >
            {filteredTasks.length === 0
              ? emptyList(!!tasks, "opt.tasks.empty")
              : onOffGroups(filteredTasks, (task) => (
                  <Row
                    key={`${task.taskPath}${task.taskName}`}
                    icon={<AppIcon name={task.taskName} source={task.action} />}
                    title={plainName(task.taskName, task.action)}
                    titleHint={`${task.taskPath}${task.taskName}`}
                    tag={
                      <>
                        {[
                          task.state === "Ready" || !task.enabled ? "" : taskStateLabel(task),
                          // Tác giả dạng "MÁY\\người dùng" chỉ là tài khoản đang dùng, không cho biết gì thêm
                          task.author.includes("\\") ? "" : task.author,
                        ]
                          .filter(Boolean)
                          .join(" · ")}
                        {task.workRelated && (
                          <>
                            {" "}
                            <WorkBadge />
                          </>
                        )}
                      </>
                    }
                    warn={task.missing && t("opt.missing")}
                    detail={programPath(task.action) || "—"}
                    detailTitle={task.action}
                  >
                    <Switch
                      on={task.enabled}
                      label={`${t(task.enabled ? "opt.tasks.disable" : "opt.tasks.enable")} ${task.taskName}`}
                      onClick={() => handleTaskAction(task, task.enabled ? "disable" : "enable")}
                    />
                    <IconButton
                      danger
                      label={`${t("common.delete")} ${task.taskName}`}
                      onClick={() => handleTaskAction(task, "delete")}
                    >
                      <Trash2 className="w-4 h-4" />
                    </IconButton>
                  </Row>
                ))}
          </Section>
        ))}

      {tab === "services" &&
        (!services && !servicesError ? (
          spinner
        ) : (
          <Section
            title={t("opt.tabServices")}
            hint={t("opt.svc.hint")}
            actions={
              <SearchBox value={servicesSearch} onChange={setServicesSearch} placeholder={t("common.search")} />
            }
          >
            {filteredServices.length === 0
              ? emptyList(!!services, "opt.svc.empty")
              : serviceGroups(filteredServices, (svc) => (
                  <Row
                    key={svc.name}
                    icon={<AppIcon name={svc.displayName} source={svc.pathName} />}
                    title={serviceNames.get(svc.name) ?? svc.displayName}
                    titleHint={svc.name}
                    tag={
                      <>
                        {/* Nhóm bên dưới đã chia theo đang chạy và đã dừng */}
                        {svc.isErrorProne && serviceStateLabel(svc.state)}
                        {svc.workRelated && <WorkBadge />}
                      </>
                    }
                    // Chỉ tô vàng dịch vụ hay lỗi; lời nhắc thường để chữ xám
                    warn={svc.isErrorProne ? svc.note : undefined}
                    detail={[!svc.isErrorProne && svc.note, programPath(svc.pathName)].filter(Boolean).join(" · ")}
                    detailTitle={`${svc.name}\n${svc.pathName}`}
                  >
                    <select
                      aria-label={svc.displayName}
                      value={svc.startMode}
                      onChange={(e) => handleServiceMode(svc, e.target.value as ServiceMode)}
                      className={`${FIELD} shrink-0 cursor-pointer`}
                    >
                      {[...new Set([svc.startMode, "Auto", "Manual", "Disabled"])].map((mode) => (
                        <option key={mode} value={mode}>
                          {serviceModeLabel(mode)}
                        </option>
                      ))}
                    </select>
                  </Row>
                ))}
          </Section>
        ))}

      {tab === "power" &&
        (power ? (
          <>
            {power.highIdleHeatWarning && (
              <Note>
                <strong>{t("opt.power.heatTitle")}.</strong> {t("opt.power.heatDesc")}
              </Note>
            )}
            <Section
              title={t("opt.power.title")}
              hint={t("opt.power.hint")
                .replace("{min}", String(power.minProcessorStateAc))
                .replace("{max}", String(power.maxProcessorStateAc))}
            >
              {power.plans.map((plan) => (
                <button
                  key={plan.guid}
                  type="button"
                  disabled={plan.active}
                  onClick={() => handleSwitchPowerPlan(plan.guid, plan.name)}
                  className={`w-full px-4 py-3 flex items-center gap-3 text-left text-sm ${
                    plan.active ? "cursor-default" : "hover:bg-slate-50 dark:hover:bg-zinc-800/40 cursor-pointer"
                  }`}
                >
                  <span
                    className={`w-4 h-4 rounded-full shrink-0 ${
                      plan.active
                        ? "border-[5px] border-sky-700 dark:border-sky-400"
                        : "border-2 border-slate-300 dark:border-zinc-600"
                    }`}
                  />
                  <span className={`font-medium ${STRONG}`}>{plan.name}</span>
                  {plan.active && <span className={`text-xs ${MUTED}`}>{t("common.active")}</span>}
                </button>
              ))}
            </Section>
          </>
        ) : (
          active.loading && spinner
        ))}

      {tab === "processes" &&
        (!procReport && !procError ? (
          spinner
        ) : (
          <>
            {procReport?.highCpuAlert && (
              <Note>
                <strong>{t("opt.proc.highCpuTitle")}</strong> {procReport.highCpuAlert}
              </Note>
            )}
            <Section
              title={t("opt.tabProcesses")}
              hint={
                procReport &&
                t("opt.proc.hint")
                  .replace("{cpu}", fmtDecimal(procReport.totalCpuPercent, 1))
                  .replace("{used}", fmtDecimal(procReport.ramUsedGb, 1))
                  .replace("{total}", fmtDecimal(procReport.ramTotalGb, 1))
              }
              actions={<SearchBox value={procSearch} onChange={setProcSearch} placeholder={t("common.search")} />}
            >
              {filteredProcesses.length === 0
                ? emptyList(!!procReport, "opt.proc.empty")
                : shownGroups.map((g) => {
                    if (g.items.length === 1) return processRow(g.items[0]);
                    const [first] = g.items;
                    const open = openPrograms.has(g.key);
                    return (
                      <div key={g.key}>
                        <Row
                          icon={<AppIcon name={first.name} source={first.path} />}
                          title={first.name}
                          tag={
                            <>
                              {t("opt.proc.count").replace("{n}", fmtNumber(g.items.length))}
                              {g.items.some((p) => p.workRelated) && (
                                <>
                                  {" · "}
                                  <WorkBadge />
                                </>
                              )}
                            </>
                          }
                          detail={first.path}
                          detailTitle={first.path}
                          expanded={open}
                          onExpand={() => toggleProgram(g.key)}
                        >
                          {loadCells(g)}
                          {/* Chừa chỗ hai nút của hàng lẻ để cột CPU, RAM thẳng nhau */}
                          <span className="w-19 shrink-0" />
                        </Row>
                        {open && (
                          <div className={`pl-10 bg-slate-50/50 dark:bg-zinc-800/20 border-t border-slate-100 dark:border-zinc-800 ${LINES}`}>
                            {g.items.map((p) => processRow(p, true))}
                          </div>
                        )}
                      </div>
                    );
                  })}
              {moreProcesses}
            </Section>
          </>
        ))}
    </div>
  );
};

import React, { useEffect, useState } from "react";
import {
  AlertCircle,
  AlertTriangle,
  ArrowRight,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Download,
  FileClock,
  FileJson,
  HeartPulse,
  Info,
  ListChecks,
  Loader2,
  LogIn,
  RefreshCw,
  ShieldCheck,
  TriangleAlert,
  X,
  Zap,
  type LucideIcon,
} from "lucide-react";
import { AppIcon } from "../components/AppIcon";
import { CareDialog } from "../components/CareDialog";
import { DiskDonut } from "../components/dashboard/DiskDonut";
import { FreedByMonth } from "../components/dashboard/FreedByMonth";
import { LiveCharts } from "../components/dashboard/LiveCharts";
import { NewAutostart } from "../components/dashboard/NewAutostart";
import { ScoreRing } from "../components/dashboard/ScoreRing";
import { ErrorBanner } from "../components/ErrorBanner";
import { IconTile } from "../components/IconTile";
import { PageHeader } from "../components/PageHeader";
import { ReclaimCard } from "../components/ReclaimCard";
import { BAD, CARD, IconButton, LINK, MUTED, Note, PRIMARY, SECONDARY, STRONG, Section, WARN } from "../components/ui";
import { WorkBadge } from "../components/WorkBadge";
import { useI18n } from "../i18n";
import {
  cleanTempOrphanedSids,
  exportHealthReport,
  extractErrorMessage,
  fmtBytes,
  fmtDecimal,
  fmtDurationSec,
  fmtNumber,
  getCleanHistory,
  getSystemOverview,
  listTopProcesses,
  openInExplorer,
  runQuickClean,
  setAlertIgnored,
} from "../lib/api";
import { cleanSummary, junkOutcome } from "../lib/cleanResult";
import { moveAlert, sortAlerts } from "../lib/healthAlerts";
import { checkTone, type StatusTone } from "../lib/protection";
import { quickFixes, quickFixOf, type QuickFix } from "../lib/quickFix";
import { markFilesChanged, pageCache, usePageData } from "../lib/usePageData";
import type {
  ConfirmOptions,
  PageTab,
  OverviewAlert,
  PageId,
  SystemOverview,
  ToastAction,
  ToastKind,
} from "../types/api";

interface DashboardPageProps {
  onNavigate: (page: PageId, tab?: PageTab | null) => void;
  onAdminDetected: (isAdmin: boolean) => void;
  onRequestElevate: () => void;
  onConfirm: (opts: ConfirmOptions) => void;
  onToast: (
    kind: ToastKind,
    title: string,
    detail?: string,
    action?: ToastAction
  ) => void;
}

/** Tình trạng bình thường thì để màu chữ thường, chỉ tô khi cần để ý. */
const TONE_CLASS: Record<StatusTone, string> = { good: STRONG, bad: BAD, neutral: MUTED };

const Metric: React.FC<{
  icon: LucideIcon;
  tile: string;
  label: string;
  value: React.ReactNode;
  tone?: string;
  note: React.ReactNode;
  onClick: () => void;
}> = ({ icon, tile, label, value, tone = STRONG, note, onClick }) => (
  <button
    type="button"
    onClick={onClick}
    className="w-full px-5 py-2.5 flex items-center gap-3.5 text-left hover:bg-slate-50/80 dark:hover:bg-zinc-800/40 cursor-pointer"
  >
    <IconTile icon={icon} tile={tile} size="sm" />
    <span className="min-w-0 flex-1">
      <span className={`block text-sm font-medium truncate ${STRONG}`}>{label}</span>
      <span className={`block text-xs truncate tabular-nums ${MUTED}`}>{note}</span>
    </span>
    <span className={`max-w-[45%] text-sm font-semibold tabular-nums truncate ${tone}`}>{value}</span>
    <ChevronRight className={`w-4 h-4 shrink-0 ${MUTED}`} />
  </button>
);

const GB = 1024 ** 3;

export const DashboardPage: React.FC<DashboardPageProps> = ({
  onNavigate,
  onAdminDetected,
  onRequestElevate,
  onConfirm,
  onToast,
}) => {
  const { t } = useI18n();
  const overview = usePageData("overview", getSystemOverview);
  const { data, loading, error } = overview;
  const { data: cleanHistory, reload: reloadHistory } = usePageData(
    "history",
    getCleanHistory,
    data !== null
  );
  const processes = usePageData("processes", listTopProcesses, data !== null);
  const procReport = processes.data;
  const [exportingFormat, setExportingFormat] = useState<"html" | "json" | null>(null);
  const [movingAlert, setMovingAlert] = useState<string | null>(null);
  const [showIgnored, setShowIgnored] = useState(false);
  const [caring, setCaring] = useState(false);

  useEffect(() => {
    if (data) onAdminDetected(data.isAdmin);
  }, [data, onAdminDetected]);

  const refresh = () => {
    overview.reload();
    reloadHistory();
    processes.reload();
  };

  const handleIgnore = async (alert: OverviewAlert, ignored: boolean) => {
    setMovingAlert(alert.id);
    try {
      await setAlertIgnored(alert.id, ignored);
      pageCache.set<SystemOverview>("overview", (prev) => moveAlert(prev, alert.id, ignored));
    } catch (err) {
      onToast("error", alert.title, extractErrorMessage(err));
    } finally {
      setMovingAlert(null);
    }
  };

  const handleQuickFix = (fixes: QuickFix[]) => {
    onConfirm({
      title: t("dash.fixTitle"),
      description: t(fixes.includes("temp") ? "dash.fixDesc" : "opt.boot.cleanSidsDesc"),
      items: fixes.map((fix) => t(fix === "temp" ? "dash.fixTemp" : "dash.fixSids")),
      confirmLabel: t("dash.fixNow"),
      tone: "primary",
      onConfirm: async () => {
        // Mỗi việc báo kết quả riêng: một việc lỗi thì việc kia vẫn chạy
        for (const fix of fixes) {
          try {
            if (fix === "sids") {
              onToast("success", t("opt.boot.cleanSids"), (await cleanTempOrphanedSids()).message);
            } else {
              const res = await runQuickClean(["user_temp"], false, 24);
              const outcome = junkOutcome(res);
              onToast(outcome.kind, t(outcome.titleKey), cleanSummary(res, t, fmtBytes, fmtNumber));
            }
          } catch (err) {
            onToast("error", t(fix === "temp" ? "dash.fixTemp" : "opt.boot.cleanSids"), extractErrorMessage(err));
          }
        }
        markFilesChanged();
        refresh();
      },
    });
  };

  const handleExport = async (format: "html" | "json") => {
    setExportingFormat(format);
    try {
      const res = await exportHealthReport(format);
      onToast(
        "success",
        t("common.exportSuccess"),
        `${res.filePath} (${fmtBytes(res.sizeBytes)})`,
        {
          label: t("common.openFolder"),
          onClick: () => {
            void openInExplorer(res.filePath).catch((err) => {
              onToast("error", t("common.openFolder"), extractErrorMessage(err));
            });
          },
        }
      );
    } catch (err) {
      onToast("error", t("common.exportHtml"), extractErrorMessage(err));
    } finally {
      setExportingFormat(null);
    }
  };

  const score = Math.round(data?.healthScore ?? 0);
  const scoreTone =
    score >= 85
      ? { color: "#10b981", label: t("dash.health.great") }
      : score >= 70
      ? { color: "#0ea5e9", label: t("dash.health.good") }
      : score >= 50
      ? { color: "#f59e0b", label: t("dash.health.fair") }
      : { color: "#f43f5e", label: t("dash.health.poor") };

  const welcome = data?.lastWelcomeSeconds ?? null;
  const ALERT_ICON = {
    danger: <AlertCircle className={`w-4 h-4 shrink-0 ${BAD}`} />,
    warn: <AlertTriangle className={`w-4 h-4 shrink-0 ${WARN}`} />,
    info: <Info className={`w-4 h-4 shrink-0 ${MUTED}`} />,
  };

  const antivirusTone = checkTone(data?.antivirusState ?? "unknown");
  const firewallTone = checkTone(data?.firewallState ?? "unknown");
  const antivirusText = !data
    ? ""
    : data.antivirusState === "unknown"
    ? t("dash.antivirusUnknown")
    : data.antivirusState === "off"
    ? t("dash.defenderOff")
    : data.otherAntivirus.length > 0
    ? `${t("dash.protectedBy")} ${data.otherAntivirus.join(", ")}`
    : t("dash.defenderOn");
  const fixes = quickFixes(data?.alerts ?? []);
  const bootUnknown = data !== null && !data.bootEventsReadable && data.bootErrorCount === 0;

  return (
    <div className="space-y-4">
      <PageHeader
        title={t("dash.title")}
        subtitle={data ? `${data.computerName} • ${data.osName}` : t("dash.subtitle")}
        loading={loading}
        measuredAt={overview.measuredAt}
        onRefresh={refresh}
      >
        {(["html", "json"] as const).map((format) => {
          const Icon = format === "html" ? Download : FileJson;
          return (
            <button
              key={format}
              type="button"
              onClick={() => void handleExport(format)}
              disabled={exportingFormat !== null}
              className="inline-flex items-center gap-1.5 px-3 py-2 rounded-xl text-xs font-medium text-slate-700 dark:text-zinc-200 hover:bg-slate-200/60 dark:hover:bg-zinc-800 transition-colors cursor-pointer disabled:opacity-50 whitespace-nowrap"
            >
              {exportingFormat === format ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin" />
              ) : (
                <Icon className="w-3.5 h-3.5" />
              )}
              <span>{t(format === "html" ? "common.exportHtml" : "common.exportJson")}</span>
            </button>
          );
        })}
      </PageHeader>

      {error && (
        <ErrorBanner
          message={error}
          onRetry={refresh}
          showElevate={!data?.isAdmin}
          onElevate={onRequestElevate}
        />
      )}

      {loading && !data ? (
        <div className="space-y-4 animate-pulse">
          <div className="h-56 rounded-2xl bg-slate-200/70 dark:bg-zinc-800/70" />
          <div className="grid grid-cols-2 lg:grid-cols-4 gap-3">
            {Array.from({ length: 8 }).map((_, i) => (
              <div key={i} className="h-24 rounded-2xl bg-slate-200/70 dark:bg-zinc-800/70" />
            ))}
          </div>
        </div>
      ) : data ? (
        <>
          <section className={`${CARD} p-6 flex flex-wrap items-center gap-x-8 gap-y-6`}>
            <ScoreRing score={score} color={scoreTone.color} label={t("dash.healthScore")} />
            <div className="min-w-0 flex-1 basis-72">
              <p className={`text-sm ${MUTED}`}>{t("dash.healthScore")}</p>
              <h2 className="text-3xl font-bold tracking-tight text-slate-900 dark:text-zinc-50">{scoreTone.label}</h2>
              <p className={`mt-1 text-sm ${MUTED}`}>{t("care.pitch")}</p>
              <button
                type="button"
                onClick={() => setCaring(true)}
                className="mt-4 inline-flex items-center gap-2.5 px-6 py-3 rounded-2xl text-base font-semibold text-white bg-linear-to-r from-emerald-700 to-sky-700 hover:from-emerald-800 hover:to-sky-800 shadow-md shadow-emerald-700/20 transition-colors cursor-pointer"
              >
                <HeartPulse className="w-5 h-5" />
                {t("care.title")}
              </button>
            </div>
            <div className="w-full lg:w-72 xl:w-80">
              <FreedByMonth history={cleanHistory} onOpen={() => onNavigate("clean", "history")} />
            </div>
          </section>

          <div className="grid md:grid-cols-2 lg:grid-cols-3 gap-4 items-stretch">
            <LiveCharts
              cpuNote={`${data.cpuCores} / ${data.cpuThreads} ${t("dash.coresThreads")}`}
              onOpen={() => onNavigate("optimize", "processes")}
            />
            <DiskDonut
              totalBytes={data.systemDriveTotalGb * GB}
              freeBytes={data.systemDriveFreeGb * GB}
              onOpen={() => onNavigate("disk")}
            />
          </div>

          <div className="grid lg:grid-cols-2 gap-4 items-start">
            <ReclaimCard onNavigate={onNavigate} />

            <div className="space-y-4 min-w-0">
            <section className={CARD}>
              <div className="p-5 flex items-center gap-4 border-b border-slate-100 dark:border-zinc-800">
                <IconTile icon={ListChecks} tile="from-amber-500 to-orange-500" />
                <div className="min-w-0 flex-1">
                  <h2 className="text-base font-semibold text-slate-900 dark:text-zinc-50">
                    {t("dash.todo")}
                  </h2>
                  <p className={`text-sm ${MUTED}`}>{score < 100 ? t("dash.scoreHint") : t("dash.scoreFull")}</p>
                </div>
                {fixes.length > 1 && (
                  <button type="button" onClick={() => handleQuickFix(fixes)} className={PRIMARY}>
                    {t("dash.fixQuick").replace("{n}", String(fixes.length))}
                  </button>
                )}
              </div>

              <div className="divide-y divide-slate-100 dark:divide-zinc-800/80">
                {data.alerts.length === 0 && (
                  <p className="px-5 py-6 flex items-center gap-2.5 text-sm text-slate-700 dark:text-zinc-300">
                    <CheckCircle2 className="w-5 h-5 text-emerald-600 shrink-0" />
                    {t("dash.alertsEmpty")}
                  </p>
                )}
                {sortAlerts(data.alerts).map((alert) => {
                  const fix = quickFixOf(alert.id);
                  return (
                  <div key={alert.id} className="px-5 py-2.5 flex items-center gap-3">
                    {ALERT_ICON[alert.severity]}
                    <div className="min-w-0 flex-1">
                      <p className={`text-sm font-medium ${STRONG}`}>
                        {alert.title}
                        <span className={`ml-2 text-xs font-normal tabular-nums whitespace-nowrap ${MUTED}`}>
                          {alert.points > 0
                            ? `−${alert.points} ${t("dash.points", alert.points)}`
                            : t("dash.noPoints")}
                        </span>
                      </p>
                      <p className={`text-xs ${MUTED}`}>{alert.detail}</p>
                    </div>
                    <button
                      type="button"
                      onClick={() => (fix ? handleQuickFix([fix]) : onNavigate(alert.targetPage, alert.targetTab))}
                      className={SECONDARY}
                    >
                      {t(fix ? "dash.fixNow" : "dash.goToFix")}
                    </button>
                    {alert.canIgnore && (
                      <IconButton
                        label={t("dash.ignore")}
                        disabled={movingAlert !== null}
                        onClick={() => void handleIgnore(alert, true)}
                      >
                        <X className="w-4 h-4" />
                      </IconButton>
                    )}
                  </div>
                  );
                })}
                {data.ignoredAlerts.length > 0 && (
                  <button
                    type="button"
                    aria-expanded={showIgnored}
                    onClick={() => setShowIgnored((v) => !v)}
                    className={`w-full px-5 py-2 flex items-center gap-1 text-xs hover:underline cursor-pointer ${MUTED}`}
                  >
                    {showIgnored ? <ChevronDown className="w-3.5 h-3.5" /> : <ChevronRight className="w-3.5 h-3.5" />}
                    {t("dash.ignoredTitle")} ({data.ignoredAlerts.length})
                  </button>
                )}
                {showIgnored &&
                  data.ignoredAlerts.map((alert) => (
                    <div key={alert.id} className="px-5 py-2 flex items-center justify-between gap-3">
                      <span title={alert.detail} className={`min-w-0 text-sm ${MUTED}`}>
                        {alert.title}
                      </span>
                      <button
                        type="button"
                        disabled={movingAlert !== null}
                        onClick={() => void handleIgnore(alert, false)}
                        className={LINK}
                      >
                        {t("dash.unignore")}
                      </button>
                    </div>
                  ))}
              </div>
            </section>

            <Section title={t("dash.state")}>
            <Metric
              icon={FileClock}
              tile="from-emerald-500 to-teal-500"
              label={t("dash.tempJunk")}
              value={fmtBytes(data.tempSizeBytes)}
              note={t("dash.tempNote")}
              onClick={() => onNavigate("clean")}
            />
            <Metric
              icon={LogIn}
              tile="from-sky-500 to-cyan-500"
              label={t("dash.welcomeTime")}
              value={fmtDurationSec(welcome)}
              tone={welcome === null ? MUTED : welcome > 30 ? BAD : welcome >= 10 ? WARN : STRONG}
              note={t("dash.welcomeSub")}
              onClick={() => onNavigate("optimize", "boot")}
            />
            <Metric
              icon={TriangleAlert}
              tile={data.bootErrorCount > 0 ? "from-rose-500 to-red-500" : "from-slate-400 to-slate-500"}
              label={t("dash.bootErrors")}
              value={bootUnknown ? "—" : fmtNumber(data.bootErrorCount)}
              tone={bootUnknown ? MUTED : data.bootErrorCount > 0 ? WARN : STRONG}
              note={bootUnknown ? t("common.unchecked") : t("dash.eventLog")}
              onClick={() => onNavigate("optimize", "boot")}
            />
            <Metric
              icon={Zap}
              tile="from-amber-500 to-orange-500"
              label={t("dash.powerPlan")}
              value={data.powerPlanName}
              note={`${t("dash.minCpu")} ${data.minCpuPercent}%`}
              onClick={() => onNavigate("optimize", "power")}
            />
            <Metric
              icon={ShieldCheck}
              tile="from-teal-500 to-green-600"
              label={t("dash.securityCard")}
              value={<span title={antivirusText}>{antivirusText}</span>}
              tone={TONE_CLASS[antivirusTone]}
              note={
                <span className={firewallTone === "bad" ? BAD : ""}>
                  {data.firewallState === "unknown"
                    ? t("dash.firewallUnknown")
                    : data.firewallState === "on"
                    ? t("dash.firewallOn")
                    : t("dash.firewallOff")}
                </span>
              }
              onClick={() => onNavigate("security")}
            />
            </Section>
            </div>
          </div>

          <NewAutostart onOpen={(tab) => onNavigate("optimize", tab)} />

          {procReport?.highCpuAlert && <Note>{procReport.highCpuAlert}</Note>}

          <Section
            title={t("dash.topProcTitle")}
            actions={
              <>
                <IconButton label={t("common.refresh")} onClick={processes.reload} disabled={processes.loading}>
                  <RefreshCw className={`w-4 h-4 ${processes.loading ? "animate-spin" : ""}`} />
                </IconButton>
                <button type="button" onClick={() => onNavigate("optimize", "processes")} className={LINK}>
                  {t("dash.topProcOpen")}
                  <ArrowRight className="w-3.5 h-3.5" />
                </button>
              </>
            }
          >
            {processes.error ? (
              <div className="p-4">
                <ErrorBanner message={processes.error} onRetry={processes.reload} />
              </div>
            ) : !procReport ? (
              <p className={`py-6 flex items-center justify-center gap-2 text-sm ${MUTED}`}>
                <Loader2 className="w-4 h-4 animate-spin text-sky-500" />
                {t("common.loading")}
              </p>
            ) : (
              <div className="grid md:grid-cols-2 xl:grid-cols-3">
                {procReport.processes.slice(0, 6).map((p) => (
                  <div key={`${p.pid}-${p.name}`} className="px-4 py-2 flex items-center gap-3 text-sm">
                    <AppIcon name={p.name} source={p.path} />
                    <span title={`${p.name} (PID ${p.pid})`} className={`min-w-0 truncate font-medium ${STRONG}`}>
                      {p.name}
                    </span>
                    {p.workRelated && <WorkBadge />}
                    <span className={`ml-auto shrink-0 tabular-nums ${MUTED}`}>
                      <span className={`font-semibold ${p.cpuPercent >= 25 ? WARN : STRONG}`}>
                        CPU {fmtDecimal(p.cpuPercent, 1)}%
                      </span>{" "}
                      · {fmtNumber(p.ramMb)} MB
                    </span>
                  </div>
                ))}
              </div>
            )}
          </Section>
        </>
      ) : null}
      {caring && data && (
        <CareDialog isAdmin={data.isAdmin} onClose={() => setCaring(false)} onNavigate={onNavigate} />
      )}
    </div>
  );
};

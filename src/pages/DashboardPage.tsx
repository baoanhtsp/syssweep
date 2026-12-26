import React, { useEffect, useState } from "react";
import {
  AlertCircle,
  AlertTriangle,
  ArrowRight,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Download,
  FileJson,
  Info,
  Loader2,
  RefreshCw,
  X,
} from "lucide-react";
import { ErrorBanner } from "../components/ErrorBanner";
import { PageHeader } from "../components/PageHeader";
import { ReclaimCard } from "../components/ReclaimCard";
import { BAD, Bar, CARD, IconButton, LINK, MUTED, Note, PRIMARY, SECONDARY, STRONG, Section, WARN } from "../components/ui";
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
import { cleanOutcome, cleanSummary } from "../lib/cleanResult";
import { moveAlert, sortAlerts } from "../lib/healthAlerts";
import { checkTone, type StatusTone } from "../lib/protection";
import { quickFixes, quickFixOf, type QuickFix } from "../lib/quickFix";
import { markFilesChanged, pageCache, usePageData } from "../lib/usePageData";
import type {
  ConfirmOptions,
  OptimizerTab,
  OverviewAlert,
  PageId,
  SystemOverview,
  ToastAction,
  ToastKind,
} from "../types/api";

interface DashboardPageProps {
  onNavigate: (page: PageId, tab?: OptimizerTab | null) => void;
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

const usageColor = (pct: number, warn: number, danger: number) =>
  pct > danger ? "bg-rose-500" : pct > warn ? "bg-amber-500" : "bg-sky-500";

/** Tình trạng bình thường thì để màu chữ thường, chỉ tô khi cần để ý. */
const TONE_CLASS: Record<StatusTone, string> = { good: STRONG, bad: BAD, neutral: MUTED };

const Metric: React.FC<{
  label: string;
  value: React.ReactNode;
  tone?: string;
  note: React.ReactNode;
  bar?: { percent: number; color: string };
  onClick: () => void;
}> = ({ label, value, tone = STRONG, note, bar, onClick }) => (
  <button
    type="button"
    onClick={onClick}
    className="px-4 py-3 min-w-0 flex flex-col text-left bg-white dark:bg-zinc-900 hover:bg-slate-50 dark:hover:bg-zinc-800/60 cursor-pointer"
  >
    <span className={`block text-xs truncate ${MUTED}`}>{label}</span>
    <span className={`block w-full mt-0.5 text-base font-semibold tabular-nums truncate ${tone}`}>{value}</span>
    {bar && (
      <span className="block w-full my-1">
        <Bar {...bar} />
      </span>
    )}
    <span className={`block w-full text-xs truncate tabular-nums ${MUTED}`}>{note}</span>
  </button>
);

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
              const outcome = cleanOutcome(res);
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
  const radius = 54;
  const circumference = 2 * Math.PI * radius;
  const strokeOffset = circumference * (1 - score / 100);

  const scoreTone =
    score >= 85
      ? { stroke: "#10b981", text: "text-emerald-700 dark:text-emerald-400", label: t("dash.health.great") }
      : score >= 70
      ? { stroke: "#0ea5e9", text: "text-sky-700 dark:text-sky-400", label: t("dash.health.good") }
      : score >= 50
      ? { stroke: "#f59e0b", text: "text-amber-700 dark:text-amber-400", label: t("dash.health.fair") }
      : { stroke: "#f43f5e", text: "text-rose-700 dark:text-rose-400", label: t("dash.health.poor") };

  const ramPct =
    data && data.ramTotalGb > 0
      ? Math.min(100, Math.round((data.ramUsedGb / data.ramTotalGb) * 100))
      : 0;

  const driveUsedGb = data
    ? Math.max(0, data.systemDriveTotalGb - data.systemDriveFreeGb)
    : 0;
  const drivePct =
    data && data.systemDriveTotalGb > 0
      ? Math.min(100, Math.round((driveUsedGb / data.systemDriveTotalGb) * 100))
      : 0;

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
          <div className="h-64 rounded-2xl bg-slate-200/70 dark:bg-zinc-800/70" />
          <div className="grid grid-cols-2 lg:grid-cols-4 gap-3">
            {Array.from({ length: 8 }).map((_, i) => (
              <div key={i} className="h-24 rounded-2xl bg-slate-200/70 dark:bg-zinc-800/70" />
            ))}
          </div>
        </div>
      ) : data ? (
        <>
          <div className="grid xl:grid-cols-2 gap-4 items-stretch">
            <ReclaimCard history={cleanHistory} onNavigate={onNavigate} />

            <section className={CARD}>
              <div className="p-5 flex items-center gap-4 border-b border-slate-100 dark:border-zinc-800">
                <div className="relative w-16 h-16 shrink-0 flex items-center justify-center">
                  <svg className="absolute inset-0 -rotate-90" viewBox="0 0 132 132" aria-hidden="true">
                    <circle cx="66" cy="66" r={radius} fill="none" strokeWidth="12" className="stroke-slate-100 dark:stroke-zinc-800" />
                    <circle
                      cx="66"
                      cy="66"
                      r={radius}
                      fill="none"
                      stroke={scoreTone.stroke}
                      strokeWidth="12"
                      strokeLinecap="round"
                      strokeDasharray={circumference}
                      strokeDashoffset={strokeOffset}
                    />
                  </svg>
                  <span className={`text-xl font-bold tabular-nums ${STRONG}`}>{score}</span>
                </div>
                <div className="min-w-0 flex-1">
                  <h2 className="text-base font-semibold text-slate-900 dark:text-zinc-50">
                    {t("dash.healthScore")}: {scoreTone.label}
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
          </div>

          <div className={`${CARD} grid grid-cols-2 lg:grid-cols-4 2xl:grid-cols-8 gap-px !bg-slate-100 dark:!bg-zinc-800`}>
            <Metric
              label={t("dash.systemDrive")}
              value={`${fmtDecimal(data.systemDriveFreeGb, 1)} GB`}
              bar={{ percent: drivePct, color: usageColor(drivePct, 80, 90) }}
              note={`${t("dash.free").toLowerCase()} / ${fmtDecimal(data.systemDriveTotalGb, 0)} GB`}
              onClick={() => onNavigate("disk")}
            />
            <Metric
              label={t("dash.ramUsage")}
              value={`${fmtDecimal(data.ramFreeGb, 1)} GB`}
              bar={{ percent: ramPct, color: usageColor(ramPct, 70, 85) }}
              note={`${t("dash.free").toLowerCase()} / ${fmtDecimal(data.ramTotalGb, 0)} GB`}
              onClick={() => onNavigate("optimize", "processes")}
            />
            <Metric
              label={t("dash.cpu")}
              value={`${Math.round(data.cpuLoadPercent)}%`}
              bar={{ percent: data.cpuLoadPercent, color: "bg-sky-500" }}
              note={`${data.cpuCores} / ${data.cpuThreads} ${t("dash.coresThreads")}`}
              onClick={() => onNavigate("optimize", "processes")}
            />
            <Metric
              label={t("dash.tempJunk")}
              value={fmtBytes(data.tempSizeBytes)}
              note={t("dash.tempNote")}
              onClick={() => onNavigate("clean")}
            />
            <Metric
              label={t("dash.welcomeTime")}
              value={fmtDurationSec(welcome)}
              tone={welcome === null ? MUTED : welcome > 30 ? BAD : welcome >= 10 ? WARN : STRONG}
              note={t("dash.welcomeSub")}
              onClick={() => onNavigate("optimize", "boot")}
            />
            <Metric
              label={t("dash.bootErrors")}
              value={bootUnknown ? "—" : fmtNumber(data.bootErrorCount)}
              tone={bootUnknown ? MUTED : data.bootErrorCount > 0 ? WARN : STRONG}
              note={bootUnknown ? t("common.unchecked") : t("dash.eventLog")}
              onClick={() => onNavigate("optimize", "boot")}
            />
            <Metric
              label={t("dash.powerPlan")}
              value={data.powerPlanName}
              note={`${t("dash.minCpu")} ${data.minCpuPercent}%`}
              onClick={() => onNavigate("optimize", "power")}
            />
            <Metric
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
          </div>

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
    </div>
  );
};

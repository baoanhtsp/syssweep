import React, { useState } from "react";
import { Check, Download, HardDrive, Loader2, ShieldAlert, ShieldCheck, ShieldOff, X } from "lucide-react";
import { AppIcon } from "../components/AppIcon";
import { ErrorBanner } from "../components/ErrorBanner";
import { IconTile } from "../components/IconTile";
import { PageHeader } from "../components/PageHeader";
import {
  BAD,
  Bar,
  Busy,
  CARD,
  Fold,
  LINES,
  MUTED,
  Row,
  SECONDARY,
  STRONG,
  Section,
  WARN,
} from "../components/ui";
import { useI18n, type TranslationKey } from "../i18n";
import {
  exportHealthReport,
  extractErrorMessage,
  fmtBytes,
  fmtDateTime,
  fmtNumber,
  getDriveHealth,
  openInExplorer,
  runSecurityAudit,
  toggleTrustedProcess,
} from "../lib/api";
import { diskHealthLevel, type DiskHealthLevel } from "../lib/diskHealth";
import { openReviews, processNote } from "../lib/processReview";
import { shieldTone, type StatusTone } from "../lib/protection";
import { pageCache, usePageData } from "../lib/usePageData";
import type {
  HostsEntry,
  ProcessSecurityEntry,
  SecurityReport,
  ToastAction,
  ToastKind,
} from "../types/api";

const DISK_HEALTH_LABEL = {
  healthy: "sec.healthy",
  warning: "sec.diskWarning",
  failing: "sec.diskFailing",
  unknown: "sec.diskUnknown",
} as const satisfies Record<DiskHealthLevel, TranslationKey>;

const FIREWALL_LABEL: Record<string, TranslationKey | undefined> = {
  Domain: "sec.fw.domain",
  Private: "sec.fw.private",
  Public: "sec.fw.public",
};

/** Danh sách dài cuộn trong khung riêng để cả trang vẫn nhìn được một lượt. */
const List: React.FC<{ children: React.ReactNode }> = ({ children }) => (
  <div className={`max-h-80 overflow-y-auto ${LINES}`}>{children}</div>
);

/** Một mục bật hoặc tắt; chỉ mục đáng lo mới có màu đỏ. */
const StateLine: React.FC<{ label: string; on: boolean; tone: StatusTone }> = ({ label, on, tone }) => {
  const { t } = useI18n();
  const Icon = on ? Check : X;
  return (
    <span className={`inline-flex items-center gap-1.5 text-sm ${tone === "bad" ? `font-semibold ${BAD}` : STRONG}`}>
      <Icon className={`w-4 h-4 shrink-0 ${on ? "text-emerald-600 dark:text-emerald-400" : ""}`} />
      {label}
      {!on && `: ${t("common.disabled")}`}
    </span>
  );
};

interface SecurityPageProps {
  isAdmin: boolean;
  onRequestElevate: () => void;
  onToast: (
    kind: ToastKind,
    title: string,
    detail?: string,
    action?: ToastAction
  ) => void;
}

export const SecurityPage: React.FC<SecurityPageProps> = ({
  isAdmin,
  onRequestElevate,
  onToast,
}) => {
  const { t } = useI18n();
  const audit = usePageData("security", runSecurityAudit);
  const report = audit.data;
  const driveHealth = usePageData("driveHealth", getDriveHealth);
  const drives = driveHealth.data;
  const [exporting, setExporting] = useState(false);
  const [togglingPath, setTogglingPath] = useState<string | null>(null);

  const refresh = () => {
    audit.reload();
    driveHealth.reload();
  };

  const handleExportHtml = async () => {
    setExporting(true);
    try {
      const res = await exportHealthReport("html");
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
      setExporting(false);
    }
  };

  const handleToggleTrust = async (proc: ProcessSecurityEntry) => {
    if (!proc.path) return;
    setTogglingPath(proc.path);
    try {
      const nextTrusted = !proc.isTrusted;
      await toggleTrustedProcess(proc.path, nextTrusted);
      onToast(
        "success",
        t("sec.trustedUpdated"),
        `${proc.name}: ${nextTrusted ? t("sec.trustedBadge") : t("sec.untrustBtn")}`
      );
      const update = (list: ProcessSecurityEntry[]) =>
        list.map((p) => (p.path === proc.path ? { ...p, isTrusted: nextTrusted } : p));
      pageCache.set<SecurityReport>("security", (prev) => ({
        ...prev,
        unsignedProcesses: update(prev.unsignedProcesses),
        unusualPathProcesses: update(prev.unusualPathProcesses),
      }));
      pageCache.markAllStale();
    } catch (err) {
      onToast("error", proc.name, extractErrorMessage(err));
    } finally {
      setTogglingPath(null);
    }
  };

  const VERDICT = {
    clean: { icon: ShieldCheck, cls: "text-emerald-600 dark:text-emerald-400", title: "sec.verdict.clean", desc: "sec.verdict.cleanDesc" },
    attention: { icon: ShieldAlert, cls: WARN, title: "sec.verdict.attention", desc: "sec.verdict.attentionDesc" },
    unknown: { icon: ShieldAlert, cls: MUTED, title: "sec.verdict.unknown", desc: "sec.verdict.unknownDesc" },
    risk: { icon: ShieldOff, cls: BAD, title: "sec.verdict.risk", desc: "sec.verdict.riskDesc" },
  } as const satisfies Record<SecurityReport["verdict"], unknown>;

  const defenderShields = report?.defender.readable
    ? [
        { label: t("sec.shield.antivirus"), ok: report.defender.antivirusEnabled },
        { label: t("sec.shield.realtime"), ok: report.defender.realTimeProtection },
        { label: t("sec.shield.behavior"), ok: report.defender.behaviorMonitor },
        { label: t("sec.shield.downloads"), ok: report.defender.ioavProtection },
        { label: t("sec.shield.network"), ok: report.defender.nisEnabled },
      ]
    : [];

  const firewallName = (name: string) => {
    const key = FIREWALL_LABEL[name];
    return key ? t(key) : name;
  };

  // Ổ cứng có vấn đề là việc gấp nhất trang này, nên đưa lên trước phần diệt virus
  const drivesFirst =
    !!drives?.physicalDisksError ||
    (drives?.physicalDisks ?? []).some((d) => diskHealthLevel(d.healthStatus) !== "healthy");
  const drivePanel = driveHealth.error ? (
    <ErrorBanner message={driveHealth.error} onRetry={driveHealth.reload} />
  ) : drives ? (
    <Section
      title={t("sec.driveHealthTitle")}
      hint={drives.physicalDisksError && `${t("sec.diskUnknown")}: ${drives.physicalDisksError}`}
    >
      {drives.physicalDisks.map((disk, idx) => {
        const health = diskHealthLevel(disk.healthStatus);
        const sick = health === "failing" || health === "warning";
        const hot = disk.temperatureC !== null && disk.temperatureC >= 50;
        return (
          <Row
            key={`${disk.friendlyName}-${idx}`}
            icon={<IconTile icon={HardDrive} tile={sick ? "from-rose-500 to-red-500" : "from-violet-500 to-purple-500"} />}
            title={disk.friendlyName}
            tag={`${disk.mediaType} · ${disk.busType} · ${fmtBytes(disk.sizeBytes)}`}
            warn={
              sick && (
                <span role="alert" className={`font-semibold ${health === "failing" ? BAD : WARN}`}>
                  {t(DISK_HEALTH_LABEL[health])}. {t("sec.diskBackupNow")}
                </span>
              )
            }
            detail={
              [
                !sick && t(DISK_HEALTH_LABEL[health]),
                disk.operationalStatus !== "OK" && `${t("sec.diskState")}: ${disk.operationalStatus}`,
              ]
                .filter(Boolean)
                .join(" · ") || undefined
            }
          >
            {disk.temperatureC !== null && (
              <span
                className={`shrink-0 text-sm tabular-nums ${
                  hot ? `font-semibold ${disk.temperatureC >= 60 ? BAD : WARN}` : MUTED
                }`}
              >
                {disk.temperatureC}°C
              </span>
            )}
          </Row>
        );
      })}
      <div className="px-4 py-3 grid grid-cols-[repeat(auto-fit,minmax(13rem,1fr))] gap-x-8 gap-y-3">
        {drives.volumes.map((vol) => {
          const pct = vol.totalBytes > 0 ? Math.min(100, Math.round((vol.usedBytes / vol.totalBytes) * 100)) : 0;
          return (
            <div key={vol.letter} className={`text-xs tabular-nums ${MUTED}`}>
              <span className={`text-sm font-medium ${STRONG}`}>{vol.letter}</span> {vol.label}
              <div className="my-1.5">
                <Bar percent={pct} color={pct > 90 ? "bg-rose-500" : pct > 80 ? "bg-amber-500" : "bg-sky-500"} />
              </div>
              {t("dash.free")} {fmtBytes(vol.freeBytes)} / {fmtBytes(vol.totalBytes)}
            </div>
          );
        })}
      </div>
    </Section>
  ) : null;

  const processesUnread = report?.unchecked.includes("processes") ?? false;
  const verdict = report && VERDICT[report.verdict];
  const titled = (title: string, items: unknown[], unread = false) =>
    unread || items.length === 0 ? title : `${title} (${items.length})`;

  const processRow = (proc: ProcessSecurityEntry, note: React.ReactNode, needsReview: boolean) => (
    <Row
      key={proc.path}
      title={proc.name}
      tag={`PID ${proc.pid}${proc.isTrusted ? ` · ${t("sec.trustedBadge")}` : ""}`}
      icon={
        <span className="relative shrink-0">
          <AppIcon name={proc.appName || proc.name} source={proc.path} />
          <span className="absolute -right-1.5 -bottom-1.5 rounded-full bg-white dark:bg-zinc-900 p-px">
            {needsReview && !proc.isTrusted ? (
              <ShieldAlert className={`w-4 h-4 ${WARN}`} />
            ) : (
              <ShieldCheck className="w-4 h-4 text-emerald-600 dark:text-emerald-400" />
            )}
          </span>
        </span>
      }
      wrap
      detail={
        <>
          {note}
          <span className="block truncate" title={proc.path}>
            {proc.path}
          </span>
        </>
      }
      onOpen={() =>
        void openInExplorer(proc.path).catch((err) => onToast("error", t("common.openFolder"), extractErrorMessage(err)))
      }
      trailing={
        (needsReview || proc.isTrusted) && (
          <button
            type="button"
            disabled={togglingPath === proc.path}
            onClick={() => void handleToggleTrust(proc)}
            className={SECONDARY}
          >
            {t(proc.isTrusted ? "sec.untrustBtn" : "sec.trustBtn")}
          </button>
        )
      }
    />
  );

  const noteTone = (proc: ProcessSecurityEntry, tone: string) => (proc.isTrusted ? "" : tone);

  const unsignedRow = (proc: ProcessSecurityEntry) => {
    const note = processNote(proc);
    const bad = note === "tampered" || note === "distrusted" || note === "impostor";
    const tone = bad ? `font-semibold ${BAD}` : note === "known" ? "" : WARN;
    return processRow(
      proc,
      <span className={noteTone(proc, tone)}>{t(`sec.note.${note}`).replace("{app}", () => proc.appName)}</span>,
      proc.needsReview
    );
  };

  const unusualRow = (proc: ProcessSecurityEntry) =>
    processRow(proc, <span className={noteTone(proc, `font-semibold ${BAD}`)}>{proc.status}</span>, true);

  const processSection = (
    list: ProcessSecurityEntry[],
    title: string,
    hint: string,
    row: (proc: ProcessSecurityEntry) => React.ReactNode
  ) => (
    <Section
      title={titled(title, list, processesUnread)}
      hint={processesUnread ? t("common.unchecked") : list.length === 0 ? t("sec.noSuspicious") : hint}
    >
      {!processesUnread && list.length > 0 && <List>{list.map(row)}</List>}
    </Section>
  );

  const outsideHosts = report?.hostsCustomEntries.filter((h) => !h.isLocalSafe) ?? [];
  const localHosts = report?.hostsCustomEntries.filter((h) => h.isLocalSafe) ?? [];
  const hostRow = (h: HostsEntry, idx: number) => (
    <div
      key={`${h.ip}-${h.host}-${idx}`}
      className="px-4 py-1.5 flex items-center justify-between gap-3 text-xs"
    >
      <span className={`min-w-0 truncate ${STRONG}`} title={h.comment || undefined}>
        {h.ip} {h.host}
        {h.comment && <span className={MUTED}> # {h.comment}</span>}
      </span>
      {!h.isLocalSafe && (
        <span className={`shrink-0 font-semibold ${WARN}`}>{t("sec.hostsExternal")}</span>
      )}
    </div>
  );

  const toReview = openReviews(report?.unsignedProcesses ?? []);
  const unsignedHint = `${
    toReview > 0 ? t("sec.unsignedReview").replace("{n}", String(toReview)) : t("sec.unsignedOk")
  } ${t("sec.unsignedHint")}`;

  return (
    <div className="space-y-4">
      <PageHeader
        title={t("sec.title")}
        subtitle={t("sec.subtitle")}
        loading={audit.loading || driveHealth.loading}
        measuredAt={audit.measuredAt}
        onRefresh={refresh}
      >
        <button type="button" onClick={() => void handleExportHtml()} disabled={exporting} className={SECONDARY}>
          {exporting ? <Loader2 className="w-4 h-4 animate-spin" /> : <Download className="w-4 h-4" />}
          {exporting ? t("common.exporting") : t("common.exportHtml")}
        </button>
      </PageHeader>

      {audit.error && (
        <ErrorBanner
          message={audit.error}
          onRetry={audit.reload}
          showElevate={!isAdmin}
          onElevate={onRequestElevate}
        />
      )}

      {drivesFirst && drivePanel}

      {!report || !verdict ? (
        !audit.error && <Busy label={t("common.scanning")} />
      ) : (
        <>
          <div className={`${CARD} px-4 py-3 flex items-center gap-4`}>
            <verdict.icon className={`w-9 h-9 shrink-0 ${verdict.cls}`} />
            <div className={`min-w-0 text-sm ${MUTED}`}>
              <h2 className={`text-lg font-bold ${report.verdict === "clean" ? STRONG : verdict.cls}`}>
                {t(verdict.title)}
              </h2>
              <p>{t(verdict.desc)}</p>
              {report.unchecked.length > 0 && (
                <p className={`font-medium ${STRONG}`}>
                  {t("sec.unchecked")}: {report.unchecked.map((part) => t(`sec.part.${part}`)).join(", ")}
                </p>
              )}
              <p className="text-xs tabular-nums">
                {t("sec.procChecked")}: {report.processesChecked}
                {report.processesSkipped > 0 && ` · ${report.processesSkipped} ${t("sec.procSkipped")}`}
                {report.processesSkipped > 0 && !isAdmin && `. ${t("sec.procSkippedAdmin")}`}
              </p>
            </div>
          </div>

          <div className="grid grid-cols-1 xl:grid-cols-2 gap-4 items-start">
            <div className="space-y-4 min-w-0">
            <Section
              title={t("sec.defenderTitle")}
              hint={
                report.defender.readable
                  ? t("sec.defenderHint")
                      .replace("{version}", report.defender.signatureVersion || "—")
                      .replace("{updated}", fmtDateTime(report.defender.signatureUpdated))
                      .replace("{scan}", fmtDateTime(report.defender.lastQuickScan))
                  : t("sec.defenderUnreadable")
              }
            >
              {report.otherAntivirus.length > 0 && (
                <p className={`px-4 py-2 text-sm ${MUTED}`}>
                  <strong className={STRONG}>
                    {t("dash.protectedBy")} {report.otherAntivirus.join(", ")}.
                  </strong>{" "}
                  {t("sec.otherAntivirus")}
                </p>
              )}
              {defenderShields.length > 0 && (
                <div className="px-4 py-3 flex flex-wrap gap-x-6 gap-y-2">
                  {defenderShields.map((s) => (
                    <StateLine key={s.label} label={s.label} on={s.ok} tone={shieldTone(s.ok, report.otherAntivirus)} />
                  ))}
                </div>
              )}
            </Section>

            {processSection(report.unsignedProcesses, t("sec.unsignedTitle"), unsignedHint, unsignedRow)}

            <Section
              title={titled(t("sec.outboundTitle"), report.outboundConnections, report.unchecked.includes("connections"))}
              hint={
                report.unchecked.includes("connections")
                  ? t("common.unchecked")
                  : report.outboundConnections.length === 0
                  ? t("sec.noOutbound")
                  : undefined
              }
            >
              {!report.unchecked.includes("connections") && report.outboundConnections.length > 0 && (
                <List>
                  {report.outboundConnections.map((grp) => (
                    <Row
                      key={grp.processName}
                      icon={<AppIcon name={grp.processName} source={grp.path} />}
                      title={grp.processName}
                      detail={grp.sampleRemotes.join(", ")}
                      detailTitle={grp.sampleRemotes.join("\n")}
                    >
                      <span className={`shrink-0 text-sm tabular-nums ${MUTED}`}>
                        {fmtNumber(grp.connectionCount)} {t("sec.connections", grp.connectionCount)}
                      </span>
                    </Row>
                  ))}
                </List>
              )}
            </Section>
            </div>

            <div className="space-y-4 min-w-0">
            <Section
              title={t("sec.firewallTitle")}
              hint={report.firewallState === "unknown" ? t("common.unchecked") : t("sec.firewallHint")}
            >
              {report.firewall.length > 0 && (
                <div className="px-4 py-3 flex flex-wrap gap-x-6 gap-y-2">
                  {report.firewall.map((fw) => (
                    <StateLine
                      key={fw.name}
                      label={firewallName(fw.name)}
                      on={fw.enabled}
                      tone={fw.enabled ? "good" : "bad"}
                    />
                  ))}
                </div>
              )}
            </Section>

            {processSection(
              report.unusualPathProcesses,
              t("sec.unusualTitle"),
              t("sec.unusualHint"),
              unusualRow
            )}

              <Section
                title={t("sec.proxyHostsTitle")}
                hint={
                  <>
                    {t("sec.proxyStatus")}:{" "}
                    <span className={report.proxyEnabled ? `font-semibold ${WARN}` : ""}>
                      {report.proxyEnabled ? report.proxyServer || t("common.enabled") : t("sec.proxyOff")}
                    </span>
                    .{" "}
                    {report.unchecked.includes("hosts")
                      ? `${t("sec.hostsFile")}: ${t("common.unchecked")}`
                      : report.hostsCustomEntries.length === 0
                      ? t("sec.hostsEmpty")
                      : t("sec.hostsCount")
                          .replace("{n}", String(report.hostsCustomEntries.length))
                          .replace("{m}", String(report.hostsCustomEntries.filter((h) => !h.isLocalSafe).length))}
                  </>
                }
              >
                {!report.unchecked.includes("hosts") && report.hostsCustomEntries.length > 0 && (
                  <>
                    {outsideHosts.length > 0 && <List>{outsideHosts.map(hostRow)}</List>}
                    {localHosts.length > 0 && (
                      <Fold title={`${t("sec.hostsLocal")} (${fmtNumber(localHosts.length)})`} note={t("sec.hostsLocalNote")}>
                        <List>{localHosts.map(hostRow)}</List>
                      </Fold>
                    )}
                  </>
                )}
              </Section>

              <Section
                title={titled(t("sec.threatsTitle"), report.recentThreats, report.unchecked.includes("threats"))}
                hint={
                  report.unchecked.includes("threats")
                    ? t("common.unchecked")
                    : report.recentThreats.length === 0
                    ? t("sec.noThreats")
                    : undefined
                }
              >
                {!report.unchecked.includes("threats") &&
                  report.recentThreats.map((th, idx) => (
                    <Row
                      key={`${th.name}-${idx}`}
                      title={<span className={th.isOld ? "" : BAD}>{th.name}</span>}
                      detail={`${t("sec.severity")} ${th.severity} · ${t(
                        th.isActive ? "sec.threatActive" : "sec.threatHandled"
                      )}`}
                      date={th.lastSeen && fmtDateTime(th.lastSeen)}
                    />
                  ))}
              </Section>
            </div>
          </div>
        </>
      )}

      {!drivesFirst && drivePanel}
    </div>
  );
};

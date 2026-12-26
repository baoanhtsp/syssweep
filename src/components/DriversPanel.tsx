import React, { useSyncExternalStore } from "react";
import { AlertTriangle, CheckCircle2, Loader2, RefreshCw, Shield } from "lucide-react";
import { useI18n } from "../i18n";
import { extractErrorMessage, fmtBytes, fmtDate, installDriverUpdate, listDriverUpdates } from "../lib/api";
import { JobQueue } from "../lib/jobQueue";
import { usePageData } from "../lib/usePageData";
import type { ConfirmOptions, DriverUpdate } from "../types/api";
import { ErrorBanner } from "./ErrorBanner";
import { Busy, Empty, Note, Row, SECONDARY, Section, WARN } from "./ui";

const driverQueue = new JobQueue(extractErrorMessage);

interface Props {
  isAdmin: boolean;
  onRequestElevate: () => void;
  onConfirm: (opts: ConfirmOptions) => void;
}

/** Tab "Driver": thiết bị đang báo lỗi và bản driver mới trên Windows Update. */
export const DriversPanel: React.FC<Props> = ({ isAdmin, onRequestElevate, onConfirm }) => {
  const { t } = useI18n();
  const { data: report, error, loading, reload } = usePageData("drivers", listDriverUpdates);
  const queue = useSyncExternalStore(driverQueue.subscribe, driverQueue.get);

  const install = async (u: DriverUpdate, withoutPoint: boolean) => {
    let needsPoint = false;
    await driverQueue.start([u.id], async (id) => {
      const result = await installDriverUpdate(id, withoutPoint);
      needsPoint = result.needsPoint;
      return result;
    });
    if (!needsPoint) return;
    onConfirm({
      title: t("drv.noPointTitle"),
      description: driverQueue.get().results[u.id]?.message ?? "",
      items: [u.device],
      warningNote: t("drv.noPointNote"),
      confirmLabel: t("drv.noPointBtn"),
      tone: "danger",
      onConfirm: () => void install(u, true),
    });
  };

  const ask = (u: DriverUpdate) =>
    onConfirm({
      title: t("drv.confirmTitle"),
      description: t("drv.confirmDesc"),
      items: [`${u.device} · ${u.provider} · ${fmtDate(u.date)}`],
      warningNote: t("drv.confirmNote"),
      confirmLabel: t("drv.install"),
      tone: "warning",
      onConfirm: () => void install(u, false),
    });

  const action = (u: DriverUpdate) => {
    if (queue.results[u.id]?.ok) return <CheckCircle2 className="w-5 h-5 shrink-0 text-emerald-600" aria-hidden="true" />;
    if (u.older) return null;
    const running = queue.running === u.id;
    const label = running ? t("drv.installing") : isAdmin ? t("drv.install") : t("common.adminRequired");
    return (
      <button
        type="button"
        disabled={queue.running !== null}
        aria-label={`${label}: ${u.device}`}
        onClick={() => (isAdmin ? ask(u) : onRequestElevate())}
        className={`${SECONDARY} min-w-24 justify-center shrink-0`}
      >
        {running ? <Loader2 className="w-4 h-4 animate-spin" /> : !isAdmin && <Shield className="w-4 h-4" />}
        {label}
      </button>
    );
  };

  if (error) return <ErrorBanner message={error} onRetry={reload} />;
  if (!report || loading) return <Busy label={t("drv.loading")} />;

  return (
    <div className="space-y-4">
      {report.problems.length > 0 && (
        <Section title={t("drv.problems")} lead={<AlertTriangle className={`w-5 h-5 ${WARN}`} />}>
          {report.problems.map((p, i) => (
            <Row key={`${p.name}-${i}`} title={p.name} tag={t("drv.code").replace("{n}", String(p.code))} detail={p.meaning} wrap />
          ))}
        </Section>
      )}
      <Section
        title={t("drv.updates")}
        hint={t("drv.hint")}
        actions={
          <button type="button" disabled={queue.running !== null} onClick={reload} className={SECONDARY}>
            <RefreshCw className="w-4 h-4" />
            {t("common.refresh")}
          </button>
        }
      >
        {report.error ? (
          <div className="p-4">
            <Note>{report.error}</Note>
          </div>
        ) : report.updates.length === 0 ? (
          <Empty>{t("drv.none")}</Empty>
        ) : (
          report.updates.map((u) => {
            const result = queue.results[u.id];
            return (
              <Row
                key={u.id}
                title={u.device}
                titleHint={u.device}
                tag={u.provider}
                warn={u.older ? t("drv.older") : result && !result.ok ? result.message : undefined}
                detail={
                  result?.ok
                    ? result.message
                    : u.installedVersion
                      ? t("drv.current").replace("{v}", u.installedVersion).replace("{date}", fmtDate(u.installedDate))
                      : t("drv.notPlugged")
                }
                wrap
                value={u.sizeBytes > 0 && fmtBytes(u.sizeBytes)}
                date={fmtDate(u.date)}
                trailing={action(u)}
              />
            );
          })
        )}
      </Section>
    </div>
  );
};

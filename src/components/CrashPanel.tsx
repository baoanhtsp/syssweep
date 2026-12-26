import React from "react";
import { AlertTriangle, CheckCircle2, Info, OctagonAlert } from "lucide-react";
import { useI18n } from "../i18n";
import { fmtDateTime, readCrashes } from "../lib/api";
import { usePageData } from "../lib/usePageData";
import type { CrashApp, CrashFinding, RepairItem } from "../types/api";
import { AppIcon } from "./AppIcon";
import { ErrorBanner } from "./ErrorBanner";
import { WorkBadge } from "./WorkBadge";
import { BAD, Busy, Empty, MUTED, Note, Row, SECONDARY, STRONG, Section, WARN } from "./ui";

const LOOK = {
  danger: { icon: OctagonAlert, color: BAD },
  warn: { icon: AlertTriangle, color: WARN },
  info: { icon: Info, color: MUTED },
} as const;

/** Tab "Vì sao máy sập": đọc nhật ký của Windows, gom theo nguyên nhân. */
export const CrashPanel: React.FC<{ repairs: RepairItem[]; onOpenRepairs: () => void }> = ({ repairs, onOpenRepairs }) => {
  const { t } = useI18n();
  const { data: report, error, reload } = usePageData("crashes", readCrashes);

  if (error) return <ErrorBanner message={error} onRetry={reload} />;
  if (!report) return <Busy label={t("crash.reading")} />;

  const finding = (f: CrashFinding) => {
    const { icon: Icon, color } = LOOK[f.severity];
    const names = f.repairs.map((id) => repairs.find((r) => r.id === id)?.name).filter(Boolean);
    return (
      <div key={f.id} className="px-4 py-4 flex items-start gap-3">
        <Icon className={`w-5 h-5 mt-0.5 shrink-0 ${color}`} aria-hidden="true" />
        <div className="min-w-0 flex-1 space-y-2">
          <div className="flex flex-wrap items-baseline justify-between gap-x-4">
            <h3 className={`text-sm font-semibold ${STRONG}`}>{f.title}</h3>
            <span className={`text-[13px] tabular-nums ${MUTED}`}>
              {t("crash.times").replace("{n}", String(f.count)).replace("{last}", fmtDateTime(f.last))}
            </span>
          </div>
          <p className={`text-sm ${MUTED}`}>{f.explanation}</p>
          <p className={`text-[13px] ${MUTED}`}>
            <span className={`font-medium ${STRONG}`}>{t("crash.logged")}</span> {f.evidence.join(" · ")}
          </p>
          <ul className={`text-sm list-disc pl-5 space-y-0.5 ${STRONG}`}>
            {f.advice.map((line) => (
              <li key={line}>{line}</li>
            ))}
            {names.length > 0 && <li>{t("crash.runRepairs").replace("{names}", names.join(", "))}</li>}
          </ul>
          {names.length > 0 && (
            <button type="button" onClick={onOpenRepairs} className={SECONDARY}>
              {t("crash.openRepairs")}
            </button>
          )}
        </div>
      </div>
    );
  };

  const app = (a: CrashApp) => (
    <Row
      key={a.name}
      icon={<AppIcon name={a.name} source={a.path} />}
      title={a.name}
      titleHint={a.path}
      tag={a.workRelated ? <WorkBadge /> : a.partOfWindows ? t("crash.windowsPart") : ""}
      detail={[
        a.crashes > 0 && t("crash.crashed").replace("{n}", String(a.crashes)),
        a.hangs > 0 && t("crash.hung").replace("{n}", String(a.hangs)),
        a.module && t("crash.module").replace("{file}", a.module),
      ]
        .filter(Boolean)
        .join(" · ")}
      date={fmtDateTime(a.last)}
    />
  );

  return (
    <div className="space-y-4">
      {!report.readable && <Note>{t("crash.partial")}</Note>}
      <Section
        title={t("crash.pcTitle")}
        hint={t("crash.pcHint").replace("{days}", String(report.days))}
        lead={report.findings.length === 0 && <CheckCircle2 className="w-5 h-5 text-emerald-600" />}
      >
        {report.findings.length === 0 ? <Empty>{t("crash.none")}</Empty> : report.findings.map(finding)}
      </Section>
      <Section title={t("crash.appsTitle")} hint={t("crash.appsHint")}>
        {report.apps.length === 0 ? <Empty>{t("crash.noApps")}</Empty> : report.apps.map(app)}
      </Section>
    </div>
  );
};

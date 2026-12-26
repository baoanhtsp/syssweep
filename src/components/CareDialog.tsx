import React, { useEffect, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  ChevronRight,
  Gauge,
  HeartPulse,
  Loader2,
  Rocket,
  ShieldCheck,
  Sparkles,
  X,
  type LucideIcon,
} from "lucide-react";
import { useI18n } from "../i18n";
import {
  cleanTempOrphanedSids,
  extractErrorMessage,
  fmtBytes,
  fmtNumber,
  getSystemOverview,
  listStartupItems,
  runQuickClean,
  runSecurityAudit,
  scanQuickClean,
  toggleStartupItem,
} from "../lib/api";
import { CARE_MIN_AGE_HOURS, carePlan, careSteps, runCare, type CareOutcome } from "../lib/care";
import { cleanSummary, firstProblem, junkOutcome } from "../lib/cleanResult";
import { useCountUp } from "../lib/useCountUp";
import { markFilesChanged, pageCache, usePageData } from "../lib/usePageData";
import type {
  OptimizerTab,
  OverviewAlert,
  PageId,
  QuickCleanReport,
  SecurityReport,
  StartupItem,
  SystemOverview,
} from "../types/api";
import { AppIcon } from "./AppIcon";
import { CleanItemIcon } from "./CleanItemIcon";
import { Dialog } from "./Dialog";
import { IconTile } from "./IconTile";
import { BAD, IconButton, LINES, LINK, MUTED, PRIMARY, Row, SECONDARY, STRONG, WARN } from "./ui";

const never = () => Promise.reject(new Error());
const CLEAN_KEY = `clean.${CARE_MIN_AGE_HOURS}`;

const PARTS = {
  clean: { icon: Sparkles, tile: "from-emerald-500 to-teal-500" },
  slow: { icon: Gauge, tile: "from-amber-500 to-orange-500" },
  security: { icon: ShieldCheck, tile: "from-teal-500 to-green-600" },
  startup: { icon: Rocket, tile: "from-blue-500 to-indigo-500" },
} as const satisfies Record<string, { icon: LucideIcon; tile: string }>;

type Phase = "scan" | "review" | "run" | "done";

interface CareDialogProps {
  isAdmin: boolean;
  onClose: () => void;
  onNavigate: (page: PageId, tab?: OptimizerTab | null) => void;
}

export const CareDialog: React.FC<CareDialogProps> = ({ isAdmin, onClose, onNavigate }) => {
  const { t } = useI18n();
  const [phase, setPhase] = useState<Phase>("scan");
  const [skipped, setSkipped] = useState<ReadonlySet<string>>(new Set());
  const [turnOff, setTurnOff] = useState<ReadonlySet<string>>(new Set());
  const [done, setDone] = useState(0);
  const [outcomes, setOutcomes] = useState<CareOutcome[]>([]);

  const clean = usePageData<QuickCleanReport>(CLEAN_KEY, never, false);
  const overview = usePageData<SystemOverview>("overview", never, false);
  const security = usePageData<SecurityReport>("security", never, false);
  const startup = usePageData<StartupItem[]>("startup", never, false);
  const source = { clean, slow: overview, security, startup };

  useEffect(() => {
    void Promise.all([
      pageCache.load(CLEAN_KEY, () => scanQuickClean(CARE_MIN_AGE_HOURS)),
      pageCache.load("overview", getSystemOverview),
      pageCache.load("security", runSecurityAudit),
      pageCache.load("startup", listStartupItems),
    ]).then(() => setPhase("review"));
  }, []);

  const plan = carePlan({
    // Lượt quét lỗi thì không dùng số cũ còn trong bộ nhớ
    clean: clean.error ? null : clean.data,
    alerts: overview.error ? [] : overview.data?.alerts ?? [],
    startup: startup.error ? null : startup.data,
    isAdmin,
  });
  const choice = {
    cleanIds: plan.clean.filter((i) => !skipped.has(i.id)).map((i) => i.id),
    sids: plan.sids && !skipped.has("sids"),
    startup: plan.startup.filter((s) => turnOff.has(s.id)),
  };
  const steps = careSteps(choice);
  const bytes = plan.clean.filter((i) => !skipped.has(i.id)).reduce((sum, i) => sum + i.sizeBytes, 0);

  const flip = (set: ReadonlySet<string>, id: string) => {
    const next = new Set(set);
    if (!next.delete(id)) next.add(id);
    return next;
  };

  const run = async () => {
    setPhase("run");
    setDone(0);
    const result = await runCare(
      choice,
      { clean: runQuickClean, sids: cleanTempOrphanedSids, startup: toggleStartupItem },
      setDone
    );
    setOutcomes(result);
    setPhase("done");
    markFilesChanged();
  };

  const go = (page: PageId, tab?: OptimizerTab | null) => {
    onClose();
    onNavigate(page, tab);
  };

  const part = (id: keyof typeof PARTS, summary: React.ReactNode, children?: React.ReactNode) => (
    <section className="border-b border-slate-100 dark:border-zinc-800 last:border-0">
      <div className="px-5 pt-4 pb-2 flex items-center gap-3">
        <IconTile icon={PARTS[id].icon} tile={PARTS[id].tile} size="sm" />
        <div className="min-w-0 flex-1">
          <h3 className={`text-sm font-semibold ${STRONG}`}>{t(`care.${id}`)}</h3>
          <p className={`text-xs ${source[id].error ? WARN : MUTED}`}>
            {source[id].error ? `${t("dash.sum.failed")}: ${source[id].error}` : summary}
          </p>
        </div>
      </div>
      {children && <div className={`${LINES} pb-1 pl-8 pr-1`}>{children}</div>}
    </section>
  );

  const alertRow = (alert: OverviewAlert) => (
    <Row
      key={alert.id}
      icon={<AlertTriangle className={`w-4 h-4 shrink-0 ${alert.severity === "danger" ? BAD : WARN}`} />}
      title={alert.title}
      detail={alert.detail}
      detailTitle={alert.detail}
      trailing={
        <button type="button" onClick={() => go(alert.targetPage, alert.targetTab)} className={LINK}>
          {t("dash.goToFix")}
          <ChevronRight className="w-3.5 h-3.5" />
        </button>
      }
    />
  );

  const verdict = security.data?.verdict ?? "unknown";

  return (
    <Dialog labelledBy="care-title" locked={phase === "run"} onClose={onClose} className="max-w-3xl">
      <div className="flex flex-col max-h-[86vh]">
        <header className="px-5 py-4 flex items-center gap-3.5 bg-linear-to-r from-emerald-100/80 to-sky-100/70 dark:from-emerald-500/10 dark:to-sky-500/10 border-b border-slate-200/80 dark:border-zinc-800">
          <IconTile icon={HeartPulse} tile="from-emerald-500 to-sky-500" size="lg" />
          <div className="min-w-0 flex-1">
            <h2 id="care-title" className={`text-lg font-bold ${STRONG}`}>
              {t("care.title")}
            </h2>
            <p role="status" className={`text-sm ${MUTED}`}>
              {t(`care.${phase}.hint`)}
            </p>
          </div>
          {phase !== "run" && (
            <IconButton label={t("common.close")} onClick={onClose}>
              <X className="w-5 h-5" />
            </IconButton>
          )}
        </header>

        <div className="flex-1 min-h-0 overflow-y-auto">
          {phase === "scan" &&
            (Object.keys(PARTS) as (keyof typeof PARTS)[]).map((id) => (
              <div key={id} className="px-5 py-3.5 flex items-center gap-3 border-b border-slate-100 dark:border-zinc-800 last:border-0">
                <IconTile icon={PARTS[id].icon} tile={PARTS[id].tile} />
                <span className={`flex-1 text-sm font-medium ${STRONG}`}>{t(`care.${id}`)}</span>
                {source[id].loading ? (
                  <Loader2 className="w-5 h-5 animate-spin text-sky-500" />
                ) : source[id].error ? (
                  <AlertTriangle className={`w-5 h-5 ${WARN}`} />
                ) : (
                  <CheckCircle2 className="w-5 h-5 text-emerald-600 dark:text-emerald-400" />
                )}
              </div>
            ))}

          {phase === "review" && (
            <>
              {part(
                "clean",
                plan.clean.length > 0 ? t("care.clean.note") : t("care.clean.none"),
                plan.clean.length > 0 &&
                  plan.clean.map((item) => (
                    <Row
                      key={item.id}
                      icon={<CleanItemIcon item={item} />}
                      title={item.name}
                      detail={item.warningNote ?? item.description}
                      detailTitle={[item.warningNote, item.description, ...item.paths].filter(Boolean).join("\n")}
                      checked={!skipped.has(item.id)}
                      onToggle={() => setSkipped(flip(skipped, item.id))}
                      value={fmtBytes(item.sizeBytes)}
                      date={`${fmtNumber(item.fileCount)} ${t("common.files", item.fileCount)}`}
                    />
                  ))
              )}
              {part(
                "slow",
                plan.sids || plan.slow.length > 0 ? t("care.slow.note") : t("care.slow.none"),
                (plan.sids || plan.slow.length > 0) && (
                  <>
                    {plan.sids && (
                      <Row
                        title={t("dash.fixSids")}
                        checked={!skipped.has("sids")}
                        onToggle={() => setSkipped(flip(skipped, "sids"))}
                      />
                    )}
                    {plan.slow.map(alertRow)}
                  </>
                )
              )}
              {part(
                "security",
                <span className={verdict === "risk" ? BAD : verdict === "attention" ? WARN : ""}>
                  {t(`sec.verdict.${verdict}`)}
                </span>,
                (plan.security.length > 0 || verdict !== "clean") && (
                  <>
                    {plan.security.map(alertRow)}
                    {plan.security.length === 0 && (
                      <Row
                        title={t("care.security.open")}
                        trailing={
                          <button type="button" onClick={() => go("security")} className={LINK}>
                            {t("dash.goToFix")}
                            <ChevronRight className="w-3.5 h-3.5" />
                          </button>
                        }
                      />
                    )}
                  </>
                )
              )}
              {part(
                "startup",
                plan.startup.length > 0 ? t("care.startup.note") : t("care.startup.none"),
                plan.startup.length > 0 &&
                  plan.startup.map((item) => (
                    <Row
                      key={item.id}
                      icon={<AppIcon name={item.name} source={item.command} />}
                      title={item.name}
                      detail={item.command}
                      detailTitle={item.command}
                      checked={turnOff.has(item.id)}
                      onToggle={() => setTurnOff(flip(turnOff, item.id))}
                    />
                  ))
              )}
            </>
          )}

          {phase === "run" && (
            <div className="px-5 py-12 flex flex-col items-center gap-4">
              <Loader2 className="w-10 h-10 animate-spin text-emerald-500" />
              <p className={`text-sm tabular-nums ${MUTED}`}>
                {t("care.progress").replace("{n}", String(done)).replace("{total}", String(steps))}
              </p>
            </div>
          )}

          {phase === "done" && <CareResult outcomes={outcomes} />}
        </div>

        {(phase === "review" || phase === "done") && (
          <footer className="px-5 py-3.5 flex flex-wrap items-center justify-between gap-3 border-t border-slate-200/80 dark:border-zinc-800">
            <p className={`min-w-0 flex-1 basis-60 text-xs ${MUTED}`}>
              {phase === "done" ? t("care.doneNote") : choice.cleanIds.length > 0 ? t("care.permanent") : ""}
            </p>
            <div className="flex items-center gap-2">
              <button type="button" data-autofocus onClick={onClose} className={`${SECONDARY} py-2`}>
                {t(phase === "done" || steps === 0 ? "common.close" : "common.cancel")}
              </button>
              {phase === "review" && steps > 0 && (
                <button type="button" onClick={() => void run()} className={PRIMARY}>
                  <HeartPulse className="w-4 h-4" />
                  {t("care.run").replace("{n}", String(steps))}
                  {bytes > 0 && ` · ${fmtBytes(bytes)}`}
                </button>
              )}
            </div>
          </footer>
        )}
      </div>
    </Dialog>
  );
};

const CareResult: React.FC<{ outcomes: CareOutcome[] }> = ({ outcomes }) => {
  const { t } = useI18n();
  const freed = outcomes.reduce((sum, o) => sum + ("result" in o ? o.result.freedBytes : 0), 0);
  const shown = useCountUp(freed);

  const line = (o: CareOutcome): { ok: boolean; title: string; detail?: string } => {
    if ("error" in o) {
      return { ok: false, title: o.name ?? t(`care.${o.step === "sids" ? "slow" : o.step}`), detail: extractErrorMessage(o.error) };
    }
    if (o.step === "clean") {
      const outcome = junkOutcome(o.result);
      const problem = firstProblem(o.result);
      const summary = cleanSummary(o.result, t, fmtBytes, fmtNumber);
      const skipped =
        o.result.skippedCount > 0 &&
        t("care.skipped", o.result.skippedCount).replace("{n}", fmtNumber(o.result.skippedCount));
      return {
        ok: outcome.kind === "success" || outcome.kind === "info",
        title: t(outcome.titleKey),
        detail: [summary, skipped, problem].filter(Boolean).join(". "),
      };
    }
    if (o.step === "sids") return { ok: true, title: t("opt.boot.cleanSids"), detail: o.message };
    return { ok: true, title: o.name, detail: t("care.startup.off") };
  };

  return (
    <div className="px-5 py-5">
      {freed > 0 && (
        <div className="mb-4 text-center">
          <p className={`text-sm ${MUTED}`}>{t("clean.freed")}</p>
          <p className="text-4xl font-bold tabular-nums tracking-tight text-emerald-700 dark:text-emerald-400">
            {fmtBytes(shown)}
          </p>
        </div>
      )}
      <ul className="space-y-3">
        {outcomes.map((o, i) => {
          const { ok, title, detail } = line(o);
          return (
            <li key={i} className="flex items-start gap-3">
              {ok ? (
                <CheckCircle2 className="w-5 h-5 shrink-0 text-emerald-600 dark:text-emerald-400" />
              ) : (
                <AlertTriangle className={`w-5 h-5 shrink-0 ${WARN}`} />
              )}
              <div className="min-w-0">
                <p className={`text-sm font-medium ${STRONG}`}>{title}</p>
                {detail && <p className={`text-xs break-words ${MUTED}`}>{detail}</p>}
              </div>
            </li>
          );
        })}
      </ul>
    </div>
  );
};

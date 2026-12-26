import React, { useEffect, useRef, useSyncExternalStore } from "react";
import { CheckCircle2, Loader2, Shield, TriangleAlert } from "lucide-react";
import { CrashPanel } from "../components/CrashPanel";
import { DriversPanel } from "../components/DriversPanel";
import { RecoverPanel } from "../components/RecoverPanel";
import { ErrorBanner } from "../components/ErrorBanner";
import { PageHeader } from "../components/PageHeader";
import { Busy, Row, SECONDARY, Section, Tabs, WARN } from "../components/ui";
import { useI18n } from "../i18n";
import { extractErrorMessage, listRepairs, runRepair } from "../lib/api";
import { JobQueue, type JobResult } from "../lib/jobQueue";
import { usePageData, useRemembered } from "../lib/usePageData";
import type { ConfirmOptions, RepairGroup, RepairItem, ToastKind } from "../types/api";

interface RepairPageProps {
  isAdmin: boolean;
  onRequestElevate: () => void;
  onConfirm: (opts: ConfirmOptions) => void;
  onToast: (kind: ToastKind, title: string, detail?: string) => void;
}

type RepairTab = "fix" | "crash" | "drivers" | "recover";

const GROUPS: RepairGroup[] = ["display", "sound_print", "network", "windows"];
/** Vô hại và xong ngay nên không hỏi lại. */
const NO_QUESTION = ["flush_dns", "clock"];

const repairQueue = new JobQueue(extractErrorMessage);

const Outcome: React.FC<{ result: JobResult }> = ({ result }) => {
  const Icon = result.ok ? CheckCircle2 : TriangleAlert;
  return (
    <span
      role="status"
      className={`mt-0.5 flex items-start gap-1.5 text-[13px] ${result.ok ? "text-emerald-700 dark:text-emerald-400" : WARN}`}
    >
      <Icon className="w-4 h-4 mt-px shrink-0" />
      <span className="min-w-0">{result.message}</span>
    </span>
  );
};

export const RepairPage: React.FC<RepairPageProps> = ({ isAdmin, onRequestElevate, onConfirm, onToast }) => {
  const { t } = useI18n();
  const { data: items, error, reload } = usePageData("repairs", listRepairs);
  const queue = useSyncExternalStore(repairQueue.subscribe, repairQueue.get);

  const [tab, setTab] = useRemembered<RepairTab>("repair.tab", "fix");

  const here = useRef(true);
  useEffect(() => {
    here.current = true;
    return () => void (here.current = false);
  }, []);

  const run = async (item: RepairItem) => {
    const summary = await repairQueue.start([item.id], runRepair);
    const result = repairQueue.get().results[item.id];
    // Còn ở trang này thì kết quả đã hiện ngay trong hàng
    if (summary && result && !here.current) onToast(result.ok ? "success" : "warning", item.name, result.message);
  };

  const ask = (item: RepairItem) => {
    if (NO_QUESTION.includes(item.id)) return void run(item);
    const notes = [item.slow && t("repair.slowNote"), item.needsRestart && t("repair.restartNote")];
    onConfirm({
      title: `${item.name}?`,
      description: item.effect,
      warningNote: notes.filter(Boolean).join(" ") || undefined,
      confirmLabel: actionLabel(item),
      tone: item.needsRestart ? "warning" : "primary",
      onConfirm: () => void run(item),
    });
  };

  const actionLabel = (item: RepairItem) => t(item.id === "disk_check" ? "repair.check" : "repair.fix");

  const button = (item: RepairItem) => {
    const width = "min-w-24 justify-center shrink-0";
    if (queue.running === item.id) {
      return (
        <button type="button" disabled className={`${SECONDARY} ${width}`}>
          <Loader2 className="w-4 h-4 animate-spin" />
          {t("repair.running")}
        </button>
      );
    }
    const locked = item.requiresAdmin && !isAdmin;
    return (
      <button
        type="button"
        disabled={queue.running !== null}
        onClick={() => (locked ? onRequestElevate() : ask(item))}
        aria-label={`${locked ? t("common.adminRequired") : actionLabel(item)}: ${item.name}`}
        className={`${SECONDARY} ${width}`}
      >
        {locked && <Shield className="w-4 h-4" />}
        {locked ? t("common.adminRequired") : actionLabel(item)}
      </button>
    );
  };

  return (
    <div className="space-y-4">
      <PageHeader title={t("repair.title")} subtitle={t("repair.subtitle")} />
      <Tabs<RepairTab>
        tabs={[
          { id: "fix", label: t("repair.tab.fix") },
          { id: "crash", label: t("repair.tab.crash") },
          { id: "drivers", label: t("repair.tab.drivers") },
          { id: "recover", label: t("repair.tab.recover") },
        ]}
        active={tab}
        onChange={setTab}
      />
      {error && <ErrorBanner message={error} onRetry={reload} />}
      {tab === "crash" ? (
        <CrashPanel repairs={items ?? []} onOpenRepairs={() => setTab("fix")} />
      ) : tab === "drivers" ? (
        <DriversPanel isAdmin={isAdmin} onRequestElevate={onRequestElevate} onConfirm={onConfirm} />
      ) : tab === "recover" ? (
        <RecoverPanel onToast={onToast} />
      ) : !items
        ? !error && <Busy label={t("common.loading")} />
        : GROUPS.map((group) => (
            <Section key={group} title={t(`repair.group.${group}`)}>
              {items
                .filter((item) => item.group === group)
                .map((item) => (
                  <Row
                    key={item.id}
                    title={item.name}
                    titleHint={item.effect}
                    tag={[item.slow && t("repair.slow"), item.needsRestart && t("repair.restart")]
                      .filter(Boolean)
                      .join(" · ")}
                    detail={
                      <>
                        {item.description}
                        {queue.results[item.id] && <Outcome result={queue.results[item.id]} />}
                      </>
                    }
                    wrap
                    trailing={button(item)}
                  />
                ))}
            </Section>
          ))}
    </div>
  );
};

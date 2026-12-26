import React, { useMemo, useState } from "react";
import { Loader2, Shield } from "lucide-react";
import { ContextMenuPanel } from "../components/ContextMenuPanel";
import { ErrorBanner } from "../components/ErrorBanner";
import { PageHeader } from "../components/PageHeader";
import { Busy, Empty, Note, Row, SECONDARY, SearchBox, Section, Switch, Tabs } from "../components/ui";
import { useI18n } from "../i18n";
import { applyTweaks, extractErrorMessage, listTweaks, runRepair } from "../lib/api";
import { matches, pendingSteps, suggestedLeft, type PendingStep } from "../lib/tweaks";
import { usePageData, useRemembered } from "../lib/usePageData";
import type { ToastAction, ToastKind, TweakChange, TweakGroup } from "../types/api";

interface TweaksPageProps {
  isAdmin: boolean;
  onRequestElevate: () => void;
  onToast: (kind: ToastKind, title: string, detail?: string, action?: ToastAction) => void;
  onOpenRollback: () => void;
}

type TweaksTab = "tweaks" | "menus";

const GROUPS: TweakGroup[] = ["ads", "privacy", "taskbar", "explorer", "speed", "other"];

export const TweaksPage: React.FC<TweaksPageProps> = ({ isAdmin, onRequestElevate, onToast, onOpenRollback }) => {
  const { t } = useI18n();
  const { data: items, error, reload } = usePageData("tweaks", listTweaks);
  const [tab, setTab] = useRemembered<TweaksTab>("tweaks.tab", "tweaks");
  const [search, setSearch] = useState("");
  const [busy, setBusy] = useState(false);
  const [pending, setPending] = useRemembered<PendingStep[]>("tweaks.pending", []);

  const shown = useMemo(() => (items ?? []).filter((item) => matches(item, search)), [items, search]);
  const left = suggestedLeft(items ?? []);

  const apply = async (changes: TweakChange[]) => {
    setBusy(true);
    try {
      await applyTweaks(changes);
      setPending(pendingSteps(items ?? [], changes, pending));
      if (changes.length > 1) {
        onToast("success", t("tweaks.changed").replace("{n}", String(changes.length)), undefined, {
          label: t("tweaks.undo"),
          onClick: onOpenRollback,
        });
      }
    } catch (err) {
      onToast("error", t("tweaks.failed"), extractErrorMessage(err));
    } finally {
      reload();
      setBusy(false);
    }
  };

  const restartTaskbar = async () => {
    setBusy(true);
    try {
      const done = await runRepair("restart_explorer");
      onToast(done.ok ? "success" : "warning", done.message);
      setPending(pending.filter((step) => step !== "explorer"));
    } catch (err) {
      onToast("error", t("tweaks.failed"), extractErrorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="space-y-4">
      <PageHeader title={t("tweaks.title")} subtitle={t("tweaks.subtitle")}>
        <SearchBox value={search} onChange={setSearch} placeholder={t("common.search")} />
      </PageHeader>
      <Tabs<TweaksTab>
        tabs={[
          { id: "tweaks", label: t("menus.tabTweaks") },
          { id: "menus", label: t("menus.tab") },
        ]}
        active={tab}
        onChange={setTab}
      />
      {pending.map((step) => (
        <Note key={step}>
          <div className="flex flex-wrap items-center justify-between gap-3">
            <span>{t(`tweaks.pending.${step}`)}</span>
            {step === "explorer" && (
              <button type="button" disabled={busy} onClick={() => void restartTaskbar()} className={SECONDARY}>
                {t("tweaks.pending.explorerRun")}
              </button>
            )}
          </div>
        </Note>
      ))}
      {tab === "menus" ? (
        <ContextMenuPanel
          search={search}
          isAdmin={isAdmin}
          onRequestElevate={onRequestElevate}
          onToast={onToast}
          onChanged={(item) => setPending(pendingSteps([item], [{ id: item.id, on: !item.on }], pending))}
        />
      ) : error ? (
        <ErrorBanner message={error} onRetry={reload} />
      ) : !items ? (
        <Busy label={t("common.loading")} />
      ) : (
        <>
          {!search && (
            <Section
              title={t("tweaks.suggestedTitle")}
              hint={
                left.length > 0
                  ? t("tweaks.suggestedLeft").replace("{n}", String(left.length))
                  : t("tweaks.suggestedDone")
              }
              actions={
                left.length > 0 && (
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void apply(left.map((item) => ({ id: item.id, on: true })))}
                    className={SECONDARY}
                  >
                    {busy && <Loader2 className="w-4 h-4 animate-spin" />}
                    {t("tweaks.suggestedRun").replace("{n}", String(left.length))}
                  </button>
                )
              }
            />
          )}
          {shown.length === 0 && <Empty>{t("tweaks.none")}</Empty>}
          {GROUPS.map((group) => {
            const inGroup = shown.filter((item) => item.group === group);
            if (inGroup.length === 0) return null;
            return (
              <Section
                key={group}
                title={t(`tweaks.group.${group}`)}
                hint={t("tweaks.count")
                  .replace("{on}", String(inGroup.filter((item) => item.on).length))
                  .replace("{all}", String(inGroup.length))}
              >
                {inGroup.map((item) => (
                  <Row
                    key={item.id}
                    title={item.name}
                    titleHint={item.name}
                    tag={[
                      item.suggested && !item.on && t("tweaks.suggestedTag"),
                      item.takes !== "now" && t(`tweaks.takes.${item.takes}`),
                    ]
                      .filter(Boolean)
                      .join(" · ")}
                    detail={item.note}
                    wrap
                    trailing={
                      item.requiresAdmin && !isAdmin ? (
                        <button
                          type="button"
                          onClick={onRequestElevate}
                          aria-label={`${t("common.adminRequired")}: ${item.name}`}
                          className={SECONDARY}
                        >
                          <Shield className="w-4 h-4" />
                          {t("common.adminRequired")}
                        </button>
                      ) : (
                        <Switch
                          on={item.on}
                          label={item.name}
                          onClick={() => !busy && void apply([{ id: item.id, on: !item.on }])}
                        />
                      )
                    }
                  />
                ))}
              </Section>
            );
          })}
        </>
      )}
    </div>
  );
};

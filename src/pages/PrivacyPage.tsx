import React, { useState } from "react";
import { Loader2 } from "lucide-react";
import { AppIcon } from "../components/AppIcon";
import { ErrorBanner } from "../components/ErrorBanner";
import { PageHeader } from "../components/PageHeader";
import { Busy, DANGER, Empty, Row, Section, SelectAll } from "../components/ui";
import { useI18n } from "../i18n";
import { clearPrivacyTraces, extractErrorMessage, fmtNumber, listPrivacyTraces } from "../lib/api";
import { canClear, lossLines, traceName } from "../lib/privacy";
import { usePageData } from "../lib/usePageData";
import type { ConfirmOptions, PrivacyTrace, ToastKind } from "../types/api";

interface PrivacyPageProps {
  onConfirm: (opts: ConfirmOptions) => void;
  onToast: (kind: ToastKind, title: string, detail?: string) => void;
}

export const PrivacyPage: React.FC<PrivacyPageProps> = ({ onConfirm, onToast }) => {
  const { t } = useI18n();
  const { data, error, loading, measuredAt, reload } = usePageData("privacy", listPrivacyTraces);
  const [selected, setSelected] = useState<ReadonlySet<string>>(new Set());
  const [busy, setBusy] = useState(false);

  const traces = data ?? [];
  const picked = traces.filter((trace) => selected.has(trace.id) && canClear(trace));

  const clear = async () => {
    setBusy(true);
    try {
      const results = await clearPrivacyTraces(picked.map((trace) => trace.id));
      const failed = results.filter((r) => r.error);
      const text = failed.length === 0 ? t("priv.done") : t("priv.partial");
      onToast(
        failed.length === 0 ? "success" : "warning",
        text.replace("{n}", String(results.length - failed.length)).replace("{failed}", String(failed.length)),
        failed.map((r) => `${r.name}: ${r.error}`).join("\n") || undefined
      );
      setSelected(new Set());
    } catch (err) {
      onToast("error", t("priv.failed"), extractErrorMessage(err));
    } finally {
      reload();
      setBusy(false);
    }
  };

  const ask = () =>
    onConfirm({
      title: t("priv.confirmTitle").replace("{n}", String(picked.length)),
      description: t("priv.confirmDesc"),
      items: lossLines(picked),
      confirmLabel: t("priv.confirmBtn"),
      tone: "danger",
      onConfirm: clear,
    });

  const toggle = (id: string) => {
    const next = new Set(selected);
    if (!next.delete(id)) next.add(id);
    setSelected(next);
  };

  const row = (trace: PrivacyTrace) => (
    <Row
      key={trace.id}
      icon={trace.iconSource && <AppIcon name={trace.name} source={trace.iconSource} size="sm" />}
      title={trace.group === "browser" && trace.profile ? trace.profile : trace.name}
      titleHint={traceName(trace)}
      tag={trace.profile && trace.name}
      warn={trace.openApp && t("priv.open")}
      detail={trace.group === "windows" && `${trace.note}. ${trace.loses}`}
      wrap
      checked={selected.has(trace.id) && canClear(trace)}
      frozen={canClear(trace) ? undefined : trace.openApp ? t("priv.open") : t("priv.empty")}
      onToggle={() => toggle(trace.id)}
      value={
        trace.count === null
          ? t("priv.unknown")
          : trace.count === 0
            ? t("priv.empty")
            : t("priv.items").replace("{n}", fmtNumber(trace.count))
      }
    />
  );

  const section = (group: PrivacyTrace["group"], title: string, hint?: string) => {
    const items = traces.filter((trace) => trace.group === group);
    return (
      <Section
        title={title}
        hint={hint}
        lead={
          <SelectAll
            ids={items.filter(canClear).map((trace) => trace.id)}
            selected={selected}
            onChange={setSelected}
            label={`${t("common.selectAll")}: ${title}`}
          />
        }
      >
        {items.length > 0 ? items.map(row) : <Empty>{t("priv.noBrowsers")}</Empty>}
      </Section>
    );
  };

  return (
    <div className="space-y-4">
      <PageHeader
        title={t("priv.title")}
        subtitle={t("priv.subtitle")}
        loading={loading || busy}
        measuredAt={measuredAt}
        onRefresh={reload}
      >
        <button type="button" disabled={busy || loading || picked.length === 0} onClick={ask} className={DANGER}>
          {busy && <Loader2 className="w-4 h-4 animate-spin" />}
          {t("priv.clear").replace("{n}", String(picked.length))}
        </button>
      </PageHeader>
      {error && <ErrorBanner message={error} onRetry={reload} />}
      {!data ? (
        !error && <Busy label={t("common.loading")} />
      ) : (
        <>
          {section("windows", t("priv.windows"))}
          {section("browser", t("priv.browsers"), traces.find((trace) => trace.group === "browser")?.loses)}
        </>
      )}
    </div>
  );
};

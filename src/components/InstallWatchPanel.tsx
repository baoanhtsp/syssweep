import React, { useState } from "react";
import { Loader2, Play, Search } from "lucide-react";
import { useI18n } from "../i18n";
import {
  checkInstallWatch,
  extractErrorMessage,
  fmtDateTime,
  installWatchStarted,
  openInExplorer,
  startInstallWatch,
  stopInstallWatch,
} from "../lib/api";
import { usePageData, useRemembered } from "../lib/usePageData";
import type { InstallChanges, ToastKind } from "../types/api";
import { ErrorBanner } from "./ErrorBanner";
import { Busy, Empty, MUTED, PRIMARY, Row, SECONDARY, Section, SubHead } from "./ui";

interface Props {
  onToast: (kind: ToastKind, title: string, detail?: string) => void;
}

/** Tab "Theo dõi cài đặt": ghi mốc trước khi cài, cài xong thì xem bộ cài đã thêm gì. */
export const InstallWatchPanel: React.FC<Props> = ({ onToast }) => {
  const { t } = useI18n();
  const { data: started, error, loading, measuredAt, reload } = usePageData("installWatch", installWatchStarted);
  const [found, setFound] = useRemembered<InstallChanges | null>("installWatch.found", null);
  const [busy, setBusy] = useState(false);

  if (error) return <ErrorBanner message={error} onRetry={reload} />;
  if (loading && !measuredAt) return <Busy label={t("common.loading")} />;

  const run = async (job: () => Promise<InstallChanges | null>) => {
    setBusy(true);
    try {
      setFound(await job());
      reload();
    } catch (err) {
      onToast("error", t("iw.tab"), extractErrorMessage(err));
    } finally {
      setBusy(false);
    }
  };
  const start = () => run(async () => (await startInstallWatch(), null));
  const check = () => run(checkInstallWatch);
  const stop = () => run(async () => (await stopInstallWatch(), null));

  const list = (title: string, count: number, rows: React.ReactNode) =>
    count > 0 && (
      <>
        <SubHead title={`${title} (${count})`} />
        {rows}
      </>
    );
  const nothing = found && found.apps.length + found.folders.length + found.autostart.length === 0;

  return (
    <Section
      title={t("iw.tab")}
      hint={started ? t("iw.since").replace("{date}", fmtDateTime(started)) : t("iw.hint")}
      actions={
        started ? (
          <>
            <button type="button" disabled={busy} onClick={() => void stop()} className={SECONDARY}>
              {t("iw.stop")}
            </button>
            <button type="button" disabled={busy} onClick={() => void check()} className={PRIMARY}>
              {busy ? <Loader2 className="w-4 h-4 animate-spin" /> : <Search className="w-4 h-4" />}
              {t("iw.check")}
            </button>
          </>
        ) : (
          <button type="button" disabled={busy} onClick={() => void start()} className={PRIMARY}>
            {busy ? <Loader2 className="w-4 h-4 animate-spin" /> : <Play className="w-4 h-4" />}
            {t("iw.start")}
          </button>
        )
      }
    >
      {!started ? (
        <ol className={`p-4 pl-9 list-decimal text-sm space-y-1 ${MUTED}`}>
          <li>{t("iw.step1")}</li>
          <li>{t("iw.step2")}</li>
          <li>{t("iw.step3")}</li>
        </ol>
      ) : !found ? (
        <Empty>{t("iw.waiting")}</Empty>
      ) : nothing ? (
        <Empty>{t("iw.nothing")}</Empty>
      ) : (
        <>
          {list(t("iw.apps"), found.apps.length, found.apps.map((a) => <Row key={a} title={a} />))}
          {list(
            t("iw.autostart"),
            found.autostart.length,
            found.autostart.map((a) => (
              <Row key={a.key} title={a.name} tag={t(`watch.kind.${a.kind}`)} detail={a.command} detailTitle={a.command} />
            ))
          )}
          {list(
            t("iw.folders"),
            found.folders.length,
            found.folders.map((f) => <Row key={f} title={f} titleHint={f} onOpen={() => void openInExplorer(f)} />)
          )}
          <p className={`px-4 py-3 text-xs ${MUTED}`}>{t("iw.note")}</p>
        </>
      )}
    </Section>
  );
};

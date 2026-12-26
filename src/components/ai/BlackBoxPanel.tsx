import React from "react";
import { History, Search } from "lucide-react";
import { useI18n } from "../../i18n";
import { visibleEntries } from "../../lib/blackBox";
import {
  extractErrorMessage,
  fmtDateTime,
  fmtNumber,
  isScanCancelled,
  restoreBlackBox,
  scanBlackBox,
  setBlackBoxRecording,
} from "../../lib/api";
import { markFilesChanged, pageCache, usePageData, useRemembered } from "../../lib/usePageData";
import type { BlackBoxEntry, BlackBoxReport } from "../../types/api";
import { ErrorBanner } from "../ErrorBanner";
import { ScanProgress } from "../ScanProgress";
import { useShowMore } from "../ShowMore";
import { CARD, Empty, PRIMARY, Row, SECONDARY, Section } from "../ui";
import type { PanelProps } from "./parts";

const DAYS = [1, 7, 30] as const;
const KEY = "blackBox";

export const BlackBoxPanel: React.FC<PanelProps> = ({ onConfirm, onToast, onOpen }) => {
  const { t } = useI18n();
  const [days, setDays] = useRemembered<number>("ai.boxDays", 7);
  const [onlyRestorable, setOnlyRestorable] = useRemembered("ai.boxRestorable", false);
  const [withRepos, setWithRepos] = useRemembered("ai.boxRepos", false);
  const box = usePageData<BlackBoxReport>(KEY, () => scanBlackBox(days), false);
  const scan = () => void pageCache.load(KEY, () => scanBlackBox(days));
  const entries = visibleEntries(box.data?.entries ?? [], { onlyRestorable, withRepos });
  const { shown, more } = useShowMore(entries);
  const recording = box.data?.recording ?? false;

  const restore = (entry: BlackBoxEntry) =>
    onConfirm({
      title: t("aid.restoreTitle"),
      description: t(entry.exists ? "aid.restoreOver" : "aid.restoreGone"),
      items: [entry.path],
      confirmLabel: t("aid.restore"),
      tone: "warning",
      onConfirm: async () => {
        try {
          onToast("success", t("aid.restore"), await restoreBlackBox(entry.id));
          markFilesChanged();
          scan();
        } catch (err) {
          onToast("error", t("aid.restore"), extractErrorMessage(err));
        }
      },
    });

  const switchRecording = () =>
    onConfirm({
      title: t(recording ? "aid.recordOffTitle" : "aid.recordOnTitle"),
      description: t(recording ? "aid.recordOffDesc" : "aid.recordOnDesc"),
      warningNote: recording ? undefined : t("aid.recordOnNote"),
      confirmLabel: t(recording ? "aid.recordOff" : "aid.recordOn"),
      tone: recording ? "warning" : "primary",
      onConfirm: async () => {
        try {
          const now = await setBlackBoxRecording(!recording);
          pageCache.set<BlackBoxReport>(KEY, (prev) => ({ ...prev, recording: now }));
          onToast("success", t("aid.boxTitle"), t(now ? "aid.recordIsOn" : "aid.recordIsOff"));
        } catch (err) {
          onToast("error", t("aid.boxTitle"), extractErrorMessage(err));
        }
      },
    });

  const check = (label: string, value: boolean, set: (v: boolean) => void) => (
    <label className="inline-flex items-center gap-2 text-sm text-slate-700 dark:text-zinc-300 cursor-pointer">
      <input
        type="checkbox"
        checked={value}
        onChange={() => set(!value)}
        className="w-4 h-4 rounded border-slate-300 dark:border-zinc-600 text-sky-700 cursor-pointer"
      />
      {label}
    </label>
  );

  return (
    <div className="space-y-4">
      <div className={`${CARD} p-4 space-y-3`}>
        <p className="text-sm text-slate-700 dark:text-zinc-300">{t("aid.boxIntro")}</p>
        <div className="flex flex-wrap items-center gap-3">
          <select
            aria-label={t("aid.boxTitle")}
            value={days}
            onChange={(e) => setDays(Number(e.target.value))}
            className="px-2.5 py-2 rounded-xl text-sm bg-white dark:bg-zinc-900 border border-slate-200 dark:border-zinc-700 cursor-pointer"
          >
            {DAYS.map((d) => (
              <option key={d} value={d}>
                {t("aid.boxDays", d).replace("{n}", String(d))}
              </option>
            ))}
          </select>
          <button type="button" className={PRIMARY} disabled={box.loading} onClick={scan}>
            <Search className="w-4 h-4" />
            {t(box.data ? "common.rescan" : "aid.boxScan")}
          </button>
          {box.data && (
            <>
              {check(t("aid.onlyRestorable"), onlyRestorable, setOnlyRestorable)}
              {check(t("aid.withRepos"), withRepos, setWithRepos)}
              <button type="button" className={`${SECONDARY} ml-auto`} onClick={switchRecording}>
                <span className={`w-2 h-2 rounded-full ${recording ? "bg-emerald-500" : "bg-slate-300 dark:bg-zinc-600"}`} />
                {t(recording ? "aid.recordOff" : "aid.recordOn")}
              </button>
            </>
          )}
        </div>
      </div>

      {box.error && !isScanCancelled(box.error) && <ErrorBanner message={box.error} onRetry={scan} />}
      {box.loading ? (
        <div className={CARD}>
          <ScanProgress kind="blackBox" path={t("aid.boxReading")} />
        </div>
      ) : (
        box.data && (
          <Section
            title={t("aid.boxTitle")}
            hint={t("aid.boxCount", entries.length)
              .replace("{n}", fmtNumber(entries.length))
              .replace("{s}", fmtNumber(box.data.sessions))}
          >
            {entries.length === 0 && <Empty>{t("aid.boxEmpty")}</Empty>}
            {shown.map((e) => (
              <Row
                key={e.id}
                title={e.path}
                detail={[t(`aid.action.${e.action}`), `${e.tool} (${e.project})`, e.note].filter(Boolean).join(" • ")}
                detailTitle={e.note ?? e.project}
                date={fmtDateTime(e.time)}
                onOpen={e.exists ? () => onOpen(e.path) : undefined}
              >
                {e.restorable && (
                  <button type="button" className={SECONDARY} onClick={() => restore(e)}>
                    <History className="w-3.5 h-3.5" />
                    {t("aid.restore")}
                  </button>
                )}
              </Row>
            ))}
            {more}
          </Section>
        )
      )}
    </div>
  );
};

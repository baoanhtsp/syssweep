import React, { useState } from "react";
import { LifeBuoy, Store } from "lucide-react";
import { useI18n } from "../i18n";
import { extractErrorMessage, listDrives, openProjectPage, recoverStatus, startRecover } from "../lib/api";
import { usePageData, useRemembered } from "../lib/usePageData";
import type { ToastKind } from "../types/api";
import { ErrorBanner } from "./ErrorBanner";
import { Busy, FIELD, MUTED, Note, PRIMARY, SECONDARY, STRONG, Section } from "./ui";

interface Props {
  onToast: (kind: ToastKind, title: string, detail?: string) => void;
}

const Field: React.FC<{ label: string; hint?: string; children: React.ReactNode }> = ({ label, hint, children }) => (
  <label className="block space-y-1">
    <span className={`block text-sm font-medium ${STRONG}`}>{label}</span>
    {children}
    {hint && <span className={`block text-xs ${MUTED}`}>{hint}</span>}
  </label>
);

/** Tab "Cứu tệp đã xóa": điền vài ô rồi mở công cụ của Microsoft. */
export const RecoverPanel: React.FC<Props> = ({ onToast }) => {
  const { t } = useI18n();
  const { data: status, error, reload } = usePageData("recover", recoverStatus);
  const { data: drives } = usePageData("drives", listDrives);
  const [picked, setSource] = useRemembered("recover.source", "");
  const [target, setTarget] = useRemembered("recover.target", "");
  const [folder, setFolder] = useRemembered("recover.folder", "");
  const [name, setName] = useRemembered("recover.name", "");
  const [deep, setDeep] = useRemembered("recover.deep", false);
  const [opening, setOpening] = useState(false);
  const source = picked || drives?.[0]?.letter || "C:";

  if (error) return <ErrorBanner message={error} onRetry={reload} />;
  if (!status) return <Busy label={t("common.loading")} />;

  const openStore = () =>
    openProjectPage("winfr").catch((err: unknown) => onToast("error", t("rec.title"), extractErrorMessage(err)));

  const start = async () => {
    setOpening(true);
    try {
      onToast("info", t("rec.title"), await startRecover({ source, target, folder, name, deep }));
    } catch (err) {
      onToast("error", t("rec.title"), extractErrorMessage(err));
    } finally {
      setOpening(false);
    }
  };

  return (
    <div className="space-y-4">
      <Note>{t("rec.stop")}</Note>
      <Section title={t("rec.title")} hint={t("rec.hint")}>
        {!status.installed ? (
          <div className="p-4 space-y-3">
            <p className={`text-sm ${MUTED}`}>{t("rec.missing")}</p>
            <div className="flex flex-wrap gap-2">
              <button type="button" onClick={openStore} className={PRIMARY}>
                <Store className="w-4 h-4" />
                {t("rec.openStore")}
              </button>
              <button type="button" onClick={reload} className={SECONDARY}>
                {t("rec.recheck")}
              </button>
            </div>
          </div>
        ) : (
          <form
            className="p-4 space-y-4 max-w-2xl"
            onSubmit={(e) => {
              e.preventDefault();
              void start();
            }}
          >
            <Field label={t("rec.source")}>
              <select value={source} onChange={(e) => setSource(e.target.value)} className={`${FIELD} w-full cursor-pointer`}>
                {(drives ?? []).map((d) => (
                  <option key={d.letter} value={d.letter}>
                    {[d.letter, d.label].filter(Boolean).join(" ")}
                  </option>
                ))}
              </select>
            </Field>
            <Field label={t("rec.folder")} hint={t("rec.folderHint")}>
              <input value={folder} onChange={(e) => setFolder(e.target.value)} className={`${FIELD} w-full`} />
            </Field>
            <Field label={t("rec.name")} hint={t("rec.nameHint")}>
              <input value={name} onChange={(e) => setName(e.target.value)} className={`${FIELD} w-full`} />
            </Field>
            <Field label={t("rec.target")} hint={t("rec.targetHint").replace("{drive}", source)}>
              <input value={target} onChange={(e) => setTarget(e.target.value)} className={`${FIELD} w-full`} />
            </Field>
            <Field label={t("rec.mode")}>
              <select
                value={deep ? "deep" : "quick"}
                onChange={(e) => setDeep(e.target.value === "deep")}
                className={`${FIELD} w-full cursor-pointer`}
              >
                <option value="quick">{t("rec.quick")}</option>
                <option value="deep">{t("rec.deep")}</option>
              </select>
            </Field>
            <button type="submit" disabled={opening || !target.trim()} className={PRIMARY}>
              <LifeBuoy className="w-4 h-4" />
              {t("rec.start")}
            </button>
          </form>
        )}
      </Section>
    </div>
  );
};

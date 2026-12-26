import React, { useState } from "react";
import { AlertTriangle, FolderCode, Loader2, ShieldAlert, X } from "lucide-react";
import { useI18n } from "../i18n";
import type { ConfirmOptions } from "../types/api";
import { Dialog } from "./Dialog";

interface ConfirmModalProps {
  options: ConfirmOptions | null;
  onClose: () => void;
}

export const ConfirmModal: React.FC<ConfirmModalProps> = ({ options, onClose }) => {
  const { t } = useI18n();
  const [busy, setBusy] = useState(false);

  if (!options) return null;

  const tone = options.tone ?? "danger";
  const toneIconBg =
    tone === "danger"
      ? "bg-rose-100 text-rose-700 dark:bg-rose-500/15 dark:text-rose-400"
      : tone === "warning"
      ? "bg-amber-100 text-amber-700 dark:bg-amber-500/15 dark:text-amber-400"
      : "bg-sky-100 text-sky-700 dark:bg-sky-500/15 dark:text-sky-400";

  const confirmBtnCls =
    tone === "danger"
      ? "bg-rose-600 hover:bg-rose-700 text-white focus:ring-rose-500/40"
      : tone === "warning"
      ? "bg-amber-700 hover:bg-amber-800 text-white focus:ring-amber-500/40"
      : "bg-sky-700 hover:bg-sky-800 text-white focus:ring-sky-500/40";

  const handleConfirm = async () => {
    setBusy(true);
    try {
      await options.onConfirm();
      onClose();
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog labelledBy="confirm-modal-title" locked={busy} onClose={onClose} className="max-w-lg">
      <div className="max-h-[calc(100vh-3rem)] flex flex-col">
        {/* Header */}
        <div className="p-5 pb-4 flex items-start gap-3.5 shrink-0">
          <div className={`w-10 h-10 rounded-xl flex items-center justify-center shrink-0 ${toneIconBg}`}>
            {tone === "danger" ? (
              <AlertTriangle className="w-5 h-5" />
            ) : (
              <ShieldAlert className="w-5 h-5" />
            )}
          </div>
          <div className="flex-1 min-w-0">
            <h3
              id="confirm-modal-title"
              className="text-[15.5px] font-semibold text-slate-900 dark:text-zinc-50 leading-snug"
            >
              {options.title}
            </h3>
            <p className="mt-1.5 text-[13px] text-slate-600 dark:text-zinc-400 leading-relaxed">
              {options.description}
            </p>
          </div>
          <button
            type="button"
            disabled={busy}
            onClick={onClose}
            aria-label={t("common.close")}
            className="p-1.5 rounded-lg text-slate-600 dark:text-zinc-400 hover:text-slate-900 dark:hover:text-zinc-200 hover:bg-slate-100 dark:hover:bg-zinc-800 transition-colors cursor-pointer disabled:opacity-40"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="min-h-0 overflow-y-auto">
          {options.workRelated && (
            <div className="px-5 pb-3">
              <div className="rounded-xl px-3.5 py-2.5 flex items-start gap-2 text-[13px] font-medium bg-rose-50 dark:bg-rose-500/10 border border-rose-300 dark:border-rose-500/40 text-rose-800 dark:text-rose-200">
                <FolderCode className="w-4 h-4 mt-0.5 shrink-0" />
                <span>{options.workNote ?? t("work.confirm")}</span>
              </div>
            </div>
          )}

          {/* Optional items list */}
          {options.items && options.items.length > 0 && (
            <div className="px-5 pb-3">
              <div className="max-h-44 overflow-y-auto rounded-xl bg-slate-50 dark:bg-zinc-950/80 border border-slate-200/80 dark:border-zinc-800 p-3 space-y-1.5">
                {options.items.map((item, idx) => (
                  <div
                    key={`${item}-${idx}`}
                    className="text-xs font-mono text-slate-700 dark:text-zinc-300 flex items-start gap-2"
                  >
                    <span className="text-slate-600 dark:text-zinc-600 select-none">•</span>
                    <span className="min-w-0 break-words">{item}</span>
                  </div>
                ))}
              </div>
            </div>
          )}

          {/* Optional Warning Note */}
          {options.warningNote && (
            <div className="px-5 pb-4">
              <div className="rounded-xl px-3.5 py-2.5 text-xs bg-amber-50 dark:bg-amber-500/10 border border-amber-200/80 dark:border-amber-500/20 text-amber-800 dark:text-amber-300">
                {options.warningNote}
              </div>
            </div>
          )}
        </div>

        {/* Footer */}
        <div className="shrink-0 px-5 py-3.5 bg-slate-50/80 dark:bg-zinc-900/80 border-t border-slate-200/80 dark:border-zinc-800 flex items-center justify-end gap-2.5">
          <button
            type="button"
            disabled={busy}
            onClick={onClose}
            data-autofocus
            className="px-4 py-2 rounded-xl text-[13px] font-medium text-slate-700 dark:text-zinc-300 bg-white dark:bg-zinc-800 border border-slate-200 dark:border-zinc-700 hover:bg-slate-100 dark:hover:bg-zinc-700 transition-colors cursor-pointer disabled:opacity-50"
          >
            {options.cancelLabel ?? t("common.cancel")}
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={handleConfirm}
            className={`inline-flex items-center gap-2 px-4 py-2 rounded-xl text-[13px] font-semibold transition-colors focus:outline-none focus:ring-2 cursor-pointer disabled:opacity-60 ${confirmBtnCls}`}
          >
            {busy && <Loader2 className="w-4 h-4 animate-spin" />}
            <span>{busy ? t("common.working") : (options.confirmLabel ?? t("common.confirm"))}</span>
          </button>
        </div>
      </div>
    </Dialog>
  );
};

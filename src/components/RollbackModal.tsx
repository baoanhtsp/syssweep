import React, { useCallback, useEffect, useState } from "react";
import { rollbackState, rollbackTarget } from "../lib/rollbackLabel";
import { ArrowRight, History, Loader2, RefreshCw, RotateCcw, X } from "lucide-react";
import { useI18n } from "../i18n";
import {
  extractErrorMessage,
  fmtDateTime,
  getRollbackHistory,
  revertRollbackEntry,
} from "../lib/api";
import { pageCache } from "../lib/usePageData";
import type { RollbackEntry, ToastKind } from "../types/api";
import { Dialog } from "./Dialog";
import { ErrorBanner } from "./ErrorBanner";

interface RollbackModalProps {
  open: boolean;
  onClose: () => void;
  onToast: (kind: ToastKind, title: string, detail?: string) => void;
}

export const RollbackModal: React.FC<RollbackModalProps> = ({
  open,
  onClose,
  onToast,
}) => {
  const { t } = useI18n();
  const [entries, setEntries] = useState<RollbackEntry[]>([]);
  const [loading, setLoading] = useState(false);
  const [revertingId, setRevertingId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  // Thông báo góc màn hình nằm dưới hộp thoại nên phải hiện cả trong hộp
  const [done, setDone] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const data = await getRollbackHistory();
      setEntries(data);
    } catch (err) {
      setError(extractErrorMessage(err));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (open) {
      setDone(null);
      void load();
    }
  }, [open, load]);

  if (!open) return null;

  const handleRevert = async (entry: RollbackEntry) => {
    setRevertingId(entry.id);
    setDone(null);
    try {
      const msg = await revertRollbackEntry(entry.id);
      onToast("success", t("rollback.reverted"), msg || entry.description);
      setDone(msg || entry.description);
      pageCache.markAllStale();
      await load();
    } catch (err) {
      setError(extractErrorMessage(err));
    } finally {
      setRevertingId(null);
    }
  };

  const categoryBadge = (cat: RollbackEntry["category"]) => {
    switch (cat) {
      case "startup":
        return "bg-sky-50 text-sky-700 border-sky-200 dark:bg-sky-500/10 dark:text-sky-300 dark:border-sky-500/20";
      case "service":
        return "bg-violet-50 text-violet-700 border-violet-200 dark:bg-violet-500/10 dark:text-violet-300 dark:border-violet-500/20";
      case "power":
        return "bg-amber-50 text-amber-700 border-amber-200 dark:bg-amber-500/10 dark:text-amber-300 dark:border-amber-500/20";
      case "tweak":
      case "menu":
        return "bg-lime-50 text-lime-800 border-lime-200 dark:bg-lime-500/10 dark:text-lime-300 dark:border-lime-500/20";
      case "task":
        return "bg-emerald-50 text-emerald-700 border-emerald-200 dark:bg-emerald-500/10 dark:text-emerald-300 dark:border-emerald-500/20";
    }
  };

  return (
    <Dialog
      labelledBy="rollback-modal-title"
      locked={revertingId !== null}
      onClose={onClose}
      className="max-w-2xl max-h-[82vh]"
    >
      <div className="max-h-[82vh] flex flex-col">
        {/* Header */}
        <div className="px-5 py-4 border-b border-slate-200/80 dark:border-zinc-800 flex items-center justify-between gap-3">
          <div className="flex items-center gap-3 min-w-0">
            <div className="w-9 h-9 rounded-xl bg-sky-500/10 text-sky-700 dark:text-sky-400 flex items-center justify-center shrink-0">
              <History className="w-5 h-5" />
            </div>
            <div className="min-w-0">
              <h3
                id="rollback-modal-title"
                className="text-[15.5px] font-semibold text-slate-900 dark:text-zinc-50"
              >
                {t("rollback.title")}
              </h3>
              <p className="text-xs text-slate-600 dark:text-zinc-400">
                {t("rollback.subtitle")}
              </p>
            </div>
          </div>
          <div className="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              onClick={() => void load()}
              disabled={loading}
              className="p-2 rounded-lg text-slate-600 hover:text-slate-900 dark:text-zinc-400 dark:hover:text-zinc-100 hover:bg-slate-100 dark:hover:bg-zinc-800 transition-colors cursor-pointer"
              title={t("common.refresh")}
            >
              <RefreshCw className={`w-4 h-4 ${loading ? "animate-spin" : ""}`} />
            </button>
            <button
              type="button"
              onClick={onClose}
              className="p-2 rounded-lg text-slate-600 hover:text-slate-900 dark:text-zinc-400 dark:hover:text-zinc-100 hover:bg-slate-100 dark:hover:bg-zinc-800 transition-colors cursor-pointer"
              aria-label={t("common.close")}
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>

        {/* Body */}
        <div className="flex-1 overflow-y-auto p-5 space-y-3">
          {done && (
            <p role="status" className="p-3 rounded-xl text-[13px] bg-emerald-50 dark:bg-emerald-500/10 border border-emerald-200 dark:border-emerald-500/25 text-emerald-800 dark:text-emerald-200">
              {t("rollback.reverted")}: {done}
            </p>
          )}
          {error && <ErrorBanner message={error} onRetry={() => void load()} />}

          {loading && entries.length === 0 ? (
            <div className="py-12 flex flex-col items-center justify-center gap-2 text-slate-600 dark:text-zinc-400">
              <Loader2 className="w-6 h-6 animate-spin text-sky-500" />
              <span className="text-sm">{t("common.loading")}</span>
            </div>
          ) : entries.length === 0 ? (
            <div className="py-12 text-center text-sm text-slate-600 dark:text-zinc-400">
              {t("rollback.empty")}
            </div>
          ) : (
            entries.map((entry) => (
              <div
                key={entry.id}
                className="p-3.5 rounded-xl border border-slate-200/80 dark:border-zinc-800 bg-slate-50/60 dark:bg-zinc-950/60 flex items-start justify-between gap-4"
              >
                <div className="min-w-0 flex-1 space-y-1.5">
                  <div className="flex flex-wrap items-center gap-2">
                    <span
                      className={`px-2 py-0.5 text-xs font-semibold rounded-md border ${categoryBadge(
                        entry.category
                      )}`}
                    >
                      {t(`rollback.cat.${entry.category}`)}
                    </span>
                    <span className="text-xs font-semibold text-slate-800 dark:text-zinc-100 truncate">
                      {rollbackTarget(entry.target)}
                    </span>
                    <span className="text-xs text-slate-600 dark:text-zinc-400 tabular-nums">
                      {fmtDateTime(entry.timestamp)}
                    </span>
                  </div>
                  <p className="text-xs text-slate-600 dark:text-zinc-400">
                    {entry.description}
                  </p>
                  <div className="flex flex-wrap items-center gap-1.5 text-xs font-mono">
                    {/* Giá trị cũ của hai loại này là dữ liệu máy, không phải chữ để đọc */}
                    {entry.category !== "tweak" && entry.category !== "menu" && (
                      <>
                        <span className="px-1.5 py-0.5 rounded bg-slate-200/70 dark:bg-zinc-800 text-slate-700 dark:text-zinc-300">
                          {t("rollback.from")} {rollbackState(entry.previousValue, t)}
                        </span>
                        <ArrowRight className="w-3 h-3 text-slate-600 dark:text-zinc-400" />
                      </>
                    )}
                    <span className="px-1.5 py-0.5 rounded bg-sky-500/10 text-sky-700 dark:text-sky-300">
                      {t("rollback.to")} {rollbackState(entry.newValue, t)}
                    </span>
                  </div>
                </div>

                <button
                  type="button"
                  disabled={!entry.canRevert || revertingId === entry.id}
                  onClick={() => void handleRevert(entry)}
                  className="shrink-0 inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium bg-white dark:bg-zinc-800 border border-slate-200 dark:border-zinc-700 text-slate-700 dark:text-zinc-200 hover:border-sky-400 hover:text-sky-700 dark:hover:text-sky-300 transition-colors cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed"
                >
                  {revertingId === entry.id ? (
                    <Loader2 className="w-3.5 h-3.5 animate-spin" />
                  ) : (
                    <RotateCcw className="w-3.5 h-3.5" />
                  )}
                  <span>{t("rollback.revert")}</span>
                </button>
              </div>
            ))
          )}
        </div>
      </div>
    </Dialog>
  );
};

import React from "react";
import { AlertCircle, RefreshCw, ShieldAlert } from "lucide-react";
import { useI18n } from "../i18n";
import { needsElevation } from "../lib/elevation";

interface ErrorBannerProps {
  message: string;
  onRetry?: () => void;
  showElevate?: boolean;
  onElevate?: () => void;
}

export const ErrorBanner: React.FC<ErrorBannerProps> = ({
  message,
  onRetry,
  showElevate,
  onElevate,
}) => {
  const { t } = useI18n();

  return (
    <div className="p-4 rounded-xl bg-rose-50/90 dark:bg-rose-500/10 border border-rose-200 dark:border-rose-500/25 flex flex-wrap items-center justify-between gap-3">
      <div className="flex items-start gap-2.5 min-w-0 flex-1">
        <AlertCircle className="w-4 h-4 text-rose-700 dark:text-rose-400 shrink-0 mt-0.5" />
        <p className="text-[13px] text-rose-800 dark:text-rose-200 break-words leading-relaxed">
          {message}
        </p>
      </div>
      <div className="flex items-center gap-2 shrink-0">
        {showElevate && onElevate && needsElevation(message) && (
          <button
            type="button"
            onClick={onElevate}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold bg-amber-700 hover:bg-amber-800 text-white transition-colors cursor-pointer"
          >
            <ShieldAlert className="w-3.5 h-3.5" />
            <span>{t("sidebar.elevate")}</span>
          </button>
        )}
        {onRetry && (
          <button
            type="button"
            onClick={onRetry}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium bg-white dark:bg-zinc-900 border border-rose-200 dark:border-rose-500/30 text-rose-700 dark:text-rose-300 hover:bg-rose-100/70 dark:hover:bg-rose-500/20 transition-colors cursor-pointer"
          >
            <RefreshCw className="w-3.5 h-3.5" />
            <span>{t("common.retry")}</span>
          </button>
        )}
      </div>
    </div>
  );
};

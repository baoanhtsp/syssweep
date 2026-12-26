import React, { useContext, useEffect } from "react";
import { RefreshCw } from "lucide-react";
import { useI18n } from "../i18n";
import { fmtTime } from "../lib/api";
import { PAGE_THEME, PageContext } from "../lib/pageTheme";
import { IconTile } from "./IconTile";

interface PageHeaderProps {
  title: string;
  subtitle: React.ReactNode;
  loading?: boolean;
  /** Mốc đo của dữ liệu đang hiện; 0 là chưa có dữ liệu. */
  measuredAt?: number;
  onRefresh?: () => void;
  children?: React.ReactNode;
}

export const PageHeader: React.FC<PageHeaderProps> = ({
  title,
  subtitle,
  loading = false,
  measuredAt = 0,
  onRefresh,
  children,
}) => {
  const { t } = useI18n();
  const theme = PAGE_THEME[useContext(PageContext)];

  useEffect(() => {
    if (!onRefresh || loading) return;
    const onKey = (e: KeyboardEvent) => {
      // Đang mở hộp thoại thì phím F5 không đo lại trang phía sau
      if (e.key === "F5" && !document.querySelector("dialog[open]")) onRefresh();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onRefresh, loading]);

  return (
    <div className="flex items-center justify-between gap-4">
      <div className="min-w-0 flex items-center gap-3.5">
        <IconTile icon={theme.icon} tile={theme.tile} size="lg" />
        <div className="min-w-0">
        <h1 className="text-2xl font-bold tracking-tight text-slate-900 dark:text-zinc-50">
          {title}
        </h1>
        <p className="mt-0.5 text-sm text-slate-600 dark:text-zinc-400">{subtitle}</p>
        </div>
      </div>
      <div className="flex items-center gap-2 shrink-0">
        {children}
        {onRefresh && (
          <button
            type="button"
            onClick={onRefresh}
            title="F5"
            disabled={loading}
            className="inline-flex items-center gap-2 px-3.5 py-2 rounded-xl text-sm font-medium bg-white dark:bg-zinc-900 border border-slate-200 dark:border-zinc-800 text-slate-700 dark:text-zinc-200 hover:border-sky-400 hover:text-sky-700 dark:hover:text-sky-300 shadow-xs transition-all cursor-pointer disabled:cursor-default"
          >
            <RefreshCw className={`w-4 h-4 ${loading ? "animate-spin text-sky-500" : ""}`} />
            <span className="whitespace-nowrap">
              {loading ? t("common.measuring") : t("common.refresh")}
            </span>
            {measuredAt > 0 && !loading && (
              <span className="text-xs font-normal text-slate-600 dark:text-zinc-400 tabular-nums whitespace-nowrap">
                {t("common.measuredAt")} {fmtTime(measuredAt)}
              </span>
            )}
          </button>
        )}
      </div>
    </div>
  );
};

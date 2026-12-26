import React, { useEffect, useState } from "react";
import { Loader2, X } from "lucide-react";
import { useI18n } from "../i18n";
import { cancelScan, fmtNumber, getScanProgress } from "../lib/api";
import type { ScanKind } from "../types/api";

interface ScanProgressProps {
  kind: ScanKind;
  path: string;
}

/** Vòng quay kèm số tệp đã đi qua và nút Hủy, dùng khi đang quét ổ đĩa. */
export const ScanProgress: React.FC<ScanProgressProps> = ({ kind, path }) => {
  const { t } = useI18n();
  const [files, setFiles] = useState(0);
  const [cancelling, setCancelling] = useState(false);

  useEffect(() => {
    const timer = window.setInterval(() => {
      getScanProgress(kind).then(setFiles, () => undefined);
    }, 500);
    return () => window.clearInterval(timer);
  }, [kind]);

  return (
    <div className="py-16 px-6 flex flex-col items-center justify-center gap-2.5 text-slate-600 dark:text-zinc-400">
      <Loader2 className="w-7 h-7 animate-spin text-sky-500" />
      <span className="text-sm font-medium tabular-nums" role="status">
        {t("common.scanning")} {files > 0 && `${fmtNumber(files)} ${t("common.files", files)}`}
      </span>
      <span className="text-xs font-mono break-all text-center">{path}</span>
      <button
        type="button"
        disabled={cancelling}
        onClick={() => {
          setCancelling(true);
          void cancelScan(kind);
        }}
        className="mt-1 inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg text-xs font-semibold bg-white dark:bg-zinc-800 border border-slate-200 dark:border-zinc-700 text-slate-700 dark:text-zinc-200 hover:border-rose-400 hover:text-rose-700 cursor-pointer disabled:opacity-50"
      >
        <X className="w-3.5 h-3.5" />
        <span>{t("disk.cancelScan")}</span>
      </button>
    </div>
  );
};

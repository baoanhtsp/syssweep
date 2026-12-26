import React, { useState } from "react";
import { useI18n } from "../i18n";
import { fmtNumber } from "../lib/api";

const STEP = 150;

/** Bảng dài chỉ dựng từng đoạn để cuộn và gõ tìm kiếm không giật. */
export function useShowMore<T>(rows: T[]): { shown: T[]; more: React.ReactNode } {
  const { t } = useI18n();
  const [limit, setLimit] = useState(STEP);
  const left = rows.length - limit;
  return {
    shown: left > 0 ? rows.slice(0, limit) : rows,
    more: left > 0 && (
      <button
        type="button"
        onClick={() => setLimit(limit + STEP)}
        className="w-full py-3 text-xs font-semibold text-sky-700 dark:text-sky-400 border-t border-slate-100 dark:border-zinc-800 hover:bg-slate-50 dark:hover:bg-zinc-800/40 cursor-pointer"
      >
        {t("common.showMore").replace("{n}", fmtNumber(left))}
      </button>
    ),
  };
}

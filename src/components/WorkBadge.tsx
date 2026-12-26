import React from "react";
import { useI18n } from "../i18n";

/** Nhắc nhẹ rằng mục này đang phục vụ dự án hoặc công cụ AI. */
export const WorkBadge: React.FC = () => {
  const { t } = useI18n();
  return (
    <span title={t("work.hint")} className="text-xs text-slate-600 dark:text-zinc-400 whitespace-nowrap">
      {t("work.badge")}
    </span>
  );
};

import React from "react";
import { useI18n } from "../i18n";

interface DeleteModeSwitchProps {
  permanent: boolean;
  onChange: (permanent: boolean) => void;
}

export const DeleteModeSwitch: React.FC<DeleteModeSwitchProps> = ({ permanent, onChange }) => {
  const { t } = useI18n();
  return (
    <div className="inline-flex p-1 rounded-xl bg-slate-100 dark:bg-zinc-800/80 border border-slate-200/80 dark:border-zinc-700/80 text-xs font-medium">
      {[false, true].map((value) => {
        const activeCls = value
          ? "bg-rose-600 text-white shadow-xs"
          : "bg-white dark:bg-zinc-900 text-slate-900 dark:text-zinc-50 shadow-xs";
        return (
          <button
            key={String(value)}
            type="button"
            aria-pressed={permanent === value}
            onClick={() => onChange(value)}
            className={`px-3 py-1.5 rounded-lg whitespace-nowrap transition-colors cursor-pointer ${
              permanent === value ? activeCls : "text-slate-600 dark:text-zinc-400"
            }`}
          >
            {t(value ? "clean.modePerm" : "clean.modeTrash")}
          </button>
        );
      })}
    </div>
  );
};

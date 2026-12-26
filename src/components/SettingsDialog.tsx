import React, { useState } from "react";
import { Download, ExternalLink, Languages, Monitor, Moon, Sun, X } from "lucide-react";
import { version } from "../../package.json";
import { useI18n, useTheme, type Theme } from "../i18n";
import { extractErrorMessage, openProjectPage, type ProjectPage } from "../lib/api";
import { keepsTray, saveTray } from "../lib/tray";
import type { ToastKind } from "../types/api";
import { Dialog } from "./Dialog";
import { IconButton, MUTED, SECONDARY, STRONG, Switch } from "./ui";

const THEMES = [
  { id: "light", icon: Sun },
  { id: "dark", icon: Moon },
  { id: "system", icon: Monitor },
] as const satisfies { id: Theme; icon: unknown }[];

const PAGES = [
  { id: "releases", icon: Download },
  { id: "issues", icon: ExternalLink },
  { id: "home", icon: ExternalLink },
] as const satisfies { id: ProjectPage; icon: unknown }[];

const choice = (on: boolean) =>
  `flex-1 inline-flex items-center justify-center gap-2 px-3 py-2.5 rounded-xl border text-sm whitespace-nowrap transition-colors cursor-pointer ${
    on
      ? "border-sky-500 bg-sky-500/10 font-semibold text-sky-800 dark:text-sky-200"
      : "border-slate-200 dark:border-zinc-700 text-slate-700 dark:text-zinc-300 hover:border-sky-400"
  }`;

export const SettingsDialog: React.FC<{
  onClose: () => void;
  onToast: (kind: ToastKind, title: string, detail?: string) => void;
}> = ({ onClose, onToast }) => {
  const { t, lang, toggleLang } = useI18n();
  const { theme, setTheme } = useTheme();
  const [tray, setTray] = useState(() => keepsTray(localStorage));
  const toggleTray = async () => {
    const error = await saveTray(localStorage, !tray);
    if (error) onToast("error", t("settings.tray"), error);
    else setTray(!tray);
  };

  return (
    <Dialog labelledBy="settings-title" onClose={onClose} className="max-w-lg">
      <div className="px-5 py-4 flex items-center justify-between border-b border-slate-100 dark:border-zinc-800">
        <h2 id="settings-title" className={`text-lg font-bold ${STRONG}`}>
          {t("settings.title")}
        </h2>
        <IconButton label={t("common.close")} onClick={onClose}>
          <X className="w-5 h-5" />
        </IconButton>
      </div>
      <div className="p-5 space-y-5">
        <div>
          <h3 className={`mb-2 text-sm font-semibold ${STRONG}`}>{t("settings.theme")}</h3>
          <div className="flex gap-2">
            {THEMES.map(({ id, icon: Icon }) => (
              <button key={id} type="button" aria-pressed={theme === id} onClick={() => setTheme(id)} className={choice(theme === id)}>
                <Icon className="w-4 h-4" />
                {t(`settings.theme.${id}`)}
              </button>
            ))}
          </div>
        </div>
        <div>
          <h3 className={`mb-2 text-sm font-semibold ${STRONG}`}>{t("sidebar.lang")}</h3>
          <div className="flex gap-2">
            {(["vi", "en"] as const).map((id) => (
              <button
                key={id}
                type="button"
                aria-pressed={lang === id}
                onClick={() => lang !== id && toggleLang()}
                className={choice(lang === id)}
              >
                <Languages className="w-4 h-4" />
                {id === "vi" ? "Tiếng Việt" : "English"}
              </button>
            ))}
          </div>
        </div>
        <div className="flex items-center justify-between gap-4">
          <div>
            <h3 className={`text-sm font-semibold ${STRONG}`}>{t("settings.tray")}</h3>
            <p className={`text-xs ${MUTED}`}>{t("settings.trayHint")}</p>
          </div>
          <Switch on={tray} label={t("settings.tray")} onClick={() => void toggleTray()} />
        </div>
      </div>
      <div className="p-5 border-t border-slate-100 dark:border-zinc-800 bg-slate-50/80 dark:bg-zinc-950/40">
        <div className="flex items-center gap-3.5">
          <img src="/logo.svg" alt="" className="w-12 h-12" />
          <div className="min-w-0">
            <p className={`text-base font-bold ${STRONG}`}>SysSweep {version}</p>
            <p className={`text-sm ${MUTED}`}>{t("settings.about")}</p>
          </div>
        </div>
        <div className="mt-4 flex flex-wrap gap-2">
          {PAGES.map(({ id, icon: Icon }) => (
            <button
              key={id}
              type="button"
              className={SECONDARY}
              onClick={() =>
                void openProjectPage(id).catch((err) => onToast("error", t(`settings.${id}`), extractErrorMessage(err)))
              }
            >
              <Icon className="w-4 h-4" />
              {t(`settings.${id}`)}
            </button>
          ))}
        </div>
        <p className={`mt-2 text-xs ${MUTED}`}>{t("settings.browser")}</p>
      </div>
    </Dialog>
  );
};

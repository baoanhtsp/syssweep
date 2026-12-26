import React from "react";
import {
  Activity,
  Bot,
  AppWindow,
  FolderLock,
  HardDrive,
  History,
  Languages,
  Moon,
  Shield,
  ShieldAlert,
  ShieldCheck,
  Sliders,
  Sparkles,
  Sun,
} from "lucide-react";
import { version } from "../../package.json";
import { useI18n, useTheme } from "../i18n";
import type { PageId } from "../types/api";

interface SidebarProps {
  activePage: PageId;
  onNavigate: (page: PageId) => void;
  isAdmin: boolean;
  onRequestElevate: () => void;
  onOpenRollback: () => void;
}

const NAV_ITEMS: {
  id: PageId;
  labelKey: Parameters<ReturnType<typeof useI18n>["t"]>[0];
  icon: React.ComponentType<{ className?: string }>;
}[] = [
  { id: "dashboard", labelKey: "nav.dashboard", icon: Activity },
  { id: "clean", labelKey: "nav.clean", icon: Sparkles },
  { id: "disk", labelKey: "nav.disk", icon: HardDrive },
  { id: "ai", labelKey: "nav.ai", icon: Bot },
  { id: "optimize", labelKey: "nav.optimize", icon: Sliders },
  { id: "apps", labelKey: "nav.apps", icon: AppWindow },
  { id: "security", labelKey: "nav.security", icon: Shield },
  { id: "exclusions", labelKey: "nav.exclusions", icon: FolderLock },
];

export const Sidebar: React.FC<SidebarProps> = ({
  activePage,
  onNavigate,
  isAdmin,
  onRequestElevate,
  onOpenRollback,
}) => {
  const { lang, toggleLang, t } = useI18n();
  const { theme, toggleTheme } = useTheme();

  return (
    <aside className="w-56 shrink-0 h-full flex flex-col bg-white dark:bg-zinc-900 border-r border-slate-200/90 dark:border-zinc-800 select-none">
      {/* Brand Header */}
      <div className="px-4 py-4 flex items-center gap-3 border-b border-slate-100 dark:border-zinc-800/80">
        <img
          src="/logo.svg"
          alt="SysSweep"
          className="w-9 h-9 rounded-xl shadow-sm shrink-0"
        />
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <span className="text-[15px] font-bold tracking-tight text-slate-900 dark:text-zinc-50">
              SysSweep
            </span>
            <span className="px-1.5 py-0.5 text-xs font-semibold rounded-md bg-sky-50 text-sky-700 border border-sky-200/80 dark:bg-sky-500/10 dark:text-sky-300 dark:border-sky-500/20">
              v{version}
            </span>
          </div>
          <p className="text-xs text-slate-600 dark:text-zinc-400 truncate">
            {t("app.tagline")}
          </p>
        </div>
      </div>

      {/* Primary Navigation */}
      <nav className="flex-1 px-3 py-4 space-y-1 overflow-y-auto" aria-label={t("nav.label")}>
        {NAV_ITEMS.map((item) => {
          const Icon = item.icon;
          const isActive = activePage === item.id;
          return (
            <button
              key={item.id}
              type="button"
              onClick={() => onNavigate(item.id)}
              aria-current={isActive ? "page" : undefined}
              className={`group relative w-full flex items-center gap-3 px-3 py-2.5 rounded-xl text-[13.5px] font-medium transition-all duration-150 cursor-pointer ${
                isActive
                  ? "bg-sky-500/10 text-sky-700 dark:bg-sky-500/15 dark:text-sky-300 shadow-[inset_0_0_0_1px_rgba(14,165,233,0.22)]"
                  : "text-slate-600 dark:text-zinc-400 hover:bg-slate-100/80 dark:hover:bg-zinc-800/70 hover:text-slate-900 dark:hover:text-zinc-100"
              }`}
            >
              {isActive && (
                <span className="absolute left-0 top-2 bottom-2 w-1 rounded-r-full bg-gradient-to-b from-sky-500 to-emerald-500" />
              )}
              <Icon
                className={`w-[18px] h-[18px] shrink-0 transition-colors ${
                  isActive
                    ? "text-sky-700 dark:text-sky-400"
                    : "text-slate-600 dark:text-zinc-400 group-hover:text-slate-600 dark:group-hover:text-zinc-300"
                }`}
              />
              <span className="truncate">{t(item.labelKey)}</span>
            </button>
          );
        })}
      </nav>

      {/* Status & Controls Footer */}
      <div className="p-3 border-t border-slate-100 dark:border-zinc-800/80 space-y-2.5">
        {/* Privilege Status Card */}
        <div
          className={`p-2.5 rounded-xl border text-xs ${
            isAdmin
              ? "bg-emerald-50/70 border-emerald-200/80 text-emerald-800 dark:bg-emerald-500/10 dark:border-emerald-500/20 dark:text-emerald-300"
              : "bg-amber-50/80 border-amber-200/80 text-amber-900 dark:bg-amber-500/10 dark:border-amber-500/20 dark:text-amber-300"
          }`}
        >
          <div className="flex items-center gap-2 font-medium">
            {isAdmin ? (
              <ShieldCheck className="w-4 h-4 text-emerald-700 dark:text-emerald-400 shrink-0" />
            ) : (
              <ShieldAlert className="w-4 h-4 text-amber-700 dark:text-amber-400 shrink-0" />
            )}
            <span className="truncate">
              {isAdmin ? t("sidebar.admin") : t("sidebar.user")}
            </span>
          </div>
          {!isAdmin && (
            <button
              type="button"
              onClick={onRequestElevate}
              className="mt-2 w-full py-1.5 px-2.5 rounded-lg bg-amber-700 hover:bg-amber-800 text-white font-semibold text-xs transition-colors cursor-pointer shadow-xs"
            >
              {t("sidebar.elevate")}
            </button>
          )}
        </div>

        {/* Rollback History */}
        <button
          type="button"
          onClick={onOpenRollback}
          className="w-full flex items-center gap-2.5 px-3 py-2 rounded-xl text-xs font-medium text-slate-600 dark:text-zinc-300 hover:bg-slate-100 dark:hover:bg-zinc-800 border border-slate-200/80 dark:border-zinc-800 transition-colors cursor-pointer"
        >
          <History className="w-4 h-4 text-sky-700 dark:text-sky-400 shrink-0" />
          <span className="truncate">{t("sidebar.rollback")}</span>
        </button>

        {/* Theme & Language Toggles */}
        <div className="grid grid-flow-col auto-cols-fr gap-2">
          <button
            type="button"
            onClick={toggleTheme}
            className="flex items-center justify-center gap-1.5 py-2 px-1.5 whitespace-nowrap rounded-xl text-xs font-medium text-slate-600 dark:text-zinc-300 bg-slate-100/80 dark:bg-zinc-800/80 hover:bg-slate-200/80 dark:hover:bg-zinc-700/80 transition-colors cursor-pointer"
          >
            {theme === "dark" ? (
              <>
                <Sun className="w-3.5 h-3.5 text-amber-400" />
                <span>{t("sidebar.themeLight")}</span>
              </>
            ) : (
              <>
                <Moon className="w-3.5 h-3.5 text-slate-600 dark:text-zinc-400" />
                <span>{t("sidebar.themeDark")}</span>
              </>
            )}
          </button>

          <button
            type="button"
            onClick={toggleLang}
            title={t("sidebar.lang")}
            className="flex items-center justify-center gap-1.5 py-2 px-1.5 whitespace-nowrap rounded-xl text-xs font-medium text-slate-600 dark:text-zinc-300 bg-slate-100/80 dark:bg-zinc-800/80 hover:bg-slate-200/80 dark:hover:bg-zinc-700/80 transition-colors cursor-pointer"
          >
            <Languages className="w-3.5 h-3.5 text-sky-700 dark:text-sky-400" />
            <span>{lang === "vi" ? "English" : "Tiếng Việt"}</span>
          </button>
        </div>
      </div>
    </aside>
  );
};

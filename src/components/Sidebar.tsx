import React from "react";
import { History, Settings, ShieldAlert, ShieldCheck } from "lucide-react";
import { version } from "../../package.json";
import { useI18n } from "../i18n";
import { PAGE_THEME } from "../lib/pageTheme";
import type { PageId } from "../types/api";
import { IconTile } from "./IconTile";

interface SidebarProps {
  activePage: PageId;
  onNavigate: (page: PageId) => void;
  isAdmin: boolean;
  onRequestElevate: () => void;
  onOpenRollback: () => void;
  onOpenSettings: () => void;
}

const GROUPS: { title?: "nav.group.clean" | "nav.group.system" | "nav.group.safe"; pages: PageId[] }[] = [
  { pages: ["dashboard"] },
  { title: "nav.group.clean", pages: ["clean", "disk", "ai"] },
  { title: "nav.group.system", pages: ["monitor", "optimize", "tweaks", "repair", "apps"] },
  { title: "nav.group.safe", pages: ["security", "privacy", "exclusions"] },
];

export const Sidebar: React.FC<SidebarProps> = ({
  activePage,
  onNavigate,
  isAdmin,
  onRequestElevate,
  onOpenRollback,
  onOpenSettings,
}) => {
  const { t } = useI18n();

  return (
    <aside className="w-56 shrink-0 h-full flex flex-col bg-white dark:bg-zinc-900 border-r border-slate-200/90 dark:border-zinc-800 select-none">
      {/* Brand Header */}
      <div data-tauri-drag-region="deep" className="px-4 pt-4 pb-3 flex items-center gap-3">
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
          <p className="text-xs text-slate-600 dark:text-zinc-400">
            {t("app.tagline")}
          </p>
        </div>
      </div>

      {/* Primary Navigation */}
      <nav className="flex-1 px-3 py-4 space-y-1 overflow-y-auto [@media(max-height:860px)]:py-2 [@media(max-height:860px)]:space-y-0.5" aria-label={t("nav.label")}>
        {GROUPS.map(({ title, pages }) => (
          <div
            key={title ?? "top"}
            role="group"
            aria-label={title && t(title)}
            className="space-y-1 [@media(max-height:860px)]:space-y-0.5"
          >
            {title && (
              <p
                aria-hidden="true"
                className="px-2.5 pt-2 [@media(max-height:860px)]:pt-1 text-xs font-medium text-slate-600 dark:text-zinc-400"
              >
                {t(title)}
              </p>
            )}
            {pages.map((page) => {
              const { icon, tile, active } = PAGE_THEME[page];
              const isActive = activePage === page;
              return (
                <button
                  key={page}
                  type="button"
                  onClick={() => onNavigate(page)}
                  aria-current={isActive ? "page" : undefined}
                  className={`w-full flex items-center gap-3 px-2.5 py-2 [@media(max-height:860px)]:py-0.5 rounded-xl text-[13.5px] transition-colors duration-150 cursor-pointer ${
                    isActive
                      ? `${active} font-semibold`
                      : "font-medium text-slate-700 dark:text-zinc-300 hover:bg-slate-100/80 dark:hover:bg-zinc-800/70"
                  }`}
                >
                  <IconTile icon={icon} tile={tile} size="sm" />
                  <span className="truncate">{t(`nav.${page}`)}</span>
                </button>
              );
            })}
          </div>
        ))}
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

        <div className="space-y-0.5">
          {[
            { label: t("sidebar.rollback"), icon: History, run: onOpenRollback },
            { label: t("settings.title"), icon: Settings, run: onOpenSettings },
          ].map(({ label, icon: Icon, run }) => (
            <button
              key={label}
              type="button"
              onClick={run}
              className="w-full flex items-center gap-2.5 px-3 py-2 rounded-xl text-[13px] font-medium text-slate-700 dark:text-zinc-300 hover:bg-slate-100 dark:hover:bg-zinc-800 transition-colors cursor-pointer"
            >
              <Icon className="w-4 h-4 shrink-0" />
              <span className="truncate">{label}</span>
            </button>
          ))}
        </div>
      </div>
    </aside>
  );
};

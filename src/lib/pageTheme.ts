import {
  Activity,
  AppWindow,
  Bot,
  Footprints,
  FolderLock,
  Gauge,
  HardDrive,
  Shield,
  Sliders,
  Sparkles,
  ToggleRight,
  Wrench,
  type LucideIcon,
} from "lucide-react";
import { createContext } from "react";
import type { PageId } from "../types/api";

export interface PageTheme {
  icon: LucideIcon;
  /** Ô biểu tượng: chuyển màu, chữ trắng. */
  tile: string;
  /** Vệt màu nhạt ở đầu trang. */
  glow: string;
  /** Thanh tiêu đề, liền màu với đầu trang. */
  bar: string;
  /** Mục đang mở ở thanh bên. */
  active: string;
}

/** Mỗi trang một màu, dùng thống nhất ở thanh bên, đầu trang và các ô dẫn tới trang đó. */
export const PAGE_THEME: Record<PageId, PageTheme> = {
  dashboard: {
    icon: Activity,
    tile: "from-sky-500 to-cyan-500",
    glow: "from-sky-100/80 dark:from-sky-500/10",
    bar: "bg-sky-100/80 dark:bg-sky-500/10",
    active: "bg-sky-500/10 text-sky-800 dark:bg-sky-500/15 dark:text-sky-200",
  },
  clean: {
    icon: Sparkles,
    tile: "from-emerald-500 to-teal-500",
    glow: "from-emerald-100/80 dark:from-emerald-500/10",
    bar: "bg-emerald-100/80 dark:bg-emerald-500/10",
    active: "bg-emerald-500/10 text-emerald-800 dark:bg-emerald-500/15 dark:text-emerald-200",
  },
  disk: {
    icon: HardDrive,
    tile: "from-violet-500 to-purple-500",
    glow: "from-violet-100/80 dark:from-violet-500/10",
    bar: "bg-violet-100/80 dark:bg-violet-500/10",
    active: "bg-violet-500/10 text-violet-800 dark:bg-violet-500/15 dark:text-violet-200",
  },
  ai: {
    icon: Bot,
    tile: "from-fuchsia-500 to-pink-500",
    glow: "from-fuchsia-100/80 dark:from-fuchsia-500/10",
    bar: "bg-fuchsia-100/80 dark:bg-fuchsia-500/10",
    active: "bg-fuchsia-500/10 text-fuchsia-800 dark:bg-fuchsia-500/15 dark:text-fuchsia-200",
  },
  monitor: {
    icon: Gauge,
    tile: "from-indigo-500 to-blue-600",
    glow: "from-indigo-100/80 dark:from-indigo-500/10",
    bar: "bg-indigo-100/80 dark:bg-indigo-500/10",
    active: "bg-indigo-500/10 text-indigo-800 dark:bg-indigo-500/15 dark:text-indigo-200",
  },
  optimize: {
    icon: Sliders,
    tile: "from-amber-500 to-orange-500",
    glow: "from-amber-100/80 dark:from-amber-500/10",
    bar: "bg-amber-100/80 dark:bg-amber-500/10",
    active: "bg-amber-500/15 text-amber-900 dark:bg-amber-500/15 dark:text-amber-200",
  },
  tweaks: {
    icon: ToggleRight,
    tile: "from-cyan-600 to-sky-700",
    glow: "from-cyan-100/80 dark:from-cyan-500/10",
    bar: "bg-cyan-100/80 dark:bg-cyan-500/10",
    active: "bg-cyan-500/10 text-cyan-900 dark:bg-cyan-500/15 dark:text-cyan-200",
  },
  repair: {
    icon: Wrench,
    tile: "from-lime-600 to-green-700",
    glow: "from-lime-100/80 dark:from-lime-500/10",
    bar: "bg-lime-100/80 dark:bg-lime-500/10",
    active: "bg-lime-500/15 text-lime-900 dark:bg-lime-500/15 dark:text-lime-200",
  },
  apps: {
    icon: AppWindow,
    tile: "from-blue-500 to-indigo-500",
    glow: "from-blue-100/80 dark:from-blue-500/10",
    bar: "bg-blue-100/80 dark:bg-blue-500/10",
    active: "bg-blue-500/10 text-blue-800 dark:bg-blue-500/15 dark:text-blue-200",
  },
  security: {
    icon: Shield,
    tile: "from-teal-500 to-green-600",
    glow: "from-teal-100/80 dark:from-teal-500/10",
    bar: "bg-teal-100/80 dark:bg-teal-500/10",
    active: "bg-teal-500/10 text-teal-800 dark:bg-teal-500/15 dark:text-teal-200",
  },
  privacy: {
    icon: Footprints,
    tile: "from-rose-500 to-pink-600",
    glow: "from-rose-100/80 dark:from-rose-500/10",
    bar: "bg-rose-100/80 dark:bg-rose-500/10",
    active: "bg-rose-500/10 text-rose-800 dark:bg-rose-500/15 dark:text-rose-200",
  },
  exclusions: {
    icon: FolderLock,
    tile: "from-slate-500 to-slate-700",
    glow: "from-slate-200/80 dark:from-slate-500/10",
    bar: "bg-slate-200/80 dark:bg-slate-500/10",
    active: "bg-slate-500/15 text-slate-900 dark:bg-slate-500/20 dark:text-slate-100",
  },
};

export const PageContext = createContext<PageId>("dashboard");

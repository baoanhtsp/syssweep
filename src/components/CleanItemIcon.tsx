import React from "react";
import { Bug, Download, FileClock, FileText, History, MonitorCog, Package, Pin, RefreshCw, Share2, Trash2, type LucideIcon } from "lucide-react";
import { cleanItemIcon } from "../lib/appIcons";
import type { CleanItem } from "../types/api";
import { AppIcon } from "./AppIcon";
import { IconTile } from "./IconTile";

const LOOK: Record<string, [LucideIcon, string] | undefined> = {
  user_temp: [FileClock, "from-emerald-500 to-teal-500"],
  windows_temp: [FileClock, "from-sky-500 to-blue-500"],
  recent_custom: [Pin, "from-indigo-500 to-violet-500"],
  nvidia_dxcache: [MonitorCog, "from-lime-500 to-green-600"],
  gpu_shaders: [MonitorCog, "from-lime-500 to-green-600"],
  partial_downloads: [Download, "from-teal-500 to-cyan-600"],
  windows_logs: [FileText, "from-slate-500 to-slate-600"],
  delivery_cache: [Share2, "from-sky-500 to-indigo-500"],
  old_windows: [History, "from-blue-500 to-indigo-500"],
  recycle_bin: [Trash2, "from-rose-500 to-red-500"],
  windows_update_cache: [RefreshCw, "from-sky-500 to-cyan-500"],
};

/** Hình phần mềm nếu mục rác là của một phần mềm; còn lại là biểu tượng màu theo loại. */
export const CleanItemIcon: React.FC<{ item: Pick<CleanItem, "id" | "name" | "categoryId"> }> = ({ item }) => {
  const source = cleanItemIcon(item.id);
  if (source || item.categoryId === "apps") return <AppIcon name={item.name} source={source} />;
  const [icon, tile] =
    (Object.hasOwn(LOOK, item.id) ? LOOK[item.id] : undefined) ??
    (item.categoryId === "dev_ai"
      ? ([Package, "from-violet-500 to-purple-500"] as const)
      : ([Bug, "from-amber-500 to-orange-500"] as const));
  return (
    <span className="w-9 h-9 shrink-0 grid place-items-center">
      <IconTile icon={icon} tile={tile} size="sm" />
    </span>
  );
};

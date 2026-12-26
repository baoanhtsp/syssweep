import React from "react";
import type { CleanResult, ConfirmOptions, ToastKind } from "../../types/api";

export interface PanelProps {
  onConfirm: (opts: ConfirmOptions) => void;
  onToast: (kind: ToastKind, title: string, detail?: string) => void;
  onDeleted: (res: CleanResult) => void;
  onOpen: (path: string) => void;
}

/** Tập các mục đang chọn; mục không còn trong danh sách thì tự rời khỏi `chosen`. */
export function useSelection<T extends { path: string; lockedReason: string | null }>(items: T[]) {
  const [selected, setSelected] = React.useState<Set<string>>(new Set());
  const toggle = (path: string) => {
    const next = new Set(selected);
    if (!next.delete(path)) next.add(path);
    setSelected(next);
  };
  return { selected, setSelected, toggle, chosen: items.filter((i) => !i.lockedReason && selected.has(i.path)) };
}

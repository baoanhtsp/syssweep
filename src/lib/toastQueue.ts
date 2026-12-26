import type { ToastMessage } from "../types/api";

const MAX_TOASTS = 5;

/** Đầy thì bỏ thông báo cũ nhất không phải lỗi. Lỗi chỉ mất khi người dùng đóng. */
export function addToast(queue: ToastMessage[], toast: ToastMessage): ToastMessage[] {
  const isRepeat = (t: ToastMessage) =>
    t.kind === "error" && t.title === toast.title && t.detail === toast.detail;
  const kept = toast.kind === "error" ? queue.filter((t) => !isRepeat(t)) : [...queue];
  while (kept.length >= MAX_TOASTS) {
    const oldest = kept.findIndex((t) => t.kind !== "error");
    if (oldest < 0) break;
    kept.splice(oldest, 1);
  }
  return [...kept, toast];
}

/** null: giữ tới khi người dùng đóng. */
export function toastLifetimeMs(toast: ToastMessage): number | null {
  if (toast.kind === "error") return null;
  return toast.action ? 7500 : 4800;
}

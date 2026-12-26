import React, { useState } from "react";
import { AlertCircle, AlertTriangle, CheckCircle2, Copy, Info, X } from "lucide-react";
import { useI18n } from "../i18n";
import type { ToastKind, ToastMessage } from "../types/api";

interface ToastStackProps {
  toasts: ToastMessage[];
  onDismiss: (id: string) => void;
}

const TOAST_STYLE: Record<
  ToastKind,
  { border: string; icon: React.ComponentType<{ className?: string }>; iconColor: string }
> = {
  success: {
    border: "border-emerald-200 dark:border-emerald-500/30",
    icon: CheckCircle2,
    iconColor: "text-emerald-600 dark:text-emerald-400",
  },
  error: {
    border: "border-rose-300 dark:border-rose-500/40",
    icon: AlertCircle,
    iconColor: "text-rose-600 dark:text-rose-400",
  },
  warning: {
    border: "border-amber-200 dark:border-amber-500/30",
    icon: AlertTriangle,
    iconColor: "text-amber-600 dark:text-amber-400",
  },
  info: {
    border: "border-sky-200 dark:border-sky-500/30",
    icon: Info,
    iconColor: "text-sky-600 dark:text-sky-400",
  },
};

const BUTTON_CLASS =
  "inline-flex items-center gap-1 px-2.5 py-1 rounded-lg text-xs font-semibold border transition-colors cursor-pointer";

const ToastCard: React.FC<{ toast: ToastMessage; onDismiss: () => void }> = ({
  toast,
  onDismiss,
}) => {
  const { t } = useI18n();
  const [copyState, setCopyState] = useState<"idle" | "done" | "failed">("idle");
  const style = TOAST_STYLE[toast.kind];
  const Icon = style.icon;

  const copy = () =>
    navigator.clipboard.writeText([toast.title, toast.detail].filter(Boolean).join("\n")).then(
      () => setCopyState("done"),
      () => setCopyState("failed")
    );

  return (
    <div
      role={toast.kind === "error" ? "alert" : undefined}
      className={`pointer-events-auto shrink-0 flex items-start gap-2.5 p-3.5 rounded-xl bg-white dark:bg-zinc-900 border shadow-lg ${style.border}`}
    >
      <Icon className={`w-4 h-4 shrink-0 mt-0.5 ${style.iconColor}`} />
      <div className="flex-1 min-w-0">
        <p className="text-[13px] font-semibold text-slate-900 dark:text-zinc-50 leading-snug break-words">
          {toast.title}
        </p>
        {toast.detail && (
          <p className="mt-0.5 max-h-32 overflow-y-auto text-xs text-slate-600 dark:text-zinc-400 break-words leading-relaxed">
            {toast.detail}
          </p>
        )}
        <div className="flex flex-wrap gap-2 mt-2 empty:hidden">
          {toast.action && (
            <button
              type="button"
              onClick={() => {
                toast.action?.onClick();
                onDismiss();
              }}
              className={`${BUTTON_CLASS} bg-sky-50 dark:bg-sky-500/15 text-sky-700 dark:text-sky-300 border-sky-200/80 dark:border-sky-500/25 hover:bg-sky-100 dark:hover:bg-sky-500/25`}
            >
              {toast.action.label}
            </button>
          )}
          {toast.kind === "error" && (
            <button
              type="button"
              onClick={() => void copy()}
              className={`${BUTTON_CLASS} bg-white dark:bg-zinc-800 text-slate-700 dark:text-zinc-200 border-slate-200 dark:border-zinc-700 hover:border-sky-400`}
            >
              <Copy className="w-3 h-3" />
              {t(
                copyState === "done"
                  ? "common.copied"
                  : copyState === "failed"
                  ? "common.copyFailed"
                  : "common.copy"
              )}
            </button>
          )}
        </div>
      </div>
      <button
        type="button"
        onClick={onDismiss}
        className="p-1 rounded-md text-slate-600 dark:text-zinc-400 hover:text-slate-900 dark:hover:text-zinc-200 hover:bg-slate-100 dark:hover:bg-zinc-800 cursor-pointer"
        aria-label={t("common.close")}
      >
        <X className="w-3.5 h-3.5" />
      </button>
    </div>
  );
};

export const ToastStack: React.FC<ToastStackProps> = ({ toasts, onDismiss }) => (
  <div
    className="fixed bottom-4 right-4 z-50 flex flex-col gap-2.5 max-w-sm w-full max-h-[calc(100vh-2rem)] overflow-y-auto pointer-events-none"
    aria-live="polite"
  >
    {toasts.map((toast) => (
      <ToastCard key={toast.id} toast={toast} onDismiss={() => onDismiss(toast.id)} />
    ))}
  </div>
);

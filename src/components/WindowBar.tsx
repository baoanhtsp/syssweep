import React, { useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Copy, Minus, Square, X } from "lucide-react";
import { useI18n } from "../i18n";

/** Thanh tiêu đề tự vẽ: kéo để di chuyển, bấm đúp để phóng to, ba nút như mọi cửa sổ Windows. */
export const WindowBar: React.FC<{ className?: string }> = ({ className = "" }) => {
  const { t } = useI18n();
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    const read = () => void getCurrentWindow().isMaximized().then(setMaximized, () => undefined);
    read();
    window.addEventListener("resize", read);
    return () => window.removeEventListener("resize", read);
  }, []);

  const buttons = [
    { label: t("window.minimize"), icon: Minus, run: () => getCurrentWindow().minimize() },
    {
      label: t(maximized ? "window.restore" : "window.maximize"),
      icon: maximized ? Copy : Square,
      run: () => getCurrentWindow().toggleMaximize(),
    },
    { label: t("window.close"), icon: X, run: () => getCurrentWindow().close(), close: true },
  ];

  return (
    <div data-tauri-drag-region className={`h-9 flex justify-end select-none ${className}`}>
      {buttons.map(({ label, icon: Icon, run, close }) => (
        <button
          key={label}
          type="button"
          tabIndex={-1}
          title={label}
          aria-label={label}
          onClick={() => void run()}
          className={`w-11.5 h-full grid place-items-center text-slate-700 dark:text-zinc-300 transition-colors ${
            close ? "hover:bg-rose-600 hover:text-white" : "hover:bg-slate-900/8 dark:hover:bg-white/10"
          }`}
        >
          <Icon className={Icon === Square || Icon === Copy ? "w-3 h-3" : "w-4 h-4"} />
        </button>
      ))}
    </div>
  );
};

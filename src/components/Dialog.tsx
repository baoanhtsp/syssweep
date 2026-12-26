import React, { useEffect, useRef } from "react";

interface DialogProps {
  labelledBy: string;
  /** Đang xử lý: không cho đóng bằng Esc hay bấm ra ngoài. */
  locked?: boolean;
  onClose: () => void;
  className: string;
  children: React.ReactNode;
}

/**
 * Hộp thoại dùng thẻ dialog của trình duyệt: phím Tab không đi ra trang phía sau, và tiêu điểm
 * trở về nút đã mở hộp khi đóng. Gắn `autoFocus` vào nút an toàn nhất (thường là Hủy).
 */
export const Dialog: React.FC<DialogProps> = ({
  labelledBy,
  locked = false,
  onClose,
  className,
  children,
}) => {
  const ref = useRef<HTMLDialogElement>(null);

  useEffect(() => {
    const dialog = ref.current;
    const opener = document.activeElement;
    dialog?.showModal();
    dialog?.querySelector<HTMLElement>("[data-autofocus]")?.focus();
    return () => {
      dialog?.close();
      if (opener instanceof HTMLElement) opener.focus();
    };
  }, []);

  return (
    <dialog
      ref={ref}
      aria-labelledby={labelledBy}
      onCancel={(e) => {
        e.preventDefault();
        if (!locked) onClose();
      }}
      onKeyDown={(e) => {
        // Trình duyệt tự đóng dialog ở lần Esc thứ hai dù đã chặn onCancel
        if (e.key === "Escape") {
          e.preventDefault();
          if (!locked) onClose();
        }
      }}
      onMouseDown={(e) => {
        if (e.target === e.currentTarget && !locked) onClose();
      }}
      className={`m-auto p-0 w-[calc(100%-2rem)] rounded-2xl bg-white dark:bg-zinc-900 text-inherit border border-slate-200 dark:border-zinc-800 shadow-2xl overflow-hidden backdrop:bg-slate-950/50 backdrop:backdrop-blur-[2px] ${className}`}
    >
      {children}
    </dialog>
  );
};

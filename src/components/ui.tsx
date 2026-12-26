import React, { useContext, useState } from "react";
import { AlertTriangle, ChevronDown, ChevronRight, ExternalLink, Loader2, Lock, Search } from "lucide-react";
import { useI18n } from "../i18n";
import { PAGE_THEME, PageContext } from "../lib/pageTheme";
import { IconTile } from "./IconTile";
import { toggleAll } from "../lib/selection";

/*
 * Kiểu chung của mọi trang. Màu của chữ chỉ dùng khi cần người dùng để ý:
 * vàng = nên xem lại, đỏ = nguy hiểm hoặc xóa, xanh = bấm được. Còn lại để chữ xám.
 * Màu trang trí nằm ở ô biểu tượng và đầu trang, theo `PAGE_THEME`.
 */
export const CARD =
  "rounded-2xl bg-white dark:bg-zinc-900 border border-slate-200/80 dark:border-zinc-800 shadow-sm shadow-slate-200/70 dark:shadow-none overflow-hidden";
/** Nổi nhẹ khi rê chuột, chỉ dành cho thẻ bấm được. */
export const RAISE =
  "transition duration-150 motion-safe:hover:-translate-y-0.5 hover:shadow-md hover:shadow-slate-300/50 dark:hover:shadow-black/40 cursor-pointer";
export const MUTED = "text-slate-600 dark:text-zinc-400";
export const STRONG = "text-slate-900 dark:text-zinc-100";
export const WARN = "text-amber-800 dark:text-amber-300";
export const BAD = "text-rose-700 dark:text-rose-400";
export const LINES = "divide-y divide-slate-100 dark:divide-zinc-800/80";

export const PRIMARY =
  "inline-flex items-center gap-2 px-4 py-2 rounded-xl text-sm font-semibold bg-sky-700 hover:bg-sky-800 text-white cursor-pointer disabled:opacity-50 disabled:cursor-default whitespace-nowrap";
export const SECONDARY =
  "inline-flex items-center gap-2 px-3 py-1.5 rounded-lg text-sm font-medium bg-white dark:bg-zinc-800 border border-slate-200 dark:border-zinc-700 text-slate-700 dark:text-zinc-200 hover:border-sky-400 cursor-pointer disabled:opacity-50 disabled:cursor-default whitespace-nowrap";
export const DANGER =
  "inline-flex items-center gap-2 px-4 py-2 rounded-xl text-sm font-semibold bg-rose-600 hover:bg-rose-700 text-white cursor-pointer disabled:opacity-50 disabled:cursor-default whitespace-nowrap";
export const LINK =
  "inline-flex items-center gap-1 text-sm font-medium text-sky-700 dark:text-sky-400 hover:underline cursor-pointer disabled:opacity-50 whitespace-nowrap";
export const FIELD =
  "px-3 py-1.5 rounded-lg text-sm bg-white dark:bg-zinc-950 border border-slate-200 dark:border-zinc-700 text-slate-900 dark:text-zinc-100 focus:outline-none focus:border-sky-500";
export const CHECKBOX =
  "w-4 h-4 shrink-0 rounded border-slate-300 dark:border-zinc-600 text-sky-700 focus:ring-sky-500 cursor-pointer disabled:cursor-default disabled:opacity-40";

interface SectionProps {
  title: React.ReactNode;
  /** Lời giải thích chung cho cả nhóm, nói một lần thay vì lặp ở từng hàng. */
  hint?: React.ReactNode;
  /** Ô chọn cả nhóm, đứng trước tiêu đề. */
  lead?: React.ReactNode;
  actions?: React.ReactNode;
  children?: React.ReactNode;
}

export const Section: React.FC<SectionProps> = ({ title, hint, lead, actions, children }) => {
  const filled = React.Children.toArray(children).length > 0;
  return (
    <section className={CARD}>
      <div
        className={`px-4 py-3 flex flex-wrap items-center justify-between gap-x-4 gap-y-2 ${
          filled ? "border-b border-slate-100 dark:border-zinc-800" : ""
        }`}
      >
        <div className="min-w-0 flex-1 basis-80 flex items-center gap-3">
          {lead}
          <div className="min-w-0">
            <h2 className="text-base font-semibold text-slate-900 dark:text-zinc-50">{title}</h2>
            {hint && <p className={`text-sm ${MUTED}`}>{hint}</p>}
          </div>
        </div>
        {actions && <div className="flex flex-wrap items-center gap-2">{actions}</div>}
      </div>
      {filled && <div className={LINES}>{children}</div>}
    </section>
  );
};

/** Tiêu đề nhỏ chia nhóm trong một thẻ. Điều cả nhóm cùng mang thì nói ở đây, không lặp ở từng hàng. */
export const SubHead: React.FC<{
  title: React.ReactNode;
  note?: React.ReactNode;
  value?: React.ReactNode;
  /** Ô chọn cả nhóm */
  lead?: React.ReactNode;
}> = ({ title, note, value, lead }) => (
  <div className="px-4 pt-3.5 pb-2 flex items-center gap-3 bg-slate-50/70 dark:bg-zinc-800/30">
    {lead}
    <h3 className="min-w-0 flex-1 text-[13px]">
      <span className={`font-semibold ${STRONG}`}>{title}</span>
      {note && <span className={MUTED}> · {note}</span>}
    </h3>
    {value && <span className={`shrink-0 text-[13px] font-semibold tabular-nums ${STRONG}`}>{value}</span>}
  </div>
);

/** Ô chọn hoặc bỏ chọn cả nhóm. `text` cho danh sách không có tiêu đề nhóm đứng cạnh. */
export const SelectAll: React.FC<{
  ids: string[];
  selected: ReadonlySet<string>;
  onChange: (next: Set<string>) => void;
  label: string;
  text?: string;
}> = ({ ids, selected, onChange, label, text }) => {
  const picked = ids.filter((id) => selected.has(id)).length;
  return (
    <label title={label} className={`shrink-0 flex items-center gap-3 cursor-pointer text-[13px] font-semibold ${STRONG}`}>
      <input
        type="checkbox"
        aria-label={label}
        disabled={ids.length === 0}
        checked={ids.length > 0 && picked === ids.length}
        ref={(el) => {
          if (el) el.indeterminate = picked > 0 && picked < ids.length;
        }}
        onChange={() => onChange(toggleAll(selected, ids))}
        className={CHECKBOX}
      />
      {text}
    </label>
  );
};

/** Nhóm ít khi cần xem, đóng sẵn. */
export const Fold: React.FC<{
  title: React.ReactNode;
  note?: React.ReactNode;
  value?: React.ReactNode;
  children: React.ReactNode;
}> = ({ title, note, value, children }) => {
  const [open, setOpen] = useState(false);
  const Chevron = open ? ChevronDown : ChevronRight;
  return (
    <div>
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className="w-full px-4 py-3 flex items-center gap-2 text-left text-[13px] bg-slate-50/70 dark:bg-zinc-800/30 hover:bg-slate-100/70 dark:hover:bg-zinc-800/60 cursor-pointer"
      >
        <Chevron className={`w-4 h-4 shrink-0 ${MUTED}`} />
        <span className="min-w-0 flex-1">
          <span className={`font-semibold ${STRONG}`}>{title}</span>
          {note && <span className={MUTED}> · {note}</span>}
        </span>
        {value && <span className={`shrink-0 font-semibold tabular-nums ${STRONG}`}>{value}</span>}
      </button>
      {open && <div className={`border-t border-slate-100 dark:border-zinc-800 ${LINES}`}>{children}</div>}
    </div>
  );
};

interface RowProps {
  title: React.ReactNode;
  titleHint?: string;
  /** Chữ xám nhỏ ngay sau tên: loại, trạng thái bình thường. */
  tag?: React.ReactNode;
  /** Dòng thứ hai: đường dẫn, hoặc lý do bị khóa. */
  detail?: React.ReactNode;
  detailTitle?: string;
  /** Hiện đủ dòng thứ hai thay vì cắt bớt. */
  wrap?: boolean;
  /** Điều cần để ý ở riêng hàng này, hiện màu vàng trước dòng thứ hai. */
  warn?: React.ReactNode;
  icon?: React.ReactNode;
  locked?: boolean;
  checked?: boolean;
  /** Không cho đổi ô chọn, kèm lý do. */
  frozen?: string;
  onToggle?: () => void;
  value?: React.ReactNode;
  date?: React.ReactNode;
  onOpen?: () => void;
  /** Nút đứng sau cùng, sau nút mở thư mục. */
  trailing?: React.ReactNode;
  /** Hàng gộp nhiều mục: bấm vào hàng để mở hay đóng. */
  expanded?: boolean;
  onExpand?: () => void;
  children?: React.ReactNode;
}

export const Row: React.FC<RowProps> = (p) => {
  const { t } = useI18n();
  const Main = p.onToggle ? "label" : p.onExpand ? "button" : "div";
  const Chevron = p.expanded ? ChevronDown : ChevronRight;
  return (
    <div className="lazy-row px-4 py-2 flex items-center gap-4 hover:bg-slate-50/80 dark:hover:bg-zinc-800/40">
      <Main
        {...(Main === "button" && { type: "button" as const, onClick: p.onExpand, "aria-expanded": p.expanded })}
        className={`flex items-center gap-3 min-w-0 flex-1 text-left ${Main === "div" ? "" : "cursor-pointer"}`}
      >
        {p.locked ? (
          <Lock className="w-4 h-4 shrink-0 text-slate-400 dark:text-zinc-500" aria-label={t("ai.locked")} />
        ) : (
          p.onToggle && (
            <input
              type="checkbox"
              checked={p.checked ?? false}
              disabled={!!p.frozen}
              title={p.frozen}
              onChange={p.onToggle}
              className={CHECKBOX}
            />
          )
        )}
        {p.icon}
        <span className="min-w-0">
          <span className="flex items-baseline gap-2 min-w-0">
            <span title={p.titleHint} className={`text-sm font-medium truncate ${p.locked ? MUTED : STRONG}`}>
              {p.title}
            </span>
            {p.tag && <span className={`text-xs shrink-0 max-w-96 truncate ${MUTED}`}>{p.tag}</span>}
          </span>
          {(p.detail || p.warn) && (
            <span className={`block text-xs ${p.wrap ? "break-words" : "truncate"} ${MUTED}`} title={p.detailTitle}>
              {p.warn && <span className={WARN}>{p.warn}</span>}
              {p.warn && p.detail && " · "}
              {p.detail}
            </span>
          )}
        </span>
      </Main>
      {p.children}
      {(p.value || p.date) && (
        <div className={`min-w-28 text-right text-xs shrink-0 tabular-nums ${MUTED}`}>
          {p.value && <div className={`text-sm font-semibold ${STRONG}`}>{p.value}</div>}
          {p.date && <div>{p.date}</div>}
        </div>
      )}
      {p.onOpen && (
        <IconButton label={t("common.openExplorer")} onClick={p.onOpen}>
          <ExternalLink className="w-4 h-4" />
        </IconButton>
      )}
      {p.trailing}
      {p.onExpand && <Chevron onClick={p.onExpand} className={`w-4 h-4 shrink-0 cursor-pointer ${MUTED}`} aria-hidden="true" />}
    </div>
  );
};

export const IconButton: React.FC<{
  label: string;
  onClick: () => void;
  danger?: boolean;
  disabled?: boolean;
  children: React.ReactNode;
}> = ({ label, onClick, danger, disabled, children }) => (
  <button
    type="button"
    onClick={onClick}
    disabled={disabled}
    title={label}
    aria-label={label}
    className={`p-1.5 rounded-lg shrink-0 ${MUTED} hover:bg-slate-100 dark:hover:bg-zinc-800 cursor-pointer disabled:opacity-40 disabled:cursor-default ${
      danger ? "hover:text-rose-700 dark:hover:text-rose-400" : "hover:text-sky-700 dark:hover:text-sky-400"
    }`}
  >
    {children}
  </button>
);

export function Tabs<T extends string>({
  tabs,
  active,
  onChange,
}: {
  tabs: { id: T; label: string; count?: React.ReactNode }[];
  active: T;
  onChange: (id: T) => void;
}) {
  const theme = PAGE_THEME[useContext(PageContext)];
  return (
    <div
      role="tablist"
      className="inline-flex flex-wrap gap-1 p-1 rounded-xl bg-white dark:bg-zinc-900 border border-slate-200/80 dark:border-zinc-800 shadow-xs text-sm font-medium"
    >
      {tabs.map((x) => (
        <button
          key={x.id}
          type="button"
          role="tab"
          aria-selected={active === x.id}
          onClick={() => onChange(x.id)}
          className={`px-3.5 py-1.5 rounded-lg whitespace-nowrap transition-colors cursor-pointer ${
            active === x.id
              ? `${theme.active} font-semibold`
              : "text-slate-600 dark:text-zinc-400 hover:text-slate-900 dark:hover:text-zinc-200"
          }`}
        >
          {x.label}
          {x.count !== undefined && <span className="ml-1.5 text-xs font-normal tabular-nums">{x.count}</span>}
        </button>
      ))}
    </div>
  );
}

export const SearchBox: React.FC<{
  value: string;
  onChange: (value: string) => void;
  placeholder: string;
}> = ({ value, onChange, placeholder }) => (
  <label className="relative block w-72 max-w-full">
    <Search className={`absolute left-3 top-1/2 -translate-y-1/2 w-4 h-4 ${MUTED}`} />
    <input
      type="search"
      value={value}
      onChange={(e) => onChange(e.target.value)}
      placeholder={placeholder}
      aria-label={placeholder}
      className={`${FIELD} w-full pl-9`}
    />
  </label>
);

/** Một câu cần người dùng để ý. */
export const Note: React.FC<{ danger?: boolean; children: React.ReactNode }> = ({ danger, children }) => (
  <div
    className={`px-4 py-2.5 rounded-xl border flex items-center gap-2.5 text-sm ${
      danger
        ? "bg-rose-50 border-rose-200 text-rose-900 dark:bg-rose-500/10 dark:border-rose-500/30 dark:text-rose-200"
        : "bg-amber-50 border-amber-200 text-amber-900 dark:bg-amber-500/10 dark:border-amber-500/30 dark:text-amber-200"
    }`}
  >
    <AlertTriangle className="w-4 h-4 shrink-0" />
    <div className="min-w-0 flex-1">{children}</div>
  </div>
);

export const Bar: React.FC<{ percent: number; color?: string }> = ({ percent, color = "bg-sky-500" }) => (
  <div className="h-1.5 rounded-full bg-slate-100 dark:bg-zinc-800 overflow-hidden">
    <div
      className={`h-full rounded-full ${color}`}
      style={{ width: `${Math.max(2, Math.min(100, percent))}%` }}
    />
  </div>
);

export const Empty: React.FC<{ children: React.ReactNode }> = ({ children }) => (
  <p className={`px-4 py-8 text-center text-sm ${MUTED}`}>{children}</p>
);

/** Trang chưa có gì để hiện: nói rõ bước đầu tiên. */
export const StartHere: React.FC<{ title: string }> = ({ title }) => {
  const theme = PAGE_THEME[useContext(PageContext)];
  return (
    <div className="px-6 py-14 flex flex-col items-center gap-4 text-center">
      <IconTile icon={theme.icon} tile={theme.tile} size="lg" />
      <p className={`max-w-md text-base font-medium ${STRONG}`}>{title}</p>
    </div>
  );
};

export const Busy: React.FC<{ label: string }> = ({ label }) => (
  <p role="status" className={`${CARD} px-4 py-12 flex items-center justify-center gap-2 text-sm ${MUTED}`}>
    <Loader2 className="w-4 h-4 animate-spin text-sky-500" />
    {label}
  </p>
);

export const Switch: React.FC<{ on: boolean; label: string; onClick: () => void }> = ({ on, label, onClick }) => (
  <button
    type="button"
    role="switch"
    aria-checked={on}
    aria-label={label}
    title={label}
    onClick={onClick}
    className={`relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors cursor-pointer ${
      on ? "bg-sky-700" : "bg-slate-300 dark:bg-zinc-700"
    }`}
  >
    <span
      className={`inline-block h-4 w-4 transform rounded-full bg-white transition-transform ${
        on ? "translate-x-6" : "translate-x-1"
      }`}
    />
  </button>
);

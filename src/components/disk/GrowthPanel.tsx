import React, { useEffect, useMemo, useState } from "react";
import { ChevronDown, ChevronRight, ExternalLink, File, Flame, Folder, Trash2 } from "lucide-react";
import { useI18n } from "../../i18n";
import {
  compareDiskSnapshots,
  deleteDiskSnapshots,
  extractErrorMessage,
  fmtBytes,
  fmtDateTime,
  listDiskSnapshots,
  saveDiskSnapshot,
} from "../../lib/api";
import {
  defaultPick,
  delta,
  filterGrowth,
  remembersScans,
  sameRoot,
  setRemembersScans,
  type GrowthFilter,
  type SnapshotPick,
} from "../../lib/growth";
import { pageCache, usePageData, useRemembered } from "../../lib/usePageData";
import type { ConfirmOptions, GrowthNode, ToastKind } from "../../types/api";
import { ErrorBanner } from "../ErrorBanner";
import { Bar, Busy, CARD, Empty, FIELD, IconButton, LINES, MUTED, Note, SECONDARY, STRONG, Section, StartHere, Switch, WARN } from "../ui";

const FILTERS: GrowthFilter[] = ["all", "grew", "shrank", "new", "gone"];

const signed = (bytes: number) => `${bytes > 0 ? "+" : bytes < 0 ? "−" : ""}${fmtBytes(Math.abs(bytes))}`;

interface Props {
  /** Thư mục đang xem ở trang Phân tích ổ đĩa. */
  currentPath: string;
  /** Tăng mỗi khi quét xong, để đọc lại danh sách. */
  scanStamp: string;
  onScan: (path: string) => void;
  onOpen: (path: string) => void;
  onConfirm: (opts: ConfirmOptions) => void;
  onToast: (kind: ToastKind, title: string, detail?: string) => void;
}

const ChangeRow: React.FC<{
  node: GrowthNode;
  depth: number;
  biggest: number;
  onOpen: (path: string) => void;
}> = ({ node, depth, biggest, onOpen }) => {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const change = delta(node);
  const Icon = node.isDir ? Folder : File;
  const Chevron = open ? ChevronDown : ChevronRight;
  const expandable = node.children.length > 0;
  return (
    <>
      <div className="lazy-row px-4 py-2 flex items-center gap-3 text-sm hover:bg-slate-50/80 dark:hover:bg-zinc-800/40">
        <button
          type="button"
          disabled={!expandable}
          aria-expanded={expandable ? open : undefined}
          onClick={() => setOpen(!open)}
          title={node.path}
          style={{ paddingLeft: Math.min(depth, 12) * 16 }}
          className="flex items-center gap-2 min-w-0 flex-1 text-left enabled:cursor-pointer"
        >
          <Chevron className={`w-4 h-4 shrink-0 ${MUTED} ${expandable ? "" : "invisible"}`} />
          <Icon className={`w-4 h-4 shrink-0 ${MUTED}`} />
          <span className={`truncate font-medium ${STRONG}`}>{node.name}</span>
          {node.status !== "changed" && (
            <span className={`shrink-0 text-xs ${MUTED}`}>{t(node.status === "new" ? "disk.grow.new" : "disk.grow.gone")}</span>
          )}
        </button>
        <span className="hidden lg:block w-28 shrink-0">
          <Bar percent={(Math.abs(change) / biggest) * 100} color={change > 0 ? "bg-amber-500" : "bg-emerald-500"} />
        </span>
        <span className={`w-20 text-right shrink-0 tabular-nums ${MUTED}`}>{fmtBytes(node.before)}</span>
        <span className={`w-20 text-right shrink-0 tabular-nums ${MUTED}`}>{fmtBytes(node.after)}</span>
        <span className={`w-24 text-right shrink-0 tabular-nums font-semibold ${change > 0 ? WARN : "text-emerald-700 dark:text-emerald-400"}`}>
          {signed(change)}
        </span>
        <IconButton label={t("common.openExplorer")} disabled={node.status === "gone"} onClick={() => onOpen(node.path)}>
          <ExternalLink className="w-4 h-4" />
        </IconButton>
      </div>
      {open &&
        node.children.map((child) => (
          <ChangeRow key={child.path} node={child} depth={depth + 1} biggest={biggest} onOpen={onOpen} />
        ))}
    </>
  );
};

export const GrowthPanel: React.FC<Props> = ({ currentPath, scanStamp, onScan, onOpen, onConfirm, onToast }) => {
  const { t } = useI18n();
  const { data: snapshots, error: listError, reload } = usePageData("disk.snapshots", listDiskSnapshots);
  const [root, setRoot] = useRemembered("disk.growthRoot", "");
  const [pick, setPick] = useState<SnapshotPick | null>(null);
  const [filter, setFilter] = useState<GrowthFilter>("all");
  const [autoSave, setAutoSave] = useState(() => remembersScans(localStorage));

  useEffect(() => {
    if (scanStamp) reload();
  }, [scanStamp, reload]);

  const roots = useMemo(() => {
    const found: string[] = [];
    for (const s of snapshots ?? []) if (!found.some((r) => sameRoot(r, s.root))) found.push(s.root);
    return found;
  }, [snapshots]);
  const shownRoot = roots.find((r) => sameRoot(r, root)) ?? roots.find((r) => sameRoot(r, currentPath)) ?? roots[0] ?? "";
  const mine = useMemo(() => (snapshots ?? []).filter((s) => sameRoot(s.root, shownRoot)), [snapshots, shownRoot]);

  const valid = pick && [pick.before, pick.after].every((id) => mine.some((s) => s.id === id)) ? pick : defaultPick(mine);
  const pairKey = valid && valid.before !== valid.after ? `disk.growth.${valid.before}.${valid.after}` : "disk.growth.none";
  const report = usePageData(
    pairKey,
    () => compareDiskSnapshots(valid!.before, valid!.after),
    pairKey !== "disk.growth.none"
  );
  const data = pairKey === "disk.growth.none" ? null : report.data;
  const rows = useMemo(() => (data ? filterGrowth(data.changes, filter) : []), [data, filter]);
  const biggest = Math.max(1, ...rows.map((n) => Math.abs(delta(n))));
  const total = data ? data.after.totalBytes - data.before.totalBytes : 0;

  const unsaved = currentPath && scanStamp && !roots.some((r) => sameRoot(r, currentPath));

  const saveNow = async () => {
    try {
      await saveDiskSnapshot(currentPath);
      setRoot(currentPath);
      reload();
      onToast("success", t("disk.grow.saved"), currentPath);
    } catch (err) {
      onToast("error", t("disk.grow.save"), extractErrorMessage(err));
    }
  };

  const forget = () =>
    onConfirm({
      title: t("disk.grow.forgetTitle"),
      description: t("disk.grow.forgetDesc").replace("{root}", shownRoot).replace("{n}", String(mine.length)),
      confirmLabel: t("common.delete"),
      tone: "warning",
      onConfirm: async () => {
        try {
          const left = await deleteDiskSnapshots(mine.map((s) => s.id));
          pageCache.set("disk.snapshots", () => left);
          setPick(null);
        } catch (err) {
          onToast("error", t("common.delete"), extractErrorMessage(err));
        }
      },
    });

  const picker = (side: keyof SnapshotPick, label: string) =>
    valid && (
      <label className={`flex items-center gap-2 text-sm ${MUTED}`}>
        {label}
        <select
          value={valid[side]}
          onChange={(e) => setPick({ ...valid, [side]: e.target.value })}
          className={`${FIELD} cursor-pointer`}
        >
          {mine.map((s) => (
            <option key={s.id} value={s.id}>
              {fmtDateTime(s.takenAt)} · {fmtBytes(s.totalBytes)}
            </option>
          ))}
        </select>
      </label>
    );

  return (
    <div className="space-y-4">
      <Section
        title={t("disk.grow.title")}
        hint={t("disk.grow.hint")}
        actions={
          <label className={`flex items-center gap-2 text-sm ${MUTED}`}>
            {t("disk.grow.auto")}
            <Switch
              on={autoSave}
              label={t("disk.grow.auto")}
              onClick={() => {
                setRemembersScans(localStorage, !autoSave);
                setAutoSave(!autoSave);
              }}
            />
          </label>
        }
      >
        {(mine.length > 0 || unsaved) && (
          <div className="px-4 py-3 flex flex-wrap items-center gap-3">
            {roots.length > 1 && (
              <select
                aria-label={t("disk.grow.root")}
                value={shownRoot}
                onChange={(e) => {
                  setRoot(e.target.value);
                  setPick(null);
                }}
                className={`${FIELD} max-w-72 cursor-pointer`}
              >
                {roots.map((r) => (
                  <option key={r} value={r}>
                    {r}
                  </option>
                ))}
              </select>
            )}
            {picker("before", t("disk.grow.before"))}
            {picker("after", t("disk.grow.after"))}
            <span className={`flex-1 text-sm ${MUTED}`}>
              {mine.length === 1 && t("disk.grow.single").replace("{root}", shownRoot)}
            </span>
            {unsaved && (
              <button type="button" onClick={() => void saveNow()} className={SECONDARY} title={currentPath}>
                {t("disk.grow.save")}
              </button>
            )}
            {mine.length > 0 && (
              <IconButton danger label={t("disk.grow.forget")} onClick={forget}>
                <Trash2 className="w-4 h-4" />
              </IconButton>
            )}
          </div>
        )}
      </Section>

      {listError && <ErrorBanner message={listError} onRetry={reload} />}
      {report.error && <ErrorBanner message={report.error} onRetry={report.reload} />}

      {!snapshots ? (
        !listError && <Busy label={t("common.loading")} />
      ) : mine.length === 0 ? (
        <div className={CARD}>
          <StartHere title={t("disk.grow.none")} />
        </div>
      ) : mine.length === 1 ? (
        <div className={`${CARD} px-6 py-10 flex flex-col items-center gap-4 text-center`}>
          <p className={`max-w-lg text-sm ${MUTED}`}>
            {t("disk.grow.one").replace("{root}", shownRoot).replace("{time}", fmtDateTime(mine[0].takenAt))}
          </p>
          <button type="button" onClick={() => onScan(shownRoot)} className={SECONDARY}>
            {t("disk.grow.scanAgain")}
          </button>
        </div>
      ) : pairKey === "disk.growth.none" ? (
        <div className={CARD}>
          <Empty>{t("disk.grow.samePick")}</Empty>
        </div>
      ) : !data ? (
        !report.error && <Busy label={t("disk.grow.comparing")} />
      ) : (
        <>
          {data.before.admin !== data.after.admin && <Note>{t("disk.grow.adminDiffers")}</Note>}
          <Section
            title={`${t("disk.grow.net")} ${signed(total)}`}
            hint={t(data.hotspots.length > 0 ? "disk.grow.hotHint" : "disk.grow.noHot")}
          >
            {data.hotspots.map((spot) => (
              <div key={spot.path} className="px-4 py-2.5 flex items-center gap-3">
                <Flame className="w-4 h-4 shrink-0 text-amber-500" />
                <div className="min-w-0 flex-1">
                  <p className={`text-sm font-medium truncate ${STRONG}`} title={spot.path}>
                    {spot.name}
                  </p>
                  <p className={`text-xs truncate ${MUTED}`} title={spot.path}>
                    {spot.path}
                  </p>
                </div>
                <span className={`shrink-0 text-xs tabular-nums ${MUTED}`}>
                  {fmtBytes(spot.before)} → {fmtBytes(spot.after)}
                </span>
                <span className={`w-24 text-right shrink-0 text-sm font-semibold tabular-nums ${WARN}`}>{signed(delta(spot))}</span>
                <IconButton label={t("common.openExplorer")} onClick={() => onOpen(spot.path)}>
                  <ExternalLink className="w-4 h-4" />
                </IconButton>
              </div>
            ))}
          </Section>

          <section className={CARD}>
            <div className="px-4 py-3 flex flex-wrap items-center justify-between gap-3 border-b border-slate-100 dark:border-zinc-800">
              <h2 className="text-base font-semibold text-slate-900 dark:text-zinc-50">{t("disk.grow.all")}</h2>
              <div className="flex flex-wrap gap-1">
                {FILTERS.map((f) => (
                  <button
                    key={f}
                    type="button"
                    aria-pressed={filter === f}
                    onClick={() => setFilter(f)}
                    className={`px-3 py-1 rounded-lg text-sm cursor-pointer ${
                      filter === f
                        ? `bg-slate-100 dark:bg-zinc-800 font-semibold ${STRONG}`
                        : `${MUTED} hover:bg-slate-50 dark:hover:bg-zinc-800/50`
                    }`}
                  >
                    {t(`disk.grow.f.${f}`)}
                  </button>
                ))}
              </div>
            </div>
            {rows.length === 0 ? (
              <Empty>{t("disk.grow.empty")}</Empty>
            ) : (
              <>
                <div className={`px-4 py-2 flex items-center gap-3 text-xs ${MUTED}`}>
                  <span className="flex-1">{t("disk.grow.folder")}</span>
                  <span className="hidden lg:block w-28" />
                  <span className="w-20 text-right">{t("disk.grow.before")}</span>
                  <span className="w-20 text-right">{t("disk.grow.after")}</span>
                  <span className="w-24 text-right">{t("disk.grow.diff")}</span>
                  <span className="w-7" />
                </div>
                <div className={LINES}>
                  {rows.map((n) => (
                    <ChangeRow key={`${filter}${n.path}`} node={n} depth={0} biggest={biggest} onOpen={onOpen} />
                  ))}
                </div>
              </>
            )}
          </section>
        </>
      )}
    </div>
  );
};

import React, { useState } from "react";
import { Bot, FolderGit2, Loader2, Lock, MonitorCog, Plus, Trash2 } from "lucide-react";
import { ErrorBanner } from "../components/ErrorBanner";
import { IconTile } from "../components/IconTile";
import { PageHeader } from "../components/PageHeader";
import {
  Busy,
  DANGER,
  Empty,
  FIELD,
  IconButton,
  LINES,
  MUTED,
  Note,
  Row,
  SECONDARY,
  Section,
} from "../components/ui";
import { useI18n } from "../i18n";
import {
  addExclusion,
  extractErrorMessage,
  fmtDateTime,
  fmtNumber,
  getExclusions,
  openInExplorer,
  removeExclusion,
  resetBrokenExclusions,
} from "../lib/api";
import { groupRules } from "../lib/exclusionGroups";
import { markFilesChanged, pageCache, usePageData } from "../lib/usePageData";
import type {
  ConfirmOptions,
  ExclusionKind,
  ExclusionRule,
  ExclusionsReport,
  ToastAction,
  ToastKind,
} from "../types/api";

interface ExclusionsPageProps {
  onConfirm: (opts: ConfirmOptions) => void;
  onToast: (
    kind: ToastKind,
    title: string,
    detail?: string,
    action?: ToastAction
  ) => void;
}

const LOCKED_GROUPS = [
  { kind: "project", title: "excl.group.project", desc: "excl.group.projectDesc", icon: FolderGit2, tile: "from-amber-500 to-orange-500" },
  { kind: "ai", title: "excl.group.ai", desc: "excl.group.aiDesc", icon: Bot, tile: "from-fuchsia-500 to-pink-500" },
  { kind: "system", title: "excl.group.system", desc: "excl.group.systemDesc", icon: MonitorCog, tile: "from-sky-500 to-blue-500" },
] as const;

export const ExclusionsPage: React.FC<ExclusionsPageProps> = ({
  onConfirm,
  onToast,
}) => {
  const { t } = useI18n();
  const rules = usePageData("exclusions", getExclusions);
  // Danh sách hỏng thì không hiện bản cũ, để không ai tưởng các thư mục vẫn đang được khóa
  const exclusions = rules.error ? null : rules.data;
  const groups = exclusions && groupRules(exclusions);

  const [newPath, setNewPath] = useState("");
  const [newReason, setNewReason] = useState("");
  const [adding, setAdding] = useState(false);
  const [openGroup, setOpenGroup] = useState<ExclusionKind | null>(null);

  const applyRules = (updated: ExclusionsReport) => {
    pageCache.set<ExclusionsReport>("exclusions", () => updated);
    markFilesChanged();
  };

  const handleAdd = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmedPath = newPath.trim();
    if (!trimmedPath) return;
    setAdding(true);
    try {
      const updated = await addExclusion(
        trimmedPath,
        newReason.trim() || t("common.protected")
      );
      applyRules(updated);
      setNewPath("");
      setNewReason("");
      onToast("success", t("excl.addedToast"), trimmedPath);
    } catch (err) {
      onToast("error", t("excl.addBtn"), extractErrorMessage(err));
    } finally {
      setAdding(false);
    }
  };

  const handleRemove = (rule: ExclusionRule) => {
    onConfirm({
      title: t("excl.removeConfirmTitle"),
      description: t("excl.removeConfirmDesc"),
      items: [rule.path],
      confirmLabel: t("excl.removeBtn"),
      tone: "warning",
      onConfirm: async () => {
        try {
          const updated = await removeExclusion(rule.id);
          applyRules(updated);
          onToast("success", t("excl.removedToast"), rule.path);
        } catch (err) {
          onToast("error", t("excl.removeBtn"), extractErrorMessage(err));
        }
      },
    });
  };

  const handleReset = () => {
    onConfirm({
      title: t("excl.resetTitle"),
      description: t("excl.resetDesc"),
      confirmLabel: t("excl.resetBtn"),
      tone: "danger",
      onConfirm: async () => {
        try {
          applyRules(await resetBrokenExclusions());
          onToast("warning", t("excl.resetBtn"), t("excl.resetDone"));
        } catch (err) {
          onToast("error", t("excl.resetBtn"), extractErrorMessage(err));
        }
      },
    });
  };

  const handleOpenExplorer = async (path: string) => {
    try {
      await openInExplorer(path);
    } catch (err) {
      onToast("error", t("common.openExplorer"), extractErrorMessage(err));
    }
  };

  return (
    <div className="space-y-4">
      <PageHeader
        title={t("excl.title")}
        subtitle={t("excl.subtitle")}
        loading={rules.loading}
        measuredAt={rules.measuredAt}
        onRefresh={rules.reload}
      />

      {rules.error && <ErrorBanner message={rules.error} onRetry={rules.reload} />}

      {rules.error && (
        <Note danger>
          <div className="flex flex-wrap items-center justify-between gap-3">
            <p className="flex-1 min-w-64">{t("excl.brokenHint")}</p>
            <button type="button" onClick={handleReset} className={DANGER}>
              {t("excl.resetBtn")}
            </button>
          </div>
        </Note>
      )}

      {!groups ? (
        !rules.error && <Busy label={t("common.loading")} />
      ) : (
        <>
          <Section title={t("excl.lockedTitle")} hint={t("excl.banner")}>
            {LOCKED_GROUPS.map(({ kind, title, desc, icon, tile }) => {
              const isOpen = openGroup === kind;
              return (
                <div key={kind}>
                  <Row
                    icon={<IconTile icon={icon} tile={tile} />}
                    title={t(title)}
                    detail={t(desc)}
                    value={
                      <span className={`inline-flex items-center gap-1.5 font-normal ${MUTED}`}>
                        <Lock className="w-3.5 h-3.5" />
                        {fmtNumber(groups[kind].length)}
                      </span>
                    }
                    expanded={isOpen}
                    onExpand={() => setOpenGroup(isOpen ? null : kind)}
                  />
                  {isOpen && (
                    <div className={`pl-7 max-h-80 overflow-y-auto border-t border-slate-100 dark:border-zinc-800 ${LINES}`}>
                      {groups[kind].length === 0 && <Empty>{t("excl.groupEmpty")}</Empty>}
                      {groups[kind].map((rule) => (
                        <Row key={rule.id} title={rule.path} titleHint={rule.path} detail={rule.reason} detailTitle={rule.reason} />
                      ))}
                    </div>
                  )}
                </div>
              );
            })}
          </Section>

          <Section
            title={`${t("excl.userSectionTitle")} (${fmtNumber(groups.user.length)})`}
            hint={groups.user.length === 0 ? t("excl.userEmpty") : undefined}
          >
            <form onSubmit={(e) => void handleAdd(e)} className="px-4 py-3 flex flex-wrap gap-2">
              <input
                type="text"
                value={newPath}
                onChange={(e) => setNewPath(e.target.value)}
                placeholder={t("excl.pathPlaceholder")}
                aria-label={t("excl.pathPlaceholder")}
                className={`${FIELD} flex-[3] min-w-48`}
              />
              <input
                type="text"
                value={newReason}
                onChange={(e) => setNewReason(e.target.value)}
                placeholder={t("excl.reasonPlaceholder")}
                aria-label={t("excl.reasonPlaceholder")}
                className={`${FIELD} flex-[2] min-w-40`}
              />
              <button type="submit" disabled={adding || !newPath.trim()} className={SECONDARY}>
                {adding ? <Loader2 className="w-4 h-4 animate-spin" /> : <Plus className="w-4 h-4" />}
                {t("excl.addBtn")}
              </button>
            </form>
            {groups.user.map((rule) => (
              <Row
                key={rule.id}
                title={rule.path}
                titleHint={rule.path}
                detail={rule.reason}
                date={rule.addedAt && fmtDateTime(rule.addedAt)}
                onOpen={() => void handleOpenExplorer(rule.path)}
                trailing={
                  <IconButton danger label={t("excl.removeBtn")} onClick={() => handleRemove(rule)}>
                    <Trash2 className="w-4 h-4" />
                  </IconButton>
                }
              />
            ))}
          </Section>
        </>
      )}
    </div>
  );
};

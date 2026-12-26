import React, { useState } from "react";
import { AppIcon } from "../AppIcon";
import { aiToolIcon } from "../../lib/appIcons";
import { Trash2 } from "lucide-react";
import { useI18n } from "../../i18n";
import {
  compactWslDisk,
  deleteAiModels,
  extractErrorMessage,
  fmtBytes,
  fmtDateTime,
  fmtNumber,
  pruneDocker,
  scanAiModels,
} from "../../lib/api";
import { usePageData } from "../../lib/usePageData";
import type { DockerPruneKind, DockerUsage, WslDisk } from "../../types/api";
import { ErrorBanner } from "../ErrorBanner";
import { Busy, DANGER, Empty, Fold, Row, SECONDARY, Section, SelectAll, SubHead } from "../ui";
import { useSelection, type PanelProps } from "./parts";

const PRUNABLE: Record<string, DockerPruneKind> = { "Build Cache": "buildCache", Images: "danglingImages" };

export const AiModelsPanel: React.FC<PanelProps> = ({ onConfirm, onToast, onDeleted, onOpen }) => {
  const { t } = useI18n();
  const { data, loading, error, reload } = usePageData("aiModels", scanAiModels);
  const [working, setWorking] = useState<string | null>(null);
  const models = data?.models ?? [];
  const { selected, setSelected, toggle, chosen } = useSelection(models);
  const free = models.filter((m) => !m.lockedReason);

  // Hộp thoại đóng ngay, nút trên hàng tự báo đang chạy: hai việc này có thể mất vài phút
  const run = async (key: string, title: string, work: () => Promise<string>) => {
    setWorking(key);
    try {
      onToast("success", title, await work());
    } catch (err) {
      onToast("error", title, extractErrorMessage(err));
    } finally {
      setWorking(null);
      reload();
    }
  };

  const prune = (usage: DockerUsage) => {
    const kind = PRUNABLE[usage.kind];
    onConfirm({
      title: t(`aid.prune.${kind}`),
      description: t(`aid.pruneDesc.${kind}`),
      confirmLabel: t("aid.clean"),
      tone: "warning",
      onConfirm: () => void run(usage.kind, t(`aid.prune.${kind}`), () => pruneDocker(kind)),
    });
  };

  const compact = (disk: WslDisk) =>
    onConfirm({
      title: t("aid.compactTitle").replace("{name}", disk.name),
      description: t("aid.compactDesc"),
      items: [disk.path],
      warningNote: t("aid.compactNote"),
      confirmLabel: t("aid.compact"),
      tone: "warning",
      onConfirm: () =>
        void run(disk.path, t("aid.compact"), async () =>
          t("aid.compactDone").replace("{size}", fmtBytes(await compactWslDisk(disk.path)))
        ),
    });

  const remove = () =>
    onConfirm({
      title: t("aid.modelsConfirm"),
      description: t("ai.confirmPerm"),
      items: chosen.map((m) => `${m.name} (${fmtBytes(m.sizeBytes)})`),
      warningNote: t("aid.modelsNote"),
      confirmLabel: `${t("common.delete")} (${fmtBytes(chosen.reduce((s, m) => s + m.sizeBytes, 0))})`,
      tone: "danger",
      onConfirm: async () => {
        try {
          onDeleted(await deleteAiModels(chosen.map((m) => m.path)));
          reload();
        } catch (err) {
          onToast("error", t("common.delete"), extractErrorMessage(err));
        }
      },
    });

  const locked = models.filter((m) => m.lockedReason !== null);
  const modelRow = (m: (typeof models)[number]) => (
    <Row
      key={m.path}
      icon={<AppIcon name={m.source} source={aiToolIcon(m.source)} />}
      title={m.name}
      tag={m.source}
      detail={m.lockedReason ?? m.note ?? t("aid.modelFree")}
      detailTitle={m.lockedReason ?? m.path}
      locked={m.lockedReason !== null}
      checked={selected.has(m.path)}
      onToggle={m.lockedReason ? undefined : () => toggle(m.path)}
      value={fmtBytes(m.sizeBytes)}
      date={fmtDateTime(m.lastUsed)}
      onOpen={() => onOpen(m.path)}
    />
  );

  if (loading && !data) return <Busy label={t("common.scanning")} />;
  if (!data) return error ? <ErrorBanner message={error} onRetry={reload} /> : null;
  return (
    <div className="space-y-4">
      {error && <ErrorBanner message={error} onRetry={reload} />}
      <Section
        title={t("aid.modelsTitle")}
        hint={t("aid.modelsHint", data.projectsChecked).replace("{n}", String(data.projectsChecked))}
        actions={
          chosen.length > 0 && (
            <button type="button" className={DANGER} onClick={remove}>
              <Trash2 className="w-4 h-4" />
              {t("ai.delete")} ({chosen.length})
            </button>
          )
        }
      >
        {models.length === 0 && <Empty>{t("aid.modelsEmpty")}</Empty>}
        {free.length > 1 && (
            <SubHead
              lead={
                <SelectAll
                  ids={free.map((i) => i.path)}
                  selected={selected}
                  onChange={setSelected}
                  label={t("common.selectAll")}
                  text={t("common.selectAll")}
                />
              }
              title={`${t("aid.freeGroup")} (${fmtNumber(free.length)})`}
              value={fmtBytes(free.reduce((sum, i) => sum + i.sizeBytes, 0))}
            />
        )}
        {free.map(modelRow)}
        {locked.length > 0 && (
          <Fold
            title={`${t("aid.lockedGroup")} (${fmtNumber(locked.length)})`}
            note={t("aid.lockedModelsNote")}
            value={fmtBytes(locked.reduce((sum, m) => sum + m.sizeBytes, 0))}
          >
            {locked.map(modelRow)}
          </Fold>
        )}
      </Section>

      <Section title={t("aid.wslTitle")} hint={t("aid.wslHint")}>
        {data.wsl.length === 0 && <Empty>{t("aid.wslEmpty")}</Empty>}
        {data.wsl.map((d) => (
          <Row
            key={d.path}
            icon={<AppIcon name={d.name} source={aiToolIcon("WSL")} />}
            title={d.name}
            detail={d.lockedReason ?? d.path}
            detailTitle={d.lockedReason ?? d.path}
            locked={d.lockedReason !== null}
            value={fmtBytes(d.sizeBytes)}
            date={fmtDateTime(d.lastUsed)}
          >
            {!d.lockedReason && (
              <button type="button" className={SECONDARY} disabled={working !== null} onClick={() => compact(d)}>
                {working === d.path ? t("common.working") : t("aid.compact")}
              </button>
            )}
          </Row>
        ))}
      </Section>

      <Section title="Docker" hint={t("aid.dockerHint")}>
        {!data.docker.installed && <Empty>{t("aid.dockerMissing")}</Empty>}
        {data.docker.error && <Empty>{data.docker.error}</Empty>}
        {data.docker.usage.map((u) => (
          <Row
            key={u.kind}
            icon={<AppIcon name={"Docker"} source={aiToolIcon("Docker")} />}
            title={`${u.kind} (${u.count})`}
            detail={PRUNABLE[u.kind] ? t("aid.reclaimable").replace("{size}", u.reclaimable) : t("aid.dockerKept")}
            locked={!PRUNABLE[u.kind]}
            value={u.size}
          >
            {PRUNABLE[u.kind] && (
              <button type="button" className={SECONDARY} disabled={working !== null} onClick={() => prune(u)}>
                {working === u.kind ? t("common.working") : t("aid.clean")}
              </button>
            )}
          </Row>
        ))}
      </Section>
    </div>
  );
};

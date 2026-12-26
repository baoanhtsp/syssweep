import React from "react";
import { AppIcon } from "../AppIcon";
import { Square } from "lucide-react";
import { useI18n } from "../../i18n";
import { extractErrorMessage, fmtBytes, fmtDateTime, scanAiOrphans, stopAiOrphan } from "../../lib/api";
import { usePageData } from "../../lib/usePageData";
import type { AiOrphan } from "../../types/api";
import { ErrorBanner } from "../ErrorBanner";
import { Busy, Empty, Row, SECONDARY, Section } from "../ui";
import type { PanelProps } from "./parts";

export const AiOrphansPanel: React.FC<PanelProps> = ({ onConfirm, onToast }) => {
  const { t } = useI18n();
  const { data, loading, error, reload } = usePageData("aiOrphans", scanAiOrphans);

  const stop = (item: AiOrphan) =>
    onConfirm({
      title: t("aid.stopTitle").replace("{name}", item.label),
      description: t("aid.stopDesc"),
      items: [item.label, ...item.children],
      warningNote: t("aid.stopNote"),
      confirmLabel: t("aid.stop"),
      tone: "danger",
      onConfirm: async () => {
        try {
          onToast("success", t("aid.orphansTitle"), await stopAiOrphan(item));
        } catch (err) {
          onToast("error", t("aid.orphansTitle"), extractErrorMessage(err));
        }
        reload();
      },
    });

  const describe = (item: AiOrphan) =>
    [
      item.lockedReason ?? t("aid.orphanFree").replace("{tool}", item.tool ?? "AI"),
      item.ports.length > 0 && `${t("aid.port")} ${item.ports.join(", ")}`,
      item.children.length > 0 && t("aid.children", item.children.length).replace("{n}", String(item.children.length)),
      item.folder,
    ]
      .filter(Boolean)
      .join(" • ");

  if (loading && !data) return <Busy label={t("common.scanning")} />;
  return (
    <div className="space-y-4">
      {error && <ErrorBanner message={error} onRetry={reload} />}
      {data && (
        <Section
          title={t("aid.orphansTitle")}
          hint={t("aid.orphansHint", data.liveSessions).replace("{n}", String(data.liveSessions))}
        >
          {data.items.length === 0 && <Empty>{t("aid.orphansEmpty")}</Empty>}
          {data.items.map((item) => (
            <Row
              key={`${item.pid}-${item.identity.startedAt}`}
              icon={<AppIcon name={item.label} source={item.identity.path} />}
              title={item.label}
              detail={describe(item)}
              detailTitle={describe(item)}
              locked={item.lockedReason !== null}
              value={fmtBytes(item.ramBytes)}
              date={fmtDateTime(item.started)}
            >
              {!item.lockedReason && (
                <button type="button" className={SECONDARY} onClick={() => stop(item)}>
                  <Square className="w-3.5 h-3.5" />
                  {t("aid.stop")}
                </button>
              )}
            </Row>
          ))}
        </Section>
      )}
    </div>
  );
};

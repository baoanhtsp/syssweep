import React from "react";
import { AiModelsPanel } from "../components/ai/AiModelsPanel";
import { AiOrphansPanel } from "../components/ai/AiOrphansPanel";
import { AiStorePanel } from "../components/ai/AiStorePanel";
import { BlackBoxPanel } from "../components/ai/BlackBoxPanel";
import type { PanelProps } from "../components/ai/parts";
import { PageHeader } from "../components/PageHeader";
import { Tabs } from "../components/ui";
import { useI18n } from "../i18n";
import { extractErrorMessage, fmtBytes, fmtNumber, openInExplorer } from "../lib/api";
import { cleanOutcome, cleanSummary, firstProblem } from "../lib/cleanResult";
import { markFilesChanged, pageCache, usePageData, useRemembered } from "../lib/usePageData";

type AiTab = "store" | "orphans" | "models" | "box";

const TABS: { id: AiTab; cacheKey: string; Panel: React.FC<PanelProps> }[] = [
  { id: "store", cacheKey: "aiStore", Panel: AiStorePanel },
  { id: "orphans", cacheKey: "aiOrphans", Panel: AiOrphansPanel },
  { id: "models", cacheKey: "aiModels", Panel: AiModelsPanel },
  { id: "box", cacheKey: "blackBox", Panel: BlackBoxPanel },
];

export const AiDataPage: React.FC<Pick<PanelProps, "onConfirm" | "onToast">> = ({ onConfirm, onToast }) => {
  const { t } = useI18n();
  const [tab, setTab] = useRemembered<AiTab>("ai.tab", "store");
  const { cacheKey, Panel } = TABS.find((x) => x.id === tab)!;
  const entry = usePageData<unknown>(cacheKey, () => Promise.reject(new Error()), false);

  return (
    <div className="space-y-4">
      <PageHeader
        title={t("nav.ai")}
        subtitle={t("aid.subtitle")}
        loading={entry.loading}
        measuredAt={entry.measuredAt}
        // Đánh dấu cũ thì thẻ đang mở tự đọc lại; hộp đen có nút quét riêng vì đọc lâu
        onRefresh={tab === "box" ? undefined : () => pageCache.markStale(cacheKey)}
      />
      <Tabs tabs={TABS.map((x) => ({ id: x.id, label: t(`aid.tab.${x.id}`) }))} active={tab} onChange={setTab} />
      <Panel
        onConfirm={onConfirm}
        onToast={onToast}
        onOpen={(path) =>
          void openInExplorer(path).catch((err) =>
            onToast("error", t("common.openExplorer"), extractErrorMessage(err))
          )
        }
        onDeleted={(res) => {
          const outcome = cleanOutcome(res);
          const problem = firstProblem(res);
          const summary = cleanSummary(res, t, fmtBytes, fmtNumber);
          onToast(outcome.kind, t(outcome.titleKey), problem ? `${summary}. ${problem}` : summary);
          markFilesChanged();
        }}
      />
    </div>
  );
};

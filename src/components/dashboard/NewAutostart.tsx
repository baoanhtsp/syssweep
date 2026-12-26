import React, { useState } from "react";
import { useI18n } from "../../i18n";
import { acceptAutostart, autostartChanges, extractErrorMessage } from "../../lib/api";
import { usePageData } from "../../lib/usePageData";
import type { AutostartChange, OptimizerTab } from "../../types/api";
import { ErrorBanner } from "../ErrorBanner";
import { LINK, Row, SECONDARY, Section } from "../ui";

/** Chỉ hiện khi có mục mới tự chạy cùng Windows kể từ lần người dùng bấm Đã xem. */
export const NewAutostart: React.FC<{ onOpen: (tab: OptimizerTab) => void }> = ({ onOpen }) => {
  const { t } = useI18n();
  const { data, reload } = usePageData("autostart.changes", autostartChanges);
  const [error, setError] = useState("");
  if (!data || data.length === 0) return null;

  const accept = async (items: AutostartChange[]) => {
    try {
      await acceptAutostart(items);
      setError("");
      reload();
    } catch (err) {
      setError(extractErrorMessage(err));
    }
  };

  return (
    <Section
      title={t("watch.title")}
      hint={t("watch.hint")}
      actions={
        <button type="button" onClick={() => void accept(data)} className={SECONDARY}>
          {t("watch.accept")}
        </button>
      }
    >
      {error && <ErrorBanner message={error} />}
      {data.map((item) => (
        <Row
          key={item.key}
          title={item.name}
          titleHint={item.name}
          tag={t(`watch.kind.${item.kind}`)}
          warn={item.changed ? t("watch.changed") : undefined}
          detail={item.command}
          detailTitle={item.command}
          trailing={
            <button type="button" onClick={() => onOpen(item.kind)} className={LINK}>
              {t("watch.open")}
            </button>
          }
        />
      ))}
    </Section>
  );
};

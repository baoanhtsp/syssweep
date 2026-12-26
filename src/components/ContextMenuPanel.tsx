import React, { useState } from "react";
import { Shield } from "lucide-react";
import { useI18n } from "../i18n";
import { extractErrorMessage, listMenuItems, setMenuItem } from "../lib/api";
import { contains } from "../lib/tweaks";
import { usePageData } from "../lib/usePageData";
import type { MenuItem, ToastKind } from "../types/api";
import { ErrorBanner } from "./ErrorBanner";
import { Busy, CARD, Empty, Fold, Row, SECONDARY, Section, Switch } from "./ui";

interface ContextMenuPanelProps {
  search: string;
  isAdmin: boolean;
  onRequestElevate: () => void;
  onToast: (kind: ToastKind, title: string, detail?: string) => void;
  /** Gọi sau khi đổi xong, kèm mục như trước khi đổi. */
  onChanged: (item: MenuItem) => void;
}

export const ContextMenuPanel: React.FC<ContextMenuPanelProps> = (p) => {
  const { t } = useI18n();
  const { data, error, reload } = usePageData("menus", listMenuItems);
  const [busy, setBusy] = useState(false);

  if (!data) return error ? <ErrorBanner message={error} onRetry={reload} /> : <Busy label={t("common.loading")} />;

  const shown = data.filter((item) => contains(`${item.name} ${item.app} ${item.publisher}`, p.search));
  const added = shown.filter((item) => !item.windows);
  const builtIn = shown.filter((item) => item.windows);

  const change = async (item: MenuItem) => {
    setBusy(true);
    try {
      await setMenuItem(item.id, !item.on);
      p.onChanged(item);
    } catch (err) {
      p.onToast("error", t("tweaks.failed"), extractErrorMessage(err));
    } finally {
      reload();
      setBusy(false);
    }
  };

  const row = (item: MenuItem) => {
    const maker = [item.app !== item.name && item.app, item.publisher].filter(Boolean).join(", ");
    const places = item.places.map((place) => t(`menus.place.${place}`)).join(", ");
    return (
      <Row
        key={item.id}
        title={item.name}
        titleHint={item.file ?? item.name}
        tag={!item.windows && (maker || (!item.app && !item.missingFile && t("menus.unknown")))}
        warn={!item.windows && item.missingFile && t("menus.missing")}
        detail={[t("menus.on").replace("{places}", places), item.shiftOnly && t("menus.shift")].filter(Boolean).join(", ")}
        wrap
        trailing={
          item.windows ? (
            !item.on && <span className="text-xs">{t("menus.off")}</span>
          ) : item.requiresAdmin && !p.isAdmin ? (
            <button
              type="button"
              onClick={p.onRequestElevate}
              aria-label={`${t("common.adminRequired")}: ${item.name}`}
              className={SECONDARY}
            >
              <Shield className="w-4 h-4" />
              {t("common.adminRequired")}
            </button>
          ) : (
            <Switch on={item.on} label={item.name} onClick={() => !busy && void change(item)} />
          )
        }
      />
    );
  };

  return (
    <>
      {error && <ErrorBanner message={error} onRetry={reload} />}
      <Section title={t("menus.title")} hint={t("menus.hint")}>
        {added.length > 0 ? added.map(row) : <Empty>{t("menus.none")}</Empty>}
      </Section>
      {builtIn.length > 0 && (
        <div className={CARD}>
          <Fold title={t("menus.windows")} note={t("menus.windowsNote")} value={builtIn.length}>
            {builtIn.map(row)}
          </Fold>
        </div>
      )}
    </>
  );
};

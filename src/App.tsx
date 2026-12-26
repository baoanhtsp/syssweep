import React, { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { ConfirmModal } from "./components/ConfirmModal";
import { RollbackModal } from "./components/RollbackModal";
import { SettingsDialog } from "./components/SettingsDialog";
import { Sidebar } from "./components/Sidebar";
import { ToastStack } from "./components/Toast";
import { WindowBar } from "./components/WindowBar";
import { useI18n } from "./i18n";
import { extractErrorMessage, getAccountMismatch, relaunchAsAdmin } from "./lib/api";
import { PAGE_THEME, PageContext } from "./lib/pageTheme";
import { addToast, toastLifetimeMs } from "./lib/toastQueue";
import { keepsTray, saveTray } from "./lib/tray";
import { PageErrorBoundary } from "./components/PageErrorBoundary";
import { AiDataPage } from "./pages/AiDataPage";
import { AppsPage } from "./pages/AppsPage";
import { DashboardPage } from "./pages/DashboardPage";
import { DiskAnalyzerPage } from "./pages/DiskAnalyzerPage";
import { ExclusionsPage } from "./pages/ExclusionsPage";
import { MonitorPage } from "./pages/MonitorPage";
import { OptimizerPage } from "./pages/OptimizerPage";
import { PrivacyPage } from "./pages/PrivacyPage";
import { QuickCleanPage } from "./pages/QuickCleanPage";
import { RepairPage } from "./pages/RepairPage";
import { SecurityPage } from "./pages/SecurityPage";
import { TweaksPage } from "./pages/TweaksPage";
import type {
  AccountMismatch,
  CleanTab,
  ConfirmOptions,
  OptimizerTab,
  PageId,
  PageTab,
  ToastAction,
  ToastKind,
  ToastMessage,
} from "./types/api";

export const App: React.FC = () => {
  const { t } = useI18n();
  const [page, setPage] = useState<PageId>("dashboard");
  const [optimizerTab, setOptimizerTab] = useState<OptimizerTab>("boot");
  const [cleanTab, setCleanTab] = useState<CleanTab>("clean");
  const mainRef = useRef<HTMLElement>(null);
  const [isAdmin, setIsAdmin] = useState(false);
  const [confirmOptions, setConfirmOptions] = useState<ConfirmOptions | null>(null);
  const [rollbackOpen, setRollbackOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [toasts, setToasts] = useState<ToastMessage[]>([]);

  const [otherAccount, setOtherAccount] = useState<AccountMismatch | null>(null);

  useEffect(() => {
    getAccountMismatch().then(setOtherAccount, () => undefined);
    if (keepsTray(localStorage)) void saveTray(localStorage, true);
  }, []);

  useLayoutEffect(() => {
    mainRef.current?.scrollTo(0, 0);
  }, [page]);

  const navigate = useCallback((next: PageId, tab?: PageTab | null) => {
    if (next === "clean") setCleanTab(tab === "history" ? tab : "clean");
    else if (tab && tab !== "clean" && tab !== "history") setOptimizerTab(tab);
    setPage(next);
  }, []);

  const pushToast = useCallback(
    (kind: ToastKind, title: string, detail?: string, action?: ToastAction) => {
      const id = `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
      const toast: ToastMessage = { id, kind, title, detail, action };
      setToasts((prev) => addToast(prev, toast));
      const lifetime = toastLifetimeMs(toast);
      if (lifetime === null) return;
      window.setTimeout(() => {
        setToasts((prev) => prev.filter((item) => item.id !== id));
      }, lifetime);
    },
    []
  );

  const dismissToast = useCallback((id: string) => {
    setToasts((prev) => prev.filter((item) => item.id !== id));
  }, []);

  const requestElevate = useCallback(() => {
    setConfirmOptions({
      title: t("admin.confirmTitle"),
      description: t("admin.confirmDesc"),
      confirmLabel: t("admin.confirmBtn"),
      tone: "warning",
      onConfirm: async () => {
        try {
          const ok = await relaunchAsAdmin();
          if (!ok) {
            pushToast("warning", t("sidebar.elevate"), t("common.cancel"));
          }
        } catch (err) {
          pushToast("error", t("sidebar.elevate"), extractErrorMessage(err));
        }
      },
    });
  }, [t, pushToast]);

  return (
    <div className="h-full w-full flex overflow-hidden bg-slate-50 dark:bg-zinc-950 text-slate-900 dark:text-zinc-100">
      <Sidebar
        activePage={page}
        onNavigate={navigate}
        isAdmin={isAdmin}
        onRequestElevate={requestElevate}
        onOpenRollback={() => setRollbackOpen(true)}
        onOpenSettings={() => setSettingsOpen(true)}
      />

      <div className="flex-1 min-w-0 h-full flex flex-col">
      <WindowBar className={`shrink-0 ${PAGE_THEME[page].bar}`} />
      <main ref={mainRef} className="flex-1 min-h-0 overflow-y-auto">
        {otherAccount && (
          <div
            role="alert"
            className="sticky top-0 z-10 px-6 py-2.5 text-[13px] font-medium bg-rose-600 text-white"
          >
            {t("admin.otherAccount")
              .replace("{running}", otherAccount.runningAs)
              .replace("{caller}", otherAccount.calledBy)}
          </div>
        )}
        {/* Vệt màu của trang, cuộn theo nội dung */}
        <div className={`bg-linear-to-b ${PAGE_THEME[page].glow} to-transparent bg-[length:100%_16rem] bg-no-repeat`}>
        <div className="max-w-[1600px] mx-auto px-6 pt-1 pb-6 motion-safe:animate-[page-in_180ms_ease-out]" key={page}>
          <PageContext value={page}>
          <PageErrorBoundary key={page}>
          {page === "dashboard" && (
            <DashboardPage
              onNavigate={navigate}
              onAdminDetected={setIsAdmin}
              onRequestElevate={requestElevate}
              onConfirm={setConfirmOptions}
              onToast={pushToast}
            />
          )}
          {page === "clean" && (
            <QuickCleanPage
              tab={cleanTab}
              onTabChange={setCleanTab}
              isAdmin={isAdmin}
              onRequestElevate={requestElevate}
              onConfirm={setConfirmOptions}
              onToast={pushToast}
            />
          )}
          {page === "disk" && (
            <DiskAnalyzerPage
              onConfirm={setConfirmOptions}
              onToast={pushToast}
            />
          )}
          {page === "ai" && <AiDataPage onConfirm={setConfirmOptions} onToast={pushToast} />}
          {page === "optimize" && (
            <OptimizerPage
              tab={optimizerTab}
              onTabChange={setOptimizerTab}
              isAdmin={isAdmin}
              onRequestElevate={requestElevate}
              onConfirm={setConfirmOptions}
              onToast={pushToast}
            />
          )}
          {page === "tweaks" && (
            <TweaksPage
              isAdmin={isAdmin}
              onRequestElevate={requestElevate}
              onToast={pushToast}
              onOpenRollback={() => setRollbackOpen(true)}
            />
          )}
          {page === "repair" && (
            <RepairPage
              isAdmin={isAdmin}
              onRequestElevate={requestElevate}
              onConfirm={setConfirmOptions}
              onToast={pushToast}
            />
          )}
          {page === "apps" && (
            <AppsPage
              isAdmin={isAdmin}
              onRequestElevate={requestElevate}
              onConfirm={setConfirmOptions}
              onToast={pushToast}
            />
          )}
          {page === "security" && (
            <SecurityPage
              isAdmin={isAdmin}
              onRequestElevate={requestElevate}
              onToast={pushToast}
            />
          )}
          {page === "monitor" && <MonitorPage onToast={pushToast} />}
          {page === "privacy" && <PrivacyPage onConfirm={setConfirmOptions} onToast={pushToast} />}
          {page === "exclusions" && (
            <ExclusionsPage
              onConfirm={setConfirmOptions}
              onToast={pushToast}
            />
          )}
          </PageErrorBoundary>
          </PageContext>
        </div>
        </div>
      </main>
      </div>

      <ConfirmModal
        options={confirmOptions}
        onClose={() => setConfirmOptions(null)}
      />

      <RollbackModal
        open={rollbackOpen}
        onClose={() => setRollbackOpen(false)}
        onToast={pushToast}
      />

      {settingsOpen && <SettingsDialog onClose={() => setSettingsOpen(false)} onToast={pushToast} />}

      <ToastStack toasts={toasts} onDismiss={dismissToast} />
    </div>
  );
};

export default App;

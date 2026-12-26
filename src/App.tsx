import React, { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { ConfirmModal } from "./components/ConfirmModal";
import { RollbackModal } from "./components/RollbackModal";
import { Sidebar } from "./components/Sidebar";
import { ToastStack } from "./components/Toast";
import { useI18n } from "./i18n";
import { extractErrorMessage, getAccountMismatch, relaunchAsAdmin } from "./lib/api";
import { addToast, toastLifetimeMs } from "./lib/toastQueue";
import { PageErrorBoundary } from "./components/PageErrorBoundary";
import { AiDataPage } from "./pages/AiDataPage";
import { AppsPage } from "./pages/AppsPage";
import { DashboardPage } from "./pages/DashboardPage";
import { DiskAnalyzerPage } from "./pages/DiskAnalyzerPage";
import { ExclusionsPage } from "./pages/ExclusionsPage";
import { OptimizerPage } from "./pages/OptimizerPage";
import { QuickCleanPage } from "./pages/QuickCleanPage";
import { SecurityPage } from "./pages/SecurityPage";
import type {
  AccountMismatch,
  ConfirmOptions,
  OptimizerTab,
  PageId,
  ToastAction,
  ToastKind,
  ToastMessage,
} from "./types/api";

export const App: React.FC = () => {
  const { t } = useI18n();
  const [page, setPage] = useState<PageId>("dashboard");
  const [optimizerTab, setOptimizerTab] = useState<OptimizerTab>("boot");
  const mainRef = useRef<HTMLElement>(null);
  const [isAdmin, setIsAdmin] = useState(false);
  const [confirmOptions, setConfirmOptions] = useState<ConfirmOptions | null>(null);
  const [rollbackOpen, setRollbackOpen] = useState(false);
  const [toasts, setToasts] = useState<ToastMessage[]>([]);

  const [otherAccount, setOtherAccount] = useState<AccountMismatch | null>(null);

  useEffect(() => {
    getAccountMismatch().then(setOtherAccount, () => undefined);
  }, []);

  useLayoutEffect(() => {
    mainRef.current?.scrollTo(0, 0);
  }, [page]);

  const navigate = useCallback((next: PageId, tab?: OptimizerTab | null) => {
    if (tab) setOptimizerTab(tab);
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
      />

      <main ref={mainRef} className="flex-1 min-w-0 h-full overflow-y-auto">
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
        <div className="max-w-[1600px] mx-auto px-6 py-5">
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
          {page === "apps" && (
            <AppsPage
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
          {page === "exclusions" && (
            <ExclusionsPage
              onConfirm={setConfirmOptions}
              onToast={pushToast}
            />
          )}
          </PageErrorBoundary>
        </div>
      </main>

      <ConfirmModal
        options={confirmOptions}
        onClose={() => setConfirmOptions(null)}
      />

      <RollbackModal
        open={rollbackOpen}
        onClose={() => setRollbackOpen(false)}
        onToast={pushToast}
      />

      <ToastStack toasts={toasts} onDismiss={dismissToast} />
    </div>
  );
};

export default App;

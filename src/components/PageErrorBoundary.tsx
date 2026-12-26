import React from "react";
import { useI18n } from "../i18n";
import { extractErrorMessage } from "../lib/api";
import { ErrorBanner } from "./ErrorBanner";

const PageCrashed: React.FC<{ error: unknown; onRetry: () => void }> = ({ error, onRetry }) => {
  const { t } = useI18n();
  return <ErrorBanner message={`${t("common.pageCrashed")} (${extractErrorMessage(error)})`} onRetry={onRetry} />;
};

/** Một trang hỏng thì chỉ trang đó báo lỗi, thanh bên và các trang khác vẫn dùng được. */
export class PageErrorBoundary extends React.Component<
  { children: React.ReactNode },
  { failed: { error: unknown } | null }
> {
  state: { failed: { error: unknown } | null } = { failed: null };

  static getDerivedStateFromError(error: unknown) {
    return { failed: { error } };
  }

  render() {
    if (!this.state.failed) return this.props.children;
    return <PageCrashed error={this.state.failed.error} onRetry={() => this.setState({ failed: null })} />;
  }
}

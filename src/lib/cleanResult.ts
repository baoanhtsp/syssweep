import type { TranslationKey } from "../i18n";
import type { CleanResult, ToastKind } from "../types/api";

type Translate = (key: TranslationKey, count?: number) => string;
type Sizes = Pick<CleanResult, "freedBytes" | "trashedBytes" | "deletedFiles">;

/** "Đã giải phóng" chỉ dành cho phần đã xóa thật; phần vào Thùng rác vẫn chiếm chỗ. */
export function cleanSummary(
  res: Sizes,
  t: Translate,
  fmtBytes: (n: number) => string,
  fmtNumber: (n: number) => string
): string {
  const parts: string[] = [];
  if (res.freedBytes > 0 || res.trashedBytes === 0) {
    parts.push(`${t("clean.freed")}: ${fmtBytes(res.freedBytes)}`);
  }
  if (res.trashedBytes > 0) {
    parts.push(`${t("clean.trashed")}: ${fmtBytes(res.trashedBytes)}`);
  }
  return `${parts.join(", ")} (${fmtNumber(res.deletedFiles)} ${t("common.files", res.deletedFiles)})`;
}

/** Không xóa được gì là lỗi, xóa sót là cảnh báo, chỉ xóa đủ mới là thành công. */
export function cleanOutcome(
  res: Pick<CleanResult, "deletedFiles" | "deletedDirs" | "skippedCount" | "details">
): { kind: ToastKind; titleKey: TranslationKey } {
  const didSomething = res.deletedFiles > 0 || res.deletedDirs > 0;
  const hasProblem = res.skippedCount > 0 || res.details.some((d) => d.error);
  if (!hasProblem) return { kind: "success", titleKey: "clean.resultTitle" };
  return didSomething
    ? { kind: "warning", titleKey: "clean.resultPartial" }
    : { kind: "error", titleKey: "clean.resultNothing" };
}

/**
 * Dọn rác: tệp tạm còn lại vì phần mềm khác đang mở là chuyện bình thường, không phải lỗi.
 * Chỉ mục có lời báo lỗi mới là cảnh báo.
 */
export function junkOutcome(
  res: Pick<CleanResult, "deletedFiles" | "deletedDirs" | "skippedCount" | "details">
): { kind: ToastKind; titleKey: TranslationKey } {
  if (res.details.some((d) => d.error)) return cleanOutcome(res);
  return res.deletedFiles > 0 || res.deletedDirs > 0 || res.skippedCount === 0
    ? { kind: "success", titleKey: "clean.resultTitle" }
    : { kind: "info", titleKey: "clean.resultBusy" };
}

export function firstProblem(res: Pick<CleanResult, "details">): string | null {
  return res.details.find((d) => d.error)?.error ?? null;
}

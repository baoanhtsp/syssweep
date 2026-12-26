import type { CleanHistorySource } from "../types/api";

/** Mọi nguồn phần Rust ghi vào nhật ký dọn; bài kiểm so bảng này với mã Rust. */
export const CLEAN_SOURCES: Record<CleanHistorySource, true> = {
  quick_clean: true,
  disk_delete: true,
  duplicates: true,
  leftovers: true,
  dism: true,
  ai_temp: true,
  ai_store: true,
  ai_compress: true,
  ai_models: true,
  wsl_compact: true,
};

/** Nhật ký do bản mới hơn ghi có thể mang nguồn mà bản này chưa biết. */
export function knownSource(source: string): CleanHistorySource | null {
  return Object.hasOwn(CLEAN_SOURCES, source) ? (source as CleanHistorySource) : null;
}

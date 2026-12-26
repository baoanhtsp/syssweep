import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { extractErrorMessage } from "./api";
import { PageCache, type CacheEntry } from "./pageCache";

export const pageCache = new PageCache(extractErrorMessage);

/** Đọc dữ liệu của một trang qua bộ nhớ đệm. `active` là false thì chỉ xem, chưa đọc. */
export function usePageData<T>(
  key: string,
  fetch: () => Promise<T>,
  active = true
): CacheEntry<T> & { reload: () => void } {
  const entry = useSyncExternalStore(pageCache.subscribe, () => pageCache.get<T>(key));
  const fetchRef = useRef(fetch);
  fetchRef.current = fetch;

  const reload = useCallback(() => void pageCache.load(key, () => fetchRef.current()), [key]);

  // Lỗi của lần mở trước thì thử lại một lần; lỗi khi đang mở thì chờ người dùng bấm Thử lại
  useEffect(() => {
    if (active) pageCache.clearError(key);
  }, [key, active]);

  useEffect(() => {
    if (active && pageCache.needsLoad(key)) reload();
  }, [active, key, entry, reload]);

  return { ...entry, reload };
}

const remembered = new Map<string, unknown>();

/** Đọc hoặc đặt giá trị của `useRemembered` từ trang khác, ví dụ chọn sẵn thẻ trước khi chuyển trang. */
export const recall = <T>(key: string, initial: T): T =>
  remembered.has(key) ? (remembered.get(key) as T) : initial;
export const remember = (key: string, value: unknown): void => void remembered.set(key, value);

/** Như useState nhưng nhớ giá trị khi rời trang, dùng cho thẻ đang mở và ô đã điền. */
export function useRemembered<T>(key: string, initial: T): [T, (next: T) => void] {
  const [value, setValue] = useState<T>(() => recall(key, initial));
  const set = useCallback(
    (next: T) => {
      remembered.set(key, next);
      setValue(next);
    },
    [key]
  );
  return [value, set];
}

/** "dropped": từng có kết quả nhưng tệp trên máy đã đổi, phải quét lại. */
export type ScanMemory<T> = T | "dropped" | null;

/** Gọi sau mọi thao tác xóa tệp hay đổi Vùng bảo vệ: trang nào mở ra cũng đọc lại, bỏ kết quả quét ổ cũ. */
export function markFilesChanged(): void {
  pageCache.markAllStale();
  for (const key of ["disk.scan", "disk.duplicates"]) {
    if (remembered.get(key)) remembered.set(key, "dropped");
  }
}

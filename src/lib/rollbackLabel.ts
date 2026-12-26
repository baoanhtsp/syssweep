const STATES = ["enabled", "disabled", "existed", "deleted", "automatic", "auto", "manual"] as const;
type StateKey = `rollback.state.${(typeof STATES)[number]}`;

/** Giá trị máy ghi trong lịch sử, đổi thành chữ người đọc; giá trị lạ giữ nguyên. */
export const rollbackState = (value: string, t: (key: StateKey) => string): string => {
  const state = STATES.find((s) => s === value.toLowerCase());
  return state ? t(`rollback.state.${state}`) : value;
};

/** `\|Tên` (tác vụ) và `HKCU::Tên` (mục khởi động) chỉ hiện phần tên. */
export const rollbackTarget = (target: string): string =>
  target.split("::").pop()?.split("|").pop() || target;

/** Chỉ tự tải lần đầu. Đã lỗi thì chờ người dùng bấm, nếu không trang sẽ tải lại mãi. */
export function shouldAutoLoad(state: {
  data: unknown;
  loading: boolean;
  error: string | null;
}): boolean {
  return !state.data && !state.loading && !state.error;
}

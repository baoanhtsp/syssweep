/** Ký tự ẩn phần Rust gắn vào câu lỗi (`util::needs_admin`) khi mở lại bằng quyền Admin là sửa được. */
const NEEDS_ADMIN = "\u2060";

/** Lỗi chưa qua phần Rust thì chỉ nhận ra bằng câu của chính Windows. */
export const needsElevation = (message: string): boolean =>
  message.includes(NEEDS_ADMIN) ||
  /access is denied|bị từ chối|từ chối truy [cn]ập|\(os error (5|740)\)/i.test(message);

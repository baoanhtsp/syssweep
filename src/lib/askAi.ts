/** Đường dẫn dùng để hỏi AI không được kèm tên tài khoản Windows. */
export const hideUser = (path: string): string => path.replace(/^([a-z]:\\users\\)[^\\]+/i, "$1<user>");

/** Điền câu hỏi mẫu. `values` thay vào các ô `{...}` trong mẫu. */
export const fillQuestion = (template: string, values: Record<string, string>): string =>
  template.replace(/\{(\w+)\}/g, (whole, key: string) => values[key] ?? whole);

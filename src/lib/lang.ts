export type Language = "vi" | "en";

const KEY = "syssweep.lang";

/** Lần đầu mở: máy dùng tiếng Việt hoặc ở múi giờ Việt Nam thì tiếng Việt, còn lại tiếng Anh. */
export function guessLanguage(languages: readonly string[], timeZone: string): Language {
  const vietnamese = languages.some((l) => l.toLowerCase().startsWith("vi"));
  return vietnamese || /^Asia\/(Saigon|Ho_Chi_Minh)$/.test(timeZone) ? "vi" : "en";
}

function initial(): Language {
  if (typeof window === "undefined") return "vi";
  try {
    const saved = localStorage.getItem(KEY);
    if (saved === "vi" || saved === "en") return saved;
  } catch {
    // không đọc được bộ nhớ trình duyệt thì đoán như lần đầu
  }
  return guessLanguage(navigator.languages, Intl.DateTimeFormat().resolvedOptions().timeZone);
}

let current = initial();

export const getLang = (): Language => current;
export const setLang = (next: Language): void => void (current = next);
export const locale = (): string => (current === "en" ? "en-US" : "vi-VN");
export const pick = (vi: string, en: string): string => (current === "en" ? en : vi);

/** Nạp lại cả giao diện để không trang nào còn chữ của ngôn ngữ cũ. */
export function switchLanguage(): void {
  localStorage.setItem(KEY, current === "vi" ? "en" : "vi");
  window.location.reload();
}

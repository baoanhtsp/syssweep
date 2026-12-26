import { extractErrorMessage, setTray } from "./api";

const KEY = "syssweep.tray";

export const keepsTray = (store: Pick<Storage, "getItem">): boolean => {
  try {
    return store.getItem(KEY) === "1";
  } catch {
    return false;
  }
};

/** Trả câu lỗi khi Windows không cho; lúc đó lựa chọn cũ giữ nguyên. */
export async function saveTray(store: Pick<Storage, "setItem">, on: boolean): Promise<string | null> {
  try {
    await setTray(on);
    store.setItem(KEY, on ? "1" : "0");
    return null;
  } catch (err) {
    return extractErrorMessage(err);
  }
}

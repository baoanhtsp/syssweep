import React, { useEffect, useSyncExternalStore } from "react";
import { getAppIcons } from "../lib/api";
import { firstLetter, IconStore, tileIndex } from "../lib/appIcons";

const store = new IconStore(getAppIcons);

const TILES = [
  "from-sky-400 to-blue-500",
  "from-emerald-400 to-teal-500",
  "from-violet-400 to-purple-500",
  "from-amber-400 to-orange-500",
  "from-pink-400 to-rose-500",
  "from-indigo-400 to-blue-600",
  "from-cyan-400 to-sky-500",
  "from-lime-500 to-green-600",
];

interface AppIconProps {
  name: string;
  /** Đường dẫn, dòng lệnh hoặc `app:tên.exe`; rỗng thì hiện ô chữ cái. */
  source?: string;
  /** Màu nền ứng dụng Store tự chọn cho logo. */
  background?: string;
  size?: "sm" | "md";
}

/** Hình thật của phần mềm; không có thì ô màu mang chữ cái đầu. */
export const AppIcon: React.FC<AppIconProps> = ({ name, source = "", background, size = "md" }) => {
  const icon = useSyncExternalStore(store.subscribe, () => store.get(source));
  useEffect(() => store.request(source), [source]);
  const box = size === "sm" ? "w-6 h-6 rounded-md text-[11px]" : "w-9 h-9 rounded-xl text-sm";

  if (icon) {
    return background === undefined ? (
      <span className={`${box} shrink-0 grid place-items-center`}>
        <img src={icon} alt="" className={size === "sm" ? "w-6 h-6" : "w-8 h-8"} draggable={false} />
      </span>
    ) : (
      <span
        className={`${box} shrink-0 grid place-items-center overflow-hidden`}
        style={{ backgroundColor: background || "#0a6cbd" }}
      >
        <img src={icon} alt="" className={size === "sm" ? "w-5 h-5" : "w-7 h-7"} draggable={false} />
      </span>
    );
  }
  return (
    <span
      aria-hidden="true"
      className={`${box} shrink-0 grid place-items-center font-bold text-white bg-gradient-to-br ${TILES[tileIndex(name, TILES.length)]}`}
    >
      {firstLetter(name)}
    </span>
  );
};

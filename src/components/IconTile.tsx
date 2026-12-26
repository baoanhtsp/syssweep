import React from "react";
import type { LucideIcon } from "lucide-react";

const SIZES = {
  sm: ["w-8 h-8 rounded-lg", "w-4 h-4"],
  md: ["w-10 h-10 rounded-xl", "w-5 h-5"],
  lg: ["w-12 h-12 rounded-2xl", "w-6 h-6"],
} as const;

/** Biểu tượng trắng trên ô chuyển màu. `tile` là cặp lớp màu, ví dụ "from-sky-500 to-cyan-500". */
export const IconTile: React.FC<{ icon: LucideIcon; tile: string; size?: keyof typeof SIZES }> = ({
  icon: Icon,
  tile,
  size = "md",
}) => {
  const [box, glyph] = SIZES[size];
  return (
    <span aria-hidden="true" className={`${box} shrink-0 grid place-items-center bg-gradient-to-br ${tile} text-white shadow-sm`}>
      <Icon className={glyph} />
    </span>
  );
};

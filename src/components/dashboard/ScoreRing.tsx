import React from "react";
import { useCountUp } from "../../lib/useCountUp";

const RADIUS = 70;
const LENGTH = 2 * Math.PI * RADIUS;

export const ScoreRing: React.FC<{ score: number; color: string; label: string }> = ({ score, color, label }) => {
  const shown = useCountUp(score, 900);
  return (
    <div role="img" aria-label={`${label}: ${score}/100`} className="relative w-44 h-44 shrink-0">
      <svg viewBox="0 0 160 160" className="w-full h-full -rotate-90">
        <circle cx="80" cy="80" r={RADIUS} fill="none" strokeWidth="13" className="stroke-slate-200/80 dark:stroke-zinc-800" />
        {shown > 0 && (
          <circle
            cx="80"
            cy="80"
            r={RADIUS}
            fill="none"
            stroke={color}
            strokeWidth="13"
            strokeLinecap="round"
            strokeDasharray={LENGTH}
            strokeDashoffset={LENGTH * (1 - shown / 100)}
          />
        )}
      </svg>
      <div className="absolute inset-0 flex flex-col items-center justify-center">
        <span className="text-5xl font-bold tabular-nums tracking-tight text-slate-900 dark:text-zinc-50">
          {Math.round(shown)}
        </span>
        <span className="text-xs text-slate-600 dark:text-zinc-400">/ 100</span>
      </div>
    </div>
  );
};

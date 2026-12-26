import { useEffect, useRef, useState } from "react";

const calm = () => document.hidden || window.matchMedia("(prefers-reduced-motion: reduce)").matches;

/** Số chạy dần tới giá trị mới. Windows tắt hiệu ứng hoặc cửa sổ đang ẩn thì nhảy thẳng. */
export function useCountUp(target: number, ms = 700): number {
  const [shown, setShown] = useState(() => (calm() ? target : 0));
  const from = useRef(shown);

  useEffect(() => {
    if (calm() || from.current === target) {
      from.current = target;
      setShown(target);
      return;
    }
    const start = from.current;
    const began = performance.now();
    let frame = requestAnimationFrame(function step(now) {
      const p = Math.min(1, (now - began) / ms);
      const value = start + (target - start) * (1 - (1 - p) ** 3);
      from.current = p === 1 ? target : value;
      setShown(from.current);
      if (p < 1) frame = requestAnimationFrame(step);
    });
    return () => cancelAnimationFrame(frame);
  }, [target, ms]);

  return shown;
}

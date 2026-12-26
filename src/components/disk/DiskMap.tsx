import React, { useLayoutEffect, useRef, useState } from "react";
import { useI18n } from "../../i18n";
import { fmtBytes, getDiskMap } from "../../lib/api";
import { arcPath, arcs, tiles, unwrap } from "../../lib/diskMap";
import { usePageData } from "../../lib/usePageData";
import type { MapNode } from "../../types/api";
import { ErrorBanner } from "../ErrorBanner";
import { Busy, Empty, MUTED, STRONG } from "../ui";

const HEIGHT = 440;
const RINGS = 4;
const INNER = 62;
const RING = 36;
/** Cỡ ô nhỏ nhất còn đọc được chữ. */
const LABEL_W = 64;
const LABEL_H = 34;

const branchColor = (branch: number) => (branch < 5 ? `var(--viz-${branch + 1})` : "var(--viz-free)");

interface Props {
  path: string;
  /** Đổi sau mỗi lần quét, để đọc lại. */
  stamp: string;
  shape: "tiles" | "rings";
  onOpen: (path: string) => void;
}

export const DiskMap: React.FC<Props> = ({ path, stamp, shape, onOpen }) => {
  const { t } = useI18n();
  const { data, error, reload } = usePageData(`disk.map.${stamp}.${path}`, () => getDiskMap(path));
  const [hover, setHover] = useState<MapNode | null>(null);
  if (error) return <ErrorBanner message={error} onRetry={reload} />;
  if (!data) return <Busy label={t("common.loading")} />;
  if (data.children.length === 0) return <Empty>{t("disk.map.empty")}</Empty>;
  const shown = hover ?? data;
  const share = data.size > 0 ? Math.round((shown.size / data.size) * 1000) / 10 : 0;
  const open = (node: MapNode) => node.isDir && node.path && onOpen(node.path);
  return (
    <div className="p-4 space-y-3" onPointerLeave={() => setHover(null)}>
      <p className={`text-sm truncate ${MUTED}`} title={shown.path}>
        <span className={`font-semibold tabular-nums ${STRONG}`}>{fmtBytes(shown.size)}</span>
        {hover && ` (${share}%)`} · {shown.path || t("disk.map.rest")}
      </p>
      {shape === "tiles" ? (
        <TileMap root={data} onHover={setHover} onOpen={open} />
      ) : (
        <RingMap root={data} hover={hover} onHover={setHover} onOpen={open} />
      )}
    </div>
  );
};

interface MapProps {
  root: MapNode;
  onHover: (node: MapNode) => void;
  onOpen: (node: MapNode) => void;
}

const TileMap: React.FC<MapProps> = ({ root, onHover, onOpen }) => {
  const { t } = useI18n();
  const frame = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    const el = frame.current;
    if (!el) return;
    const watch = new ResizeObserver(() => setWidth(el.clientWidth));
    watch.observe(el);
    setWidth(el.clientWidth);
    return () => watch.disconnect();
  }, []);
  const outer = width > 0 ? tiles(root.children, { x: 0, y: 0, w: width, h: HEIGHT }) : [];
  return (
    <div ref={frame} className="relative w-full overflow-hidden rounded-xl" style={{ height: HEIGHT }}>
      {outer.map((tile) => {
        const { node, x, y, w, h } = tile;
        const name = node.path ? node.name : t("disk.map.rest");
        const labelled = w >= LABEL_W && h >= LABEL_H;
        const inside = labelled && node.children.length > 0 ? tiles(unwrap(node.children), { x: 3, y: 34, w: w - 8, h: h - 39 }) : [];
        return (
          <div
            key={node.path || "rest"}
            className="absolute p-px"
            style={{ left: x, top: y, width: w, height: h }}
            onPointerOver={() => onHover(node)}
          >
            <button
              type="button"
              disabled={!node.isDir || !node.path}
              title={`${name} · ${fmtBytes(node.size)}`}
              onClick={() => onOpen(node)}
              className="relative w-full h-full rounded-md overflow-hidden text-left bg-sky-100 dark:bg-sky-950 enabled:cursor-pointer enabled:hover:bg-sky-200 dark:enabled:hover:bg-sky-900"
            >
              {labelled && (
                <span className="absolute inset-x-2 top-1 text-xs leading-tight">
                  <span className={`block truncate font-medium ${STRONG}`}>{name}</span>
                  <span className="block truncate tabular-nums text-slate-700 dark:text-zinc-300">{fmtBytes(node.size)}</span>
                </span>
              )}
            </button>
            {inside.map((sub) => (
              <button
                key={sub.node.path || "rest"}
                type="button"
                tabIndex={-1}
                disabled={!sub.node.isDir || !sub.node.path}
                onPointerOver={(e) => {
                  e.stopPropagation();
                  onHover(sub.node);
                }}
                onClick={() => onOpen(sub.node)}
                title={`${sub.node.path ? sub.node.name : t("disk.map.rest")} · ${fmtBytes(sub.node.size)}`}
                className="absolute p-px enabled:cursor-pointer group"
                style={{ left: sub.x, top: sub.y, width: sub.w, height: sub.h }}
              >
                <span
                  className={`block w-full h-full rounded-[3px] overflow-hidden px-1.5 py-0.5 text-left text-[11px] truncate text-slate-800 dark:text-zinc-200 ${
                    sub.node.path
                      ? "bg-sky-300/70 dark:bg-sky-800/80 group-hover:bg-sky-400/70 dark:group-hover:bg-sky-700"
                      : "bg-sky-200/50 dark:bg-sky-900/40"
                  }`}
                >
                  {sub.w >= 56 && sub.h >= 18 && sub.node.name}
                </span>
              </button>
            ))}
          </div>
        );
      })}
    </div>
  );
};

const RingMap: React.FC<MapProps & { hover: MapNode | null }> = ({ root, hover, onHover, onOpen }) => {
  const { t } = useI18n();
  const parts = arcs(root, RINGS);
  const size = INNER + RINGS * RING + 2;
  return (
    <div className="flex flex-wrap items-center gap-6">
      <svg
        viewBox={`${-size} ${-size} ${size * 2} ${size * 2}`}
        role="img"
        aria-label={t("disk.map.rings")}
        className="w-full max-w-[27rem] shrink-0"
      >
        {parts.map(({ node, ring, from, to, branch }) => (
          <path
            key={`${ring}-${node.path || `rest-${from}`}`}
            d={arcPath(from, to, INNER + ring * RING, INNER + (ring + 1) * RING)}
            fill={node.path ? branchColor(branch) : "var(--viz-free)"}
            fillOpacity={hover && hover !== node ? 0.45 - ring * 0.07 : 1 - ring * 0.18}
            strokeWidth={1.5}
            className={`stroke-white dark:stroke-zinc-900 ${node.isDir && node.path ? "cursor-pointer" : ""}`}
            onPointerEnter={() => onHover(node)}
            onClick={() => onOpen(node)}
          />
        ))}
        <text textAnchor="middle" y="6" className="fill-slate-900 dark:fill-zinc-100 text-[17px] font-bold tabular-nums">
          {fmtBytes((hover ?? root).size)}
        </text>
      </svg>
      <ul className="flex-1 min-w-52 text-sm">
        {root.children.slice(0, 12).map((node, i) => (
          <li key={node.path || "rest"}>
            <button
              type="button"
              disabled={!node.isDir || !node.path}
              onPointerEnter={() => onHover(node)}
              onClick={() => onOpen(node)}
              className={`w-full px-2 py-1 rounded-md flex items-center gap-2 text-left enabled:cursor-pointer ${
                hover === node ? "bg-slate-100 dark:bg-zinc-800" : ""
              }`}
            >
              <span
                className="w-2.5 h-2.5 rounded-[3px] shrink-0"
                style={{ backgroundColor: node.path ? branchColor(i) : "var(--viz-free)" }}
              />
              <span className={`min-w-0 flex-1 truncate ${MUTED}`}>{node.path ? node.name : t("disk.map.rest")}</span>
              <span className={`tabular-nums font-semibold ${STRONG}`}>{fmtBytes(node.size)}</span>
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
};

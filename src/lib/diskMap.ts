import type { MapNode } from "../types/api";

export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}
export interface Tile extends Box {
  node: MapNode;
}

/** Xếp ô theo dung lượng sao cho ô gần vuông nhất (squarified treemap). `nodes` xếp lớn trước. */
export function tiles(nodes: MapNode[], box: Box): Tile[] {
  const out: Tile[] = [];
  let { x, y, w, h } = box;
  let left = nodes.reduce((sum, n) => sum + n.size, 0);
  let i = 0;
  while (i < nodes.length && left > 0 && w > 0 && h > 0) {
    const scale = (w * h) / left;
    const side = Math.min(w, h);
    const worst = (sum: number, big: number, small: number) => {
      const s2 = (sum * scale) ** 2;
      return Math.max((side ** 2 * big * scale) / s2, s2 / (side ** 2 * small * scale));
    };
    let sum = nodes[i].size;
    let end = i + 1;
    while (end < nodes.length && nodes[end].size > 0) {
      const next = sum + nodes[end].size;
      if (worst(next, nodes[i].size, nodes[end].size) > worst(sum, nodes[i].size, nodes[end - 1].size)) break;
      sum = next;
      end += 1;
    }
    const thick = (sum * scale) / side;
    let at = 0;
    for (const node of nodes.slice(i, end)) {
      const long = (node.size / sum) * side;
      out.push(w >= h ? { node, x, y: y + at, w: thick, h: long } : { node, x: x + at, y, w: long, h: thick });
      at += long;
    }
    if (w >= h) {
      x += thick;
      w -= thick;
    } else {
      y += thick;
      h -= thick;
    }
    left -= sum;
    i = end;
  }
  return out;
}

/** Một mục con chiếm gần hết (như `Users\\Admin`) thì thay nó bằng những thứ bên trong, để ô không trơ một khối. */
export function unwrap(nodes: MapNode[]): MapNode[] {
  let list = nodes;
  for (;;) {
    const [first, ...rest] = list;
    const total = list.reduce((sum, n) => sum + n.size, 0);
    if (!first || first.children.length === 0 || first.size < total * 0.85) return list;
    list = [...first.children, ...rest].sort((a, b) => b.size - a.size);
  }
}

export interface Arc {
  node: MapNode;
  /** 0 là vòng trong cùng */
  ring: number;
  /** Phần của vòng tròn, từ 0 tới 1 */
  from: number;
  to: number;
  /** Nhánh ở vòng trong cùng, để tô cùng màu */
  branch: number;
}

const MIN_ARC = 0.004;

export function arcs(root: MapNode, rings: number): Arc[] {
  const out: Arc[] = [];
  const walk = (parent: MapNode, ring: number, from: number, share: number, branch: number) => {
    if (ring >= rings || parent.size <= 0) return;
    let at = from;
    parent.children.forEach((node, i) => {
      const part = (node.size / parent.size) * share;
      if (part >= MIN_ARC) {
        const own = ring === 0 ? i : branch;
        out.push({ node, ring, from: at, to: at + part, branch: own });
        walk(node, ring + 1, at, part, own);
      }
      at += part;
    });
  };
  walk(root, 0, 0, 1, 0);
  return out;
}

/** Đường vẽ một miếng vành khăn, bắt đầu từ 12 giờ. */
export function arcPath(from: number, to: number, inner: number, outer: number): string {
  const end = Math.min(to, from + 0.99999);
  const at = (part: number, r: number) => {
    const angle = part * 2 * Math.PI - Math.PI / 2;
    return `${(Math.cos(angle) * r).toFixed(2)} ${(Math.sin(angle) * r).toFixed(2)}`;
  };
  const large = end - from > 0.5 ? 1 : 0;
  return `M${at(from, outer)}A${outer} ${outer} 0 ${large} 1 ${at(end, outer)}L${at(end, inner)}A${inner} ${inner} 0 ${large} 0 ${at(from, inner)}Z`;
}

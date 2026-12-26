import assert from "node:assert/strict";
import { test } from "node:test";
import { arcPath, arcs, tiles, unwrap } from "../src/lib/diskMap.ts";
import type { MapNode } from "../src/types/api.ts";

const node = (name: string, size: number, children: MapNode[] = []): MapNode => ({ name, path: name, size, isDir: true, children });

test("ô vuông phủ kín khung, đúng tỉ lệ, không chồng nhau", () => {
  const nodes = [600, 300, 150, 90, 60, 40, 5, 1].map((s, i) => node(`n${i}`, s));
  const total = nodes.reduce((a, n) => a + n.size, 0);
  const out = tiles(nodes, { x: 0, y: 0, w: 900, h: 400 });
  assert.equal(out.length, nodes.length);
  for (const tile of out) {
    assert.ok(Math.abs((tile.w * tile.h) / 360_000 - tile.node.size / total) < 1e-9, tile.node.name);
    assert.ok(tile.x >= -1e-6 && tile.y >= -1e-6 && tile.x + tile.w <= 900 + 1e-6 && tile.y + tile.h <= 400 + 1e-6);
  }
  for (const a of out)
    for (const b of out)
      if (a !== b)
        assert.ok(a.x + a.w <= b.x + 1e-6 || b.x + b.w <= a.x + 1e-6 || a.y + a.h <= b.y + 1e-6 || b.y + b.h <= a.y + 1e-6);
  assert.ok(out.slice(0, 5).every((r) => Math.max(r.w / r.h, r.h / r.w) < 4), "ô lớn không bị dẹt");
  assert.deepEqual(tiles([], { x: 0, y: 0, w: 1, h: 1 }), []);
  assert.deepEqual(tiles([node("rỗng", 0)], { x: 0, y: 0, w: 1, h: 1 }), []);
});

test("vòng ngoài nằm gọn trong nhánh của nó, miếng quá nhỏ thì bỏ", () => {
  const root = node("gốc", 1000, [node("a", 600, [node("a1", 300)]), node("b", 399), node("c", 1)]);
  const out = arcs(root, 3);
  assert.deepEqual(out.map((a) => [a.node.name, a.ring, a.branch]), [["a", 0, 0], ["a1", 1, 0], ["b", 0, 1]]);
  assert.ok(out[1].from >= out[0].from && out[1].to <= out[0].to);
  assert.match(arcPath(0, 1, 10, 20), /^M0\.00 -20\.00A20 20 0 1 1 /);
});

test("thư mục chỉ có một con chiếm gần hết thì cho thấy bên trong con đó", () => {
  const admin = node("Admin", 950, [node("AppData", 700, [node("Local", 400), node("Roaming", 300)]), node("Desktop", 250)]);
  assert.deepEqual(unwrap([admin, node("Public", 50)]).map((n) => n.name), ["AppData", "Desktop", "Public"]);
  const even = [node("a", 60, [node("a1", 60)]), node("b", 40)];
  assert.equal(unwrap(even), even);
  assert.deepEqual(unwrap([]), []);
});

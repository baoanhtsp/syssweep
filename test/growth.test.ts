import assert from "node:assert/strict";
import { test } from "node:test";
import { defaultPick, filterGrowth, remembersScans, sameRoot } from "../src/lib/growth.ts";
import type { GrowthNode, SnapshotInfo } from "../src/types/api.ts";

const node = (path: string, before: number, after: number, children: GrowthNode[] = []): GrowthNode => ({
  name: path, path, isDir: true, before, after, children,
  status: before === 0 ? "new" : after === 0 ? "gone" : "changed",
});
const shot = (id: string, takenAt: string): SnapshotInfo => ({
  id, takenAt, root: "C:\\", totalBytes: 1, totalFiles: 1, admin: false, unreadableDirs: 0,
});

test("lọc thay đổi vẫn giữ thư mục cha của mục khớp", () => {
  const tree = [node("cha", 100, 90, [node("tang", 10, 40), node("giam", 90, 50)]), node("moi", 0, 5), node("mat", 5, 0)];
  const names = (nodes: GrowthNode[]): unknown[] => nodes.map((n) => [n.name, names(n.children)]);
  assert.deepEqual(names(filterGrowth(tree, "grew")), [["cha", [["tang", []]]], ["moi", []]]);
  assert.deepEqual(names(filterGrowth(tree, "gone")), [["mat", []]]);
  assert.equal(filterGrowth(tree, "all"), tree);
});

test("mặc định so với lần quét của hôm trước, không phải lần vừa bấm lại", () => {
  const today = shot("c", "2026-12-26T10:00:00+07:00");
  const minutesAgo = shot("b", "2026-12-26T09:50:00+07:00");
  const yesterday = shot("a", "2026-12-25T10:00:00+07:00");
  assert.deepEqual(defaultPick([today, minutesAgo, yesterday]), { before: "a", after: "c" });
  assert.deepEqual(defaultPick([today, minutesAgo]), { before: "b", after: "c" });
  assert.equal(defaultPick([today]), null);
});

test("cùng một ổ dù viết khác nhau; chưa chọn gì thì tự lưu lần quét", () => {
  assert.ok(sameRoot("C:\\", "c:"));
  assert.ok(!sameRoot("C:\\A", "C:\\AB"));
  assert.ok(remembersScans({ getItem: () => null }));
  assert.ok(!remembersScans({ getItem: () => "0" }));
});

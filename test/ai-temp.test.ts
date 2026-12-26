import assert from "node:assert/strict";
import { test } from "node:test";
import { groupByProject } from "../src/lib/aiTemp.ts";
import { toggleAll } from "../src/lib/selection.ts";

const item = (path: string, project: string | null, sizeBytes: number) => ({
  path, project, sizeBytes, name: path, fileCount: 1, lastUsed: "", lockedReason: null, note: null,
});

test("gom tệp tạm AI theo dự án, nhóm nặng nhất trước", () => {
  const groups = groupByProject([item("a", "x", 1), item("b", null, 5), item("c", "x", 2)]);
  assert.deepEqual(groups.map((g) => [g.project, g.bytes, g.items.length]), [[null, 5, 1], ["x", 3, 2]]);
});

test("chọn cả nhóm rồi bấm lại thì bỏ chọn, không đụng nhóm khác", () => {
  const some = toggleAll(new Set(["a", "khac"]), ["a", "c"]);
  assert.deepEqual([...some].sort(), ["a", "c", "khac"]);
  assert.deepEqual([...toggleAll(some, ["a", "c"])], ["khac"]);
});

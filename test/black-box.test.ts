import assert from "node:assert/strict";
import { test } from "node:test";
import { visibleEntries } from "../src/lib/blackBox.ts";
import type { BlackBoxEntry } from "../src/types/api.ts";

const entry = (id: string, inRepo: boolean, restorable: boolean): BlackBoxEntry => ({
  id, inRepo, restorable, tool: "Claude", time: "", project: "", path: id, action: "edited", changes: 1, exists: true, note: null,
});

test("hộp đen mặc định ẩn tệp trong kho git khác, lọc được mục lấy lại được", () => {
  const all = [entry("a", false, false), entry("b", false, true), entry("c", true, true)];
  const ids = (onlyRestorable: boolean, withRepos: boolean) =>
    visibleEntries(all, { onlyRestorable, withRepos }).map((e) => e.id).join("");
  assert.equal(ids(false, false), "ab");
  assert.equal(ids(true, false), "b");
  assert.equal(ids(false, true), "abc");
});

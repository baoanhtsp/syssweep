import assert from "node:assert/strict";
import { test } from "node:test";
import { cleanOutcome, cleanSummary } from "../src/lib/cleanResult.ts";

const t = (k: string) => k;
const n = (v: number) => String(v);
const res = (over: object) => ({
  freedBytes: 0, trashedBytes: 0, deletedFiles: 0, deletedDirs: 0, skippedCount: 0, durationMs: 0,
  details: [], ...over,
});

test("chuyển vào Thùng rác không được ghi là đã giải phóng", () => {
  assert.equal(cleanSummary(res({ trashedBytes: 5, deletedFiles: 2 }), t, n, n), "clean.trashed: 5 (2 common.files)");
  assert.equal(cleanSummary(res({ freedBytes: 7, deletedFiles: 1 }), t, n, n), "clean.freed: 7 (1 common.files)");
  assert.equal(
    cleanSummary(res({ freedBytes: 7, trashedBytes: 5, deletedFiles: 3 }), t, n, n),
    "clean.freed: 7, clean.trashed: 5 (3 common.files)"
  );
});

test("xóa sót hoặc không xóa được gì thì không báo thành công", () => {
  assert.equal(cleanOutcome(res({ deletedFiles: 1 })).kind, "success");
  assert.equal(cleanOutcome(res({})).kind, "success");
  assert.equal(cleanOutcome(res({ deletedFiles: 1, skippedCount: 1 })).kind, "warning");
  assert.equal(cleanOutcome(res({ skippedCount: 1 })).kind, "error");
});

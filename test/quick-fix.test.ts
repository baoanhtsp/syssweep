import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { quickFixes, quickFixOf } from "../src/lib/quickFix.ts";

test("chỉ gom cảnh báo có cách xử lý ngay, mỗi việc một lần", () => {
  const ids = ["welcome-slow", "temp-heavy", "temp-orphaned-sids", "boot-errors-some"].map((id) => ({ id }));
  assert.deepEqual(quickFixes(ids), ["temp", "sids"]);
  assert.deepEqual(quickFixes([{ id: "antivirus-off" }]), []);
  assert.equal(quickFixOf("constructor"), undefined);
});

test("mã cảnh báo khớp với phần Rust", () => {
  const rust = readFileSync("src-tauri/src/overview/mod.rs", "utf8");
  for (const id of ["temp-heavy", "temp-moderate", "temp-orphaned-sids"]) {
    assert.ok(rust.includes(`id: "${id}"`), id);
    assert.ok(quickFixOf(id), id);
  }
});

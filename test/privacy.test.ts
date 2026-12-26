import assert from "node:assert/strict";
import { test } from "node:test";
import { canClear, lossLines } from "../src/lib/privacy.ts";
import type { PrivacyTrace } from "../src/types/api.ts";

const trace = (over: Partial<PrivacyTrace>): PrivacyTrace => ({
  id: "a",
  group: "windows",
  name: "Hộp Run",
  profile: null,
  note: "",
  loses: "Mất lệnh.",
  count: 2,
  openApp: null,
  iconSource: null,
  ...over,
});

test("chỉ chọn được mục có gì để xóa và trình duyệt đã đóng", () => {
  assert.ok(canClear(trace({})));
  assert.ok(canClear(trace({ count: null })), "không đếm được thì vẫn cho xóa");
  assert.ok(!canClear(trace({ count: 0 })));
  assert.ok(!canClear(trace({ openApp: "Google Chrome" })));
});

test("hộp xác nhận nói đủ điều mất của từng mục", () => {
  const chrome = { name: "Google Chrome", loses: "Mất lịch sử." };
  assert.deepEqual(lossLines([trace({}), trace({ ...chrome, profile: "Nhà" }), trace({ ...chrome, profile: "Cơ quan" })]), [
    "Hộp Run: Mất lệnh.",
    "Google Chrome (Nhà), Google Chrome (Cơ quan): Mất lịch sử.",
  ]);
});

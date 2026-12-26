import assert from "node:assert/strict";
import { test } from "node:test";
import { shouldAutoLoad } from "../src/lib/autoLoad.ts";
import { checkTone, shieldTone } from "../src/lib/protection.ts";
import { serviceChangeWarnings } from "../src/lib/serviceChange.ts";

test("tải lỗi thì không tự tải lại", () => {
  const first = { data: null, loading: false, error: null };
  assert.equal(shouldAutoLoad(first), true);
  assert.equal(shouldAutoLoad({ ...first, error: "hỏng" }), false);
  assert.equal(shouldAutoLoad({ ...first, loading: true }), false);
  assert.equal(shouldAutoLoad({ ...first, data: [] }), false);
});

test("không kiểm được không phải là bật cũng không phải là tắt", () => {
  assert.equal(checkTone("on"), "good");
  assert.equal(checkTone("off"), "bad");
  assert.equal(checkTone("unknown"), "neutral");
  assert.equal(shieldTone(false, []), "bad");
  assert.equal(shieldTone(false, ["Kaspersky"]), "neutral");
});

test("tắt dịch vụ nêu đủ hậu quả, không che lời nhắc quyền Admin", () => {
  const change = { mode: "Disabled", isRunning: true, dependentCount: 2, isAdmin: false } as const;
  assert.deepEqual(serviceChangeWarnings(change), ["admin", "disable", "stopNow", "dependents"]);
  assert.deepEqual(serviceChangeWarnings({ ...change, isRunning: false }), ["admin", "disable"]);
  assert.deepEqual(serviceChangeWarnings({ ...change, mode: "Manual", isAdmin: true }), []);
});

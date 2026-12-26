import assert from "node:assert/strict";
import { test } from "node:test";
import { matches, pendingSteps, suggestedLeft } from "../src/lib/tweaks.ts";
import type { TweakItem } from "../src/types/api.ts";

const item = (id: string, over: Partial<TweakItem> = {}): TweakItem => ({
  id,
  group: "ads",
  name: "Tắt mã quảng cáo",
  note: "Đỡ phiền",
  on: false,
  suggested: true,
  requiresAdmin: false,
  takes: "now",
  ...over,
});

test("tìm được khi gõ không dấu", () => {
  assert.ok(matches(item("a"), " quang CAO"));
  assert.ok(matches(item("a"), "đỡ"));
  assert.ok(matches(item("a"), "do phien"));
  assert.ok(!matches(item("a"), "chuột"));
});

test("bật nhanh chỉ gồm mục nên bật, đang tắt và không cần Admin", () => {
  const items = [item("a"), item("b", { on: true }), item("c", { suggested: false }), item("d", { requiresAdmin: true })];
  assert.deepEqual(suggestedLeft(items).map((i) => i.id), ["a"]);
});

test("việc còn phải làm được gom lại, không lặp", () => {
  const items = [item("a", { takes: "restart" }), item("b", { takes: "explorer" }), item("c")];
  const change = (id: string) => ({ id, on: true });
  assert.deepEqual(pendingSteps(items, [change("c")], []), []);
  assert.deepEqual(pendingSteps(items, [change("a"), change("b")], ["explorer"]), ["explorer", "restart"]);
});

import assert from "node:assert/strict";
import { test } from "node:test";
import { defaultSelection, groupIds } from "../src/lib/cleanSelection.ts";
import { needsElevation } from "../src/lib/elevation.ts";
import { groupRules } from "../src/lib/exclusionGroups.ts";
import { healthScore, moveAlert, sortAlerts } from "../src/lib/healthAlerts.ts";
import { PageCache } from "../src/lib/pageCache.ts";
import { addToast, toastLifetimeMs } from "../src/lib/toastQueue.ts";
import type { OverviewAlert, SystemOverview, ToastKind, ToastMessage } from "../src/types/api.ts";

const toast = (id: string, kind: ToastKind): ToastMessage => ({ id, kind, title: id });
const ids = (list: { id: string }[]) => list.map((x) => x.id).join(",");

test("đầy thông báo thì bỏ cái cũ nhất không phải lỗi", () => {
  let queue: ToastMessage[] = [];
  for (const t of [toast("e1", "error"), toast("s1", "success"), toast("e2", "error"), toast("s2", "info"), toast("e3", "error")]) {
    queue = addToast(queue, t);
  }
  queue = addToast(queue, toast("s3", "success"));
  assert.equal(ids(queue), "e1,e2,s2,e3,s3");
  queue = addToast(queue, toast("e4", "error"));
  queue = addToast(queue, toast("e5", "error"));
  assert.equal(ids(queue), "e1,e2,e3,e4,e5");
  assert.equal(ids(addToast(queue, toast("e6", "error"))), "e1,e2,e3,e4,e5,e6");
});

test("lỗi giữ tới khi đóng, lỗi lặp lại chỉ hiện một lần", () => {
  assert.equal(toastLifetimeMs(toast("e", "error")), null);
  assert.equal(toastLifetimeMs(toast("s", "success")), 4800);
  const again = { ...toast("b", "error"), title: "a" };
  assert.equal(ids(addToast([toast("a", "error"), toast("s", "info")], again)), "s,b");
});

const alert = (id: string, severity: OverviewAlert["severity"], points: number): OverviewAlert => ({
  id, severity, points, title: id, detail: "", targetPage: "clean", targetTab: null, canIgnore: true,
});
const overview = {
  healthScore: 62,
  alerts: [alert("a", "danger", 30), alert("b", "warn", 8), alert("c", "info", 0)],
  ignoredAlerts: [],
} as unknown as SystemOverview;

test("bỏ qua cảnh báo thì hoàn điểm, hiện lại thì trừ lại đúng chỗ cũ", () => {
  const hidden = moveAlert(overview, "b", true);
  assert.equal(hidden.healthScore, 70);
  assert.equal(ids(hidden.alerts), "a,c");
  assert.equal(ids(hidden.ignoredAlerts), "b");
  const back = moveAlert(hidden, "b", false);
  assert.equal(back.healthScore, 62);
  assert.equal(ids(sortAlerts(back.alerts)), "a,b,c");
  assert.equal(ids(back.ignoredAlerts), "");
  assert.equal(moveAlert(overview, "khong-co", true), overview);
  assert.equal(healthScore([{ points: 80 }, { points: 70 }]), 0);
});

test("chỉ tích sẵn mục được khuyên, không bao giờ tích Thùng rác", () => {
  const item = (id: string, recommended: boolean, sizeBytes = 1) => ({ id, recommended, sizeBytes });
  const cat = { id: "system", items: [item("temp", true), item("rong", true, 0), item("npm", false), item("recycle_bin", true)] };
  assert.deepEqual([...defaultSelection({ categories: [cat] } as never)], ["temp"]);
  assert.deepEqual(groupIds(cat as never), ["temp", "rong", "npm"]);
});

test("quy tắc khóa sẵn không rơi vào nhóm gỡ được", () => {
  const rule = (id: string, kind?: string) => ({ id, kind });
  const groups = groupRules({
    userRules: [rule("u")],
    builtinRules: [rule("p", "project"), rule("a", "ai"), rule("s", "system"), rule("cu"), rule("sai", "user")],
  } as never);
  assert.equal(ids(groups.user), "u");
  assert.equal(ids(groups.project), "p");
  assert.equal(ids(groups.ai), "a");
  assert.equal(ids(groups.system), "s,cu,sai");
});

const later = <T>() => {
  let done!: (value: T) => void;
  const promise = new Promise<T>((resolve) => (done = resolve));
  return { promise, done };
};

test("làm mới vẫn giữ dữ liệu cũ, thay đổi máy thì phải đọc lại", async () => {
  const cache = new PageCache(String);
  assert.equal(cache.needsLoad("k"), true);
  await cache.load("k", async () => 1);
  assert.equal(cache.needsLoad("k"), false);
  assert.equal(cache.needsLoad("k", Date.now() + 6 * 60_000), true);

  const next = later<number>();
  const running = cache.load("k", () => next.promise);
  assert.deepEqual([cache.get("k").data, cache.get("k").loading], [1, true]);
  // Máy đổi khi đang đọc: kết quả đọc dở không còn đúng
  cache.markAllStale();
  next.done(2);
  await running;
  assert.equal(cache.get("k").data, 1);
  assert.equal(cache.needsLoad("k"), true);
});

test("đọc lỗi thì giữ dữ liệu cũ và không tự đọc lại mãi", async () => {
  const cache = new PageCache(String);
  await cache.load("k", async () => 1);
  await cache.load("k", () => Promise.reject("hỏng"));
  assert.deepEqual([cache.get("k").data, cache.get("k").error], [1, "hỏng"]);
  assert.equal(cache.needsLoad("k", Date.now() + 1e9), false);
  cache.clearError("k");
  assert.equal(cache.needsLoad("k"), true);
  cache.set<number>("k", (n) => n + 1);
  assert.equal(cache.get("k").data, 2);
});

test("việc dài đang chạy không bị quên khi dữ liệu khác đổi", async () => {
  const cache = new PageCache(String);
  const next = later<number>();
  const running = cache.load("work.nen", () => next.promise);
  cache.markAllStale();
  assert.equal(cache.get("work.nen").loading, true);
  next.done(3);
  await running;
  assert.equal(cache.get("work.nen").data, 3);
});

test("nút nâng quyền theo dấu của phần Rust, không theo câu chữ", () => {
  for (const lang of ["Thiếu quyền để làm việc này.", "This needs Administrator rights."]) {
    assert.equal(needsElevation(`${lang}\u2060`), true);
  }
  assert.equal(needsElevation("Không ghi được a.json: Access is denied. (os error 5)"), true);
  // Đang có quyền Admin hoặc là mục được bảo vệ: nâng quyền không giúp được
  assert.equal(needsElevation("Mở SysSweep như bình thường (không dùng quyền Admin) để dọn mục này"), false);
  assert.equal(needsElevation("Từ chối xóa tệp thuộc Vùng Bảo Vệ: D:\\a"), false);
});

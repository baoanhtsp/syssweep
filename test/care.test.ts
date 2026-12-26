import assert from "node:assert/strict";
import { test } from "node:test";
import { carePlan, careSteps, runCare, type CareActions } from "../src/lib/care.ts";
import type { CleanResult, OverviewAlert, QuickCleanReport, StartupItem } from "../src/types/api.ts";

const cleanItem = (id: string, change: object = {}) => ({
  id, categoryId: "system", name: id, description: "", paths: [], sizeBytes: 10, fileCount: 1, dirCount: 0,
  recommended: true, requiresAdmin: false, warningNote: null, ...change,
});
const report = (items: object[]) => ({ categories: [{ id: "system", name: "", items }] }) as unknown as QuickCleanReport;
const alert = (id: string, targetPage: string) => ({ id, targetPage }) as unknown as OverviewAlert;
const startup = (id: string, change: object = {}) =>
  ({ id, name: id, enabled: true, canToggle: true, category: "app", workRelated: false, requiresAdmin: false, ...change }) as unknown as StartupItem;

test("chỉ đề nghị thứ an toàn: không Thùng rác, không đồ của Windows hay của dự án", () => {
  const plan = carePlan({
    clean: report([
      cleanItem("user_temp"), cleanItem("recycle_bin"), cleanItem("pip_cache", { recommended: false }),
      cleanItem("chrome_cache", { sizeBytes: 0 }), cleanItem("windows_temp", { requiresAdmin: true }),
    ]),
    alerts: [alert("temp-heavy", "clean"), alert("temp-orphaned-sids", "optimize"), alert("power-high-idle", "optimize"), alert("firewall-off", "security")],
    startup: [
      startup("Zalo"), startup("Node", { workRelated: true }), startup("Realtek", { category: "hardware" }),
      startup("Tắt rồi", { enabled: false }), startup("Máy", { requiresAdmin: true }), startup("Store", { canToggle: false }),
    ],
    isAdmin: false,
  });
  assert.deepEqual(plan.clean.map((i) => i.id), ["user_temp"]);
  assert.equal(plan.sids, true);
  assert.deepEqual(plan.slow.map((a) => a.id), ["power-high-idle"]);
  assert.deepEqual(plan.security.map((a) => a.id), ["firewall-off"]);
  assert.deepEqual(plan.startup.map((s) => s.id), ["Zalo"]);
  assert.deepEqual(carePlan({ clean: null, alerts: [], startup: null, isAdmin: true }), {
    clean: [], sids: false, slow: [], security: [], startup: [],
  });
});

test("làm đúng thứ đã chọn, việc lỗi không chặn việc sau", async () => {
  const calls: unknown[] = [];
  const actions: CareActions = {
    clean: async (...args) => { calls.push(args); return { freedBytes: 5 } as CleanResult; },
    sids: async () => { calls.push("sids"); throw new Error("bị chặn"); },
    startup: async (id, enabled) => { calls.push([id, enabled]); return startup(id); },
  };
  const choice = { cleanIds: ["user_temp"], sids: true, startup: [startup("Zalo")] };
  const seen: number[] = [];
  const outcomes = await runCare(choice, actions, (n) => seen.push(n));
  assert.deepEqual(calls, [[["user_temp"], true, 24], "sids", ["Zalo", false]]);
  assert.deepEqual(seen, [1, 2, 3]);
  assert.equal(careSteps(choice), 3);
  assert.deepEqual(outcomes.map((o) => [o.step, "error" in o]), [["clean", false], ["sids", true], ["startup", false]]);

  calls.length = 0;
  assert.deepEqual(await runCare({ cleanIds: [], sids: false, startup: [] }, actions), []);
  assert.deepEqual(calls, []);
});

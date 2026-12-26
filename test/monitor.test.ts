import assert from "node:assert/strict";
import { test } from "node:test";
import { linePaths } from "../src/lib/liveLoad.ts";
import { keepRecent, MONITOR_STEP_MS, MONITOR_WINDOW_MS, rateTop, topApps, type MonitorSample } from "../src/lib/monitor.ts";

test("chỉ giữ 60 giây gần nhất và để hở quãng không đo", () => {
  const at = (ms: number) => ({ at: ms }) as MonitorSample;
  const kept = keepRecent([at(0), at(30_000)], at(61_000));
  assert.deepEqual(kept.map((s) => s.at), [30_000, 61_000]);
  const points = [0, 1000, 2000, 20_000, 21_000].map((ms) => ({ at: ms, percent: 50 }));
  const { line } = linePaths(points, 60_000, MONITOR_WINDOW_MS, MONITOR_STEP_MS);
  assert.equal(line.match(/M/g)?.length, 2);
  assert.ok(line.startsWith("M0.00,50.00"));
});

test("đỉnh biểu đồ tốc độ là số tròn và không nhỏ hơn 64 KB", () => {
  assert.equal(rateTop([0, 10]), 65_536);
  assert.equal(rateTop([1_500_000]), 2_097_152);
  assert.equal(rateTop([]), 65_536);
});

test("xếp phần mềm theo cột đang chọn, bằng nhau thì theo RAM", () => {
  const app = (name: string, cpuPercent: number, ramMb: number, ioBytes: number) => ({ name, count: 1, cpuPercent, ramMb, ioBytes });
  const apps = [app("a", 0, 10, 5), app("b", 0, 20, 0), app("c", 3, 5, 1)];
  assert.deepEqual(topApps(apps, "cpu").map((x) => x.name), ["c", "b", "a"]);
  assert.deepEqual(topApps(apps, "io").map((x) => x.name), ["a", "c", "b"]);
});

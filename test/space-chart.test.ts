import assert from "node:assert/strict";
import { test } from "node:test";
import { chartPoints, freeChange } from "../src/lib/spaceChart.ts";

const GB = 1024 ** 3;
const history = (...points: [string, number][]) => ({
  drive: "C:",
  totalBytes: 500 * GB,
  fullInDays: null,
  points: points.map(([day, gb]) => ({ day, freeBytes: gb * GB })),
});

test("điểm đặt đúng ngày, ngày không mở máy để trống", () => {
  const points = chartPoints(history(["2026-12-01", 100], ["2026-12-02", 60], ["2026-12-11", 50]));
  assert.deepEqual(points.map((p) => p.x), [0, 0.1, 1]);
  assert.deepEqual([points[0].y, points[2].y], [0, 1]);
});

test("dao động nhỏ không bị phóng thành tụt mạnh", () => {
  const [a, b] = chartPoints(history(["2026-12-01", 100], ["2026-12-02", 99]));
  assert.ok(Math.abs(a.y - b.y) < 0.05);
  assert.equal(chartPoints(history(["2026-12-01", 100]))[0].y, 0.5);
});

test("so với một tuần trước", () => {
  assert.equal(freeChange(history(["2026-12-01", 100], ["2026-12-04", 90], ["2026-12-11", 50]), 7), -40 * GB);
  assert.equal(freeChange(history(["2026-12-10", 100], ["2026-12-11", 50]), 7), null);
});

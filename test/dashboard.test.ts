import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { aiToolIcon, cleanItemIcon, firstLetter, IconStore, tileIndex } from "../src/lib/appIcons.ts";
import { savedBreakdown, saveBreakdown, slices } from "../src/lib/driveBreakdown.ts";
import { freedByMonth } from "../src/lib/freedByMonth.ts";
import { addSample, linePaths, LIVE_WINDOW_MS } from "../src/lib/liveLoad.ts";

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

test("hình được hỏi theo đợt, mỗi nguồn một lần, lỗi thì coi như không có hình", async () => {
  const asked: string[][] = [];
  const store = new IconStore(async (sources) => {
    asked.push(sources);
    if (sources.includes("hỏng")) throw new Error();
    return { a: "data:a" };
  }, 2);
  for (const s of ["a", "b", "a", "", "hỏng"]) store.request(s);
  await wait(60);
  store.request("a");
  store.request("b");
  await wait(40);
  assert.deepEqual(asked, [["a", "b"], ["hỏng"]]);
  assert.deepEqual([store.get("a"), store.get("b"), store.get("hỏng"), store.get("chưa hỏi")], ["data:a", null, null, undefined]);
});

test("ô chữ cái: đúng chữ đầu, màu cố định theo tên", () => {
  assert.deepEqual(["ứng dụng", "  7-Zip", "(x)", "…"].map(firstLetter), ["Ứ", "7", "X", "?"]);
  assert.equal(tileIndex("Zalo", 8), tileIndex("zalo", 8));
});

test("mã mục dọn rác có hình khớp với phần Rust", () => {
  const rust = readFileSync("src-tauri/src/cleaner/mod.rs", "utf8");
  for (const id of ["chrome_cache", "edge_cache", "coccoc_cache", "brave_cache", "firefox_cache", "vscode_cache"]) {
    assert.ok(rust.includes(`id: "${id}"`), id);
    assert.match(cleanItemIcon(id), /^app:\w+\.exe$/);
  }
  assert.equal(cleanItemIcon("constructor"), "");
  assert.match(aiToolIcon("Antigravity IDE · nhật ký"), /Antigravity IDE\.exe$/);
  assert.match(aiToolIcon("Antigravity · nhật ký"), /antigravity\\Antigravity\.exe$/);
  assert.equal(aiToolIcon("Claudette"), "");
});

test("vòng tròn ổ đĩa kín đúng một vòng; bản lưu hỏng thì bỏ", () => {
  const b = {
    letter: "C:", totalBytes: 100, freeBytes: 40, windowsBytes: 10, appsBytes: 20, mediaBytes: 5,
    tempBytes: 5, otherBytes: 20, measuredAt: "",
  };
  const parts = slices(b, { totalBytes: 0, freeBytes: 0 });
  assert.equal(parts.at(-1)!.to, 1);
  assert.equal(parts.at(-1)!.id, "free");
  assert.deepEqual(slices(null, { totalBytes: 100, freeBytes: 25 }).map((p) => [p.id, p.to]), [["used", 0.75], ["free", 1]]);

  const box = new Map<string, string>();
  const storage = { getItem: (k: string) => box.get(k) ?? null, setItem: (k: string, v: string) => void box.set(k, v) };
  assert.equal(savedBreakdown(storage), null);
  saveBreakdown(storage, b);
  assert.deepEqual(savedBreakdown(storage), b);
  for (const bad of ["{", "3", JSON.stringify({ ...b, tempBytes: "5" })]) {
    box.set([...box.keys()][0], bad);
    assert.equal(savedBreakdown(storage), null, bad);
  }
});

test("dung lượng đã dọn gom theo tháng, qua năm vẫn đúng", () => {
  const months = freedByMonth(
    [
      { timestamp: "2027-01-03T08:00:00+07:00", freedBytes: 5 },
      { timestamp: "2026-12-26T08:00:00+07:00", freedBytes: 2 },
      { timestamp: "2026-12-01T08:00:00+07:00", freedBytes: 1 },
      { timestamp: "2025-01-15T08:00:00+07:00", freedBytes: 9 },
    ],
    new Date(2027, 0, 31),
    3
  );
  assert.deepEqual(months.map((m) => [m.month.getMonth() + 1, m.bytes]), [[11, 0], [12, 3], [1, 5]]);
});

test("biểu đồ trực tiếp: bỏ điểm quá cũ, quãng không đo thì để hở", () => {
  const sample = (at: number) => ({ at, cpuPercent: 0, ramTotalGb: 1, ramUsedGb: 0 });
  const list = addSample([sample(0), sample(5000)], sample(LIVE_WINDOW_MS + 1));
  assert.deepEqual(list.map((s) => s.at), [5000, LIVE_WINDOW_MS + 1]);

  const now = LIVE_WINDOW_MS;
  const { line } = linePaths([0, 1500, 60_000, 61_500].map((at) => ({ at, percent: 150 })), now);
  assert.equal(line.match(/M/g)?.length, 2);
  assert.ok(line.startsWith("M0.00,0.00"));
  assert.equal(linePaths([{ at: 0, percent: 5 }], now).line, "");
});

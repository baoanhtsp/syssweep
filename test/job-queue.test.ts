import assert from "node:assert/strict";
import { test } from "node:test";
import { groupUpdates } from "../src/lib/appUpdates.ts";
import { JobQueue, type JobResult } from "../src/lib/jobQueue.ts";
import type { AppUpdate } from "../src/types/api.ts";

const queue = () => new JobQueue((err) => String(err));
const good: JobResult = { ok: true, message: "xong" };

test("chạy lần lượt từng việc, việc lỗi không chặn việc sau", async () => {
  const q = queue();
  const seen: string[] = [];
  let atOnce = 0;
  const summary = await q.start(["a", "b", "c"], async (id) => {
    atOnce += 1;
    assert.equal(atOnce, 1);
    seen.push(`${id}:${q.get().finished}/${q.get().total}:${q.get().waiting.join("")}`);
    await Promise.resolve();
    atOnce -= 1;
    if (id === "b") throw "hỏng";
    return good;
  });
  assert.deepEqual(seen, ["a:0/3:bc", "b:1/3:c", "c:2/3:"]);
  assert.deepEqual(summary, { ok: 2, failed: 1, left: 0 });
  assert.deepEqual(q.get().results.b, { ok: false, message: "hỏng" });
  assert.equal(q.get().running, null);
});

test("dừng sau việc đang chạy, phần còn lại không chạy", async () => {
  const q = queue();
  q.stopAfterCurrent();
  const summary = await q.start(["a", "b", "c"], async () => {
    q.stopAfterCurrent();
    return good;
  });
  assert.deepEqual(summary, { ok: 1, failed: 0, left: 2 });
  assert.deepEqual(Object.keys(q.get().results), ["a"]);
  assert.equal(q.get().stopping, false);
});

test("đang chạy thì không nhận lượt mới và không xóa kết quả", async () => {
  const q = queue();
  let finish = () => {};
  const first = q.start(["a"], () => new Promise((r) => (finish = () => r(good))));
  assert.equal(await q.start(["b"], async () => good), null);
  finish();
  await first;
  q.clear();
  assert.deepEqual(q.get().results, {});
  assert.equal(await q.start([], async () => good), null);
});

test("công cụ dự án và phần mềm tự cập nhật không nằm trong nhóm phần mềm thường", () => {
  const app = (id: string, workRelated: boolean, heldBack: boolean): AppUpdate => ({
    id, name: id, installedVersion: "1", availableVersion: "2", workRelated, heldBack, iconSource: "",
  });
  const groups = groupUpdates([app("a", false, false), app("b", true, false), app("c", false, true), app("d", true, true)]);
  assert.deepEqual(groups.normal.map((u) => u.id), ["a"]);
  assert.deepEqual(groups.work.map((u) => u.id), ["b", "d"]);
  assert.deepEqual(groups.held.map((u) => u.id), ["c"]);
});

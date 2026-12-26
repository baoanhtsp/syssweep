import assert from "node:assert/strict";
import { test } from "node:test";
import { reclaim, type ReclaimInput } from "../src/lib/reclaim.ts";

const nothing: ReclaimInput = { clean: null, aiStore: null, aiTemp: null, aiModels: null, leftovers: null };
const input = {
  clean: {
    categories: [
      {
        id: "system",
        items: [
          { id: "temp", recommended: true, sizeBytes: 100 },
          { id: "npm", recommended: false, sizeBytes: 5000 },
          { id: "recycle_bin", recommended: true, sizeBytes: 7000 },
        ],
      },
    ],
  },
  aiStore: {
    conversations: [{ compressibleBytes: 900 }, { compressibleBytes: 50 }],
    items: [
      { sizeBytes: 20, lockedReason: null },
      { sizeBytes: 8000, lockedReason: "dự án đang dùng" },
    ],
  },
  aiTemp: { deletableBytes: 3000, totalBytes: 9999 },
  aiModels: { models: [{ sizeBytes: 40, lockedReason: null }, { sizeBytes: 6000, lockedReason: "khóa" }] },
  leftovers: { totalBytes: 60 },
} as unknown as ReclaimInput;

test("số dọn được chỉ cộng mục tích sẵn và bộ nhớ đệm AI không bị khóa", () => {
  const r = reclaim(input);
  assert.equal(r.safeBytes, 120);
  assert.deepEqual(r.bytes, { clean: 100, aiCache: 20, aiTemp: 3000, compress: 950, leftovers: 60, models: 40 });
});

test("phần chưa quét thì để trống chứ không ghi 0", () => {
  assert.deepEqual(Object.values(reclaim(nothing).bytes), [null, null, null, null, null, null]);
  assert.equal(reclaim({ ...nothing, aiTemp: input.aiTemp }).bytes.clean, null);
});

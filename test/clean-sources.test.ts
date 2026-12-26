import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { CLEAN_SOURCES, knownSource } from "../src/lib/cleanSources.ts";

test("mọi nguồn trong nhật ký dọn đều có nhãn, nguồn lạ không làm hỏng trang", () => {
  const rust = readdirSync("src-tauri/src", { recursive: true, encoding: "utf8" })
    .filter((f) => f.endsWith(".rs"))
    .map((f) => readFileSync(join("src-tauri/src", f), "utf8"))
    .join("\n");
  // Nguồn viết thẳng trong lời gọi, hoặc truyền qua delete_checked
  const used = [...rust.matchAll(/(?:record_clean_history|delete_checked)\([^;]*?"([a-z]+_?[a-z]*)"/g)].map((m) => m[1]);
  assert.ok(used.length >= 6, used.join());
  for (const source of used) assert.ok(Object.hasOwn(CLEAN_SOURCES, source), source);
  const i18n = readFileSync("src/i18n/index.tsx", "utf8");
  for (const source of Object.keys(CLEAN_SOURCES)) {
    assert.equal(i18n.split(`"excl.src.${source}"`).length, 3, source);
  }
  assert.equal(knownSource("tuong_lai"), null);
  assert.equal(knownSource("quick_clean"), "quick_clean");
});

import assert from "node:assert/strict";
import { test } from "node:test";
import { rollbackState, rollbackTarget } from "../src/lib/rollbackLabel.ts";

test("lịch sử hoàn tác không hiện chữ máy", () => {
  const t = (key: string) => `<${key}>`;
  assert.equal(rollbackState("existed", t), "<rollback.state.existed>");
  assert.equal(rollbackState("Manual", t), "<rollback.state.manual>");
  assert.equal(rollbackState("381b4222-f694", t), "381b4222-f694");
  assert.equal(rollbackTarget("\\|SysSweepThu"), "SysSweepThu");
  assert.equal(rollbackTarget("HKCU::Zalo"), "Zalo");
  assert.equal(rollbackTarget("Spooler"), "Spooler");
});

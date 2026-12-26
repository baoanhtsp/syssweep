import assert from "node:assert/strict";
import { test } from "node:test";
import { diskHealthLevel } from "../src/lib/diskHealth.ts";

test("ổ hỏng không bao giờ được coi là khỏe", () => {
  assert.equal(diskHealthLevel("Healthy"), "healthy");
  assert.equal(diskHealthLevel("Unhealthy"), "failing");
  assert.equal(diskHealthLevel(" warning "), "warning");
  for (const status of ["Unknown", "", "Not healthy", null, undefined]) {
    assert.equal(diskHealthLevel(status), "unknown");
  }
});

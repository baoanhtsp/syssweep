import assert from "node:assert/strict";
import { test } from "node:test";
import { openReviews, processNote } from "../src/lib/processReview.ts";
import type { ProcessSecurityEntry } from "../src/types/api.ts";

const entry = (over: Partial<ProcessSecurityEntry> = {}): ProcessSecurityEntry => ({
  pid: 1,
  name: "a.exe",
  path: "C:\\a.exe",
  status: "NotSigned",
  isTrusted: false,
  isImpostor: false,
  appName: "",
  origin: "unknown",
  needsReview: true,
  ...over,
});

test("mỗi tiến trình có đúng một lời giải thích, chữ ký hỏng nói trước", () => {
  const git = { appName: "Git", origin: "installed", needsReview: false } as const;
  assert.equal(processNote(entry(git)), "known");
  assert.equal(processNote(entry({ ...git, status: "HashMismatch", needsReview: true })), "tampered");
  assert.equal(processNote(entry({ status: "NotTrusted" })), "distrusted");
  assert.equal(processNote(entry({ appName: "Laragon", origin: "loose" })), "loose");
  assert.equal(processNote(entry()), "unknown");
  assert.equal(processNote(entry({ appName: "Git", origin: "installed", isImpostor: true })), "impostor");
});

test("chỉ đếm cái chưa rõ và chưa được tin cậy", () => {
  assert.equal(openReviews([entry(), entry({ isTrusted: true }), entry({ needsReview: false })]), 1);
  assert.equal(openReviews([]), 0);
});

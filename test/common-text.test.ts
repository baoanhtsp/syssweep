import assert from "node:assert/strict";
import { test } from "node:test";
import { commonText } from "../src/lib/commonText.ts";

test("câu lặp ở nửa số hàng trở lên thì đưa lên đầu nhóm", () => {
  assert.equal(commonText(["a", "a", "b"]), "a");
  assert.equal(commonText(["a", "a", null, null]), "a");
});

test("câu chỉ có ở một hàng, hoặc ở ít hàng, thì giữ ở hàng", () => {
  assert.equal(commonText(["a"]), null);
  assert.equal(commonText(["a", "a", null, null, null]), null);
  assert.equal(commonText([null, undefined, ""]), null);
});

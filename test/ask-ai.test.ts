import assert from "node:assert/strict";
import { test } from "node:test";
import { fillQuestion, hideUser } from "../src/lib/askAi.ts";

test("câu hỏi cho AI không lộ tên tài khoản", () => {
  assert.equal(hideUser("C:\\Users\\An Nguyễn\\AppData\\Local\\Xyz"), "C:\\Users\\<user>\\AppData\\Local\\Xyz");
  assert.equal(hideUser("c:\\users\\an"), "c:\\users\\<user>");
  assert.equal(hideUser("D:\\Phim\\Users\\a"), "D:\\Phim\\Users\\a");
});

test("chữ trong đường dẫn không bị hiểu thành ô điền", () => {
  assert.equal(fillQuestion("{path} nặng {size}", { path: "C:\\{size}$&", size: "1 GB" }), "C:\\{size}$& nặng 1 GB");
});

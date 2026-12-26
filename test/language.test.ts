import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { test } from "node:test";
import { guessLanguage } from "../src/lib/lang.ts";

const VIETNAMESE = /[ăâđêôơưáàảãạắằẳẵặấầẩẫậéèẻẽẹếềểễệíìỉĩịóòỏõọốồổỗộớờởỡợúùủũụứừửữựýỳỷỹỵ]/i;
const STRING = String.raw`"(?:[^"\\]|\\[\s\S])*"`;

const files = (dir: string, ext: RegExp): string[] =>
  readdirSync(dir, { recursive: true, encoding: "utf8" })
    .filter((f) => ext.test(f))
    .map((f) => path.join(dir, f));

test("lần đầu mở: máy người Việt ra tiếng Việt, còn lại tiếng Anh", () => {
  assert.equal(guessLanguage(["en-US", "vi"], "Europe/Paris"), "vi");
  assert.equal(guessLanguage(["en-US"], "Asia/Saigon"), "vi");
  assert.equal(guessLanguage(["en-US"], "America/New_York"), "en");
});

test("mọi câu của phần Rust đều có bản tiếng Anh", () => {
  const missing: string[] = [];
  for (const file of files("src-tauri/src", /\.rs$/)) {
    const code = readFileSync(file, "utf8")
      .replaceAll("\r\n", "\n")
      .replace(/^#\[cfg\(test\)\]\n(pub )?(mod|fn)[\s\S]*?^\}$/gm, "")
      .replace(/^\s*\/\/.*$/gm, "");
    const pairs = new RegExp(String.raw`(?:\btrs?!|\b(?:name|note): )\(\s*(${STRING})\s*,\s*(${STRING})`, "g");
    const rest = code.replace(pairs, (_all, _vi, en: string) => (VIETNAMESE.test(en) ? en : ""));
    for (const [text] of rest.matchAll(new RegExp(STRING, "g"))) {
      if (VIETNAMESE.test(text)) missing.push(`${file}: ${text.slice(0, 80)}`);
    }
  }
  assert.deepEqual(missing, []);
});

test("giao diện không còn chữ tiếng Việt viết thẳng trong mã", () => {
  const missing: string[] = [];
  for (const file of files("src", /\.tsx?$/)) {
    if (/i18n|types|lang\.ts/.test(file)) continue;
    const code = readFileSync(file, "utf8")
      .replace(/\/\*[\s\S]*?\*\//g, "")
      .replace(/(^|\s)\/\/.*$/gm, "")
      .replace(/pick\([^;]*;/g, "")
      .replace(/"Tiếng Việt"/g, "");
    code.split("\n").forEach((line, i) => {
      if (VIETNAMESE.test(line) && !line.includes("/i.test(")) missing.push(`${file}:${i + 1}: ${line.trim()}`);
    });
  }
  assert.deepEqual(missing, []);
});

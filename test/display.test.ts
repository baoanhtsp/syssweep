import assert from "node:assert/strict";
import { test } from "node:test";
import { freedByFamily, groupHistory, summaryNames } from "../src/lib/cleanHistory.ts";
import { plainName, programPath, serviceTitles, storeAppName, storePublisher, versionBeside } from "../src/lib/displayNames.ts";
import { groupProcesses } from "../src/lib/processGroups.ts";
import { splitSmall } from "../src/lib/smallNodes.ts";
import type { CleanHistoryEntry, LiveProcessItem } from "../src/types/api.ts";

const entry = (timestamp: string, source: string, freedBytes: number, trashedBytes = 0, summary = "x"): CleanHistoryEntry => ({
  id: `${timestamp}-${source}`, timestamp, source, summary, freedBytes, trashedBytes, deletedFiles: 1, permanent: true,
});

test("nhật ký: gom lượt cùng loại liền nhau theo buổi, tổng buổi chỉ tính phần đã giải phóng", () => {
  const sessions = groupHistory([
    entry("2026-12-26T14:20:00", "ai_temp", 5),
    entry("2026-12-26T14:00:00", "ai_temp", 7),
    entry("2026-12-26T13:00:00", "quick_clean", 2, 9),
    entry("2026-12-26T12:30:00", "ai_temp", 1),
    entry("2026-12-26T09:00:00", "ai_temp", 3),
    entry("2026-12-25T09:00:00", "ai_temp", 4),
    entry("hỏng", "ai_temp", 1),
  ]);
  assert.deepEqual(
    sessions.map((s) => [s.part, s.freedBytes, s.groups.map((g) => [g.source, g.entries.length])]),
    [
      ["afternoon", 15, [["ai_temp", 2], ["quick_clean", 1], ["ai_temp", 1]]],
      ["morning", 3, [["ai_temp", 1]]],
      ["morning", 4, [["ai_temp", 1]]],
      ["morning", 1, [["ai_temp", 1]]],
    ]
  );
  assert.equal(sessions.at(-1)!.day, null);
});

test("nhật ký: chia theo nhóm, nguồn lạ tính là tệp tự chọn, Thùng rác không tính", () => {
  const e = [entry("2026-12-26T14:20:00", "ai_temp", 5), entry("2026-12-26T14:20:00", "lạ", 3), entry("2026-12-26T14:20:00", "dism", 0, 8)];
  assert.deepEqual(freedByFamily(e), [{ family: "ai", bytes: 5 }, { family: "files", bytes: 3 }]);
});

test("nhật ký: tên đã dọn bỏ phần mở đầu, ngoặc và tên trùng; đường dẫn giữ nguyên", () => {
  const e = (s: string) => entry("2026-12-26T14:20:00", "quick_clean", 1, 0, s);
  assert.deepEqual(summaryNames([e("Dọn rác nhanh: Tệp tạm (Temp), Chrome"), e("Chrome")]), ["Tệp tạm", "Chrome"]);
  assert.deepEqual(summaryNames([e("C:\\Users\\a: b")]), ["C:\\Users\\a: b"]);
});

test("tên hiển thị: bỏ mã máy, giữ tên gốc khi chẳng còn gì", () => {
  assert.equal(plainName("Ollama.lnk"), "Ollama");
  assert.equal(plainName("GoogleUpdaterTaskSystem{E1A2B3C4-1111-2222-3333-444455556666}"), "GoogleUpdaterTaskSystem");
  assert.equal(plainName("OneDrive Reporting Task-S-1-5-21-111-222-333-1001"), "OneDrive Reporting Task");
  assert.equal(plainName("MicrosoftEdgeAutoLaunch_0123456789ABCDEF0123456789ABCDEF"), "MicrosoftEdgeAutoLaunch");
  assert.equal(plainName("{E1A2B3C4-1111-2222-3333-444455556666}"), "{E1A2B3C4-1111-2222-3333-444455556666}");
  assert.equal(plainName("S-1-5-21-111-222-333-1001", '"C:\\a\\Starter.exe" /x'), "Starter");
});

test("dòng lệnh: lấy đường dẫn chương trình; chương trình chạy hộ thì giữ cả dòng", () => {
  assert.equal(programPath('"C:\\Program Files\\Zalo\\Zalo.exe" --hidden'), "C:\\Program Files\\Zalo\\Zalo.exe");
  assert.equal(programPath("C:\\Program Files\\A B\\a.exe /x"), "C:\\Program Files\\A B\\a.exe");
  for (const c of ['wscript.exe "D:\\an.vbs"', '"C:\\Windows\\System32\\rundll32.exe" x.dll,Run', "%windir%\\x"]) assert.equal(programPath(c), c);
  assert.equal(programPath(""), "");
});

test("ứng dụng: phiên bản, dịch vụ, tên và nhà phát hành Store", () => {
  assert.equal(versionBeside("Zalo 26.11.20", "26.11.20"), "");
  assert.equal(versionBeside("Python 3.12.4 (64-bit)", "3.12.4150.0"), "");
  assert.equal(versionBeside("Cursor", "1.2.3"), "1.2.3");
  const services = [
    { name: "GoogleUpdater", displayName: "Google Updater Service (GoogleUpdater)" },
    { name: "y", displayName: "Dịch vụ (x)" },
    { name: "edgeupdate", displayName: "Edge Update (edgeupdate)" },
    { name: "edgeupdatem", displayName: "Edge Update (edgeupdatem)" },
  ];
  assert.deepEqual([...serviceTitles(services).values()], [
    "Google Updater Service", "Dịch vụ (x)", "Edge Update (edgeupdate)", "Edge Update (edgeupdatem)",
  ]);
  assert.equal(storeAppName("Microsoft.ZuneMusic", "ZuneMusic"), "Windows Media Player");
  assert.equal(storeAppName("B9ECED6F.ArmouryCrate", "ArmouryCrate"), "Armoury Crate");
  assert.equal(storeAppName("Microsoft.HEVCVideoExtension", "HEVCVideoExtension"), "HEVC Video Extension");
  assert.equal(storePublisher("CN=Microsoft Corporation, O=Microsoft Corporation, L=Redmond", "Microsoft.X"), "Microsoft Corporation");
  assert.equal(storePublisher('CN=x, O="Spotify, AB"', "a.b"), "Spotify, AB");
  assert.equal(storePublisher("CN=B19F4B61-1111-2222-3333-444455556666", "SpotifyAB.SpotifyMusic"), "Spotify AB");
  assert.equal(storePublisher("CN=B19F4B61-1111-2222-3333-444455556666", "NVIDIACorp.NVIDIAControlPanel"), "NVIDIA Corp");
  assert.equal(storePublisher("CN=B19F4B61-1111-2222-3333-444455556666", "B9ECED6F.ArmouryCrate"), "");
});

test("tiến trình: gom theo tệp chương trình, bản giả danh luôn đứng riêng", () => {
  const p = (pid: number, name: string, cpuPercent: number, ramMb: number, isImpostor = false): LiveProcessItem => ({
    pid, name, cpuPercent, ramMb, path: `C:\\${name}`, startedAt: "x", isProtectedSystem: false, isImpostor, workRelated: false,
  });
  const groups = groupProcesses([p(1, "a.exe", 1, 10), p(2, "b.exe", 1.5, 5), p(3, "A.exe", 2, 20), p(4, "a.exe", 0, 1, true)]);
  assert.deepEqual(groups.map((g) => [g.items.map((i) => i.pid), g.cpuPercent, g.ramMb]), [[[1, 3], 3, 30], [[2], 1.5, 5], [[4], 0, 1]]);
});

test("cây thư mục: gom mục nhỏ, trừ khi quá ít hoặc cả thư mục đều nhỏ", () => {
  const nodes = (...pcts: number[]) => pcts.map((percentOfParent) => ({ percentOfParent }));
  assert.deepEqual(splitSmall(nodes(60, 1, 0.9, 0.5, 0, 0, 0)), { main: nodes(60, 1), small: nodes(0.9, 0.5, 0, 0, 0) });
  assert.equal(splitSmall(nodes(60, 0.5, 0)).small.length, 0);
  assert.equal(splitSmall(nodes(0.5, 0.5, 0.5, 0.5, 0.5, 0.5)).main.length, 6);
});

# SysSweep

Phần mềm miễn phí để dọn rác, xem ổ đĩa và tối ưu Windows 10/11. Có tiếng Việt và tiếng Anh.

SysSweep viết cho người dùng Windows bình thường và cho người làm việc với công cụ AI như Claude Code, Codex, Gemini, Cursor: các công cụ này để lại rất nhiều tệp tạm mà phần mềm dọn rác khác không nhận ra, hoặc xóa nhầm.

*English version below.*

## Làm được gì

| Trang | Việc |
|---|---|
| Tổng quan | Điểm sức khỏe máy, CPU và RAM trực tiếp, ổ đĩa đang chứa gì, phần mềm nào vừa tự thêm mình vào khởi động, và nút **Chăm sóc máy** |
| Dọn rác nhanh | Tệp tạm, báo cáo lỗi, bộ nhớ đệm của trình duyệt, công cụ lập trình và hơn 30 loại phần mềm. Không đụng cookie, mật khẩu, lịch sử |
| Phân tích ổ đĩa | Thư mục và tệp nào chiếm chỗ (danh sách, biểu đồ ô, biểu đồ tròn), cái gì vừa phình ra so với lần trước, bao giờ thì đầy ổ, tệp trùng nhau |
| Dữ liệu AI | Tệp tạm cũ của AI, nén hội thoại cũ, tiến trình bỏ quên, Docker, WSL, mô hình đã tải |
| Tối ưu Windows | Chương trình khởi động cùng máy, dịch vụ, chế độ nguồn |
| Chỉnh Windows | Khoảng 50 nút: tắt quảng cáo và gợi ý, riêng tư, thanh tác vụ, File Explorer. Tắt bớt mục thừa trong menu chuột phải. Đổi gì cũng hoàn tác được |
| Sửa lỗi thường gặp | Mất tiếng, kẹt lệnh in, mạng, Windows Update, tệp hệ thống hỏng. Tìm lý do máy hay treo hoặc tự tắt, cập nhật driver qua Windows Update, cứu tệp đã xóa |
| Theo dõi máy | CPU, RAM, ổ đĩa, mạng, card đồ họa và nhiệt độ theo từng giây, phần mềm nào đang tốn nhất |
| Ứng dụng | Gỡ ứng dụng, cập nhật phần mềm, xem phần mềm nào lâu không mở, dọn phần mềm hỏng trình gỡ, xem bộ cài đã thêm gì vào máy |
| Bảo mật & Ổ đĩa | Defender, tường lửa, chữ ký tệp, tình trạng ổ cứng |
| Dấu vết riêng tư | Danh sách tệp vừa mở, lệnh đã gõ, lịch sử trình duyệt. Không chọn sẵn mục nào, không đụng mật khẩu và đăng nhập |
| Vùng bảo vệ | Thư mục mà SysSweep không bao giờ xóa |

**Chăm sóc máy** quét một lượt rác an toàn, lỗi làm máy chậm, bảo mật và phần mềm tự khởi động. Bạn xem bảng kết quả, bỏ tích mục không muốn, rồi bấm một lần để làm hết. Phần bảo mật chỉ báo cho bạn biết; phần mềm tự khởi động chỉ tắt khi bạn tự tích. Tệp tạm cũ hơn 24 giờ và bộ nhớ đệm bị **xóa hẳn**, không vào Thùng rác.

## Cài đặt

Cần Windows 10 hoặc 11, bản 64-bit. Tải ở trang [Releases](https://github.com/baoanhtsp/syssweep/releases/latest), chọn một trong ba tệp:

- `SysSweep-<phiên bản>-Portable.exe`: chạy ngay, không cần cài.
- `SysSweep_<phiên bản>_x64-setup.exe`: bộ cài thông thường.
- `SysSweep_<phiên bản>_x64_en-US.msi`: cho người quản trị nhiều máy.

**Windows sẽ hiện cảnh báo "Windows protected your PC"** vì phần mềm chưa có chứng thư ký số. Trước khi mở, hãy so mã SHA-256 của tệp với tệp `SysSweep-<phiên bản>-SHA256.txt`:

```powershell
Get-FileHash .\SysSweep-2.0.0-Portable.exe -Algorithm SHA256
```

Mã khớp thì bấm **More info**, rồi **Run anyway**. Mã không khớp thì đừng mở.

## Chạy từ dòng lệnh

`--quet` xem dọn được bao nhiêu (JSON, không xóa gì), `--don-tam` dọn tệp tạm cũ, `--help` xem hướng dẫn.

## An toàn

- Chỉ xóa sau khi bạn xác nhận. Lịch tự dọn tệp tạm hằng ngày mặc định tắt.
- Thư mục có dấu hiệu là dự án (`.git`, `package.json`, `.env`, cơ sở dữ liệu…) được khóa sẵn, kể cả khi nằm trong thư mục tạm.
- Thay đổi về khởi động, dịch vụ, chế độ nguồn và cài đặt Windows đều có bản ghi để hoàn tác.
- Không có nút nào tắt Defender, tường lửa hay cập nhật Windows.
- SysSweep không gửi dữ liệu nào ra ngoài và không có quảng cáo. Cập nhật phần mềm và driver do winget và Windows Update của Microsoft tải về.
- Muốn chắc chắn hơn, hãy thêm thư mục quan trọng vào trang **Vùng bảo vệ** trước khi dọn.

Phần mềm được cung cấp nguyên trạng, không kèm bảo hành. Hãy sao lưu dữ liệu quan trọng trước khi dùng.

## Báo lỗi

Mở một [Issue](https://github.com/baoanhtsp/syssweep/issues), ghi phiên bản Windows, phiên bản SysSweep và các bước gặp lỗi. Đừng gửi mật khẩu, khóa hay tệp riêng tư.

## Dữ liệu của SysSweep

Cài đặt, lịch sử dọn và bản ghi hoàn tác nằm ở `%LOCALAPPDATA%\SysSweep`. Gỡ phần mềm rồi thì có thể xóa thư mục này.

## Tự dựng từ mã nguồn

Cần Node.js 24 và Rust (`stable-x86_64-pc-windows-gnu`).

```powershell
npm install
npm test
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/build-release.ps1
```

Tệp dựng xong nằm trong `release/`.

---

# SysSweep (English)

A free app to clean up, inspect and tune Windows 10/11, in English and Vietnamese.

It is made for everyday Windows users and for people who work with AI tools such as Claude Code, Codex, Gemini and Cursor. Those tools leave behind large temp folders that other cleaners miss or delete by mistake.

## What it does

| Page | What it covers |
|---|---|
| Overview | PC health score, live CPU and RAM, what fills the drive, apps that added themselves to startup, and the **PC Care** button |
| Quick Clean | Temp files, crash reports, browser and developer caches. Never touches cookies, passwords or history |
| Disk Analyzer | What takes up space, what grew since the last scan, when the drive will be full, and duplicate files |
| AI Data | Old AI temp files, compressing old chats, forgotten processes, Docker, WSL, downloaded models |
| Windows Optimizer | Startup apps, services, power plan |
| Windows Settings | About 50 switches: ads and suggestions, privacy, taskbar, File Explorer. Turn off extra right-click menu items. Every change can be undone |
| Common Fixes | No sound, stuck print jobs, network, Windows Update, damaged system files. Find out why the PC freezes or shuts down, update drivers through Windows Update, recover deleted files |
| System Monitor | CPU, RAM, drives, network, graphics card and temperatures every second, and which apps use the most |
| Applications | Uninstall and update apps, see which ones you have not opened for long, clean up apps with a broken uninstaller, see what an installer added |
| Security & Drives | Defender, firewall, file signatures, drive health |
| Privacy Traces | Recent files, typed commands, browser history. Nothing is preselected, and passwords and sign-ins are never touched |
| Protected Folders | Folders SysSweep will never delete |

**PC Care** checks safe junk, slowdowns, security and startup apps in one pass. You review the list, untick what you want to keep, then press once. Security items are only reported, and startup apps are only turned off if you tick them. Temp files older than 24 hours and caches are **deleted permanently**, not moved to the Recycle Bin.

## Install

Requires 64-bit Windows 10 or 11. Download from [Releases](https://github.com/baoanhtsp/syssweep/releases/latest) and pick one file: `Portable.exe` (no install), `setup.exe` or `.msi`.

**Windows will show "Windows protected your PC"** because the app is not code-signed. Compare the file's SHA-256 with `SysSweep-<version>-SHA256.txt` first. If it matches, choose **More info**, then **Run anyway**. If it does not match, do not open the file.

## Command line

`--scan` shows how much can be cleaned (JSON, deletes nothing), `--clean-temp` cleans old temp files, `--help` lists the commands.

## Safety

- Nothing is deleted until you confirm. The daily temp cleanup is off by default.
- Folders that look like projects (`.git`, `package.json`, `.env`, databases and so on) are locked, even inside temp folders.
- Changes to startup apps, services, the power plan and Windows settings are recorded so you can undo them.
- There is no switch that turns off Defender, the firewall or Windows updates.
- SysSweep sends no data anywhere and shows no ads. App and driver updates are downloaded by Microsoft's winget and Windows Update.
- To be extra safe, add important folders to **Protected Folders** before cleaning.

The software is provided as is, without warranty. Back up important data before using it.

Found a bug? Open an [issue](https://github.com/baoanhtsp/syssweep/issues) with your Windows version, SysSweep version and the steps. Do not post passwords, keys or private files.

Settings, cleaning history and undo records are stored in `%LOCALAPPDATA%\SysSweep`.

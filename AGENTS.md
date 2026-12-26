# AGENTS.md — SysSweep

## Mục tiêu
SysSweep là ứng dụng tối ưu, dọn rác, phân tích ổ đĩa, quản lý ứng dụng (Win32 + UWP) và kiểm tra bảo mật dành cho Windows 10/11, viết mới 100% bằng Rust + Tauri v2 + React/TypeScript/Tailwind CSS.

## Kiến trúc thư mục
- `docs/`: tài liệu thiết kế (`SPEC.md`). Không tạo tệp tài liệu/nháp ở gốc kho.
- `src/`: mã nguồn Frontend React + TypeScript + Tailwind CSS (8 trang, i18n Việt/Anh, Dark/Light).
- `src-tauri/`: mã nguồn Backend Rust + cấu hình Tauri v2 (`src/util`, `src/cleaner`, `src/disk`, `src/optimizer`, `src/apps`, `src/security`).

## Quy tắc an toàn bắt buộc
- Không bao giờ đi theo Junction/Symlink (`ReparsePoint`) khi đếm hoặc xóa tệp.
- Không bao giờ xóa tệp của dự án hay của công cụ AI, dù nằm ở đâu. Mọi chỗ xóa phải đi qua `util::safe_delete`, luật nhận diện ở `util/work.rs`; thêm chỗ xóa mới thì thêm bài kiểm giữ dự án.
- Không bao giờ xóa cookie, mật khẩu, lịch sử đăng nhập hay tệp hệ thống Windows.
- Mọi thao tác xóa/tắt đều yêu cầu xác nhận rõ ràng; thay đổi Startup/Services/Power Plan luôn lưu bản ghi hoàn tác tại `%LOCALAPPDATA%\SysSweep\rollback.json`.
- Mọi lệnh PowerShell/OS đều tham số hóa an toàn, không ghép chuỗi đầu vào người dùng vào shell.

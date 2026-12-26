//! Chạy từ dòng lệnh, không mở cửa sổ. Bản phát hành là phần mềm có cửa sổ nên Windows không nối sẵn
//! với cửa sổ lệnh; phải tự nối trước khi viết chữ ra.

use crate::cleaner::{clean_temp_now, scan_quick_clean, QuickCleanReport};
use crate::util::lang::set_language;
use crate::util::{to_wide_null, CALLER_FLAG};
use crate::{tr, trs};
use serde_json::{json, Value};
use std::io::Write;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, GetFileType, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TYPE_UNKNOWN, OPEN_EXISTING,
};
use windows_sys::Win32::System::Console::{
    AttachConsole, GetStdHandle, SetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
};

/// Sai cú pháp, theo thông lệ của công cụ dòng lệnh.
const USAGE_ERROR: i32 = 2;

#[derive(Debug, PartialEq, Eq)]
enum Task {
    Scan,
    CleanTemp,
    Help,
    Version,
    Unknown(String),
}

/// `None` là mở cửa sổ như thường. Kèm ngôn ngữ nếu cách viết lệnh đã nói rõ.
fn parse(args: &[String]) -> Option<(Task, Option<&'static str>)> {
    let first = args.first()?;
    if first == CALLER_FLAG {
        return None;
    }
    if let Some(extra) = args.get(1) {
        return Some((Task::Unknown(extra.clone()), None));
    }
    Some(match first.as_str() {
        "--quet" => (Task::Scan, Some("vi")),
        "--scan" => (Task::Scan, Some("en")),
        "--don-tam" => (Task::CleanTemp, Some("vi")),
        "--clean-temp" => (Task::CleanTemp, Some("en")),
        "--help" | "-h" | "/?" => (Task::Help, None),
        "--version" => (Task::Version, None),
        _ => (Task::Unknown(first.clone()), None),
    })
}

fn system_language() -> &'static str {
    const VIETNAMESE: u16 = 0x2A;
    if unsafe { GetUserDefaultUILanguage() } & 0x3FF == VIETNAMESE { "vi" } else { "en" }
}

/// Nối với cửa sổ lệnh đã gọi mình. Đầu ra đã được chuyển vào tệp hay lệnh khác thì giữ nguyên.
fn connect_console() {
    unsafe {
        let missing = |which| GetFileType(GetStdHandle(which)) == FILE_TYPE_UNKNOWN;
        let lost: Vec<_> = [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].into_iter().filter(|&w| missing(w)).collect();
        if lost.is_empty() || AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
            return;
        }
        for which in lost {
            let name = to_wide_null("CONOUT$");
            let console = CreateFileW(
                name.as_ptr(), GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0,
                null_mut(),
            );
            if console != INVALID_HANDLE_VALUE {
                SetStdHandle(which, console);
            }
        }
        // Cửa sổ lệnh không chờ phần mềm có cửa sổ nên đã in sẵn dấu nhắc; viết từ dòng mới
        say("");
    }
}

/// Nơi nhận đóng giữa chừng thì thôi, không phải lỗi của việc đang làm.
fn say(text: &str) {
    let _ = writeln!(std::io::stdout(), "{text}");
}

fn help() -> String {
    tr!(
        "SysSweep {}\n\n\
         Cách dùng: syssweep.exe [lệnh]\n\n\
         \x20 (không có lệnh)          Mở cửa sổ SysSweep\n\
         \x20 --quet, --scan           Xem dọn được bao nhiêu, in ra dạng JSON. Không xóa gì\n\
         \x20 --don-tam, --clean-temp  Dọn tệp tạm cũ, giống lịch dọn mỗi ngày\n\
         \x20 --help                   Hiện hướng dẫn này\n\
         \x20 --version                Hiện số phiên bản\n\n\
         Muốn cửa sổ lệnh chờ xong: start /wait syssweep.exe --quet\n\
         Mã trả về: 0 là xong, 1 là lỗi, 2 là gõ sai lệnh",
        "SysSweep {}\n\n\
         Usage: syssweep.exe [command]\n\n\
         \x20 (no command)             Open the SysSweep window\n\
         \x20 --scan, --quet           Show how much can be cleaned, as JSON. Deletes nothing\n\
         \x20 --clean-temp, --don-tam  Clean old temp files, same as the daily schedule\n\
         \x20 --help                   Show this help\n\
         \x20 --version                Show the version\n\n\
         To make the command window wait: start /wait syssweep.exe --scan\n\
         Exit codes: 0 done, 1 error, 2 wrong command",
        env!("CARGO_PKG_VERSION")
    )
}

/// Chỉ tên nhóm và số lượng, không có đường dẫn nào trên máy.
fn summary(report: &QuickCleanReport) -> Value {
    json!({
        "scannedAt": report.scanned_at,
        "totalBytes": report.total_bytes,
        "totalFiles": report.total_files,
        "categories": report.categories.iter().map(|c| json!({
            "id": c.id,
            "name": c.name,
            "sizeBytes": c.items.iter().map(|i| i.size_bytes).sum::<u64>(),
            "fileCount": c.items.iter().map(|i| i.file_count).sum::<u64>(),
            "items": c.items.iter().map(|i| json!({
                "id": i.id,
                "name": i.name,
                "sizeBytes": i.size_bytes,
                "fileCount": i.file_count,
                "recommended": i.recommended,
                "requiresAdmin": i.requires_admin,
                "openApp": i.open_app,
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

fn perform(task: Task) -> Result<String, (i32, String)> {
    let failed = |message: String| (1, message);
    match task {
        Task::Scan => {
            let report = scan_quick_clean(None).map_err(failed)?;
            serde_json::to_string_pretty(&summary(&report)).map_err(|e| failed(e.to_string()))
        }
        Task::CleanTemp => {
            let megabytes = clean_temp_now().map_err(failed)? as f64 / 1_048_576.0;
            Ok(tr!("Đã dọn tệp tạm cũ, giải phóng {megabytes:.1} MB", "Old temp files cleaned, {megabytes:.1} MB freed"))
        }
        Task::Help => Ok(help()),
        Task::Version => Ok(format!("SysSweep {}", env!("CARGO_PKG_VERSION"))),
        Task::Unknown(arg) => {
            let problem = tr!("Không có lệnh '{arg}'", "Unknown command '{arg}'");
            Err((USAGE_ERROR, format!("{problem}\n\n{}", help())))
        }
    }
}

/// Mã thoát nếu đã làm xong một lệnh; `None` là mở cửa sổ như thường.
pub fn run() -> Option<i32> {
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().to_string()).collect();
    let (task, language) = parse(&args)?;
    let _ = set_language(language.unwrap_or_else(system_language));
    connect_console();
    Some(match perform(task) {
        Ok(text) => {
            say(&text);
            0
        }
        Err((code, text)) => {
            let _ = writeln!(std::io::stderr(), "{}{text}", if code == 1 { trs!("Lỗi: ", "Error: ") } else { "" });
            code
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(args: &[&str]) -> Option<(Task, Option<&'static str>)> {
        parse(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn known_commands_run_and_the_app_still_opens_as_before() {
        assert!(read(&[]).is_none());
        assert!(read(&[CALLER_FLAG, "S-1-5-21-9", r"C:\Users\An\AppData\Local"]).is_none());
        assert_eq!(read(&["--quet"]), Some((Task::Scan, Some("vi"))));
        assert_eq!(read(&["--clean-temp"]), Some((Task::CleanTemp, Some("en"))));
        assert_eq!(read(&["--version"]), Some((Task::Version, None)));
    }

    #[test]
    fn anything_unknown_shows_help_and_does_nothing() {
        for args in [&["--xoa-het"][..], &["--don-tam", "--force"], &["quet"], &["--quet", "x"]] {
            let (task, _) = read(args).unwrap();
            assert!(matches!(task, Task::Unknown(_)), "{args:?}");
            let (code, text) = perform(task).unwrap_err();
            assert_eq!(code, 2);
            assert!(text.contains("--clean-temp") && text.contains("--quet"));
        }
        assert!(["vi", "en"].contains(&system_language()));
    }
}

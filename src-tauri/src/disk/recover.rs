//! Cứu tệp đã xóa bằng Windows File Recovery của Microsoft. SysSweep chỉ kiểm các ô đã điền rồi mở công cụ
//! đó trong cửa sổ riêng bằng quyền Admin, để người dùng thấy nó làm gì.

use crate::util::{env_path, to_wide_null};
use crate::{tr, trs};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoverRequest {
    /// Ổ có tệp bị xóa, dạng `C:`
    pub source: String,
    /// Thư mục nhận tệp cứu được, phải ở ổ khác.
    pub target: String,
    /// Thư mục từng chứa tệp, không có tên ổ cũng được; trống là cả ổ.
    pub folder: String,
    /// Tên hoặc đuôi tệp, như `*.docx`; trống là mọi tệp.
    pub name: String,
    /// Quét kỹ cả ổ, cho tệp xóa đã lâu hoặc ổ đã định dạng.
    pub deep: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoverStatus {
    /// Máy đã cài Windows File Recovery chưa.
    pub installed: bool,
}

/// Lối chạy của ứng dụng Store là liên kết đặc biệt nên không dùng `is_file`.
fn tool_path() -> Option<PathBuf> {
    env_path("LOCALAPPDATA")
        .map(|d| d.join(r"Microsoft\WindowsApps\winfr.exe"))
        .filter(|p| std::fs::symlink_metadata(p).is_ok())
}

pub fn recover_status() -> Result<RecoverStatus, String> {
    Ok(RecoverStatus { installed: tool_path().is_some() })
}

fn drive_of(path: &str) -> Option<String> {
    let mut chars = path.trim().chars();
    match (chars.next(), chars.next()) {
        (Some(letter), Some(':')) if letter.is_ascii_alphabetic() => Some(format!("{}:", letter.to_ascii_uppercase())),
        _ => None,
    }
}

/// Dấu nháy kép và ký tự điều khiển sẽ phá dòng lệnh; các ký tự còn lại không có trong tên tệp Windows.
fn is_plain(text: &str) -> bool {
    !text.chars().any(|c| c.is_control() || "\"<>|&^%".contains(c))
}

fn arguments(r: &RecoverRequest) -> Result<String, String> {
    let source = drive_of(&r.source).ok_or_else(|| tr!("Hãy chọn ổ có tệp bị xóa.", "Choose the drive the file was deleted from."))?;
    let target = r.target.trim().trim_end_matches('\\');
    let target_drive = drive_of(target).ok_or_else(|| tr!("Hãy chọn thư mục để lưu tệp cứu được.", "Choose a folder for the recovered files."))?;
    if target_drive == source {
        return Err(tr!(
            "Hãy chọn thư mục ở ổ khác. Ghi vào cùng ổ {source} có thể đè mất tệp đang cần cứu.",
            "Choose a folder on another drive. Writing to {source} could overwrite the files you want back."
        ));
    }
    let folder = r.folder.trim();
    let folder = match drive_of(folder) {
        Some(drive) if drive != source => {
            return Err(tr!("Thư mục từng chứa tệp phải nằm trên ổ {source}.", "The original folder must be on drive {source}."));
        }
        Some(_) => &folder[2..],
        None => folder,
    }
    .trim_matches('\\');
    let name = r.name.trim();
    if ![target, folder, name].iter().all(|s| is_plain(s)) || name.contains('\\') {
        return Err(tr!("Tên thư mục hoặc tên tệp có ký tự không hợp lệ.", "The folder or file name has characters that are not allowed."));
    }
    // Công cụ hiểu đường dẫn kết thúc bằng `\` là cả thư mục
    let filter = match (folder.is_empty(), name.is_empty()) {
        (true, true) => None,
        (true, false) => Some(name.to_string()),
        (false, true) => Some(format!("\\{folder}\\*")),
        (false, false) => Some(format!("\\{folder}\\{name}")),
    };
    // Ổ gốc phải ghi `D:\\.` vì dấu `\` đứng sát nháy kép sẽ nuốt mất dấu nháy
    let target = if target.len() == 2 { format!("{target}\\.") } else { target.to_string() };
    let mode = if r.deep { "/extensive" } else { "/regular" };
    Ok(match filter {
        Some(filter) => format!("{source} \"{target}\" {mode} /n \"{filter}\""),
        None => format!("{source} \"{target}\" {mode}"),
    })
}

pub fn start_recover(request: RecoverRequest) -> Result<String, String> {
    let args = arguments(&request)?;
    let tool = tool_path().ok_or_else(|| tr!("Máy chưa có Windows File Recovery.", "Windows File Recovery is not installed."))?;
    if !Path::new(request.target.trim()).is_dir() {
        return Err(tr!("Không thấy thư mục lưu tệp cứu được.", "The folder for recovered files was not found."));
    }
    let (verb, file, params) = (to_wide_null("runas"), to_wide_null(&tool.to_string_lossy()), to_wide_null(&args));
    let code = unsafe {
        ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), params.as_ptr(), std::ptr::null(), SW_SHOWNORMAL)
    } as isize;
    match code {
        c if c > 32 => Ok(trs!(
            "Đã mở công cụ của Microsoft ở cửa sổ riêng. Bấm Y rồi Enter khi nó hỏi. Tệp cứu được nằm trong thư mục Recovery ở nơi bạn chọn.",
            "Microsoft's tool opened in its own window. Press Y and Enter when it asks. Recovered files go to a Recovery folder in the place you chose."
        )
        .to_string()),
        5 => Err(tr!("Bạn chưa cho phép chạy bằng quyền Admin nên chưa làm gì.", "You did not allow Admin rights, so nothing was done.")),
        _ => Err(tr!("Không mở được công cụ cứu tệp (mã lỗi {code}).", "Could not open the recovery tool (error code {code}).")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(source: &str, target: &str, folder: &str, name: &str) -> Result<String, String> {
        arguments(&RecoverRequest { source: source.into(), target: target.into(), folder: folder.into(), name: name.into(), deep: false })
    }

    #[test]
    fn builds_the_command_for_each_kind_of_search() {
        assert_eq!(ask("c:", r"D:\Cuu", "", "").unwrap(), r#"C: "D:\Cuu" /regular"#);
        assert_eq!(ask("C:", "D:\\", "", "*.docx").unwrap(), r#"C: "D:\." /regular /n "*.docx""#);
        assert_eq!(ask("C:", r"D:\Cuu\", r"C:\Users\An\Ảnh cũ\", "").unwrap(), r#"C: "D:\Cuu" /regular /n "\Users\An\Ảnh cũ\*""#);
        assert_eq!(ask("C:", r"D:\Cuu", r"\Users\An", "a.txt").unwrap(), r#"C: "D:\Cuu" /regular /n "\Users\An\a.txt""#);
    }

    #[test]
    fn refuses_the_same_drive_and_injected_text() {
        assert!(ask("C:", r"c:\Cuu", "", "").is_err());
        assert!(ask("C:", r"D:\Cuu", r"E:\Anh", "").is_err());
        assert!(ask("C:", r"D:\Cuu", "", r#"a" /x "b"#).is_err());
        assert!(ask("C:", r"D:\Cuu", "", r"..\a").is_err());
        assert!(ask("", r"D:\Cuu", "", "").is_err());
        assert!(ask("C:", "Cuu", "", "").is_err());
    }
}

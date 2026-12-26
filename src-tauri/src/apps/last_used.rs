//! Lần mở gần nhất của phần mềm, theo sổ `UserAssist` mà Windows tự ghi khi người dùng mở phần mềm.
//! Phần mềm tự chạy cùng Windows không được ghi ở đây, nên thiếu ngày không có nghĩa là chưa từng dùng.

use crate::util::{env_path, reg_enum_binary_values, reg_enum_subkeys, reg_open_key, system_time_to_iso};
use std::path::Path;
use std::time::{Duration, SystemTime};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, KEY_READ};

const USER_ASSIST: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist";
/// Giây từ 1601 (mốc của FILETIME) tới 1970.
const EPOCH_GAP_SECS: u64 = 11_644_473_600;

struct Launch {
    /// Đường dẫn tệp chạy hoặc lối tắt, chữ thường.
    path: String,
    at: SystemTime,
}

pub struct Launches(Vec<Launch>);

fn rot13(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'a'..='m' | 'A'..='M' => (c as u8 + 13) as char,
            'n'..='z' | 'N'..='Z' => (c as u8 - 13) as char,
            _ => c,
        })
        .collect()
}

/// Windows ghi vài thư mục quen thuộc bằng mã thay cho đường dẫn.
fn expand_folder_id(path: &str) -> String {
    let known = [
        ("{6d809377-6af0-444b-8957-a3773f02200e}", "ProgramW6432"),
        ("{7c5a40ef-a0fb-4bfc-874a-c0f2e0b9fa8e}", "ProgramFiles(x86)"),
        ("{f38bf404-1d43-42f2-9305-67de0b28fc23}", "WINDIR"),
    ];
    known
        .iter()
        .find_map(|(id, var)| Some(format!("{}{}", env_path(var)?.to_string_lossy().to_lowercase(), path.strip_prefix(id)?)))
        .unwrap_or_else(|| path.to_string())
}

fn parse(name: &str, data: &[u8]) -> Option<Launch> {
    let stamp = u64::from_le_bytes(data.get(60..68)?.try_into().ok()?);
    let since_1970 = Duration::from_nanos(stamp.checked_sub(EPOCH_GAP_SECS * 10_000_000)?.checked_mul(100)?);
    let at = SystemTime::UNIX_EPOCH + since_1970;
    Some(Launch { path: expand_folder_id(&rot13(name).to_lowercase()), at })
}

pub fn read_launches() -> Launches {
    let mut found = Vec::new();
    if let Some(root) = reg_open_key(HKEY_CURRENT_USER, USER_ASSIST, KEY_READ) {
        for id in reg_enum_subkeys(root.0) {
            if let Some(key) = reg_open_key(HKEY_CURRENT_USER, &format!(r"{USER_ASSIST}\{id}\Count"), KEY_READ) {
                found.extend(reg_enum_binary_values(key.0).iter().filter_map(|(name, data)| parse(name, data)));
            }
        }
    }
    Launches(found)
}

impl Launches {
    /// `icon` là tệp chạy của phần mềm nếu biết, `folder` là thư mục cài.
    pub fn last_used(&self, name: &str, icon: &str, folder: &str) -> Option<String> {
        let icon = icon.trim().trim_matches('"').to_lowercase();
        let icon = icon.rsplit_once(',').map_or(icon.as_str(), |(file, _)| file).to_string();
        let folder = folder.trim().trim_matches('"').trim_end_matches('\\').to_lowercase();
        // Thư mục nông như `C:\Program Files` chứa nhiều phần mềm khác nhau.
        let folder = Some(folder).filter(|f| f.split('\\').filter(|p| !p.is_empty()).count() >= 3).map(|f| f + "\\");
        let name = name.to_lowercase();
        self.0
            .iter()
            .filter(|l| {
                let is_uninstaller = l.path.contains("unins") || l.path.contains("setup");
                let shortcut = l.path.ends_with(".lnk")
                    && Path::new(&l.path).file_stem().is_some_and(|s| s.to_string_lossy() == name);
                shortcut
                    || (!is_uninstaller
                        && ((icon.ends_with(".exe") && l.path == icon)
                            || folder.as_ref().is_some_and(|f| l.path.starts_with(f.as_str()))))
            })
            .map(|l| l.at)
            .max()
            .map(system_time_to_iso)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, secs_since_1970: u64) -> Option<Launch> {
        let mut data = vec![0u8; 72];
        data[60..68].copy_from_slice(&((secs_since_1970 + EPOCH_GAP_SECS) * 10_000_000).to_le_bytes());
        parse(&rot13(path), &data)
    }

    #[test]
    fn picks_the_latest_launch_of_the_right_app() {
        let launches = Launches(
            [
                entry(r"C:\Apps\Ve\Hinh\ve.exe", 1_700_000_000),
                entry(r"C:\Apps\Ve\Hinh\phu.exe", 1_750_000_000),
                entry(r"C:\Apps\Ve\Hinh\unins000.exe", 1_790_000_000),
                entry(r"C:\Apps\Khac\khac.exe", 1_780_000_000),
                entry(r"{0139D44E-6AFE-49F2-8690-3DAFCAE6FFB8}\Nhạc Hay.lnk", 1_760_000_000),
            ]
            .into_iter()
            .flatten()
            .collect(),
        );
        assert!(launches.last_used("Vẽ", r"C:\Apps\Ve\Hinh\ve.exe,0", "").unwrap().starts_with("2023-11-1"));
        assert!(launches.last_used("Vẽ", "", r"C:\Apps\Ve\Hinh\").unwrap().starts_with("2025-06-1"), "bỏ qua tệp gỡ");
        assert!(launches.last_used("nhạc hay", "", "").unwrap().starts_with("2025-10-"));
        assert_eq!(launches.last_used("Lạ", "", r"C:\Apps"), None, "thư mục nông không tính");
    }

    #[test]
    fn entries_without_a_date_are_ignored() {
        assert!(parse("n", &[0; 72]).is_none());
        assert!(parse("n", &[0; 16]).is_none());
        assert_eq!(rot13("Mnyb.rkr"), "Zalo.exe");
    }
}

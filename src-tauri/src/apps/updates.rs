//! Cập nhật phần mềm bằng winget của Windows. Kết quả của winget là bảng chữ canh cột, tên cột theo
//! ngôn ngữ của Windows, nên cột được tính từ dòng tiêu đề chứ không theo tên.

use super::list_win32_apps;
use crate::util::work::{is_work_app, is_work_related};
use crate::util::{
    ensure_same_account, env_path, is_admin, needs_admin, reg_read_string_path, run_powershell, run_tool,
};
use crate::{tr, trs};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, TryLockError};
use std::time::Duration;
use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;

const LIST_TIMEOUT: Duration = Duration::from_secs(180);
const UPDATE_TIMEOUT: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateReport {
    /// Máy có winget không. Không có thì danh sách rỗng và giao diện chỉ cách cài.
    pub available: bool,
    pub updates: Vec<AppUpdate>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdate {
    pub id: String,
    pub name: String,
    pub installed_version: String,
    pub available_version: String,
    /// Công cụ AI, lập trình hoặc phần mềm của dự án: cập nhật có thể làm việc đang chạy bị ngắt.
    pub work_related: bool,
    /// winget chỉ cập nhật khi được gọi đích danh: phần mềm tự cập nhật, hoặc người dùng đã ghim.
    pub held_back: bool,
    pub icon_source: String,
}

/// Danh sách của lần đọc gần nhất: chỉ mã có trong này mới được cập nhật.
static LAST_LIST: Mutex<Option<Vec<AppUpdate>>> = Mutex::new(None);
static UPDATING: Mutex<()> = Mutex::new(());

const LIST_ARGS: [&str; 5] =
    ["upgrade", "--source", "winget", "--accept-source-agreements", "--disable-interactivity"];

fn update_args(id: &str) -> [&str; 10] {
    [
        "upgrade", "--id", id, "--exact", "--source", "winget", "--silent",
        "--accept-package-agreements", "--accept-source-agreements", "--disable-interactivity",
    ]
}

// ==================== Đọc bảng của winget ====================

/// Số ô một ký tự chiếm trên màn hình dòng lệnh, đủ để dóng cột: dấu rời là 0, chữ Hán và hình là 2.
fn cell_width(c: char) -> usize {
    match c as u32 {
        0x0300..=0x036F | 0x200B..=0x200F | 0x20D0..=0x20FF | 0xFE00..=0xFE0F => 0,
        0x1100..=0x115F
        | 0x2E80..=0x303E
        | 0x3041..=0xA4CF
        | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF
        | 0xFE30..=0xFE6F
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6
        | 0x1F300..=0x1FAFF
        | 0x20000..=0x3FFFD => 2,
        _ => 1,
    }
}

/// Vị trí (theo ô) bắt đầu của từng chữ trong dòng tiêu đề.
fn column_starts(header: &str) -> Vec<usize> {
    let (mut starts, mut cell, mut in_word) = (Vec::new(), 0, false);
    for c in header.chars() {
        if !c.is_whitespace() && !in_word {
            starts.push(cell);
        }
        in_word = !c.is_whitespace();
        cell += cell_width(c);
    }
    starts
}

/// Cắt dòng tại các ô `starts`. Trả `None` khi có chỗ cắt rơi vào giữa một chữ.
fn cut(line: &str, starts: &[usize]) -> Option<Vec<String>> {
    let mut cells = vec![String::new(); starts.len()];
    let (mut cell, mut column, mut before) = (0, 0, ' ');
    for c in line.chars() {
        if column + 1 < starts.len() && cell >= starts[column + 1] {
            column += 1;
            if cell != starts[column] || before != ' ' || c == ' ' {
                return None;
            }
        }
        cells[column].push(c);
        before = c;
        cell += cell_width(c);
    }
    (column + 1 == starts.len()).then(|| cells.into_iter().map(|s| s.trim().to_string()).collect())
}

/// Tên có ký tự lạ thì winget và SysSweep có thể đếm ô khác nhau; mọi cột sau tên lệch cùng một
/// khoảng, không quá số ký tự lạ đó.
fn cut_row(line: &str, starts: &[usize]) -> Option<Vec<String>> {
    let unusual = line.chars().filter(|c| !c.is_ascii()).count() as isize;
    (0..=unusual).flat_map(|d| [d, -d]).find_map(|shift| {
        let moved: Option<Vec<usize>> = starts
            .iter()
            .enumerate()
            .map(|(i, s)| if i == 0 { Some(*s) } else { s.checked_add_signed(shift) })
            .collect();
        cut(line, &moved?).filter(|cells| is_package_id(&cells[1]))
    })
}

/// Khuôn mã gói của winget: 2 đến 8 đoạn cách nhau bằng dấu chấm. Mã bị cắt có dấu "…" nên bị loại.
fn is_package_id(id: &str) -> bool {
    let parts: Vec<&str> = id.split('.').collect();
    (2..=8).contains(&parts.len())
        && id.starts_with(|c: char| c.is_alphanumeric())
        && parts.iter().all(|p| {
            (1..=32).contains(&p.chars().count())
                && p.chars().all(|c| c.is_alphanumeric() || "-_+&!@#$()',~".contains(c))
        })
}

fn parse_updates(output: &str) -> Vec<AppUpdate> {
    // Thanh tiến độ vẽ đè bằng dấu về đầu dòng: chỉ phần sau cùng là chữ còn lại trên màn hình.
    let lines: Vec<&str> = output
        .split('\n')
        .map(|l| l.trim_end().rsplit('\r').next().unwrap_or_default())
        .collect();
    let is_rule = |l: &str| l.len() >= 10 && l.chars().all(|c| c == '-');
    let mut updates: Vec<AppUpdate> = Vec::new();
    for (at, _) in lines.iter().enumerate().filter(|(at, l)| *at > 0 && is_rule(l)) {
        let starts = column_starts(lines[at - 1]);
        if !(4..=5).contains(&starts.len()) {
            continue;
        }
        let intro = at.checked_sub(2).map_or("", |i| lines[i]);
        let held_back = intro.ends_with([':', '：']);
        for line in lines[at + 1..].iter().take_while(|l| !l.is_empty()) {
            let Some(cells) = cut_row(line, &starts) else {
                continue;
            };
            let [name, id, installed, available] = [0, 1, 2, 3].map(|i| cells[i].clone());
            let is_version = |v: &str| v.contains(|c: char| c.is_ascii_digit());
            if name.is_empty() || !is_version(&available) || updates.iter().any(|u| u.id == id) {
                continue;
            }
            updates.push(AppUpdate {
                id,
                name,
                installed_version: installed,
                available_version: available,
                work_related: false,
                held_back,
                icon_source: String::new(),
            });
        }
    }
    updates
}

// ==================== Tìm winget ====================

/// Đường dẫn này nằm trong kho ứng dụng của Windows, nơi người dùng thường không ghi được.
fn is_installer_package(folder: &Path, program_files: &Path) -> bool {
    let store = program_files.join("WindowsApps").to_string_lossy().to_lowercase();
    folder
        .to_string_lossy()
        .to_lowercase()
        .strip_prefix(&format!("{store}\\microsoft.desktopappinstaller_"))
        .is_some_and(|rest| rest.ends_with("__8wekyb3d8bbwe") && !rest.contains(['\\', '/']) && !rest.contains(".."))
}

/// `None`: máy không có winget. Đang có quyền Admin thì không chạy lối tắt trong LOCALAPPDATA, vì
/// phần mềm thường tráo được tệp ở đó.
fn find_winget() -> Result<Option<PathBuf>, String> {
    if !is_admin() {
        return Ok(env_path("LOCALAPPDATA")
            .map(|d| d.join(r"Microsoft\WindowsApps\winget.exe"))
            .filter(|p| std::fs::symlink_metadata(p).is_ok()));
    }
    let folder = run_powershell(
        "(Get-AppxPackage -Name Microsoft.DesktopAppInstaller | Sort-Object { [version]$_.Version } | Select-Object -Last 1).InstallLocation",
    )?;
    if folder.is_empty() {
        return Ok(None);
    }
    let program_files = reg_read_string_path(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion",
        "ProgramFilesDir",
    )
    .unwrap_or_else(|| r"C:\Program Files".to_string());
    let exe = Path::new(&folder).join("winget.exe");
    if is_installer_package(Path::new(&folder), Path::new(&program_files)) && exe.is_file() {
        Ok(Some(exe))
    } else {
        Err(tr!(
            "Không tìm thấy winget ở nơi an toàn để chạy bằng quyền Admin. Hãy mở SysSweep như bình thường rồi thử lại.",
            "Could not find winget in a place that is safe to run as Admin. Open SysSweep normally and try again."
        ))
    }
}

// ==================== Mã kết quả ====================

const NO_PACKAGE_FOUND: u32 = 0x8A15_0014;
const NO_UPDATE: u32 = 0x8A15_002B;

/// Câu dễ hiểu cho mã thoát của winget (bảng "Return codes" trong tài liệu winget của Microsoft).
/// `Ok` là đã cập nhật xong.
fn explain_exit(code: u32) -> Result<String, String> {
    let message = match code {
        0 => return Ok(tr!("Đã cập nhật.", "Updated.")),
        0x8A15_0109 => {
            return Ok(tr!("Đã cập nhật. Khởi động lại máy để hoàn tất.", "Updated. Restart the PC to finish."))
        }
        0x8A15_010B => return Ok(tr!("Đã cập nhật. Máy sắp khởi động lại.", "Updated. The PC is about to restart.")),
        0x8A15_0101 | 0x8A15_0103 | 0x8A15_0111 => trs!(
            "Phần mềm đang mở. Hãy đóng nó rồi cập nhật lại.",
            "The app is open. Close it, then update again."
        ),
        0x8A15_0102 => trs!(
            "Máy đang cài một phần mềm khác. Chờ xong rồi thử lại.",
            "Another installation is running. Wait for it to finish, then try again."
        ),
        0x8A15_0019 | 0x8007_0005 | 0x8007_02E4 => {
            return Err(needs_admin(tr!(
                "Phần mềm này cần quyền Admin để cập nhật.",
                "This app needs Admin rights to update."
            )))
        }
        0x8A15_0056 | 0x8A15_007D => trs!(
            "Phần mềm này không cập nhật được bằng quyền Admin. Hãy mở SysSweep như bình thường rồi thử lại.",
            "This app cannot be updated as Admin. Open SysSweep normally and try again."
        ),
        0x8007_04C7 | 0x8A15_010C | 0x8A15_0005 => trs!("Bạn đã hủy, chưa cập nhật.", "You cancelled it, so nothing was updated."),
        NO_UPDATE | NO_PACKAGE_FOUND | 0x8A15_004F | 0x8A15_010D | 0x8A15_010E => trs!(
            "Không có bản mới phù hợp với phần mềm trên máy này. Hãy bấm Làm mới.",
            "No newer version fits what is installed on this PC. Click Refresh."
        ),
        0x8A15_0010 | 0x8A15_0113 | 0x8A15_0114 | 0x8A15_008E => trs!(
            "Bản mới không cài đè được lên bản đang có. Hãy tải bản mới từ trang của hãng.",
            "The new version cannot replace the installed one. Download it from the maker's website."
        ),
        0x8A15_0011 | 0x8A15_002D | 0x8A15_002E | 0x8A15_0086 => trs!(
            "Tệp tải về không khớp với bản hãng công bố nên không cài. Hãy thử lại sau vài giờ.",
            "The downloaded file does not match the published one, so it was not installed. Try again in a few hours."
        ),
        0x8A15_0008 | 0x8A15_0107 | 0x8A15_000F | 0x8A15_0045 | 0x8A15_004B | 0x8A15_006D | 0x8007_2EE7
        | 0x8007_2EFD | 0x8007_2EE2 => trs!(
            "Không tải được. Hãy kiểm tra mạng rồi thử lại.",
            "Could not download. Check your connection and try again."
        ),
        0x8A15_0105 | 0x8007_0070 => trs!(
            "Ổ đĩa hết chỗ trống. Hãy dọn bớt rồi thử lại.",
            "The drive is full. Free some space and try again."
        ),
        0x8A15_010A => trs!(
            "Hãy khởi động lại máy rồi cập nhật lại.",
            "Restart the PC, then update again."
        ),
        0x8A15_003A | 0x8A15_010F => trs!(
            "Quản trị viên của tổ chức không cho cập nhật phần mềm này.",
            "Your organization does not allow updating this app."
        ),
        0x8A15_0068 => trs!(
            "Bạn đã ghim phiên bản này trong winget nên chưa cập nhật.",
            "You pinned this version in winget, so it was not updated."
        ),
        0x8A15_0002 => trs!(
            "winget trên máy quá cũ. Hãy cập nhật App Installer trong Microsoft Store.",
            "winget on this PC is too old. Update App Installer in Microsoft Store."
        ),
        _ => {
            return Err(tr!(
                "Trình cài đặt báo lỗi, chưa cập nhật (mã 0x{code:08X}).",
                "The installer reported an error, so it was not updated (code 0x{code:08X})."
            ))
        }
    };
    Err(message.to_string())
}

// ==================== Lệnh ====================

pub fn list_app_updates() -> Result<AppUpdateReport, String> {
    let Some(winget) = find_winget()? else {
        *LAST_LIST.lock().unwrap_or_else(|e| e.into_inner()) = None;
        return Ok(AppUpdateReport { available: false, updates: Vec::new() });
    };
    let done = run_tool(&winget, &LIST_ARGS, LIST_TIMEOUT)?;
    let mut updates = parse_updates(&done.text);
    let code = done.code as u32;
    if updates.is_empty() && ![0, NO_PACKAGE_FOUND, NO_UPDATE].contains(&code) {
        return Err(match explain_exit(code) {
            Err(reason) if [0x8A15_0002, 0x8A15_003A].contains(&code) => reason,
            _ => tr!(
                "winget chưa đọc được danh sách bản mới (mã 0x{code:08X}). Hãy kiểm tra mạng rồi thử lại.",
                "winget could not read the list of updates (code 0x{code:08X}). Check your connection and try again."
            ),
        });
    }

    let installed = list_win32_apps().unwrap_or_default();
    for update in &mut updates {
        let app = installed.iter().find(|a| a.name.eq_ignore_ascii_case(&update.name));
        update.icon_source = app.map(|a| a.icon_source.clone()).unwrap_or_default();
        update.work_related = app.is_some_and(|a| a.work_related) || is_work_update(&update.name, &update.id);
    }
    *LAST_LIST.lock().unwrap_or_else(|e| e.into_inner()) = Some(updates.clone());
    Ok(AppUpdateReport { available: true, updates })
}

/// Tên có thể bị cắt hoặc không nói rõ, nên xét cả từng đoạn của mã gói.
fn is_work_update(name: &str, id: &str) -> bool {
    is_work_app(name, "") || id.split('.').any(|part| is_work_app(part, "") || is_work_related(part, ""))
}

fn check_listed(id: &str, listed: &[AppUpdate]) -> Result<(), String> {
    if is_package_id(id) && listed.iter().any(|u| u.id == id) {
        Ok(())
    } else {
        Err(tr!(
            "Phần mềm này không còn trong danh sách cập nhật. Hãy bấm Làm mới.",
            "This app is no longer in the update list. Click Refresh."
        ))
    }
}

pub fn update_app(id: String) -> Result<String, String> {
    ensure_same_account()?;
    let _one_at_a_time = UPDATING.try_lock();
    if matches!(_one_at_a_time, Err(TryLockError::WouldBlock)) {
        return Err(tr!(
            "Đang cập nhật một phần mềm khác. Chờ xong rồi thử lại.",
            "Another app is being updated. Wait for it to finish, then try again."
        ));
    }
    let last = || LAST_LIST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let listed = match last() {
        Some(list) => list,
        None => list_app_updates()?.updates,
    };
    check_listed(&id, &listed)?;
    let winget = find_winget()?.ok_or_else(|| tr!("Máy này không có winget.", "This PC does not have winget."))?;
    let done = run_tool(&winget, &update_args(&id), UPDATE_TIMEOUT)?;
    let message = explain_exit(done.code as u32)?;
    if let Some(list) = LAST_LIST.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        list.retain(|u| u.id != id);
    }
    Ok(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(cells: [&str; 4], widths: [usize; 3]) -> String {
        let mut line = String::new();
        for (cell, width) in cells.iter().zip(widths) {
            let used: usize = cell.chars().map(cell_width).sum();
            line += cell;
            line += &" ".repeat(width - used);
        }
        line + cells[3]
    }

    fn brief(updates: &[AppUpdate]) -> Vec<(&str, &str, &str, &str)> {
        updates
            .iter()
            .map(|u| (u.name.as_str(), u.id.as_str(), u.installed_version.as_str(), u.available_version.as_str()))
            .collect()
    }

    #[test]
    fn english_table_is_read() {
        let text = "\r   - \r   \\ \r                    \rName                        Id                           Version       Available\r\n\
            ------------------------------------------------------------------------------\r\n\
            Microsoft Edge              Microsoft.Edge               130.0.1       131.0.2\r\n\
            Notepad++ (32-bit x86)      Notepad++.Notepad++          8.9.7         8.9.9.1\r\n\
            Microsoft Visual C++ (x64)  Microsoft.VCRedist.2015+.x64 14.51.36247.0 14.52.37029.0\r\n\
            Python Launcher             Python.Launcher              < 3.15.2      3.15.3\r\n\
            4 upgrades available.";
        let found = parse_updates(text);
        assert_eq!(
            brief(&found),
            [
                ("Microsoft Edge", "Microsoft.Edge", "130.0.1", "131.0.2"),
                ("Notepad++ (32-bit x86)", "Notepad++.Notepad++", "8.9.7", "8.9.9.1"),
                ("Microsoft Visual C++ (x64)", "Microsoft.VCRedist.2015+.x64", "14.51.36247.0", "14.52.37029.0"),
                ("Python Launcher", "Python.Launcher", "< 3.15.2", "3.15.3"),
            ]
        );
        assert!(found.iter().all(|u| !u.held_back));
    }

    #[test]
    fn localized_headers_and_wide_names_are_read() {
        let widths = [22, 24, 9];
        let table = [
            row(["名称", "ID", "版本", "可用"], widths),
            "-".repeat(60),
            row(["微信", "Tencent.WeChat", "3.9.0", "3.9.12"], widths),
            row(["Trình phát nhạc", "Hang.NgheNhac", "1.0", "2.0"], widths),
            row(["Trình phát", "Hang.Dau.Roi", "1.0", "1.1"], widths),
            "3 个升级可用。".to_string(),
        ]
        .join("\r\n");
        assert_eq!(
            parse_updates(&table).iter().map(|u| u.id.as_str()).collect::<Vec<_>>(),
            ["Tencent.WeChat", "Hang.NgheNhac", "Hang.Dau.Roi"]
        );

        let german = "Name        ID               Version Verfügbar Quelle\n\
                      --------------------------------------------------\n\
                      Beispiel    Firma.Beispiel   1.0     1.1       winget\n\
                      1 Aktualisierungen verfügbar.";
        assert_eq!(brief(&parse_updates(german)), [("Beispiel", "Firma.Beispiel", "1.0", "1.1")]);
    }

    #[test]
    fn columns_moved_by_an_unusual_name_are_still_found() {
        let head = "Name          Id              Version Available\n------------------------------------------------";
        // winget đếm hình này một ô, SysSweep đếm hai
        let text = format!("{head}\n🎵 Nhac       Hang.Nhac       1.0     2.0\nABCDEF        Hang.Chu        1.0     2.0");
        assert_eq!(
            parse_updates(&text).iter().map(|u| u.id.as_str()).collect::<Vec<_>>(),
            ["Hang.Nhac", "Hang.Chu"]
        );
        // Tên toàn chữ thường mà cột vẫn lệch thì bỏ, không đoán
        assert!(parse_updates(&format!("{head}\nABCDEF          Hang.Chu        1.0     2.0")).is_empty());
    }

    #[test]
    fn cut_off_ids_are_dropped_but_cut_off_names_are_kept() {
        let text = "Name             Id                  Version Available\n\
                    ------------------------------------------------------\n\
                    Một phần mềm có… Hang.PhanMem        1.0     1.1\n\
                    Ten khac         Hang.MaRatDaiBiCa…  1.0     1.1\n\
                    Ten cuoi         Hang.Cuoi           1.0     1.1\n";
        assert_eq!(
            parse_updates(text).iter().map(|u| u.id.as_str()).collect::<Vec<_>>(),
            ["Hang.PhanMem", "Hang.Cuoi"]
        );
    }

    #[test]
    fn packages_needing_an_explicit_call_are_marked() {
        let text = "Name   Id         Version Available\n\
                    -----------------------------------\n\
                    Mot    Hang.Mot   1.0     1.1\n\
                    1 upgrades available.\n\
                    \n\
                    The following packages have an upgrade available, but require explicit targeting for upgrade:\n\
                    Name      Id          Version Available\n\
                    ---------------------------------------\n\
                    Tu chay   Hang.TuChay 1.0     3.0\n\
                    2 package(s) have pins that prevent upgrade.\n";
        let found = parse_updates(text);
        assert_eq!(found.iter().map(|u| (u.id.as_str(), u.held_back)).collect::<Vec<_>>(), [("Hang.Mot", false), ("Hang.TuChay", true)]);
    }

    #[test]
    fn no_updates_gives_an_empty_list() {
        assert!(parse_updates("No installed package found matching input criteria.\r\n").is_empty());
        assert!(parse_updates("").is_empty());
        assert!(parse_updates("-----------------------------\n").is_empty());
    }

    #[test]
    fn only_listed_well_formed_ids_are_updated() {
        for id in ["Git.Git", "Notepad++.Notepad++", "Microsoft.VCRedist.2015+.x64", "OpenJS.NodeJS.24"] {
            assert!(is_package_id(id), "{id}");
        }
        for id in ["", "Git", "--all", "-q.x", "Git.Git --force", "Git.Git\"", "a.b;c", "a.b|c", "a.b%c", "Git..Git", "Hang.Ma…", "a.b\nc", r"..\x.y"] {
            assert!(!is_package_id(id), "{id}");
        }
        let listed = parse_updates("Name Id      Version Available\n------------------------------\nGit  Git.Git 1.0     2.0");
        assert!(check_listed("Git.Git", &listed).is_ok());
        assert!(check_listed("Hang.Khac", &listed).is_err());
        assert!(check_listed("Git.Git", &[]).is_err());

        let args = update_args("Git.Git");
        assert_eq!(args[..4], ["upgrade", "--id", "Git.Git", "--exact"]);
        for flag in ["--silent", "--accept-package-agreements", "--accept-source-agreements", "--disable-interactivity"] {
            assert!(args.contains(&flag), "{flag}");
        }
    }

    #[test]
    fn admin_only_runs_winget_from_the_protected_store_folder() {
        let pf = Path::new(r"C:\Program Files");
        let ok = |p: &str| is_installer_package(Path::new(p), pf);
        assert!(ok(r"C:\Program Files\WindowsApps\Microsoft.DesktopAppInstaller_1.30.320.0_x64__8wekyb3d8bbwe"));
        for bad in [
            "",
            r"C:\Users\A\AppData\Local\Microsoft\WindowsApps",
            r"C:\Users\A\Microsoft.DesktopAppInstaller_1.0.0.0_x64__8wekyb3d8bbwe",
            r"C:\Program Files\WindowsApps\Microsoft.DesktopAppInstaller_1.0.0.0_x64__abcdefghjkmnp",
            r"C:\Program Files\WindowsApps\Microsoft.DesktopAppInstaller_1\..\..\x__8wekyb3d8bbwe",
        ] {
            assert!(!ok(bad), "{bad}");
        }
    }

    #[test]
    #[ignore = "gọi winget thật trên máy, chỉ đọc"]
    fn real_list_on_this_pc() {
        let report = list_app_updates().unwrap();
        assert!(report.available);
        for u in &report.updates {
            println!("{} | {} | {} | {} | dự án: {} | hình: {}", u.name, u.id, u.installed_version, u.available_version, u.work_related, !u.icon_source.is_empty());
        }
    }

    #[test]
    fn exit_codes_become_plain_sentences() {
        assert!(explain_exit(0).is_ok());
        assert!(explain_exit(0x8A15_0109).unwrap().contains("Khởi động lại"));
        let says = |code: i32, part: &str| {
            let text = explain_exit(code as u32).unwrap_err();
            assert!(text.contains(part), "{code}: {text}");
        };
        says(-1978335189, "Không có bản mới"); // 0x8A15002B
        says(-1978335215, "không khớp"); // 0x8A150011
        says(-1978335224, "kiểm tra mạng"); // 0x8A150008
        says(-2147023673, "hủy"); // 0x800704C7
        says(0x8A15_0101u32 as i32, "đang mở");
        says(0x8A15_0019u32 as i32, "\u{2060}");
        says(1603, "0x00000643");
    }

    #[test]
    fn developer_and_ai_tools_are_recognised_by_name_or_id() {
        assert!(is_work_update("Claude Code", "Anthropic.ClaudeCode"));
        assert!(is_work_update("Node.js", "OpenJS.NodeJS.24"));
        assert!(is_work_update("Một tên bị cắt…", "Git.Git"));
        assert!(is_work_update("FFmpeg", "Gyan.FFmpeg"));
        assert!(!is_work_update("WinRAR 5.90 (64-bit)", "RARLab.WinRAR"));
    }
}

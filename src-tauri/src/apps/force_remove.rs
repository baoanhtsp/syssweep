//! Dọn phần mềm mà trình gỡ đã mất: thư mục cài, lối tắt và mục trong danh sách ứng dụng của Windows.
//! Thư mục vào Thùng rác, mục registry được sao lưu ra tệp .reg trước, nên lấy lại được cả hai.

use super::{collect_in_use_paths, folder_is_in_use, install_folders_of, read_uninstall_string, UNINSTALL_HIVES};
use crate::util::safe_delete::{delete_path, is_blocked, recycle_program_folder};
use crate::util::work::is_work_app;
use crate::util::{
    app_data_dir, command_exe, command_target_missing, ensure_same_account, env_path, is_admin, needs_admin, ps_quote,
    reg_enum_subkeys, reg_open_key, reg_query_string, run_powershell, run_tool, to_wide_null,
};
use crate::{tr, trs};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{RegDeleteTreeW, HKEY, KEY_WOW64_32KEY};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ForceRemovePlan {
    pub id: String,
    pub name: String,
    pub folder: Option<String>,
    /// Thư mục còn đó nhưng SysSweep giữ lại, kèm lý do.
    pub folder_kept: Option<String>,
    pub shortcuts: Vec<String>,
    pub requires_admin: bool,
}

struct Record {
    root: HKEY,
    /// Đường dẫn khóa, không kèm tên gốc.
    key: String,
    is_32bit: bool,
    name: String,
    location: String,
    uninstall: String,
}

fn find_record(id: &str) -> Result<Record, String> {
    let missing = || tr!("Phần mềm này không còn trong danh sách. Hãy bấm Làm mới.", "This app is no longer in the list. Click Refresh.");
    let (scope, key_name) = id.split_once("::").ok_or_else(missing)?;
    let (_, root, subkey, access) = UNINSTALL_HIVES.iter().find(|(label, ..)| *label == scope).ok_or_else(missing)?;
    if key_name.is_empty() || key_name.contains('\\') {
        return Err(missing());
    }
    let key = format!("{subkey}\\{key_name}");
    let app = reg_open_key(*root, &key, *access).ok_or_else(missing)?;
    let uninstall = read_uninstall_string(app.0).ok_or_else(missing)?;
    let name = reg_query_string(app.0, "DisplayName").unwrap_or_default().trim().to_string();
    if is_work_app(&name, &uninstall) {
        return Err(tr!("Đây là công cụ của dự án hoặc AI nên SysSweep giữ nguyên.", "This is a tool your projects or AI use, so SysSweep keeps it."));
    }
    if !command_target_missing(&uninstall) {
        return Err(tr!(
            "Trình gỡ của phần mềm này vẫn còn. Hãy dùng nút Gỡ cài đặt.",
            "This app still has its uninstaller. Use the Uninstall button."
        ));
    }
    Ok(Record {
        root: *root,
        key,
        is_32bit: access & KEY_WOW64_32KEY != 0,
        name,
        location: reg_query_string(app.0, "InstallLocation").unwrap_or_default(),
        uninstall,
    })
}

/// Thư mục riêng của phần mềm: chỗ cài ghi trong registry, không có thì nơi trình gỡ từng nằm.
fn own_folder(location: &str, uninstall: &str) -> Option<PathBuf> {
    let location = location.trim().trim_matches('"').trim_end_matches('\\');
    let from_location = (!location.is_empty()).then(|| PathBuf::from(location));
    let from_uninstaller = || command_exe(uninstall).and_then(|exe| Path::new(&exe).parent().map(Path::to_path_buf));
    from_location.filter(|p| p.is_dir()).or_else(|| from_uninstaller().filter(|p| p.is_dir()))
}

/// Tên trong Program Files mà nhiều phần mềm hoặc chính Windows dùng chung.
fn is_shared_folder(name: &str) -> bool {
    let name = name.to_lowercase();
    ["common", "python", "internet explorer", "windows", "microsoft", "dotnet", "modifiablewindowsapps", "reference assemblies", "nvidia", "intel", "amd", "realtek"]
        .iter()
        .any(|shared| name.starts_with(shared))
}

/// Tên thư mục có một chữ nào đó của tên phần mềm. Không khớp thì có thể là thư mục chứa chung, như
/// `D:\Phan mem`, mà bộ cài đặt trình gỡ vào.
fn carries_name(folder: &Path, app: &str) -> bool {
    let folder = folder.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    app.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|word| word.chars().count() >= 3 && folder.contains(word))
}

/// Lý do không đụng thư mục này; `None` là đưa vào Thùng rác được.
fn why_kept(folder: &Path, app: &str, program_files: &[PathBuf], others: &[String], in_use: &[String]) -> Option<&'static str> {
    let lower = folder.to_string_lossy().to_lowercase();
    let inside = program_files.iter().find_map(|root| {
        lower.strip_prefix(&format!("{}\\", root.to_string_lossy().to_lowercase())).map(str::to_string)
    });
    match &inside {
        Some(rest) if is_shared_folder(rest) => {
            return Some(trs!("nhiều phần mềm dùng chung thư mục này", "other apps share this folder"));
        }
        Some(_) => {}
        None if is_blocked(folder) => return Some(trs!("nằm trong vùng SysSweep giữ lại", "it is in a place SysSweep protects")),
        None => {}
    }
    if !carries_name(folder, app) {
        return Some(trs!("tên thư mục không giống tên phần mềm", "the folder name does not match the app"));
    }
    let prefix = format!("{lower}\\");
    if others.iter().any(|o| *o == lower || o.starts_with(&prefix)) {
        return Some(trs!("có phần mềm khác cài bên trong", "another app is installed inside it"));
    }
    if folder_is_in_use(folder, in_use) {
        return Some(trs!("có chương trình bên trong đang chạy hoặc được dùng", "a program inside it is running or in use"));
    }
    None
}

fn program_files() -> Vec<PathBuf> {
    ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"].into_iter().filter_map(env_path).collect()
}

/// Nơi phần mềm cài riêng cho người dùng. Cả thư mục này bị khóa vì chứa công cụ lập trình, nhưng
/// phần mềm của dự án đã được `is_offered` loại ra từ trước.
fn user_programs() -> Option<PathBuf> {
    env_path("LOCALAPPDATA").map(|d| d.join("Programs"))
}

/// Thư mục cài của các phần mềm khác còn trình gỡ.
fn other_folders(except: &Record) -> Vec<String> {
    let mut found = Vec::new();
    for (_, root, subkey, access) in UNINSTALL_HIVES {
        let Some(parent) = reg_open_key(root, subkey, access) else { continue };
        for name in reg_enum_subkeys(parent.0) {
            let key = format!("{subkey}\\{name}");
            let is_32bit = access & KEY_WOW64_32KEY != 0;
            if root == except.root && is_32bit == except.is_32bit && key == except.key {
                continue;
            }
            if let Some(app) = reg_open_key(root, &key, access) {
                let location = reg_query_string(app.0, "InstallLocation").unwrap_or_default();
                let location = location.trim().trim_matches('"').trim_end_matches('\\').to_lowercase();
                // Program Files bị luật chung bỏ qua nên lấy thẳng, khỏi sót phần mềm cài ở đó
                if !location.is_empty() {
                    found.push(location.clone());
                }
                found.extend(install_folders_of(&location, &read_uninstall_string(app.0).unwrap_or_default()));
            }
        }
    }
    found
}

/// Lối tắt trỏ vào thư mục cài, trong menu Start và màn hình nền.
fn shortcuts_into(folder: &Path) -> Result<Vec<String>, String> {
    let script = format!(
        r#"
$into = {}
$dirs = 'Programs','CommonPrograms','DesktopDirectory','CommonDesktopDirectory' | ForEach-Object {{ [Environment]::GetFolderPath($_) }} | Where-Object {{ $_ -and (Test-Path -LiteralPath $_) }}
$shell = New-Object -ComObject WScript.Shell
Get-ChildItem -LiteralPath $dirs -Filter *.lnk -Recurse -ErrorAction SilentlyContinue | ForEach-Object {{
    if ($shell.CreateShortcut($_.FullName).TargetPath.StartsWith($into, 'OrdinalIgnoreCase')) {{ $_.FullName }}
}}"#,
        ps_quote(&format!("{}\\", folder.to_string_lossy().trim_end_matches('\\')))
    );
    Ok(run_powershell(&script)?.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect())
}

fn make_plan(id: &str, record: &Record) -> Result<ForceRemovePlan, String> {
    let folder = own_folder(&record.location, &record.uninstall);
    let kept = match &folder {
        Some(folder) => why_kept(folder, &record.name, &program_files().into_iter().chain(user_programs()).collect::<Vec<_>>(), &other_folders(record), &collect_in_use_paths(false)?),
        None => None,
    };
    let removable = folder.as_ref().filter(|_| kept.is_none());
    let in_program_files = removable.is_some_and(|f| {
        program_files().iter().any(|root| f.to_string_lossy().to_lowercase().starts_with(&root.to_string_lossy().to_lowercase()))
    });
    Ok(ForceRemovePlan {
        id: id.to_string(),
        name: record.name.clone(),
        shortcuts: removable.map_or(Ok(Vec::new()), |f| shortcuts_into(f))?,
        folder: removable.map(|f| f.to_string_lossy().to_string()),
        folder_kept: folder.zip(kept).map(|(f, why)| format!("{} ({why})", f.to_string_lossy())),
        requires_admin: in_program_files || !id.starts_with("HKCU::"),
    })
}

pub fn plan_force_remove(id: String) -> Result<ForceRemovePlan, String> {
    make_plan(&id, &find_record(&id)?)
}

/// Sao lưu mục registry ra tệp .reg; trả đường dẫn tệp.
fn back_up(record: &Record) -> Result<PathBuf, String> {
    let failed = || tr!("Không sao lưu được mục registry nên chưa xóa gì.", "Could not back up the registry entry, so nothing was removed.");
    let dir = app_data_dir()?.join("da-go");
    fs::create_dir_all(&dir).map_err(|_| failed())?;
    let safe: String = record.name.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).take(60).collect();
    let file = dir.join(format!("{safe}-{}.reg", chrono::Local::now().format("%Y%m%d-%H%M%S")));
    let root = if record.root == windows_sys::Win32::System::Registry::HKEY_CURRENT_USER { "HKCU" } else { "HKLM" };
    let view = if record.is_32bit { "/reg:32" } else { "/reg:64" };
    let done = run_tool(
        Path::new("reg.exe"),
        &["export", &format!("{root}\\{}", record.key), &file.to_string_lossy(), "/y", view],
        Duration::from_secs(30),
    )?;
    if done.code == 0 && fs::metadata(&file).is_ok_and(|m| m.len() > 0) { Ok(file) } else { Err(failed()) }
}

fn delete_record(record: &Record) -> Result<(), String> {
    let (parent, name) = record.key.rsplit_once('\\').unwrap_or_default();
    let view = if record.is_32bit { KEY_WOW64_32KEY } else { windows_sys::Win32::System::Registry::KEY_WOW64_64KEY };
    let access = windows_sys::Win32::System::Registry::KEY_ALL_ACCESS | view;
    let code = match reg_open_key(record.root, parent, access) {
        Some(key) => unsafe { RegDeleteTreeW(key.0, to_wide_null(name).as_ptr()) },
        None => 5,
    };
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(tr!("Không bỏ được phần mềm khỏi danh sách của Windows (mã lỗi {code}).", "Could not remove the app from the Windows list (error code {code})."))
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmedPlan {
    pub folder: Option<String>,
    pub shortcuts: Vec<String>,
}

/// `confirmed` là những gì người dùng đã thấy. Kế hoạch được lập lại; khác đi thì không làm.
pub fn force_remove(id: String, confirmed: ConfirmedPlan) -> Result<String, String> {
    if id.starts_with("HKCU::") {
        ensure_same_account()?;
    }
    let record = find_record(&id)?;
    let plan = make_plan(&id, &record)?;
    if plan.folder != confirmed.folder || plan.shortcuts != confirmed.shortcuts {
        return Err(tr!("Danh sách vừa thay đổi so với lúc bạn xem nên chưa xóa gì. Hãy thử lại.", "The list changed after you reviewed it, so nothing was removed. Try again."));
    }
    if plan.requires_admin && !is_admin() {
        return Err(needs_admin(tr!("Gỡ phần mềm này cần quyền Admin.", "Removing this app needs Admin rights.")));
    }
    let backup = back_up(&record)?;
    if let Some(folder) = &plan.folder {
        // Thư mục trước, mục trong danh sách sau: hỏng giữa chừng thì phần mềm vẫn còn đó để làm lại
        recycle_program_folder(Path::new(folder))?;
    }
    let kept_shortcuts = plan.shortcuts.iter().filter(|s| delete_path(Path::new(s), false).files == 0).count();
    delete_record(&record)?;
    let backup = backup.display();
    Ok(if kept_shortcuts > 0 {
        tr!(
            "Đã gỡ. Còn {kept_shortcuts} lối tắt chưa xóa được. Bản sao lưu registry: {backup}",
            "Removed. {kept_shortcuts} shortcuts could not be deleted. Registry backup: {backup}"
        )
    } else {
        tr!("Đã gỡ, thư mục nằm trong Thùng rác. Bản sao lưu registry: {backup}", "Removed. The folder is in the Recycle Bin. Registry backup: {backup}")
    })
}

/// Trình gỡ đã mất và không phải công cụ của dự án.
pub(super) fn is_offered(name: &str, uninstall: &str) -> bool {
    command_target_missing(uninstall) && !is_work_app(name, uninstall)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_or_occupied_folders_are_kept() {
        let roots = [PathBuf::from(r"C:\Program Files")];
        let kept = |folder: &str, others: &[&str], used: &[&str]| {
            let own = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
            why_kept(Path::new(folder), "Ve Hinh VeHinh Hang Office", &roots, &own(others), &own(used)).is_some()
        };
        assert!(!kept(r"C:\Program Files\VeHinh", &[], &[]));
        assert!(!kept(r"C:\Program Files\VeHinh", &[r"c:\program files\vehinh2"], &[]));
        assert!(kept(r"C:\Program Files\Common Files\VeHinh", &[], &[]));
        assert!(kept(r"C:\Program Files\Microsoft Office", &[], &[]));
        assert!(kept(r"C:\Program Files\Hang", &[r"c:\program files\hang\khac"], &[]));
        assert!(kept(r"C:\Program Files\VeHinh", &[], &[r"c:\program files\vehinh\nen.exe"]));
        assert!(kept(r"C:\Program Files", &[], &[]), "chính Program Files nằm trong vùng khóa");
        assert!(kept(r"C:\Windows\VeHinh", &[], &[]));
        assert!(kept(r"D:\Phan mem", &[], &[]), "thư mục chứa chung");
    }

    #[test]
    fn an_apps_own_shortcut_does_not_keep_its_folder() {
        let (all, without) = (collect_in_use_paths(true).unwrap(), collect_in_use_paths(false).unwrap());
        assert!(all.len() > without.len(), "máy nào cũng có lối tắt trong menu Start");
        let me = std::env::current_exe().unwrap().to_string_lossy().to_lowercase();
        assert!(without.contains(&me), "tiến trình đang chạy vẫn tính là đang dùng");
    }

    #[test]
    fn the_folder_comes_from_the_record_or_the_old_uninstaller() {
        let base = std::env::temp_dir().join(format!("SysSweepThu-go-{}", std::process::id()));
        let (named, near) = (base.join("Ten"), base.join("Canh"));
        fs::create_dir_all(&named).unwrap();
        fs::create_dir_all(&near).unwrap();
        let uninstall = format!("\"{}\"", near.join("unins000.exe").display());
        let lower = |p: PathBuf| p.to_string_lossy().to_lowercase();
        assert_eq!(own_folder(&format!("\"{}\\\"", named.display()), &uninstall).map(lower), Some(lower(named)));
        assert_eq!(own_folder("", &uninstall).map(lower), Some(lower(near)));
        assert_eq!(own_folder(r"C:\KhongCo\SysSweepThu", ""), None);
        fs::remove_dir_all(&base).unwrap();
    }
}

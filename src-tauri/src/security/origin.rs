//! Tiến trình thuộc phần mềm nào đã cài, và chỗ để tệp có được Windows bảo vệ không.

use crate::apps::{split_uninstall_cmd, UNINSTALL_HIVES};
use crate::util::{
    env_path, is_admin, reg_enum_subkeys, reg_open_key, reg_query_string, reg_read_string_path,
    windows_dir,
};
use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use windows_sys::Win32::Storage::FileSystem::{FILE_ADD_FILE, FILE_FLAG_BACKUP_SEMANTICS};
use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    /// Phần mềm cài cho cả máy, tệp nằm trong Program Files.
    Installed,
    /// Trùng thư mục của một phần mềm đã cài nhưng ai cũng sửa được tệp.
    Loose,
    #[default]
    Unknown,
}

struct InstalledApp {
    name: String,
    /// Chữ thường, không có dấu `\` ở cuối.
    folder: String,
    machine_wide: bool,
}

/// Danh sách phần mềm đã cài, đọc một lần cho cả lượt kiểm tra.
#[derive(Default)]
pub struct InstalledApps {
    apps: Vec<InstalledApp>,
    program_files: Vec<String>,
}

fn normalize(path: &str) -> String {
    path.trim().trim_matches('"').replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

fn is_inside(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('\\'))
}

fn parent(file: &str) -> Option<String> {
    file.rsplit_once('\\').map(|(dir, _)| dir.to_string())
}

/// Thư mục của phần mềm theo ba chỗ nó khai với Windows. Có phần mềm khai `InstallLocation`
/// là tệp chạy, có phần mềm bỏ trống và chỉ để lại biểu tượng hoặc trình gỡ.
fn declared_folders(location: &str, icon: &str, uninstall: &str) -> Vec<String> {
    let location = normalize(location);
    let icon = icon.rsplit_once(',').map_or(icon, |(file, _)| file);
    let uninstaller = split_uninstall_cmd(uninstall).map(|(exe, _)| exe).unwrap_or_default();
    [
        if location.ends_with(".exe") { parent(&location) } else { Some(location) },
        parent(&normalize(icon)),
        parent(&normalize(&uninstaller)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

impl InstalledApps {
    pub fn read() -> Self {
        let program_files: Vec<String> = ["ProgramFilesDir", "ProgramFilesDir (x86)"]
            .iter()
            .filter_map(|value| {
                reg_read_string_path(
                    HKEY_LOCAL_MACHINE,
                    r"SOFTWARE\Microsoft\Windows\CurrentVersion",
                    value,
                )
            })
            .collect();
        let shared: Vec<String> =
            ["USERPROFILE", "LOCALAPPDATA", "APPDATA", "ProgramData", "PUBLIC", "TEMP"]
                .iter()
                .filter_map(|var| env_path(var))
                .chain(env_path("LOCALAPPDATA").map(|p| p.join("Programs")))
                .chain([windows_dir(), windows_dir().join("System32"), windows_dir().join("SysWOW64")])
                .map(|p| p.to_string_lossy().into_owned())
                .collect();

        let mut declared = Vec::new();
        for (_, root, subkey, access) in UNINSTALL_HIVES {
            let Some(parent_key) = reg_open_key(root, subkey, access) else {
                continue;
            };
            for key_name in reg_enum_subkeys(parent_key.0) {
                let Some(key) = reg_open_key(root, &format!("{subkey}\\{key_name}"), access) else {
                    continue;
                };
                let read = |value| reg_query_string(key.0, value).unwrap_or_default();
                let name = read("DisplayName").trim().to_string();
                if name.is_empty() {
                    continue;
                }
                let folders = declared_folders(
                    &read("InstallLocation"),
                    &read("DisplayIcon"),
                    &read("UninstallString"),
                );
                declared.push((name, folders, root == HKEY_LOCAL_MACHINE));
            }
        }
        // Bản chạy ngay mở bằng quyền Admin tự chép mình vào đây nên không có trong danh sách cài.
        let own: Vec<String> =
            program_files.iter().map(|p| normalize(&format!(r"{p}\SysSweep Portable"))).collect();
        declared.push(("SysSweep".to_string(), own, true));
        Self::new(declared, &program_files, &shared)
    }

    /// Bỏ thư mục dùng chung (Program Files, hồ sơ người dùng...): khai cả vùng đó thì
    /// không nói lên tệp thuộc phần mềm nào.
    fn new(
        declared: Vec<(String, Vec<String>, bool)>,
        program_files: &[String],
        shared: &[String],
    ) -> Self {
        let program_files: Vec<String> = program_files.iter().map(|p| normalize(p)).collect();
        let shared: Vec<String> = shared.iter().map(|p| normalize(p)).collect();
        let apps = declared
            .into_iter()
            .flat_map(|(name, folders, machine_wide)| {
                folders.into_iter().map(move |folder| InstalledApp {
                    name: name.clone(),
                    folder,
                    machine_wide,
                })
            })
            .filter(|app| {
                app.folder.contains('\\')
                    && !program_files
                        .iter()
                        .chain(&shared)
                        .any(|s| *s == app.folder || is_inside(s, &app.folder))
            })
            .collect();
        Self { apps, program_files }
    }

    /// Tên phần mềm (rỗng khi không rõ) và nguồn gốc. `open_to_all`: người dùng thường ghi
    /// được vào thư mục chứa tệp.
    pub fn origin_of(&self, path: &str, open_to_all: impl Fn(&Path) -> bool) -> (String, Origin) {
        let low = normalize(path);
        // Thư mục lồng nhau thì lấy phần mềm khai sát tệp nhất; bằng nhau thì ưu tiên cài cho cả máy.
        let Some(app) = self
            .apps
            .iter()
            .filter(|a| is_inside(&low, &a.folder))
            .max_by_key(|a| (a.folder.len(), a.machine_wide))
        else {
            return (String::new(), Origin::Unknown);
        };
        let protected = app.machine_wide
            && self.program_files.iter().any(|p| is_inside(&low, p))
            && !Path::new(path).parent().is_some_and(open_to_all);
        (app.name.clone(), if protected { Origin::Installed } else { Origin::Loose })
    }
}

/// Thử mở thư mục với quyền thêm tệp, không tạo gì. Đang chạy bằng quyền Admin thì phép thử
/// luôn thành công nên bỏ qua.
pub fn writable_without_admin(folder: &Path) -> bool {
    !is_admin()
        && OpenOptions::new()
            .access_mode(FILE_ADD_FILE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(folder)
            .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apps() -> InstalledApps {
        let app = |name: &str, location: &str, icon: &str, uninstall: &str, machine| {
            (name.to_string(), declared_folders(location, icon, uninstall), machine)
        };
        InstalledApps::new(
            vec![
                app("Git", r"C:\Program Files\Git\", "", r#""C:\Program Files\Git\unins000.exe""#, true),
                app("OBS Studio", "", r"C:\Program Files\obs-studio\bin\64bit\obs64.exe,0", "", true),
                app("Drive", r"C:\Program Files\Google\Drive\1.0\Drive.exe", "", "", true),
                app("Laragon", r"C:\laragon\", "", "", true),
                app("Tham Lam", r"C:\Program Files", "", r"C:\Windows\System32\msiexec.exe /X{1}", true),
                app("Cả ổ", r"C:\", "", "", true),
                app("Giả Git", r"C:\Program Files\Git\usr", "", "", false),
                app("Cả hồ sơ", r"C:\Users\An\AppData\Local", "", "", false),
                app("Riêng", r"C:\Users\An\AppData\Local\Programs\Rieng", "", "", false),
            ],
            &[r"C:\Program Files".into(), r"C:\Program Files (x86)".into()],
            &[
                r"C:\Users\An".into(),
                r"C:\Users\An\AppData\Local".into(),
                r"C:\Users\An\AppData\Local\Programs".into(),
                r"C:\Windows\System32".into(),
            ],
        )
    }

    #[test]
    fn a_file_is_matched_to_the_app_that_installed_it() {
        let apps = apps();
        let origin = |path| apps.origin_of(path, |_| false);
        let is = |name: &str, origin| (name.to_string(), origin);
        assert_eq!(origin(r"C:\Program Files\Git\bin\bash.exe"), is("Git", Origin::Installed));
        assert_eq!(origin(r"c:\program files\GIT\git-cmd.exe"), is("Git", Origin::Installed));
        assert_eq!(origin(r"C:\Program Files\obs-studio\bin\64bit\x.exe"), is("OBS Studio", Origin::Installed));
        assert_eq!(origin(r"C:\Program Files\Google\Drive\1.0\y.exe"), is("Drive", Origin::Installed));
        assert_eq!(origin(r"C:\laragon\bin\mysqld.exe"), is("Laragon", Origin::Loose));
        assert_eq!(origin(r"C:\Users\An\AppData\Local\Programs\Rieng\r.exe"), is("Riêng", Origin::Loose));
        // Phần mềm khai trong vùng của người dùng không được tự nhận là an toàn.
        assert_eq!(origin(r"C:\Program Files\Git\usr\bin\bash.exe"), is("Giả Git", Origin::Loose));
        // Tên thư mục giống nhau phần đầu, hoặc khai cả vùng dùng chung, thì không tính.
        for path in [
            r"C:\Program Files\GitGia\a.exe",
            r"C:\Program Files\La\a.exe",
            r"C:\Users\An\AppData\Local\la.exe",
            r"C:\Windows\System32\la.exe",
            r"D:\tool\a.exe",
        ] {
            assert_eq!(origin(path), is("", Origin::Unknown), "{path}");
        }
    }

    #[test]
    fn a_folder_anyone_can_write_to_is_not_protected() {
        let (name, origin) = apps().origin_of(r"C:\Program Files\Git\bin\bash.exe", |_| true);
        assert_eq!((name.as_str(), origin), ("Git", Origin::Loose));

        let dir = std::env::temp_dir().join(format!("syssweep-origin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(writable_without_admin(&dir), !is_admin());
        assert!(!writable_without_admin(&dir.join("khong-co")));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "phép thử không được tạo tệp");
        std::fs::remove_dir(&dir).unwrap();
        assert!(!writable_without_admin(&windows_dir().join("System32")));
    }

    /// Chỉ đọc danh sách phần mềm thật của máy.
    #[test]
    fn installed_apps_are_read_on_this_machine() {
        let apps = InstalledApps::read();
        assert!(!apps.program_files.is_empty());
        let own = format!(r"{}\SysSweep Portable\1.0.0\syssweep.exe", apps.program_files[0]);
        assert_eq!(apps.origin_of(&own, |_| false), ("SysSweep".to_string(), Origin::Installed));
        assert!(apps.apps.iter().all(|a| !apps.program_files.contains(&a.folder)));
    }
}

//! Theo dõi lúc cài đặt: ghi lại máy trước khi cài, cài xong thì so để biết bộ cài đã thêm những gì.
//! Chỉ đọc; không chạy bộ cài thay người dùng.

use super::list_win32_apps;
use crate::optimizer::watch::{current_items, AutostartChange};
use crate::tr;
use crate::util::{app_data_dir, env_path, now_iso};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Before {
    at: String,
    apps: BTreeSet<String>,
    folders: BTreeSet<String>,
    autostart: BTreeSet<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallChanges {
    pub started_at: String,
    pub apps: Vec<String>,
    pub folders: Vec<String>,
    pub autostart: Vec<AutostartChange>,
}

fn saved_path() -> Result<PathBuf, String> {
    Ok(app_data_dir()?.join("install-watch.json"))
}

/// Thư mục con trực tiếp của những nơi bộ cài hay đặt tệp, và lối tắt trên màn hình nền.
fn watched_entries() -> BTreeSet<String> {
    let mut roots: Vec<PathBuf> = ["ProgramFiles", "ProgramFiles(x86)", "ProgramData", "LOCALAPPDATA", "APPDATA"]
        .into_iter()
        .filter_map(env_path)
        .collect();
    roots.extend(env_path("LOCALAPPDATA").map(|d| d.join("Programs")));
    roots.extend(env_path("USERPROFILE").map(|d| d.join("Desktop")));
    roots.extend(env_path("PUBLIC").map(|d| d.join("Desktop")));
    roots.extend(env_path("SystemDrive").map(|d| PathBuf::from(format!("{}\\", d.display()))));
    roots
        .iter()
        .flat_map(|root| fs::read_dir(root).into_iter().flatten().flatten())
        .map(|e| e.path().to_string_lossy().to_string())
        .collect()
}

fn look() -> Result<(BTreeSet<String>, BTreeSet<String>, Vec<AutostartChange>), String> {
    let apps = list_win32_apps()?.into_iter().map(|a| format!("{} {}", a.name, a.version).trim().to_string()).collect();
    Ok((apps, watched_entries(), current_items()?))
}

/// Mốc đang chờ so; `None` là chưa bắt đầu theo dõi.
pub fn install_watch_started() -> Result<Option<String>, String> {
    Ok(fs::read_to_string(saved_path()?).ok().and_then(|s| serde_json::from_str::<Before>(&s).ok()).map(|b| b.at))
}

pub fn start_install_watch() -> Result<String, String> {
    let (apps, folders, autostart) = look()?;
    let before = Before { at: now_iso(), apps, folders, autostart: autostart.into_iter().map(|i| i.key).collect() };
    let failed = |e: String| tr!("Không lưu được mốc trước khi cài: {e}", "Could not save the state before installing: {e}");
    fs::write(saved_path()?, serde_json::to_string(&before).map_err(|e| failed(e.to_string()))?)
        .map_err(|e| failed(e.to_string()))?;
    Ok(before.at)
}

fn compare(before: Before, apps: BTreeSet<String>, folders: BTreeSet<String>, autostart: Vec<AutostartChange>) -> InstallChanges {
    let known = before.autostart;
    InstallChanges {
        started_at: before.at,
        apps: apps.difference(&before.apps).cloned().collect(),
        folders: folders.difference(&before.folders).cloned().collect(),
        autostart: autostart.into_iter().filter(|i| !known.contains(&i.key)).collect(),
    }
}

pub fn check_install_watch() -> Result<InstallChanges, String> {
    let before: Before = fs::read_to_string(saved_path()?)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .ok_or_else(|| tr!("Chưa bắt đầu theo dõi. Hãy bấm Bắt đầu trước khi cài.", "Not started yet. Click Start before you install."))?;
    let (apps, folders, autostart) = look()?;
    Ok(compare(before, apps, folders, autostart))
}

pub fn stop_install_watch() -> Result<(), String> {
    match fs::remove_file(saved_path()?) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(tr!("Không bỏ được mốc theo dõi: {e}", "Could not clear the saved state: {e}"))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_the_installer_added_is_listed() {
        let set = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>();
        let auto = |key: &str| AutostartChange { key: key.into(), kind: "tasks".into(), name: key.into(), command: String::new(), changed: false };
        let before = Before { at: "x".into(), apps: set(&["A 1"]), folders: set(&[r"C:\A"]), autostart: set(&["a"]) };
        let found = compare(before, set(&["A 1", "B 2"]), set(&[r"C:\B"]), vec![auto("a"), auto("b")]);
        assert_eq!((found.apps, found.folders), (vec!["B 2".to_string()], vec![r"C:\B".to_string()]));
        assert_eq!(found.autostart.len(), 1);
    }
}

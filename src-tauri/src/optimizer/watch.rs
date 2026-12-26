//! Canh mục mới tự chạy: khởi động cùng Windows, dịch vụ, tác vụ hẹn giờ. Mỗi lần mở SysSweep thì so với
//! những gì người dùng đã xem. Đây không phải trình diệt virus: chỉ báo có gì mới, không nói tốt hay xấu.

use super::{list_startup_items, list_third_party_services, list_third_party_tasks};
use crate::tr;
use crate::util::app_data_dir;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutostartChange {
    pub key: String,
    /// startup | services | tasks: cũng là tên thẻ trong trang Tối ưu Windows.
    pub kind: String,
    pub name: String,
    pub command: String,
    /// `true`: tên cũ nhưng chạy tệp khác.
    pub changed: bool,
}

/// khóa → lệnh chạy, đều đã bỏ số
type Known = BTreeMap<String, String>;

static BASELINE: Mutex<()> = Mutex::new(());

/// Bỏ số và mã GUID: phần mềm hay đổi số phiên bản trong tên tác vụ, đường dẫn mỗi lần cập nhật.
fn steady(text: &str) -> String {
    let mut out = String::new();
    let mut in_id = false;
    for c in text.to_lowercase().chars() {
        match c {
            '{' => in_id = true,
            '}' => in_id = false,
            _ if in_id || c.is_ascii_digit() => {}
            _ => out.push(c),
        }
    }
    // "1.10.2" và "1.9" đều còn lại vài dấu chấm
    while out.contains("..") {
        out = out.replace("..", ".");
    }
    out
}

fn item(kind: &str, id: &str, name: &str, command: &str) -> AutostartChange {
    AutostartChange {
        key: format!("{kind}|{}", steady(id)),
        kind: kind.to_string(),
        name: name.to_string(),
        command: command.to_string(),
        changed: false,
    }
}

pub(crate) fn current_items() -> Result<Vec<AutostartChange>, String> {
    let (startup, services, tasks) = std::thread::scope(|s| {
        let services = s.spawn(list_third_party_services);
        let tasks = s.spawn(list_third_party_tasks);
        (list_startup_items(), services.join(), tasks.join())
    });
    let broken = || tr!("Không đọc được danh sách tự chạy", "Could not read the list of things that start by themselves");
    let mut items: Vec<AutostartChange> = startup?.iter().map(|i| item("startup", &i.id, &i.name, &i.command)).collect();
    items.extend(
        services.map_err(|_| broken())??.iter().map(|s| item("services", &s.name, &s.display_name, &s.path_name)),
    );
    items.extend(
        tasks
            .map_err(|_| broken())??
            .iter()
            .map(|t| item("tasks", &format!("{}{}", t.task_path, t.task_name), &t.task_name, &t.action)),
    );
    Ok(items)
}

fn compare(known: &Known, now: Vec<AutostartChange>) -> Vec<AutostartChange> {
    let mut found: Vec<AutostartChange> = now
        .into_iter()
        .filter_map(|mut i| match known.get(&i.key) {
            None => Some(i),
            Some(command) if *command != steady(&i.command) => {
                i.changed = true;
                Some(i)
            }
            Some(_) => None,
        })
        .collect();
    found.sort_by(|a, b| a.key.cmp(&b.key));
    found.dedup_by(|a, b| a.key == b.key);
    found
}

fn baseline_path() -> Result<PathBuf, String> {
    Ok(app_data_dir()?.join("autostart-known.json"))
}

fn save(known: &Known) -> Result<(), String> {
    let failed = |e: String| tr!("Không ghi được danh sách đã xem: {e}", "Could not save the reviewed list: {e}");
    let path = baseline_path()?;
    let temp = path.with_extension("tmp");
    fs::write(&temp, serde_json::to_string(known).map_err(|e| failed(e.to_string()))?)
        .and_then(|()| fs::rename(&temp, &path))
        .map_err(|e| failed(e.to_string()))
}

fn load() -> Result<Option<Known>, String> {
    Ok(fs::read_to_string(baseline_path()?).ok().and_then(|s| serde_json::from_str(&s).ok()))
}

pub fn autostart_changes() -> Result<Vec<AutostartChange>, String> {
    let now = current_items()?;
    let _lock = BASELINE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut known) = load()? else {
        // Lần đầu: những gì đang có coi như đã biết
        save(&now.iter().map(|i| (i.key.clone(), steady(&i.command))).collect())?;
        return Ok(Vec::new());
    };
    // Mục đã gỡ thì quên luôn, để lần sau quay lại vẫn được báo
    let before = known.len();
    known.retain(|key, _| now.iter().any(|i| i.key == *key));
    if known.len() != before {
        save(&known)?;
    }
    Ok(compare(&known, now))
}

/// Người dùng bấm "Đã xem" cho đúng những mục đang hiện.
pub fn accept_autostart(items: Vec<AutostartChange>) -> Result<(), String> {
    let _lock = BASELINE.lock().unwrap_or_else(|e| e.into_inner());
    let mut known = load()?.unwrap_or_default();
    known.extend(items.into_iter().map(|i| (i.key, steady(&i.command))));
    save(&known)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_new_or_rerouted_items_are_reported() {
        let known: Known = [item("startup", "HKCU::Zalo", "Zalo", r"C:\Zalo\zalo.exe"), item("tasks", r"\Update131.0.1", "", "u.exe 131")]
            .iter()
            .map(|i| (i.key.clone(), steady(&i.command)))
            .collect();
        let now = vec![
            item("startup", "HKCU::Zalo", "Zalo", r"C:\Temp\la.exe"),
            item("tasks", r"\Update132.0.45", "", "u.exe 132"),
            item("services", "LaService", "Lạ", "la.exe"),
        ];
        let found = compare(&known, now);
        let names: Vec<_> = found.iter().map(|i| (i.name.as_str(), i.changed)).collect();
        assert_eq!(names, [("Lạ", false), ("Zalo", true)], "đổi số phiên bản thì không báo");
    }

    #[test]
    fn versions_and_ids_do_not_matter() {
        assert_eq!(steady(r"C:\App\1.10.2\a.exe"), steady(r"C:\App\1.9\a.exe"));
        assert_eq!(steady("Job{AB-12}"), steady("job{CD-34}"));
        assert_ne!(steady("a.exe"), steady("b.exe"));
    }
}

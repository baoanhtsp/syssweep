//! Dấu vết sử dụng máy: vừa mở tệp nào, gõ gì, xem trang nào. Chỉ đếm chứ không gửi tên tệp hay địa chỉ
//! trang lên giao diện. Không có mục cookie, phiên đăng nhập hay mật khẩu.

use crate::cleaner::{open_app, running_names};
use crate::util::safe_delete::{delete_browser_history, delete_path, goes_through_link};
use crate::util::sqlite::Db;
use crate::util::{
    ensure_exclusions_ready, ensure_same_account, env_path, is_excluded_path, is_reparse_point, reg_enum_subkeys,
    reg_open_key, run_powershell, RegKeyGuard,
};
use crate::{tr, trs};
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::Storage::FileSystem::DELETE;
use windows_sys::Win32::System::DataExchange::{CloseClipboard, CountClipboardFormats, EmptyClipboard, OpenClipboard};
use windows_sys::Win32::System::Registry::{
    RegDeleteTreeW, RegQueryInfoKeyW, RegQueryValueExW, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE,
};

const EXPLORER: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer";
/// Mục người dùng ghim ở Truy cập nhanh nằm trong tệp này, không bao giờ xóa.
const QUICK_ACCESS_PINS: &str = "f01b4d95cf55d32a.automaticdestinations-ms";
/// Danh sách tệp gần đây của File Explorer, cùng thư mục với menu thanh tác vụ.
const EXPLORER_RECENT: &str = "5f7b5f1e01b83767.automaticdestinations-ms";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrivacyTrace {
    pub id: String,
    /// windows | browser
    pub group: &'static str,
    pub name: &'static str,
    /// Tên hồ sơ trình duyệt, chỉ có khi trình duyệt có nhiều hồ sơ.
    pub profile: Option<String>,
    pub note: &'static str,
    /// Điều mất nếu xóa.
    pub loses: &'static str,
    /// `None` là không đếm được.
    pub count: Option<u64>,
    /// Trình duyệt đang mở, phải đóng rồi mới xóa được.
    pub open_app: Option<String>,
    pub icon_source: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TraceResult {
    pub name: String,
    pub error: Option<String>,
}

/// Dấu vết của Windows: vài khóa registry, vài tệp, hoặc cả hai.
struct Trace {
    id: &'static str,
    keys: &'static [&'static str],
    files: fn(&Places) -> Vec<PathBuf>,
}

const TRACES: [Trace; 6] = [
    Trace { id: "recent_files", keys: &["RecentDocs"], files: recent_files },
    Trace { id: "jump_lists", keys: &[], files: jump_lists },
    Trace { id: "run_box", keys: &["RunMRU"], files: no_files },
    Trace { id: "address_bar", keys: &["TypedPaths"], files: no_files },
    Trace { id: "file_search", keys: &["WordWheelQuery"], files: no_files },
    Trace {
        id: "file_dialogs",
        keys: &[r"ComDlg32\OpenSavePidlMRU", r"ComDlg32\LastVisitedPidlMRU", r"ComDlg32\LastVisitedPidlMRULegacy"],
        files: no_files,
    },
];

/// (tên, nó là gì, mất gì)
fn texts(id: &str) -> (&'static str, &'static str, &'static str) {
    match id {
        "recent_files" => (
            trs!("Tệp mở gần đây", "Recently opened files"),
            trs!("Danh sách tệp gần đây trong File Explorer và menu Start", "The recent files list in File Explorer and Start"),
            trs!("Mất danh sách tệp gần đây. Tệp thật và mục đã ghim ở Truy cập nhanh giữ nguyên.", "The recent files list is lost. Your files and items pinned to Quick access are kept."),
        ),
        "jump_lists" => (
            trs!("Menu chuột phải trên thanh tác vụ", "Taskbar right-click menus"),
            trs!("Tệp và thư mục từng phần mềm mở gần đây", "Files and folders each app opened recently"),
            trs!("Mất danh sách gần đây trong menu của từng phần mềm, cả mục bạn đã ghim trong menu đó. Phần mềm ghim trên thanh tác vụ giữ nguyên.", "The recent list in each app's menu is lost, including items you pinned inside that menu. Apps pinned to the taskbar are kept."),
        ),
        "run_box" => (
            trs!("Hộp Run", "Run box"),
            trs!("Lệnh đã gõ trong hộp Windows + R", "Commands typed in the Windows + R box"),
            trs!("Mất các lệnh đã gõ, lần sau phải gõ lại đủ.", "The typed commands are lost. Next time you type them in full."),
        ),
        "address_bar" => (
            trs!("Thanh địa chỉ của File Explorer", "File Explorer address bar"),
            trs!("Đường dẫn thư mục bạn đã gõ. Nên đóng các cửa sổ thư mục trước khi xóa", "Folder paths you typed. Close open folder windows before clearing"),
            trs!("Mất các đường dẫn đã gõ. Thư mục giữ nguyên.", "The typed paths are lost. The folders are kept."),
        ),
        "file_search" => (
            trs!("Ô tìm kiếm của File Explorer", "File Explorer search box"),
            trs!("Từ bạn đã tìm trong cửa sổ thư mục", "Words you searched for in folder windows"),
            trs!("Mất các từ đã tìm.", "The searched words are lost."),
        ),
        "file_dialogs" => (
            trs!("Hộp Mở và Lưu tệp", "Open and Save windows"),
            trs!("Tệp đã chọn và thư mục dùng lần cuối của từng phần mềm", "Files you picked and the last folder each app used"),
            trs!("Mất danh sách tệp đã chọn. Lần sau hộp thoại mở ở thư mục mặc định.", "The list of picked files is lost. Next time the window opens in the default folder."),
        ),
        "clipboard" => (
            trs!("Nội dung đã sao chép", "Clipboard"),
            trs!("Thứ đang sao chép và danh sách Windows + V", "What is copied now and the Windows + V list"),
            trs!("Mất mọi thứ đã sao chép mà chưa dán. Mục bạn đã ghim trong Windows + V giữ nguyên.", "Everything copied but not pasted is lost. Items you pinned in Windows + V are kept."),
        ),
        _ => (
            "",
            trs!("Các trang đã mở", "Pages you visited"),
            trs!("Mất lịch sử xem trang, danh sách tải xuống và gợi ý ở ô địa chỉ. Tệp đã tải, dấu trang, mật khẩu và đăng nhập giữ nguyên. Đang bật đồng bộ thì lịch sử lưu trên tài khoản vẫn còn.", "Browsing history, the download list and address bar suggestions are lost. Downloaded files, bookmarks, passwords and sign-ins are kept. If sync is on, history saved in your account stays there."),
        ),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Engine {
    Chromium,
    Firefox,
}

struct Browser {
    id: &'static str,
    name: &'static str,
    engine: Engine,
    exe: &'static [&'static str],
    /// (nằm trong Roaming, thư mục chứa các hồ sơ)
    homes: &'static [(bool, &'static str)],
}

const fn chromium(id: &'static str, name: &'static str, exe: &'static [&'static str], homes: &'static [(bool, &'static str)]) -> Browser {
    Browser { id, name, engine: Engine::Chromium, exe, homes }
}

const BROWSERS: [Browser; 7] = [
    chromium("chrome", "Google Chrome", &["chrome.exe"], &[(false, r"Google\Chrome\User Data")]),
    chromium("edge", "Microsoft Edge", &["msedge.exe"], &[(false, r"Microsoft\Edge\User Data")]),
    chromium("brave", "Brave", &["brave.exe"], &[(false, r"BraveSoftware\Brave-Browser\User Data")]),
    chromium("coccoc", "Coc Coc", &["browser.exe", "coccoc.exe"], &[(false, r"CocCoc\Browser\User Data")]),
    chromium(
        "opera",
        "Opera",
        &["opera.exe"],
        &[(true, r"Opera Software\Opera Stable"), (true, r"Opera Software\Opera GX Stable")],
    ),
    chromium("vivaldi", "Vivaldi", &["vivaldi.exe"], &[(false, r"Vivaldi\User Data")]),
    Browser {
        id: "firefox",
        name: "Mozilla Firefox",
        engine: Engine::Firefox,
        exe: &["firefox.exe"],
        homes: &[
            (true, r"Mozilla\Firefox\Profiles"),
            (false, r"Packages\Mozilla.Firefox_n80bbvh6b1yt2\LocalCache\Roaming\Mozilla\Firefox\Profiles"),
        ],
    },
];

const CHROMIUM_FILES: [&str; 6] =
    ["History", "Top Sites", "Shortcuts", "Visited Links", "Favicons", "Network Action Predictor"];
const SIDE_FILES: [&str; 3] = ["-journal", "-wal", "-shm"];

impl Browser {
    fn name(&self) -> &'static str {
        if self.id == "coccoc" { trs!("Cốc Cốc", "Coc Coc") } else { self.name }
    }

    fn main_file(&self) -> &'static str {
        if self.engine == Engine::Firefox { "places.sqlite" } else { "History" }
    }

    fn count(&self, profile: &Path) -> Option<u64> {
        let sql = match self.engine {
            Engine::Chromium => "SELECT count(*) FROM urls",
            Engine::Firefox => "SELECT count(*) FROM moz_places WHERE last_visit_date IS NOT NULL",
        };
        Db::peek(&profile.join(self.main_file()))?.number(sql).map(|n| n.max(0) as u64)
    }

    fn clear(&self, profile: &Path) -> Result<(), String> {
        let main = profile.join(self.main_file());
        if is_excluded_path(&main) {
            return Err(tr!("Nằm trong Vùng bảo vệ của bạn nên giữ nguyên", "Kept because it is in your Protected Folders"));
        }
        if goes_through_link(&main) {
            return Err(tr!("Hồ sơ này nằm sau một liên kết nên giữ nguyên", "Kept because this profile is behind a link"));
        }
        let files: &[&str] = if self.engine == Engine::Firefox {
            clear_firefox(&main)?;
            &["favicons.sqlite"]
        } else {
            &CHROMIUM_FILES
        };
        // Tệp chính đi trước: còn tệp chính mà mất tệp phụ thì trình duyệt có thể không đọc được nữa.
        for file in files {
            let path = profile.join(file);
            if path.exists() {
                delete_browser_history(&path);
            }
            if path.exists() {
                return Err(tr!("Trình duyệt vẫn đang giữ tệp lịch sử. Đóng hẳn rồi thử lại", "The browser is still using its history file. Close it completely and try again"));
            }
            for tail in SIDE_FILES {
                let side = profile.join(format!("{file}{tail}"));
                if side.exists() {
                    delete_browser_history(&side);
                }
            }
        }
        Ok(())
    }
}

/// Firefox để lịch sử chung tệp với dấu trang, nên phải xóa từng hàng và giữ trang đã đánh dấu.
fn clear_firefox(places: &Path) -> Result<(), String> {
    let busy = || tr!("Chưa xóa được lịch sử Firefox. Đóng hẳn Firefox rồi thử lại", "Could not clear Firefox history. Close Firefox completely and try again");
    let db = Db::edit(places).ok_or_else(busy)?;
    let mut sql = String::from("PRAGMA secure_delete = ON; BEGIN IMMEDIATE;");
    // Bảng phụ chỉ có ở một số bản Firefox
    for table in ["moz_places_metadata", "moz_places_metadata_search_queries", "moz_historyvisits_extra", "moz_places_extra"] {
        if db.has_table(table) {
            sql += &format!("DELETE FROM {table};");
        }
    }
    sql += "DELETE FROM moz_historyvisits; DELETE FROM moz_inputhistory;
        DELETE FROM moz_places WHERE foreign_count = 0 AND id NOT IN (SELECT fk FROM moz_bookmarks WHERE fk IS NOT NULL);
        DELETE FROM moz_annos WHERE place_id NOT IN (SELECT id FROM moz_places);
        UPDATE moz_places SET visit_count = 0, typed = 0, last_visit_date = NULL;";
    if db.has_table("moz_origins") {
        sql += "DELETE FROM moz_origins WHERE id NOT IN (SELECT origin_id FROM moz_places WHERE origin_id IS NOT NULL);";
    }
    sql += "COMMIT;";
    db.run(&sql).map_err(|_| busy())?;
    // Chỉ để tệp nhỏ lại; nội dung cũ đã bị ghi đè nhờ `secure_delete`.
    let _ = db.run("VACUUM");
    Ok(())
}

/// Các hồ sơ có lịch sử. Opera cũ để thẳng tệp trong thư mục gốc, không chia hồ sơ.
fn profiles(browser: &Browser, places: &Places) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    for (roaming, rel) in browser.homes {
        let home = if *roaming { &places.roaming } else { &places.local }.join(rel);
        let names = profile_names(&home);
        let inside = fs::read_dir(&home).into_iter().flatten().flatten().map(|e| e.path());
        for dir in std::iter::once(home.clone()).chain(inside) {
            let real_dir = fs::symlink_metadata(&dir).is_ok_and(|md| md.is_dir() && !is_reparse_point(&md));
            if !real_dir || !dir.join(browser.main_file()).is_file() {
                continue;
            }
            let folder = dir.file_name().unwrap_or_default().to_string_lossy().to_string();
            // Tên thư mục hồ sơ Firefox là "mã.tên"
            let shown = match browser.engine {
                Engine::Firefox => folder.split_once('.').map_or(folder.clone(), |(_, name)| name.to_string()),
                Engine::Chromium => names.get(&folder).cloned().unwrap_or(folder),
            };
            found.push((dir, shown));
        }
    }
    found
}

/// Tên hồ sơ người dùng đã đặt, theo tên thư mục.
fn profile_names(home: &Path) -> HashMap<String, String> {
    let state: Option<serde_json::Value> =
        fs::read(home.join("Local State")).ok().and_then(|raw| serde_json::from_slice(&raw).ok());
    state
        .as_ref()
        .and_then(|s| s.pointer("/profile/info_cache")?.as_object())
        .into_iter()
        .flatten()
        .filter_map(|(dir, info)| Some((dir.clone(), info.get("name")?.as_str()?.to_string())))
        .collect()
}

struct Places {
    /// `...\Microsoft\Windows\Recent`
    recent: PathBuf,
    local: PathBuf,
    roaming: PathBuf,
    /// Khóa trong HKCU chứa các danh sách của Explorer.
    explorer: String,
}

impl Places {
    fn real() -> Result<Self, String> {
        let dir = |var| env_path(var).ok_or_else(|| tr!("Windows không cho biết thư mục {var}", "Windows did not say where {var} is"));
        let roaming = dir("APPDATA")?;
        Ok(Self {
            recent: roaming.join(r"Microsoft\Windows\Recent"),
            local: dir("LOCALAPPDATA")?,
            roaming,
            explorer: EXPLORER.to_string(),
        })
    }

    fn key(&self, name: &str, access: u32) -> Option<RegKeyGuard> {
        reg_open_key(HKEY_CURRENT_USER, &format!(r"{}\{name}", self.explorer), access)
    }

    fn count(&self, trace: &Trace) -> u64 {
        let files = (trace.files)(self).len() as u64;
        // RecentDocs chép lại đúng danh sách tệp, cộng vào là đếm hai lần
        if files > 0 {
            return files;
        }
        trace.keys.iter().filter_map(|k| self.key(k, KEY_READ)).map(|k| count_values(&k)).sum()
    }

    fn clear(&self, trace: &Trace) -> Result<(), String> {
        for name in trace.keys {
            if self.key(name, KEY_READ).is_none() {
                continue;
            }
            // Xóa phần bên trong, giữ chính khóa đó
            let code = match self.key(name, KEY_READ | KEY_WRITE | DELETE) {
                Some(key) => unsafe { RegDeleteTreeW(key.0, null()) },
                None => 5,
            };
            if code != ERROR_SUCCESS {
                return Err(tr!("Windows không cho xóa (mã lỗi {code})", "Windows did not allow clearing this (error code {code})"));
            }
        }
        let kept: u64 = (trace.files)(self).iter().map(|p| delete_path(p, true).skipped).sum();
        if kept > 0 {
            return Err(tr!("Còn {kept} mục đang được dùng hoặc được bảo vệ", "Items still in use or protected: {kept}"));
        }
        Ok(())
    }
}

fn no_files(_: &Places) -> Vec<PathBuf> {
    Vec::new()
}

fn files_in(dir: &Path, wanted: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()) && wanted(&e.file_name().to_string_lossy().to_lowercase()))
        .map(|e| e.path())
        .collect()
}

fn recent_files(places: &Places) -> Vec<PathBuf> {
    let mut files = files_in(&places.recent, |name| name.ends_with(".lnk") || name.ends_with(".url"));
    files.extend(files_in(&places.recent.join("AutomaticDestinations"), |name| name == EXPLORER_RECENT));
    files
}

fn jump_lists(places: &Places) -> Vec<PathBuf> {
    let mut files = files_in(&places.recent.join("AutomaticDestinations"), |name| {
        name.ends_with(".automaticdestinations-ms") && name != QUICK_ACCESS_PINS && name != EXPLORER_RECENT
    });
    files.extend(files_in(&places.recent.join("CustomDestinations"), |name| name.ends_with(".customdestinations-ms")));
    files
}

/// Số mục trong khóa và các khóa con, trừ hai giá trị Windows dùng để nhớ thứ tự.
fn count_values(key: &RegKeyGuard) -> u64 {
    let mut values = 0u32;
    unsafe {
        RegQueryInfoKeyW(
            key.0, null_mut(), null_mut(), null(), null_mut(), null_mut(), null_mut(), &mut values, null_mut(), null_mut(),
            null_mut(), null_mut(),
        );
    }
    let order = ["MRUList", "MRUListEx"]
        .iter()
        .filter(|name| unsafe {
            let name = crate::util::to_wide_null(name);
            RegQueryValueExW(key.0, name.as_ptr(), null(), null_mut(), null_mut(), null_mut()) == ERROR_SUCCESS
        })
        .count() as u64;
    let inside: u64 =
        reg_enum_subkeys(key.0).iter().filter_map(|sub| reg_open_key(key.0, sub, KEY_READ)).map(|k| count_values(&k)).sum();
    u64::from(values).saturating_sub(order) + inside
}

// ==================== Việc chạm vào máy ngoài tệp và registry ====================

trait Machine {
    /// Tên tệp chạy, chữ thường.
    fn running(&self) -> Vec<String>;
    fn clipboard_count(&self) -> Option<u64>;
    fn clear_clipboard(&self) -> Result<(), String>;
}

struct ThisPc;

const CLIPBOARD_TYPE: &str =
    "$c = [Windows.ApplicationModel.DataTransfer.Clipboard, Windows.ApplicationModel.DataTransfer, ContentType = WindowsRuntime]";

impl Machine for ThisPc {
    fn running(&self) -> Vec<String> {
        running_names()
    }

    fn clipboard_count(&self) -> Option<u64> {
        let now = u64::from(unsafe { CountClipboardFormats() } > 0);
        let script = format!(
            r#"$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Runtime.WindowsRuntime
{CLIPBOARD_TYPE}
if (-not $c::IsHistoryEnabled()) {{ '0'; exit 0 }}
$wait = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {{
    $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1'
}} | Select-Object -First 1
$task = $wait.MakeGenericMethod([Windows.ApplicationModel.DataTransfer.ClipboardHistoryItemsResult]).Invoke($null, @($c::GetHistoryItemsAsync()))
if (-not $task.Wait(5000) -or $task.Result.Status -ne 'Success') {{ exit 1 }}
$task.Result.Items.Count"#
        );
        run_powershell(&script).ok()?.trim().parse::<u64>().ok().map(|n| n.max(now))
    }

    fn clear_clipboard(&self) -> Result<(), String> {
        let failed = || tr!("Windows chưa xóa được danh sách Windows + V", "Windows could not clear the Windows + V list");
        let script = format!(
            "$ErrorActionPreference = 'Stop'\n{CLIPBOARD_TYPE}\nif ($c::IsHistoryEnabled() -and -not $c::ClearHistory()) {{ exit 1 }}"
        );
        run_powershell(&script).map_err(|_| failed())?;
        unsafe {
            if OpenClipboard(null_mut()) == 0 {
                return Err(tr!("Phần mềm khác đang dùng bộ nhớ sao chép, hãy thử lại", "Another app is using the clipboard. Try again"));
            }
            let emptied = EmptyClipboard();
            CloseClipboard();
            if emptied == 0 { Err(failed()) } else { Ok(()) }
        }
    }
}

fn list_from(places: &Places, machine: &dyn Machine) -> Vec<PrivacyTrace> {
    let windows = |id: &'static str, count: Option<u64>| {
        let (name, note, loses) = texts(id);
        PrivacyTrace {
            id: id.to_string(),
            group: "windows",
            name,
            profile: None,
            note,
            loses,
            count,
            open_app: None,
            icon_source: None,
        }
    };
    let mut found: Vec<PrivacyTrace> = TRACES.iter().map(|t| windows(t.id, Some(places.count(t)))).collect();
    found.push(windows("clipboard", machine.clipboard_count()));

    let running = machine.running();
    let (_, note, loses) = texts("browser");
    for browser in &BROWSERS {
        let profiles = profiles(browser, places);
        let several = profiles.len() > 1;
        for (dir, shown) in profiles {
            let count = browser.count(&dir);
            if count == Some(0) {
                continue;
            }
            found.push(PrivacyTrace {
                id: browser_id(browser, &dir),
                group: "browser",
                name: browser.name(),
                profile: several.then_some(shown),
                note,
                loses,
                count,
                open_app: open_app(browser.exe, &running).map(|_| browser.name().to_string()),
                icon_source: Some(format!("app:{}", browser.exe[0])),
            });
        }
    }
    found
}

/// Giao diện chỉ gửi lại mã này; lúc xóa thì tìm hồ sơ khớp mã chứ không tin đường dẫn nhận được.
fn browser_id(browser: &Browser, profile: &Path) -> String {
    format!("{}|{}", browser.id, profile.to_string_lossy())
}

fn clear_from(ids: &[String], places: &Places, machine: &dyn Machine) -> Result<Vec<TraceResult>, String> {
    let running = machine.running();
    let mut results = Vec::new();
    for id in ids {
        let (name, outcome) = if let Some(trace) = TRACES.iter().find(|t| t.id == id) {
            (texts(trace.id).0.to_string(), places.clear(trace))
        } else if id == "clipboard" {
            (texts("clipboard").0.to_string(), machine.clear_clipboard())
        } else {
            let (browser, (dir, shown)) = BROWSERS
                .iter()
                .find_map(|b| profiles(b, places).into_iter().find(|(dir, _)| browser_id(b, dir) == *id).map(|p| (b, p)))
                .ok_or_else(|| tr!("Danh sách đã đổi, hãy bấm Làm mới", "The list has changed. Click Refresh"))?;
            let outcome = if open_app(browser.exe, &running).is_some() {
                Err(tr!(
                    "{} đang mở, có thể đang chạy ngầm. Đóng hẳn rồi thử lại",
                    "{} is open, maybe in the background. Close it completely and try again",
                    browser.name()
                ))
            } else {
                browser.clear(&dir)
            };
            (format!("{} ({shown})", browser.name()), outcome)
        };
        results.push(TraceResult { name, error: outcome.err() });
    }
    Ok(results)
}

pub fn list_privacy_traces() -> Result<Vec<PrivacyTrace>, String> {
    Ok(list_from(&Places::real()?, &ThisPc))
}

pub fn clear_privacy_traces(ids: Vec<String>) -> Result<Vec<TraceResult>, String> {
    ensure_same_account()?;
    ensure_exclusions_ready()?;
    clear_from(&ids, &Places::real()?, &ThisPc)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::safe_delete::is_blocked;
    use crate::util::safe_delete::test_tree::TempTree;
    use crate::util::{reg_create_key, reg_set_binary, to_wide_null};
    use std::cell::Cell;

    #[derive(Default)]
    struct Fake {
        running: Vec<String>,
        copied: Cell<u64>,
    }

    impl Machine for Fake {
        fn running(&self) -> Vec<String> {
            self.running.clone()
        }
        fn clipboard_count(&self) -> Option<u64> {
            Some(self.copied.get())
        }
        fn clear_clipboard(&self) -> Result<(), String> {
            self.copied.set(0);
            Ok(())
        }
    }

    /// Hồ sơ người dùng giả: thư mục tạm và một khóa registry riêng, tự xóa khi xong.
    struct Pc {
        tree: TempTree,
        places: Places,
    }

    impl Pc {
        fn new(tag: &str) -> Self {
            let tree = TempTree::new(tag);
            let places = Places {
                recent: tree.0.join(r"Roaming\Microsoft\Windows\Recent"),
                local: tree.0.join("Local"),
                roaming: tree.0.join("Roaming"),
                explorer: format!(r"Software\SysSweepThu-{tag}-{}", std::process::id()),
            };
            Self { tree, places }
        }

        fn value(&self, key: &str, name: &str) {
            let key = reg_create_key(HKEY_CURRENT_USER, &format!(r"{}\{key}", self.places.explorer), KEY_WRITE).unwrap();
            reg_set_binary(key.0, name, &[1]).unwrap();
        }

        fn clear(&self, ids: &[&str], machine: &Fake) -> Vec<TraceResult> {
            let ids: Vec<String> = ids.iter().map(|s| s.to_string()).collect();
            clear_from(&ids, &self.places, machine).unwrap()
        }

        fn list(&self, machine: &Fake) -> Vec<PrivacyTrace> {
            list_from(&self.places, machine)
        }

        fn chrome(&self, profile: &str, pages: usize) -> PathBuf {
            let history = self.tree.file(&format!(r"Local\Google\Chrome\User Data\{profile}\History"), 1);
            fs::remove_file(&history).unwrap();
            let db = Db::create(&history);
            db.run("CREATE TABLE urls (id INTEGER PRIMARY KEY, url TEXT)").unwrap();
            for i in 0..pages {
                db.run(&format!("INSERT INTO urls (url) VALUES ('https://vi.du/{i}')")).unwrap();
            }
            history.parent().unwrap().to_path_buf()
        }
    }

    impl Drop for Pc {
        fn drop(&mut self) {
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, to_wide_null(&self.places.explorer).as_ptr()) };
        }
    }

    fn count(list: &[PrivacyTrace], id: &str) -> Option<u64> {
        list.iter().find(|t| t.id == id).unwrap().count
    }

    #[test]
    fn clearing_recent_files_never_touches_quick_access_pins_or_other_files() {
        let pc = Pc::new("ganday");
        let auto = r"Roaming\Microsoft\Windows\Recent\AutomaticDestinations";
        let pins = pc.tree.file(&format!(r"{auto}\f01b4d95cf55d32a.automaticDestinations-ms"), 1);
        let explorer = pc.tree.file(&format!(r"{auto}\5f7b5f1e01b83767.automaticDestinations-ms"), 1);
        let app = pc.tree.file(&format!(r"{auto}\1234567890abcdef.automaticDestinations-ms"), 1);
        let custom = pc.tree.file(r"Roaming\Microsoft\Windows\Recent\CustomDestinations\a.customDestinations-ms", 1);
        let link = pc.tree.file(r"Roaming\Microsoft\Windows\Recent\thu.lnk", 1);
        let ini = pc.tree.file(r"Roaming\Microsoft\Windows\Recent\desktop.ini", 1);
        pc.value("RecentDocs", "0");
        pc.value(r"RecentDocs\.txt", "0");
        let list = pc.list(&Fake::default());
        assert_eq!((count(&list, "recent_files"), count(&list, "jump_lists")), (Some(2), Some(2)));

        assert_eq!(pc.clear(&["recent_files"], &Fake::default())[0].error, None);
        assert!(!link.exists() && !explorer.exists() && app.exists() && custom.exists());
        assert_eq!(count(&pc.list(&Fake::default()), "recent_files"), Some(0), "khóa RecentDocs cũng trống");
        pc.clear(&["jump_lists"], &Fake::default());
        assert!(!app.exists() && !custom.exists());
        assert!(pins.exists() && ini.exists());
    }

    #[test]
    fn registry_lists_are_counted_and_emptied_one_by_one() {
        let pc = Pc::new("khoa");
        for (key, name) in [
            ("RunMRU", "a"),
            ("RunMRU", "MRUList"),
            ("TypedPaths", "url1"),
            ("TypedPaths", "url2"),
            ("WordWheelQuery", "0"),
            ("WordWheelQuery", "MRUListEx"),
            (r"ComDlg32\OpenSavePidlMRU\txt", "0"),
            (r"ComDlg32\LastVisitedPidlMRU", "0"),
            (r"ComDlg32\CIDSizeMRU", "0"),
        ] {
            pc.value(key, name);
        }
        let machine = Fake { copied: Cell::new(3), ..Fake::default() };
        let counts = |ids: &[&str]| ids.iter().map(|id| count(&pc.list(&machine), id).unwrap()).collect::<Vec<_>>();
        let all = ["run_box", "address_bar", "file_search", "file_dialogs", "clipboard"];
        assert_eq!(counts(&all), [1, 2, 1, 2, 3]);
        pc.clear(&["address_bar"], &machine);
        assert_eq!(counts(&all), [1, 0, 1, 2, 3], "chỉ xóa đúng mục đã chọn");
        assert!(pc.clear(&all, &machine).iter().all(|r| r.error.is_none()));
        assert_eq!(counts(&all), [0; 5]);
        let other = pc.places.key(r"ComDlg32\CIDSizeMRU", KEY_READ).unwrap();
        assert_eq!(count_values(&other), 1, "khóa ngoài danh sách giữ nguyên");
        assert!(pc.places.key("RunMRU", KEY_READ).is_some(), "chỉ xóa phần bên trong");
    }

    #[test]
    fn browser_history_goes_but_everything_else_in_the_profile_stays() {
        let pc = Pc::new("chrome");
        let work = pc.chrome("Default", 3);
        let home = pc.chrome("Profile 1", 2);
        pc.chrome("Profile 2", 0);
        fs::write(
            pc.tree.0.join(r"Local\Google\Chrome\User Data\Local State"),
            r#"{"profile":{"info_cache":{"Default":{"name":"Cơ quan"}}}}"#,
        )
        .unwrap();
        let keep = ["Login Data", "Bookmarks", r"Network\Cookies", "Web Data", r"Sessions\Tabs_1", "History Backup"]
            .map(|f| pc.tree.file(&format!(r"Local\Google\Chrome\User Data\Default\{f}"), 1));
        let gone = ["History-journal", "Top Sites", "Shortcuts", "Favicons"]
            .map(|f| pc.tree.file(&format!(r"Local\Google\Chrome\User Data\Default\{f}"), 1));

        let list = pc.list(&Fake::default());
        let seen: Vec<_> = list.iter().filter(|t| t.group == "browser").collect();
        assert_eq!(seen.len(), 2, "hồ sơ trống không hiện");
        let default = seen.iter().find(|t| t.profile.as_deref() == Some("Cơ quan")).unwrap();
        assert_eq!(default.count, Some(3));

        let open = Fake { running: vec!["chrome.exe".into()], ..Fake::default() };
        assert_eq!(pc.list(&open).iter().filter(|t| t.open_app.is_some()).count(), 2);
        assert!(pc.clear(&[&default.id], &open)[0].error.is_some());
        assert!(work.join("History").exists(), "đang mở thì không đụng");

        assert_eq!(pc.clear(&[&default.id], &Fake::default())[0].error, None);
        assert!(!work.join("History").exists() && gone.iter().all(|f| !f.exists()));
        assert!(keep.iter().all(|f| f.exists()));
        assert!(home.join("History").exists(), "hồ sơ khác giữ nguyên");
        assert!(clear_from(&["chrome|C:\\Windows".into()], &pc.places, &Fake::default()).is_err());
    }

    #[test]
    fn firefox_keeps_bookmarks() {
        let pc = Pc::new("firefox");
        let places = pc.tree.file(r"Roaming\Mozilla\Firefox\Profiles\ab12.default-release\places.sqlite", 1);
        fs::remove_file(&places).unwrap();
        let logins = pc.tree.file(r"Roaming\Mozilla\Firefox\Profiles\ab12.default-release\logins.json", 1);
        let icons = pc.tree.file(r"Roaming\Mozilla\Firefox\Profiles\ab12.default-release\favicons.sqlite", 1);
        Db::create(&places)
            .run(
                "CREATE TABLE moz_origins (id INTEGER PRIMARY KEY, host TEXT);
                 CREATE TABLE moz_places (id INTEGER PRIMARY KEY, url TEXT, visit_count INTEGER, typed INTEGER,
                    last_visit_date INTEGER, foreign_count INTEGER, origin_id INTEGER);
                 CREATE TABLE moz_bookmarks (id INTEGER PRIMARY KEY, fk INTEGER);
                 CREATE TABLE moz_historyvisits (id INTEGER PRIMARY KEY, place_id INTEGER);
                 CREATE TABLE moz_inputhistory (place_id INTEGER, input TEXT);
                 CREATE TABLE moz_annos (id INTEGER PRIMARY KEY, place_id INTEGER);
                 CREATE TABLE moz_places_metadata (id INTEGER PRIMARY KEY, place_id INTEGER);
                 INSERT INTO moz_origins VALUES (1, 'giu'), (2, 'bo');
                 INSERT INTO moz_places VALUES (1, 'https://giu', 5, 1, 99, 1, 1), (2, 'https://bo', 2, 0, 99, 0, 2);
                 INSERT INTO moz_bookmarks VALUES (1, NULL), (2, 1);
                 INSERT INTO moz_historyvisits VALUES (1, 1), (2, 2);
                 INSERT INTO moz_annos VALUES (1, 2);
                 INSERT INTO moz_places_metadata VALUES (1, 2);",
            )
            .unwrap();
        let list = pc.list(&Fake::default());
        let item = list.iter().find(|t| t.group == "browser").unwrap();
        assert_eq!((item.count, &item.profile), (Some(2), &None));
        assert_eq!(pc.clear(&[&item.id], &Fake::default())[0].error, None);

        let db = Db::peek(&places).unwrap();
        let number = |sql: &str| db.number(sql).unwrap();
        assert_eq!(number("SELECT count(*) FROM moz_bookmarks"), 2);
        assert_eq!(number("SELECT id FROM moz_places"), 1);
        assert_eq!(number("SELECT count(*) FROM moz_places WHERE last_visit_date IS NOT NULL"), 0);
        for table in ["moz_historyvisits", "moz_annos", "moz_places_metadata"] {
            assert_eq!(number(&format!("SELECT count(*) FROM {table}")), 0, "{table}");
        }
        assert_eq!(number("SELECT count(*) FROM moz_origins"), 1);
        assert!(logins.exists() && !icons.exists());
        drop(db);
        assert!(!String::from_utf8_lossy(&fs::read(&places).unwrap()).contains("https://bo"), "không còn trong tệp");
    }

    #[test]
    fn only_history_files_can_leave_a_browser_profile() {
        let t = TempTree::new("hoso");
        for name in ["Login Data", "Cookies", "places.sqlite", "Bookmarks", "logins.json", "History.bak"] {
            let p = t.file(name, 1);
            assert_eq!(delete_browser_history(&p).skipped, 1);
            assert!(p.exists(), "{name}");
        }
        let elsewhere = t.file(r"that\History", 1);
        t.junction("gia", &t.0.join("that"));
        assert_eq!(delete_browser_history(&t.0.join(r"gia\History")).skipped, 1);
        assert!(elsewhere.exists());
        // Các đường xóa khác vẫn không chạm được vào hồ sơ trình duyệt
        let local = env_path("LOCALAPPDATA").unwrap();
        assert!(is_blocked(&local.join(r"Google\Chrome\User Data\Default\History")));
    }

    /// Đọc thật nhưng không in tên hay địa chỉ nào ra.
    #[test]
    fn real_lists_can_be_counted_without_changing_them() {
        let places = Places::real().unwrap();
        let first = list_from(&places, &Fake::default());
        assert!(first.iter().filter(|t| t.group == "windows").all(|t| t.count.is_some()));
        assert!(first.iter().filter(|t| t.group == "browser").all(|t| t.count.is_some()), "đọc được cả khi đang mở");
        assert!(ThisPc.clipboard_count().is_some());
        assert!(recent_files(&places).iter().chain(&jump_lists(&places)).all(|p| {
            !p.to_string_lossy().to_lowercase().ends_with(QUICK_ACCESS_PINS) && !is_blocked(p)
        }));
    }
}

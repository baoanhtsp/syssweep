//! Menu chuột phải: mục nào do phần mềm nào thêm vào, và tắt bật từng mục. Tắt là đánh dấu cho Windows
//! bỏ qua, không xóa khóa nào, nên bật lại được y như cũ:
//! - lệnh tĩnh (`shell\<lệnh>`): giá trị `LegacyDisable`;
//! - thành phần nạp bằng DLL (`shellex\ContextMenuHandlers`): danh sách `Shell Extensions\Blocked`.
//!
//! Bản ghi hoàn tác nằm ở chỗ người dùng thường ghi được, nên lúc trả lại phải kiểm từng ô (`is_ours`).

use super::process::is_windows_owned_path;
use super::tweaks::{Registry, Root, Val, REAL};
use crate::util::icons::expand;
use crate::util::{
    command_exe, ensure_same_account, from_wide_slice, is_admin, needs_admin, reg_enum_subkeys, reg_key_owner,
    reg_query_string, system_dir, to_wide_null, windows_dir, with_rollback, RegKeyGuard, RollbackDraft,
};
use crate::{tr, trs};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHLoadIndirectString, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

const CLASSES: &str = r"Software\Classes";
const BLOCKED: &str = r"Software\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked";
const VERB_OFF: &str = "LegacyDisable";

/// (lớp trong registry, chỗ người dùng thấy mục đó)
const PLACES: [(&str, &[&str]); 6] = [
    ("*", &["file"]),
    ("AllFilesystemObjects", &["file", "folder"]),
    ("Directory", &["folder"]),
    (r"Directory\Background", &["background"]),
    ("Folder", &["folder"]),
    ("Drive", &["drive"]),
];

/// Lệnh Windows tự hiểu theo tên. Tắt `open` là không mở được thư mục nữa.
const WINDOWS_VERBS: &[&str] = &[
    "open", "opennew", "opennewprocess", "opennewtab", "opennewwindow", "openas", "explore", "find", "print", "printto",
    "properties", "runas", "runasuser", "edit", "pintohome", "pintohomefile", "removeproperties",
];

/// Chương trình của Windows chạy hộ lệnh của người khác, nên không nói lên mục này của ai.
const RUNNERS: &[&str] =
    &["cmd.exe", "conhost.exe", "cscript.exe", "mshta.exe", "powershell.exe", "reg.exe", "regsvr32.exe", "rundll32.exe", "wscript.exe"];

const TRUSTED_INSTALLER: &str = "S-1-5-80-956008885-";
const LOCAL_SYSTEM: &str = "S-1-5-18";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MenuItem {
    pub id: String,
    pub name: String,
    /// Phần mềm và hãng, đọc từ tệp chương trình. Rỗng là không biết.
    pub app: String,
    pub publisher: String,
    pub file: Option<String>,
    /// file | folder | background | drive
    pub places: Vec<&'static str>,
    pub on: bool,
    /// Của Windows: chỉ xem, không cho tắt.
    pub windows: bool,
    /// Chỉ hiện khi giữ Shift lúc bấm chuột phải.
    pub shift_only: bool,
    /// Tệp chương trình không còn: phần mềm đã gỡ mà sót lại.
    pub missing_file: bool,
    /// now | explorer: phải chạy lại thanh tác vụ mới thấy
    pub takes: &'static str,
    /// Đổi trạng thái lúc này có cần quyền Admin không.
    pub requires_admin: bool,
}

/// Một ô registry mà việc tắt sẽ ghi vào.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Spot {
    machine: bool,
    key: String,
    name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Saved {
    spot: Spot,
    old: Option<Val>,
}

struct Entry {
    item: MenuItem,
    is_verb: bool,
    /// Ghi vào đây khi tắt.
    off: Vec<Spot>,
    /// Có giá trị ở đây nghĩa là đang tắt.
    seen: Vec<Spot>,
}

impl Spot {
    fn root(&self) -> Root {
        if self.machine { Root::Machine } else { Root::User }
    }

    fn blocked(machine: bool, clsid: &str) -> Self {
        Self { machine, key: BLOCKED.to_string(), name: clsid.to_string() }
    }

    /// Chỉ nhận đúng hai loại ô mà việc tắt mục menu có thể ghi.
    fn is_ours(&self) -> bool {
        if self.key == BLOCKED {
            return is_clsid(&self.name);
        }
        self.name == VERB_OFF
            && PLACES.iter().any(|(class, _)| {
                self.key
                    .strip_prefix(&format!(r"{CLASSES}\{class}\shell\"))
                    .is_some_and(|verb| !verb.is_empty() && !verb.contains('\\'))
            })
    }
}

fn is_clsid(text: &str) -> bool {
    text.len() == 38
        && text.starts_with('{')
        && text.ends_with('}')
        && text[1..37].bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

/// Tên đọc được từ tệp chương trình: (phần mềm, hãng).
fn file_names(file: &str) -> (String, String) {
    let read = || unsafe {
        let wide = to_wide_null(file);
        let size = GetFileVersionInfoSizeW(wide.as_ptr(), null_mut());
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(wide.as_ptr(), 0, size, data.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let query = |path: &str| {
            let (mut found, mut len) = (null_mut(), 0u32);
            let ok = VerQueryValueW(data.as_ptr().cast(), to_wide_null(path).as_ptr(), &mut found, &mut len);
            (ok != 0 && len > 0 && !found.is_null()).then(|| (found.cast::<u16>().cast_const(), len as usize))
        };
        let (codes, _) = query(r"\VarFileInfo\Translation").filter(|(_, bytes)| *bytes >= 4)?;
        let language = format!("{:04x}{:04x}", *codes, *codes.add(1));
        let text = |name: &str| {
            query(&format!(r"\StringFileInfo\{language}\{name}"))
                .map(|(at, len)| from_wide_slice(std::slice::from_raw_parts(at, len)).trim().to_string())
                .unwrap_or_default()
        };
        let product = text("ProductName");
        Some((if product.is_empty() { text("FileDescription") } else { product }, text("CompanyName")))
    };
    read().unwrap_or_default()
}

/// Đường dẫn đầy đủ trên ổ của máy. Đường dẫn mạng thì bỏ: hỏi tới là Windows tự gửi thông tin đăng nhập ra ngoài.
fn local_file(text: &str) -> Option<String> {
    let path = expand(text.trim().trim_matches('"'));
    if path.as_bytes().get(1..3) == Some(b":\\") {
        return Some(path);
    }
    let bare = !path.is_empty() && !path.contains(['\\', '/', ':']);
    bare.then(|| system_dir().join(&path)).filter(|p| p.is_file()).map(|p| p.to_string_lossy().to_string())
}

/// Chữ trên menu. Dạng `@tệp,-số` là chữ nằm trong tệp của phần mềm.
fn readable(label: &str) -> Option<String> {
    let text = if label.starts_with('@') {
        if label.contains(r"\\") {
            return None;
        }
        let mut buf = [0u16; 512];
        let source = to_wide_null(label);
        let code = unsafe { SHLoadIndirectString(source.as_ptr(), buf.as_mut_ptr(), buf.len() as u32, null_mut()) };
        if code < 0 {
            return None;
        }
        from_wide_slice(&buf)
    } else {
        label.to_string()
    };
    // "Open Git Ba&sh here": dấu & chỉ để gạch chân phím tắt
    let text = text.replace("&&", "\u{0}").replace('&', "").replace('\u{0}', "&");
    Some(text.trim().to_string()).filter(|t| !t.is_empty())
}

/// Chữ trên menu lấy từ một tệp trong thư mục Windows.
fn label_is_windows(label: &str) -> bool {
    label
        .strip_prefix('@')
        .and_then(|rest| rest.rsplit_once(','))
        .and_then(|(file, _)| local_file(file))
        .is_some_and(|file| is_windows_owned_path(&file, &windows_dir()))
}

/// Tệp của chính Windows, không tính driver của hãng khác nằm trong thư mục Windows.
fn file_is_windows(file: &str, publisher: &str) -> bool {
    publisher.starts_with("Microsoft")
        && (is_windows_owned_path(file, &windows_dir()) || file.to_lowercase().contains(r":\program files\windows defender\"))
}

fn is_from_windows(verb: Option<&str>, label: &str, file: Option<&str>, publisher: &str, owner: Option<&str>) -> bool {
    if verb.is_some_and(|v| WINDOWS_VERBS.contains(&v.to_lowercase().as_str()))
        || owner.is_some_and(|o| o.starts_with(TRUSTED_INSTALLER))
        || label_is_windows(label)
    {
        return true;
    }
    match file {
        Some(file) => {
            let name = file.rsplit('\\').next().unwrap_or_default().to_lowercase();
            file_is_windows(file, publisher) && !(verb.is_some() && RUNNERS.contains(&name.as_str()))
        }
        // Không biết của ai mà do hệ thống tạo thì coi là của Windows, thà không cho tắt.
        None => owner == Some(LOCAL_SYSTEM),
    }
}

impl Registry {
    /// Tệp DLL hoặc EXE đứng sau một mã thành phần.
    fn clsid_file(&self, clsid: &str) -> Option<String> {
        [Root::User, Root::Machine].into_iter().find_map(|root| {
            let key = self.open(root, &format!(r"{CLASSES}\CLSID\{clsid}\InprocServer32"))?;
            let file = local_file(&reg_query_string(key.0, "")?)?;
            if !file.to_lowercase().ends_with(r"\mscoree.dll") {
                return Some(file);
            }
            // Thành phần viết bằng .NET: `mscoree.dll` chỉ là bộ nạp
            let base = reg_query_string(key.0, "CodeBase")?;
            local_file(&base.strip_prefix("file:///")?.replace('/', r"\"))
        })
    }

    /// Chỉ đăng ký cho phần mềm 32 bit: Explorer không bao giờ hiện mục này.
    fn is_32_bit_only(&self, clsid: &str) -> bool {
        let has = |sub: &str| {
            [Root::User, Root::Machine].into_iter().any(|r| self.open(r, &format!(r"{CLASSES}\{sub}\{clsid}")).is_some())
        };
        !has("CLSID") && has(r"Wow6432Node\CLSID")
    }

    fn verb(&self, machine: bool, path: &str, verb: &str, places: &[&'static str]) -> Option<Entry> {
        let root = if machine { Root::Machine } else { Root::User };
        let key = self.open(root, path)?;
        let text = |key: &RegKeyGuard, name: &str| reg_query_string(key.0, name);
        // Lệnh chỉ dành cho phần mềm gọi, không hiện trên menu
        if text(&key, "ProgrammaticAccessOnly").is_some() {
            return None;
        }
        let command = self.open(root, &format!(r"{path}\command"));
        let line = command.as_ref().and_then(|c| text(c, "")).unwrap_or_default();
        let file = command_exe(&line)
            .or_else(|| local_file(line.split_whitespace().next()?))
            .or_else(|| self.clsid_file(&text(&key, "ExplorerCommandHandler")?))
            .or_else(|| self.clsid_file(&command.as_ref().and_then(|c| text(c, "DelegateExecute"))?));
        let label = text(&key, "MUIVerb").or_else(|| text(&key, "")).unwrap_or_default();
        let spot = Spot { machine, key: path.to_string(), name: VERB_OFF.to_string() };
        let id = format!("verb|{machine}|{verb}|{}", file.as_deref().unwrap_or(&label)).to_lowercase();
        let windows_verb = Some(verb);
        Some(self.entry(id, readable(&label).unwrap_or_else(|| verb.to_string()), windows_verb, &label, file, &key, places, Entry {
            item: MenuItem { shift_only: text(&key, "Extended").is_some(), ..blank() },
            is_verb: true,
            off: vec![spot.clone()],
            seen: vec![spot],
        }))
    }

    fn handler(&self, machine: bool, path: &str, name: &str, places: &[&'static str]) -> Option<Entry> {
        let root = if machine { Root::Machine } else { Root::User };
        let key = self.open(root, path)?;
        let clsid = [reg_query_string(key.0, "").unwrap_or_default(), name.to_string()]
            .iter()
            .map(|s| s.trim().to_uppercase())
            .find(|s| is_clsid(s))?;
        if self.is_32_bit_only(&clsid) {
            return None;
        }
        let file = self.clsid_file(&clsid);
        let title = if is_clsid(&name.to_uppercase()) { String::new() } else { name.trim().to_string() };
        Some(self.entry(format!("handler|{clsid}"), title, None, "", file, &key, places, Entry {
            item: MenuItem { takes: "explorer", ..blank() },
            is_verb: false,
            off: vec![Spot::blocked(machine, &clsid)],
            seen: vec![Spot::blocked(false, &clsid), Spot::blocked(true, &clsid)],
        }))
    }

    #[allow(clippy::too_many_arguments)]
    fn entry(&self, id: String, title: String, verb: Option<&str>, label: &str, file: Option<String>, key: &RegKeyGuard, places: &[&'static str], mut entry: Entry) -> Entry {
        let missing = file.as_ref().is_some_and(|f| Path::new(f).try_exists().is_ok_and(|there| !there));
        let (app, publisher) = file.as_deref().map(file_names).unwrap_or_default();
        let owner = reg_key_owner(key.0);
        let windows = is_from_windows(verb, label, file.as_deref(), &publisher, owner.as_deref());
        // Tên khóa của thành phần DLL là chữ cho máy đọc, tên phần mềm dễ hiểu hơn. Của Windows thì tên
        // phần mềm nào cũng là "Windows" nên giữ tên khóa.
        let stem = file.as_deref().and_then(|f| Path::new(f).file_stem()).map(|s| s.to_string_lossy().to_string());
        let app_name = Some(app.clone()).filter(|a| !a.is_empty() && verb.is_none() && !windows);
        entry.item = MenuItem {
            name: app_name.or(Some(title).filter(|t| !t.is_empty())).or(stem).unwrap_or_else(|| id.clone()),
            id,
            app,
            publisher,
            missing_file: missing || (file.is_none() && verb.is_none()),
            file,
            places: places.to_vec(),
            windows,
            ..entry.item
        };
        entry
    }

    fn entries(&self) -> Vec<Entry> {
        let mut found: Vec<Entry> = Vec::new();
        for machine in [false, true] {
            let root = if machine { Root::Machine } else { Root::User };
            for (class, places) in PLACES {
                for (sub, is_verb) in [("shell", true), (r"shellex\ContextMenuHandlers", false)] {
                    let parent = format!(r"{CLASSES}\{class}\{sub}");
                    let Some(key) = self.open(root, &parent) else { continue };
                    for name in reg_enum_subkeys(key.0) {
                        let path = format!(r"{parent}\{name}");
                        let read = if is_verb { self.verb(machine, &path, &name, places) } else { self.handler(machine, &path, &name, places) };
                        let Some(entry) = read else { continue };
                        // Cùng một mục hiện ở nhiều chỗ thì chung một nút
                        match found.iter_mut().find(|e| e.item.id == entry.item.id) {
                            Some(same) => same.join(entry),
                            None => found.push(entry),
                        }
                    }
                }
            }
        }
        for entry in &mut found {
            self.refresh(entry);
        }
        found.sort_by_key(|e| e.item.name.to_lowercase());
        found
    }

    fn value(&self, spot: &Spot) -> Option<Val> {
        self.read_at(spot.root(), &spot.key, &spot.name)
    }

    fn refresh(&self, entry: &mut Entry) {
        let present: Vec<&Spot> = entry.seen.iter().filter(|s| self.value(s).is_some()).collect();
        let off = if entry.is_verb { present.len() == entry.seen.len() } else { !present.is_empty() };
        entry.item.on = !off;
        entry.item.requires_admin = if off { present.iter().any(|s| s.machine) } else { entry.off.iter().any(|s| s.machine) };
    }

    /// Các ô sẽ đổi, kèm giá trị cũ.
    fn changes(&self, entry: &Entry, on: bool) -> Vec<Saved> {
        let spots = if on { &entry.seen } else { &entry.off };
        spots
            .iter()
            .map(|spot| Saved { spot: spot.clone(), old: self.value(spot) })
            .filter(|s| s.old.is_some() == on)
            .collect()
    }

    fn switch(&self, saved: &[Saved], on: bool) -> Result<(), String> {
        let mark = Val::Text(String::new());
        saved.iter().try_for_each(|s| self.write_spot(&s.spot, (!on).then_some(&mark)))
    }

    fn write_spot(&self, spot: &Spot, value: Option<&Val>) -> Result<(), String> {
        // Phần mềm vừa gỡ thì khóa đã mất; ghi vào là tạo ra một mục menu ma.
        if spot.key != BLOCKED && self.open(spot.root(), &spot.key).is_none() {
            return Ok(());
        }
        self.write_at(spot.root(), &spot.key, &spot.name, value)
    }

    fn put_back(&self, saved: &[Saved]) -> Result<(), String> {
        saved.iter().try_for_each(|s| self.write_spot(&s.spot, s.old.as_ref()))
    }
}

fn blank() -> MenuItem {
    MenuItem {
        id: String::new(),
        name: String::new(),
        app: String::new(),
        publisher: String::new(),
        file: None,
        places: Vec::new(),
        on: true,
        windows: false,
        shift_only: false,
        missing_file: false,
        takes: "now",
        requires_admin: false,
    }
}

impl Entry {
    fn join(&mut self, other: Entry) {
        for place in other.item.places {
            if !self.item.places.contains(&place) {
                self.item.places.push(place);
            }
        }
        self.item.windows |= other.item.windows;
        self.item.shift_only &= other.item.shift_only;
        if self.is_verb {
            self.off.extend(other.off);
            self.seen.extend(other.seen);
        } else if other.off.iter().any(|s| s.machine) {
            // Đăng ký cả cho riêng tài khoản này lẫn cho cả máy: chặn ở phần cả máy
            self.off = other.off;
        }
    }
}

fn announce() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, null(), null()) };
}

pub fn list_menu_items() -> Result<Vec<MenuItem>, String> {
    Ok(REAL.entries().into_iter().map(|e| e.item).collect())
}

pub fn set_menu_item(id: &str, on: bool) -> Result<(), String> {
    ensure_same_account()?;
    let entry = REAL
        .entries()
        .into_iter()
        .find(|e| e.item.id == id)
        .ok_or_else(|| tr!("Mục này không còn trên máy, hãy bấm Làm mới", "This item is no longer on the PC. Click Refresh"))?;
    if entry.item.windows {
        return Err(tr!("Mục này của Windows nên không tắt được", "This item belongs to Windows and cannot be turned off"));
    }
    let saved = REAL.changes(&entry, on);
    if saved.is_empty() {
        return Ok(());
    }
    if saved.iter().any(|s| s.spot.machine) && !is_admin() {
        return Err(needs_admin(tr!("Mục này áp dụng cho cả máy nên cần quyền Admin", "This item applies to the whole PC and needs Admin rights")));
    }
    with_rollback(
        RollbackDraft {
            category: "menu",
            target: entry.item.name.clone(),
            description: tr!("Mục trong menu chuột phải", "Right-click menu item"),
            previous_value: serde_json::to_string(&saved).map_err(|e| e.to_string())?,
            new_value: if on { "enabled" } else { "disabled" }.to_string(),
            snapshot: None,
        },
        || REAL.switch(&saved, on),
        || saved.iter().all(|s| REAL.value(&s.spot) == s.old),
    )?;
    announce();
    Ok(())
}

fn read_record(previous: &str) -> Option<Vec<Saved>> {
    serde_json::from_str::<Vec<Saved>>(previous).ok().filter(|saved| saved.iter().all(|s| s.spot.is_ours()))
}

/// Trả lại đúng trạng thái trước lần đổi.
pub fn restore_menu(previous: &str) -> Result<String, String> {
    let saved = read_record(previous).ok_or(trs!("Bản ghi hoàn tác đã hỏng", "The rollback record is damaged"))?;
    if saved.iter().any(|s| s.spot.machine) && !is_admin() {
        return Err(needs_admin(tr!("Hoàn tác mục này cần quyền Admin", "Reverting this needs Admin rights")));
    }
    REAL.put_back(&saved)?;
    announce();
    Ok(tr!("Đã trả lại mục trong menu chuột phải", "The right-click menu item is back as it was"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Registry::{RegDeleteTreeW, HKEY_CURRENT_USER};

    const WINRAR: &str = "{B41DB860-64E4-11D2-9906-E49FADC173CA}";
    const SHELL32: &str = "{A2A9545D-A0C2-42B4-9708-A0B2BADD77C8}";

    struct Fake(Registry);

    impl Fake {
        fn new(tag: &str) -> Self {
            Self(Registry { test_key: Some(format!(r"Software\SysSweepThu-{tag}-{}", std::process::id())) })
        }

        fn set(&self, root: Root, key: &str, name: &str, value: &str) {
            self.0.write_at(root, &format!(r"{CLASSES}\{key}"), name, Some(&Val::Text(value.into()))).unwrap();
        }

        fn find(&self, name: &str) -> Entry {
            self.0.entries().into_iter().find(|e| e.item.name == name).unwrap_or_else(|| panic!("không thấy {name}"))
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let key = to_wide_null(self.0.test_key.as_ref().unwrap());
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) };
        }
    }

    #[test]
    fn one_switch_covers_every_place_and_goes_back_exactly() {
        let reg = Fake::new("lenh");
        for class in ["Directory", r"Directory\Background"] {
            reg.set(Root::Machine, &format!(r"{class}\shell\git_shell"), "", "Open Git Ba&sh here");
            reg.set(Root::Machine, &format!(r"{class}\shell\git_shell\command"), "", r#""C:\Khong co\git-bash.exe" "--cd=%1""#);
        }
        // Phần mềm tự tắt sẵn một chỗ bằng giá trị riêng
        reg.set(Root::Machine, r"Directory\shell\git_shell", VERB_OFF, "san");
        let entry = reg.find("Open Git Bash here");
        assert_eq!(entry.item.places, ["folder", "background"]);
        assert!(entry.item.on && entry.item.requires_admin && entry.item.missing_file && !entry.item.windows);

        let saved = reg.0.changes(&entry, false);
        assert_eq!(saved.len(), 1, "chỗ đã tắt sẵn thì không ghi đè");
        reg.0.switch(&saved, false).unwrap();
        assert!(!reg.find("Open Git Bash here").item.on);
        let record = serde_json::to_string(&saved).unwrap();
        reg.0.put_back(&read_record(&record).unwrap()).unwrap();
        assert!(reg.find("Open Git Bash here").item.on);

        // Bật lại rồi hoàn tác thì giá trị riêng của phần mềm còn nguyên
        reg.0.switch(&reg.0.changes(&reg.find("Open Git Bash here"), false), false).unwrap();
        let entry = reg.find("Open Git Bash here");
        let saved = reg.0.changes(&entry, true);
        reg.0.switch(&saved, true).unwrap();
        assert!(reg.find("Open Git Bash here").item.on);
        reg.0.put_back(&saved).unwrap();
        assert_eq!(reg.0.value(&entry.seen[0]), Some(Val::Text("san".into())));
    }

    #[test]
    fn handlers_are_blocked_by_id_where_they_were_registered() {
        let reg = Fake::new("dll");
        reg.set(Root::User, r"*\shellex\ContextMenuHandlers\Zip cua toi", "", WINRAR);
        reg.set(Root::User, &format!(r"CLSID\{WINRAR}\InprocServer32"), "", r"C:\Khong co\zip-menu.dll");
        let entry = reg.find("Zip cua toi");
        assert!(entry.item.on && !entry.item.requires_admin);
        reg.0.switch(&reg.0.changes(&entry, false), false).unwrap();
        assert!(!reg.find("Zip cua toi").item.on);
        assert!(reg.0.value(&Spot::blocked(false, WINRAR)).is_some());

        reg.set(Root::Machine, r"Folder\shellex\ContextMenuHandlers\Zip", "", WINRAR);
        let both = reg.find("Zip cua toi");
        assert_eq!(both.item.places, ["file", "folder"]);
        assert!(!both.item.requires_admin, "đang chặn ở phần của tài khoản nên bật lại không cần Admin");
        reg.0.switch(&reg.0.changes(&both, true), true).unwrap();
        assert!(reg.find("Zip cua toi").item.requires_admin);
        reg.set(Root::Machine, r"*\shellex\ContextMenuHandlers\Ban 32", "", "{B41DB860-8EE4-11D2-9906-E49FADC173CA}");
        reg.set(Root::Machine, r"Wow6432Node\CLSID\{B41DB860-8EE4-11D2-9906-E49FADC173CA}", "", "x");
        assert_eq!(reg.0.entries().len(), 1, "mục 32 bit không bao giờ hiện nên không liệt kê");
    }

    #[test]
    fn windows_entries_are_marked_and_custom_ones_are_not() {
        let reg = Fake::new("cuawin");
        reg.set(Root::User, r"Folder\shell\open", "", "");
        reg.set(Root::User, r"Directory\shell\cmdhere", "", "@shell32.dll,-8506");
        reg.set(Root::User, r"Directory\shell\cua_toi", "", "Chạy lệnh của tôi");
        reg.set(Root::User, r"Directory\shell\cua_toi\command", "", r"cmd.exe /k echo xin chao");
        reg.set(Root::User, r"*\shell\ngam", "ProgrammaticAccessOnly", "");
        reg.set(Root::User, r"*\shellex\ContextMenuHandlers\Mo", "", SHELL32);
        reg.set(Root::User, &format!(r"CLSID\{SHELL32}\InprocServer32"), "", r"%SystemRoot%\system32\shell32.dll");
        let entries = reg.0.entries();
        assert_eq!(entries.len(), 4);
        assert_eq!(entries.iter().filter(|e| e.item.windows).count(), 3);
        assert!(!reg.find("Chạy lệnh của tôi").item.windows);
        assert!(is_from_windows(None, "", None, "", Some(LOCAL_SYSTEM)));
        assert!(!file_is_windows(r"C:\Windows\System32\DriverStore\nvshext.dll", "NVIDIA Corporation"));
    }

    #[test]
    fn undo_record_can_only_write_menu_switches() {
        let record = |key: &str, name: &str| {
            read_record(&serde_json::json!([{ "spot": { "machine": true, "key": key, "name": name }, "old": null }]).to_string())
        };
        assert!(record(r"Software\Classes\*\shell\abc", VERB_OFF).is_some());
        assert!(record(BLOCKED, WINRAR).is_some());
        assert!(record(BLOCKED, "abc").is_none());
        assert!(record(r"Software\Classes\*\shell\abc\command", VERB_OFF).is_none());
        assert!(record(r"Software\Classes\exefile\shell\open", VERB_OFF).is_none());
        assert!(record(r"Software\Classes\*\shell\abc", "").is_none());
        assert!(record(r"Software\Microsoft\Windows\CurrentVersion\Run", "x").is_none());
    }

    #[test]
    fn real_menu_is_readable_and_core_verbs_are_locked() {
        let entries = REAL.entries();
        assert!(entries.iter().any(|e| e.item.windows));
        for e in &entries {
            assert!(e.off.iter().chain(&e.seen).all(Spot::is_ours), "{}", e.item.id);
            assert!(e.item.windows || !e.item.id.contains("|open|"), "{}", e.item.id);
            if std::env::var_os("XEM_MENU").is_some() {
                let i = &e.item;
                println!("{} win={} on={} admin={} shift={} thieu={} | {} | {} | {:?} | {:?}", i.name, i.windows, i.on, i.requires_admin, i.shift_only, i.missing_file, i.app, i.publisher, i.places, i.file);
            }
        }
    }
}

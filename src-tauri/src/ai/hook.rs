//! Phần ghi của hộp đen: Claude Code gọi `syssweep-hook.exe --ai-hook` trước mỗi lệnh. Lệnh sắp xóa
//! tệp nằm ngoài dự án thì giữ lại một bản trong kho rồi cho lệnh chạy tiếp.
//!
//! Chạy trong lúc AI đang làm việc nên không bao giờ được chặn, in gì, hay chạy lâu.

use super::{claude_dir, files_in, inside, norm};
use crate::tr;
use crate::util::{app_data_dir, env_path, now_iso};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

pub const HOOK_ARG: &str = "--ai-hook";
const HOOK_EXE: &str = "syssweep-hook.exe";
const TIME_LIMIT: Duration = Duration::from_secs(2);
/// Giữ bản lớn hơn thì ổ đĩa không trống ra dù người dùng cố ý bảo AI dọn.
const MAX_KEEP_BYTES: u64 = 500 * 1024 * 1024;
const MAX_KEEP_FILES: usize = 5_000;
const VAULT_LIMIT_BYTES: u64 = 5 * 1024 * 1024 * 1024;
const VAULT_DAYS: u64 = 30;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Kept {
    pub id: String,
    pub time: String,
    pub session: String,
    pub project: String,
    pub path: String,
    pub is_dir: bool,
    /// Tên trong kho; `None` là không giữ được, `reason` ghi vì sao.
    pub stored: Option<String>,
    pub bytes: u64,
    pub files: u64,
    pub reason: Option<String>,
}

pub fn vault_dir() -> Result<PathBuf, String> {
    let dir = app_data_dir()?.join("hop-den");
    fs::create_dir_all(dir.join("tep")).map_err(|e| {
        tr!("Không tạo được kho giữ của hộp đen: {e}", "Could not create the black box folder: {e}")
    })?;
    Ok(dir)
}

pub fn read_kept(vault: &Path) -> Vec<Kept> {
    fs::read_to_string(vault.join("nhat-ky.jsonl"))
        .map(|text| text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect())
        .unwrap_or_default()
}

pub fn add_kept(vault: &Path, kept: &Kept) -> std::io::Result<()> {
    let line = serde_json::to_string(kept)? + "\n";
    OpenOptions::new().create(true).append(true).open(vault.join("nhat-ky.jsonl"))?.write_all(line.as_bytes())
}

pub fn new_id() -> String {
    let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    format!("{nanos:x}-{:x}", std::process::id())
}

// ==================== Đọc lệnh ====================

/// Tách lệnh thành từng câu, mỗi câu là các từ; hiểu dấu nháy đơn, nháy kép và `\` trước dấu cách.
fn sentences(command: &str) -> Vec<Vec<String>> {
    let mut all = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut word: Option<String> = None;
    let mut quote: Option<char> = None;
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => word.get_or_insert_default().push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (None, '\\') if chars.peek().is_some_and(|n| matches!(n, ' ' | '"' | '\'' | '(' | ')' | '&')) => {
                word.get_or_insert_default().extend(chars.next());
            }
            (None, ' ' | '\t' | ',') => words.extend(word.take()),
            (None, ';' | '\n' | '\r' | '|' | '&' | '(' | ')' | '{' | '}') => {
                words.extend(word.take());
                if !words.is_empty() {
                    all.push(std::mem::take(&mut words));
                }
            }
            (None, c) => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    if !words.is_empty() {
        all.push(words);
    }
    all
}

/// Đường dẫn Windows của một từ trong lệnh; `None` khi có biến không biết giá trị.
fn to_path(word: &str, folder: &Path) -> Option<PathBuf> {
    let home = env_path("USERPROFILE")?;
    let home = home.to_string_lossy();
    let mut text = word.to_string();
    for name in ["${HOME}", "$HOME", "$env:USERPROFILE", "$USERPROFILE", "%USERPROFILE%"] {
        text = text.replace(name, &home);
    }
    if text == "~" || text.starts_with("~/") || text.starts_with(r"~\") {
        text.replace_range(..1, &home);
    }
    if text.contains(['$', '%', '`', '<', '>', '?']) || text.is_empty() {
        return None;
    }
    let bytes = text.as_bytes();
    if bytes[0] == b'/' {
        let is_drive = bytes.len() >= 2 && bytes[1].is_ascii_alphabetic() && (bytes.len() == 2 || bytes[2] == b'/');
        if !is_drive {
            return None;
        }
        text = format!("{}:\\{}", bytes[1] as char, text.get(3..).unwrap_or_default());
    }
    let joined = folder.join(text.replace('/', "\\"));
    let mut plain = PathBuf::new();
    for part in joined.components() {
        match part {
            Component::ParentDir => {
                plain.pop();
            }
            Component::CurDir => {}
            other => plain.push(other),
        }
    }
    plain.is_absolute().then_some(plain)
}

fn expand(path: PathBuf) -> Vec<PathBuf> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    if !name.contains('*') {
        return vec![path];
    }
    let (Some(parent), Some((start, end))) = (path.parent(), name.split_once('*')) else {
        return Vec::new();
    };
    let end = end.rsplit('*').next().unwrap_or_default();
    fs::read_dir(parent)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_lowercase();
            n.len() >= start.len() + end.len() && n.starts_with(start) && n.ends_with(end)
        })
        .map(|e| e.path())
        .collect()
}

/// Các đường dẫn mà lệnh sắp xóa. Chỗ nào không chắc thì bỏ qua, không đoán.
pub fn deletion_targets(command: &str, folder: &Path) -> Vec<PathBuf> {
    let mut here = Some(folder.to_path_buf());
    let mut targets = Vec::new();
    for words in sentences(command) {
        let mut words = words.iter().skip_while(|w| {
            matches!(w.as_str(), "sudo" | "command" | "then" | "do" | "else" | "time")
                || w.split_once('=').is_some_and(|(k, _)| k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        });
        let Some(verb) = words.next().map(|w| w.to_lowercase()) else { continue };
        let verb = verb.rsplit(['/', '\\']).next().unwrap_or_default().trim_end_matches(".exe");
        match verb {
            "cd" | "set-location" | "pushd" => {
                let next = words.find(|w| !w.starts_with('-'));
                here = next.zip(here).and_then(|(w, h)| to_path(w, &h));
            }
            "rm" | "unlink" | "rmdir" | "remove-item" | "ri" | "del" | "erase" | "rd" => {
                let Some(here) = &here else { continue };
                let slash_flags = matches!(verb, "del" | "erase" | "rd" | "rmdir");
                targets.extend(
                    words
                        .filter(|w| !w.starts_with('-'))
                        .filter(|w| !(slash_flags && w.len() == 2 && w.starts_with('/')))
                        .filter_map(|w| to_path(w, here))
                        .flat_map(expand),
                );
            }
            _ => {}
        }
    }
    targets
}

/// Chỗ không cần giữ: chính dự án (đã có git), thư mục tạm, dữ liệu riêng của công cụ AI.
pub fn is_outside(path: &Path, project: &str) -> bool {
    let path = norm(&path.to_string_lossy());
    let project = norm(project);
    !(project.is_empty() || inside(&path, &project) || path.len() <= 3)
        && !["\\temp\\", "\\.claude\\projects\\", "\\.claude\\plans\\", "\\.claude\\todos\\", "\\.codex\\", "\\$recycle.bin\\", "\\node_modules\\"]
            .iter()
            .any(|p| path.contains(p))
        && !["\\temp", "\\node_modules"].iter().any(|p| path.ends_with(p))
}

// ==================== Giữ lại ====================

fn keep_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    // Liên kết cứng không tốn chỗ và xong ngay; khác ổ đĩa thì phải chép
    fs::hard_link(from, to).or_else(|_| fs::copy(from, to).map(|_| ()))
}

pub fn keep(vault: &Path, path: &Path, session: &str, project: &str, copy: bool) -> Option<Kept> {
    let started = Instant::now();
    let meta = fs::symlink_metadata(path).ok()?;
    if crate::util::is_reparse_point(&meta) {
        return None;
    }
    let mut kept = Kept {
        id: new_id(),
        time: now_iso(),
        session: session.to_string(),
        project: project.to_string(),
        path: path.to_string_lossy().to_string(),
        is_dir: meta.is_dir(),
        stored: None,
        bytes: 0,
        files: 0,
        reason: None,
    };
    let stored = vault.join("tep").join(&kept.id);
    let list: Vec<(PathBuf, u64)> = if meta.is_dir() {
        files_in(path, &|_| started.elapsed() < TIME_LIMIT).into_iter().map(|f| (f.path, f.meta.len())).collect()
    } else {
        vec![(path.to_path_buf(), meta.len())]
    };
    kept.bytes = list.iter().map(|(_, n)| n).sum();
    if kept.bytes > MAX_KEEP_BYTES || list.len() > MAX_KEEP_FILES {
        kept.reason = Some(tr!("Quá lớn nên không giữ bản nào", "Too large to keep a copy"));
        return Some(kept);
    }
    for (file, _) in &list {
        if started.elapsed() >= TIME_LIMIT {
            kept.reason = Some(tr!("Hết giờ nên chỉ giữ được một phần", "Ran out of time, only part was kept"));
            break;
        }
        let rel = file.strip_prefix(path).ok().filter(|r| !r.as_os_str().is_empty());
        let to = match rel {
            Some(rel) => stored.join(rel),
            None => stored.join(path.file_name()?),
        };
        let done = if copy { fs::create_dir_all(to.parent()?).and_then(|()| fs::copy(file, &to).map(|_| ())) } else { keep_file(file, &to) };
        kept.files += u64::from(done.is_ok());
    }
    if kept.files > 0 {
        kept.stored = Some(kept.id.clone());
    }
    Some(kept)
}

fn record(input: &str) -> Option<()> {
    let input: Value = serde_json::from_str(input).ok()?;
    let text = |key: &str| input.get(key).and_then(Value::as_str);
    if !matches!(text("tool_name")?, "Bash" | "PowerShell") {
        return None;
    }
    let command = input.get("tool_input")?.get("command")?.as_str()?;
    let folder = text("cwd")?;
    let project = std::env::var("CLAUDE_PROJECT_DIR").unwrap_or_else(|_| folder.to_string());
    let targets = deletion_targets(command, Path::new(folder));
    let mut targets: Vec<PathBuf> = targets.into_iter().filter(|p| is_outside(p, &project)).collect();
    if targets.is_empty() {
        return None;
    }
    targets.truncate(200);
    let vault = vault_dir().ok()?;
    let started = Instant::now();
    for path in targets {
        if started.elapsed() >= TIME_LIMIT {
            break;
        }
        if let Some(kept) = keep(&vault, &path, text("session_id").unwrap_or_default(), &project, false) {
            let _ = add_kept(&vault, &kept);
        }
    }
    Some(())
}

/// Luôn thoát êm: lỗi ở đây không được làm hỏng việc của AI.
pub fn run() {
    let mut input = String::new();
    if std::io::stdin().take(8 * 1024 * 1024).read_to_string(&mut input).is_ok() {
        let _ = std::panic::catch_unwind(|| record(&input));
    }
}

/// Bỏ bản quá 30 ngày, rồi bỏ từ cũ nhất tới khi kho còn dưới 5 GB.
pub fn prune(vault: &Path) {
    let all = read_kept(vault);
    let oldest = chrono::Local::now() - chrono::Duration::days(VAULT_DAYS as i64);
    let mut total = 0u64;
    let mut stay: Vec<&Kept> = all
        .iter()
        .rev()
        .filter(|k| chrono::DateTime::parse_from_rfc3339(&k.time).is_ok_and(|t| t >= oldest))
        .filter(|k| {
            total += if k.stored.is_some() { k.bytes } else { 0 };
            total <= VAULT_LIMIT_BYTES
        })
        .collect();
    stay.reverse();
    if stay.len() == all.len() {
        return;
    }
    let text: String =
        stay.iter().filter_map(|k| serde_json::to_string(k).ok()).map(|l| l + "\n").collect();
    let tmp = vault.join("nhat-ky.tmp");
    if fs::write(&tmp, text).and_then(|()| fs::rename(&tmp, vault.join("nhat-ky.jsonl"))).is_err() {
        return;
    }
    for gone in all.iter().filter(|k| !stay.iter().any(|s| s.id == k.id)) {
        if let Some(name) = gone.stored.as_deref().filter(|n| !n.contains(['/', '\\', '.'])) {
            let _ = fs::remove_dir_all(vault.join("tep").join(name));
        }
    }
}

// ==================== Bật, tắt ====================

fn is_ours(group: &Value) -> bool {
    group.get("hooks").and_then(Value::as_array).is_some_and(|hooks| {
        hooks.iter().any(|h| h.get("command").and_then(Value::as_str).is_some_and(|c| c.contains(HOOK_EXE)))
    })
}

fn with_hook(mut settings: Value, command: Option<&str>) -> Option<Value> {
    let root = settings.as_object_mut()?;
    let hooks = root.entry("hooks").or_insert_with(|| json!({})).as_object_mut()?;
    let list = hooks.entry("PreToolUse").or_insert_with(|| json!([])).as_array_mut()?;
    list.retain(|group| !is_ours(group));
    if let Some(command) = command {
        list.push(json!({
            "matcher": "Bash|PowerShell",
            "hooks": [{ "type": "command", "command": command, "timeout": 5 }]
        }));
    }
    if list.is_empty() {
        hooks.shift_remove("PreToolUse");
    }
    if hooks.is_empty() {
        root.shift_remove("hooks");
    }
    Some(settings)
}

fn read_settings(file: &Path) -> Result<Value, String> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(json!({})),
        Err(e) => return Err(tr!("Không đọc được {}: {e}", "Could not read {}: {e}", file.display())),
    };
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| {
        tr!("Tệp {} đang hỏng nên không sửa: {e}", "{} is damaged, so it was not changed: {e}", file.display())
    })
}

fn write_settings(file: &Path, command: Option<&str>) -> Result<(), String> {
    let settings = with_hook(read_settings(file)?, command).ok_or_else(|| {
        tr!("Tệp {} có khuôn lạ nên không sửa", "{} has an unexpected layout, so it was not changed", file.display())
    })?;
    let failed = |e: std::io::Error| tr!("Không ghi được {}: {e}", "Could not write {}: {e}", file.display());
    if file.exists() {
        fs::copy(file, file.with_extension("json.truoc-syssweep")).map_err(failed)?;
    }
    let text = serde_json::to_string_pretty(&settings).map_err(|e| e.to_string())? + "\n";
    let tmp = file.with_extension("json.syssweep-tmp");
    fs::write(&tmp, text).and_then(|()| fs::rename(&tmp, file)).map_err(failed)
}

pub fn is_recording() -> bool {
    claude_dir()
        .and_then(|d| read_settings(&d.join("settings.json")))
        .ok()
        .and_then(|s| s.get("hooks")?.get("PreToolUse")?.as_array().map(|l| l.iter().any(is_ours)))
        .unwrap_or(false)
}

/// Chép chương trình ghi sang chỗ cố định, vì bản đang mở có thể bị dời hay xóa bất cứ lúc nào.
fn install_exe() -> Result<PathBuf, String> {
    let failed = |e: std::io::Error| tr!("Không cài được phần ghi của hộp đen: {e}", "Could not install the black box recorder: {e}");
    let me = std::env::current_exe().map_err(failed)?;
    let dir = vault_dir()?;
    let exe = dir.join(HOOK_EXE);
    let same = fs::metadata(&exe).ok().zip(fs::metadata(&me).ok()).is_some_and(|(a, b)| {
        a.len() == b.len() && a.modified().ok() >= b.modified().ok()
    });
    if !same {
        if let Some(dll) = me.parent().map(|p| p.join("WebView2Loader.dll")).filter(|p| p.is_file()) {
            fs::copy(dll, dir.join("WebView2Loader.dll")).map_err(failed)?;
        }
        fs::copy(&me, &exe).map_err(failed)?;
    }
    Ok(exe)
}

pub fn set_recording(enabled: bool) -> Result<bool, String> {
    crate::util::ensure_same_account()?;
    let dir = claude_dir()?;
    if !dir.is_dir() {
        return Err(tr!("Máy này chưa cài Claude Code", "Claude Code is not installed on this computer"));
    }
    let file = dir.join("settings.json");
    if enabled {
        let exe = install_exe()?;
        let command = format!("\"{}\" {HOOK_ARG}", exe.to_string_lossy().replace('\\', "/"));
        write_settings(&file, Some(&command))?;
    } else if is_recording() {
        write_settings(&file, None)?;
    }
    Ok(is_recording())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::safe_delete::test_tree::TempTree;

    fn targets(command: &str) -> Vec<String> {
        deletion_targets(command, Path::new(r"D:\du-an")).iter().map(|p| p.display().to_string()).collect()
    }

    #[test]
    fn finds_what_a_command_deletes() {
        let cases: &[(&str, &[&str])] = &[
            ("rm -rf /c/anh/cu \"D:/tai lieu/a b.txt\"", &[r"c:\anh\cu", r"D:\tai lieu\a b.txt"]),
            ("cd /d/khac && rm x.txt ../y", &[r"d:\khac\x.txt", r"d:\y"]),
            ("Remove-Item -Recurse -Force -LiteralPath 'E:\\cu', 'E:\\moi'", &[r"E:\cu", r"E:\moi"]),
            ("del /q C:\\a.log", &[r"C:\a.log"]),
            ("FOO=1 rm build", &[r"D:\du-an\build"]),
            ("echo rm -rf /c/x", &[]),
            ("git commit -m 'rm /c/x'; ls /c", &[]),
            ("rm -rf $DIR/x", &[]),
            ("cd $DIR && rm x", &[]),
        ];
        for (command, want) in cases {
            assert_eq!(targets(command), *want, "{command}");
        }
    }

    #[test]
    fn project_temp_and_drive_roots_are_not_recorded() {
        let outside = |p: &str| is_outside(Path::new(p), "D:/du-an");
        assert!(outside(r"C:\Users\An\Documents\hop-dong.docx"));
        assert!(outside(r"D:\du-an-khac\a"));
        for p in [r"D:\Du-An\src\a.ts", r"C:\Users\An\AppData\Local\Temp\x", r"C:\", r"D:\khac\node_modules\a"] {
            assert!(!outside(p), "{p}");
        }
    }

    #[test]
    fn deleted_folder_survives_in_the_vault() {
        let t = TempTree::new("hopden");
        let vault = t.0.join("kho");
        fs::create_dir_all(vault.join("tep")).unwrap();
        t.file(r"anh\2020\a.jpg", 1);
        t.file(r"anh\b.jpg", 1);
        let kept = keep(&vault, &t.0.join("anh"), "s", "D:\\x", false).unwrap();
        add_kept(&vault, &kept).unwrap();
        fs::remove_dir_all(t.0.join("anh")).unwrap();
        let stored = vault.join("tep").join(kept.stored.unwrap());
        assert_eq!(fs::read(stored.join(r"2020\a.jpg")).unwrap(), b"noi dung");
        assert_eq!((kept.files, read_kept(&vault).len()), (2, 1));
    }

    #[test]
    fn old_copies_are_pruned() {
        let t = TempTree::new("hopdencu");
        fs::create_dir_all(t.0.join(r"tep\cu")).unwrap();
        fs::create_dir_all(t.0.join(r"tep\moi")).unwrap();
        for (id, age) in [("cu", 31), ("moi", 1)] {
            let time = (chrono::Local::now() - chrono::Duration::days(age)).to_rfc3339();
            let kept = Kept { id: id.into(), time, session: String::new(), project: String::new(), path: r"C:\a".into(), is_dir: false, stored: Some(id.into()), bytes: 1, files: 1, reason: None };
            add_kept(&t.0, &kept).unwrap();
        }
        prune(&t.0);
        assert!(!t.0.join(r"tep\cu").exists() && t.0.join(r"tep\moi").exists());
        assert_eq!(read_kept(&t.0).len(), 1);
    }

    #[test]
    fn switching_the_hook_keeps_every_other_setting() {
        let t = TempTree::new("caidat");
        let file = t.0.join("settings.json");
        let before = json!({
            "zeta": 1, "alpha": {"b": 2},
            "hooks": {"PreToolUse": [{"matcher": "Edit", "hooks": [{"type": "command", "command": "cua-toi"}]}], "Stop": []}
        });
        fs::write(&file, serde_json::to_string_pretty(&before).unwrap()).unwrap();
        write_settings(&file, Some("\"C:/x/syssweep-hook.exe\" --ai-hook")).unwrap();
        write_settings(&file, Some("\"C:/x/syssweep-hook.exe\" --ai-hook")).unwrap();
        let on = read_settings(&file).unwrap();
        assert_eq!(on["hooks"]["PreToolUse"].as_array().unwrap().len(), 2);
        write_settings(&file, None).unwrap();
        let off = read_settings(&file).unwrap();
        assert_eq!(off, before);
        assert_eq!(off.as_object().unwrap().keys().next().unwrap(), "zeta", "giữ thứ tự khóa");

        fs::write(&file, "{hong").unwrap();
        assert!(write_settings(&file, None).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "{hong");
    }
}

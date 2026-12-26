//! Hộp đen: tệp mà AI đã tạo, sửa, xóa ngoài dự án của phiên, và cách lấy lại.
//!
//! Đọc từ bản ghi hội thoại mà Claude, Codex vốn đã lưu, cộng với kho giữ của `hook`. Giao diện chỉ
//! thấy đường dẫn và thời gian, không thấy nội dung tệp.

use super::hook::{self, add_kept, deletion_targets, is_outside, keep, read_kept, vault_dir};
use super::{claude_dir, codex_dir, files_in, idle_for, norm};
use crate::disk::BLACK_BOX_SCAN;
use crate::tr;
use crate::util::{ensure_same_account, is_protected_system_path, is_reparse_point};
use memchr::memmem;
use rayon::prelude::*;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const MAX_ENTRIES: usize = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Created,
    Edited,
    Deleted,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlackBoxEntry {
    pub id: String,
    pub tool: String,
    pub time: String,
    pub project: String,
    pub path: String,
    pub action: Action,
    pub changes: u32,
    pub exists: bool,
    /// Nằm trong một kho git, thường là nháp của AI ở bản sao dự án.
    pub in_repo: bool,
    pub restorable: bool,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlackBoxReport {
    pub entries: Vec<BlackBoxEntry>,
    pub days: u32,
    pub sessions: usize,
    pub recording: bool,
    pub duration_ms: u64,
}

/// Nơi lấy lại nội dung cũ.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Original {
    /// Bản sao nguyên byte: `file-history` của Claude hoặc kho giữ.
    Copy(PathBuf),
    /// Nằm trong một dòng của bản ghi hội thoại, bắt đầu ở byte này.
    Transcript { file: PathBuf, at: u64 },
    /// Cả thư mục trong kho giữ.
    Folder(PathBuf),
}

struct Change {
    tool: &'static str,
    session: String,
    project: String,
    time: String,
    path: PathBuf,
    action: Action,
    original: Option<Original>,
    note: Option<String>,
}

static LAST_SCAN: Mutex<Option<HashMap<String, (PathBuf, Original)>>> = Mutex::new(None);

// ==================== Đọc bản ghi ====================

/// Gọi `each` cho từng dòng chứa một trong các dấu, kèm vị trí của dòng.
fn scan_lines(file: &Path, marks: &[&str], go_on: &dyn Fn() -> bool, mut each: impl FnMut(u64, &[u8])) {
    let finders: Vec<_> = marks.iter().map(|m| memmem::Finder::new(m.as_bytes())).collect();
    let Ok(source) = File::open(file) else { return };
    let mut reader = BufReader::with_capacity(1 << 20, source);
    let (mut line, mut at) = (Vec::new(), 0u64);
    while go_on() {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(n) if n > 0 => {
                if at == 0 || finders.iter().any(|f| f.find(&line).is_some()) {
                    each(at, &line);
                }
                at += n as u64;
            }
            _ => return,
        }
    }
}

fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// Bản Claude tự sao trước khi sửa, theo (đường dẫn đã `norm`) → tên tệp sao đầu tiên.
fn history_backups(line: &Value, found: &mut HashMap<String, String>) {
    let Some(files) = line.get("snapshot").and_then(|s| s.get("trackedFileBackups")).and_then(Value::as_object) else {
        return;
    };
    for (key, backup) in files {
        let Some(name) = str_of(backup, "backupFileName") else { continue };
        let path = match str_of(backup, "realParentDir") {
            Some(parent) => Path::new(parent).join(Path::new(key).file_name().unwrap_or_default()),
            None => PathBuf::from(key),
        };
        let current = found.entry(norm(&path.to_string_lossy())).or_insert_with(|| name.to_string());
        let version = |n: &str| n.rsplit("@v").next().and_then(|v| v.parse::<u32>().ok()).unwrap_or(u32::MAX);
        if version(name) < version(current) {
            *current = name.to_string();
        }
    }
}

fn claude_changes(file: &Path, history: &Path, go_on: &dyn Fn() -> bool) -> Vec<Change> {
    const MARKS: &[&str] = &["\"structuredPatch\"", "\"file-history-snapshot\"", "\"name\":\"Bash\"", "\"name\":\"PowerShell\""];
    let mut project = String::new();
    let mut changes: Vec<Change> = Vec::new();
    let mut backups = HashMap::new();
    scan_lines(file, MARKS, go_on, |at, line| {
        let Ok(line) = serde_json::from_slice::<Value>(line) else { return };
        history_backups(&line, &mut backups);
        let Some(cwd) = str_of(&line, "cwd") else { return };
        if project.is_empty() {
            project = cwd.to_string();
        }
        let mut push = |path: PathBuf, action, original, note| {
            if is_outside(&path, &project) {
                changes.push(Change {
                    tool: "Claude",
                    session: str_of(&line, "sessionId").unwrap_or_default().to_string(),
                    project: project.clone(),
                    time: str_of(&line, "timestamp").unwrap_or_default().to_string(),
                    path,
                    action,
                    original,
                    note,
                });
            }
        };
        if let Some((done, path)) = line.get("toolUseResult").and_then(|r| Some((r, str_of(r, "filePath")?))) {
            let action = if str_of(done, "type") == Some("create") { Action::Created } else { Action::Edited };
            let known = done.get("originalFile").is_some_and(Value::is_string) && action == Action::Edited;
            let original = known.then(|| Original::Transcript { file: file.to_path_buf(), at });
            push(PathBuf::from(path), action, original, None);
        }
        let blocks = line.get("message").and_then(|m| m.get("content")).and_then(Value::as_array);
        for block in blocks.into_iter().flatten().filter(|b| str_of(b, "type") == Some("tool_use")) {
            if !matches!(str_of(block, "name"), Some("Bash" | "PowerShell")) {
                continue;
            }
            let Some(command) = block.get("input").and_then(|i| str_of(i, "command")) else { continue };
            for path in deletion_targets(command, Path::new(cwd)) {
                // Tệp còn nguyên nghĩa là lệnh không chạy hoặc đã tạo lại
                if !path.exists() {
                    let note = tr!(
                        "Lệnh xóa của AI không để lại bản nào. Bật ghi hộp đen để lần sau giữ được.",
                        "The AI's delete command left no copy. Turn on recording to keep one next time."
                    );
                    push(path, Action::Deleted, None, Some(note));
                }
            }
        }
    });
    for change in changes.iter_mut().filter(|c| c.action == Action::Edited) {
        if let Some(name) = backups.get(&norm(&change.path.to_string_lossy())) {
            let copy = history.join(&change.session).join(name);
            if !name.contains(['/', '\\']) && copy.is_file() {
                change.original = Some(Original::Copy(copy));
            }
        }
    }
    changes
}

fn codex_changes(file: &Path, go_on: &dyn Fn() -> bool) -> Vec<Change> {
    let mut project = String::new();
    let mut session = String::new();
    let mut changes = Vec::new();
    scan_lines(file, &["\"FileChange\""], go_on, |at, line| {
        let Ok(line) = serde_json::from_slice::<Value>(line) else { return };
        let Some(payload) = line.get("payload") else { return };
        if project.is_empty() {
            project = str_of(payload, "cwd").unwrap_or_default().to_string();
            session = str_of(payload, "id").unwrap_or_default().to_string();
        }
        let Some(item) = payload.get("item").filter(|i| str_of(i, "status") == Some("completed")) else { return };
        for (path, change) in item.get("changes").and_then(Value::as_object).into_iter().flatten() {
            let path = PathBuf::from(path);
            if !is_outside(&path, &project) {
                continue;
            }
            let (action, original, note) = match str_of(change, "type") {
                Some("add") => (Action::Created, None, None),
                Some("delete") => {
                    (Action::Deleted, Some(Original::Transcript { file: file.to_path_buf(), at }), None)
                }
                _ => {
                    let note = tr!(
                        "Codex chỉ ghi phần thay đổi, không có bản cũ đầy đủ",
                        "Codex records only the diff, not the full earlier version"
                    );
                    (Action::Edited, None, Some(note))
                }
            };
            changes.push(Change {
                tool: "Codex",
                session: session.clone(),
                project: project.clone(),
                time: str_of(&line, "timestamp").unwrap_or_default().to_string(),
                path,
                action,
                original,
                note,
            });
        }
    });
    changes
}

fn vault_changes(vault: &Path, days: u32) -> Vec<Change> {
    let since = chrono::Local::now() - chrono::Duration::days(i64::from(days));
    read_kept(vault)
        .into_iter()
        .filter(|k| chrono::DateTime::parse_from_rfc3339(&k.time).is_ok_and(|t| t >= since))
        .filter_map(|k| {
            let path = PathBuf::from(&k.path);
            if path.exists() && k.session != RESTORE_SESSION {
                return None;
            }
            let stored = k.stored.filter(|n| !n.contains(['/', '\\', '.'])).map(|n| vault.join("tep").join(n));
            let original = stored.and_then(|dir| {
                Some(if k.is_dir { Original::Folder(dir) } else { Original::Copy(dir.join(path.file_name()?)) })
            });
            let restored = k.session == RESTORE_SESSION;
            Some(Change {
                tool: if restored { "SysSweep" } else { "Claude" },
                session: if restored { k.id } else { k.session },
                project: k.project,
                time: chrono::DateTime::parse_from_rfc3339(&k.time).ok()?.to_utc().to_rfc3339(),
                path,
                action: if restored { Action::Edited } else { Action::Deleted },
                original,
                note: k.reason,
            })
        })
        .collect()
}

// ==================== Gom ====================

/// Mỗi tệp trong một phiên thành một dòng: lần sửa đầu tiên cho biết nội dung trước khi phiên đụng vào.
fn merge(mut changes: Vec<Change>) -> Vec<(BlackBoxEntry, Option<Original>)> {
    changes.sort_by(|a, b| a.time.cmp(&b.time));
    let mut order: Vec<(String, String)> = Vec::new();
    let mut groups: HashMap<(String, String), Vec<Change>> = HashMap::new();
    for change in changes {
        let key = (change.session.clone(), norm(&change.path.to_string_lossy()));
        if !groups.contains_key(&key) {
            order.push(key.clone());
        }
        groups.entry(key).or_default().push(change);
    }
    let mut found: Vec<(BlackBoxEntry, Option<Original>)> = order
        .into_iter()
        .filter_map(|key| groups.remove(&key))
        .filter_map(|group| {
            let (first, last) = (group.first()?, group.last()?);
            let exists = last.path.exists();
            let born_here = first.action == Action::Created;
            let deleted = last.action == Action::Deleted && !exists;
            // Vừa tạo vừa xóa trong một phiên là tệp nháp của chính AI
            if born_here && deleted {
                return None;
            }
            let action = if deleted { Action::Deleted } else { first.action };
            // Tệp bị xóa thì lấy bản ngay trước khi xóa; tệp bị sửa thì lấy bản trước lần sửa đầu
            let original = if deleted {
                group.iter().rev().find_map(|c| c.original.clone())
            } else {
                first.original.clone()
            };
            let original = original.filter(|_| !born_here);
            let entry = BlackBoxEntry {
                id: String::new(),
                tool: last.tool.to_string(),
                time: last.time.clone(),
                project: last.project.clone(),
                path: last.path.to_string_lossy().to_string(),
                action,
                changes: group.iter().filter(|c| c.action != Action::Deleted).count() as u32,
                exists,
                in_repo: last.path.ancestors().skip(1).any(|p| p.join(".git").exists()),
                restorable: original.is_some(),
                note: group.iter().rev().find_map(|c| c.note.clone()).filter(|_| original.is_none()),
            };
            Some((entry, original))
        })
        .collect();
    found.sort_by(|a, b| b.0.time.cmp(&a.0.time));
    found.truncate(MAX_ENTRIES);
    for (i, (entry, _)) in found.iter_mut().enumerate() {
        entry.id = format!("bb-{i}");
    }
    found
}

fn recent_transcripts(dir: &Path, days: u32) -> Vec<PathBuf> {
    let limit = Duration::from_secs(u64::from(days) * 86_400);
    files_in(dir, &|_| true)
        .into_iter()
        .filter(|f| f.path.extension().is_some_and(|x| x == "jsonl"))
        .filter(|f| f.meta.modified().is_ok_and(|m| !idle_for(m, limit)))
        .map(|f| f.path)
        .collect()
}

pub fn scan_black_box(days: u32) -> Result<BlackBoxReport, String> {
    let started = Instant::now();
    ensure_same_account()?;
    let days = days.clamp(1, 90);
    let ticket = BLACK_BOX_SCAN.begin();
    let go_on = || !ticket.cancelled();
    let vault = vault_dir()?;
    hook::prune(&vault);

    let claude = claude_dir()?;
    let history = claude.join("file-history");
    let claude_files = recent_transcripts(&claude.join("projects"), days);
    let codex_files = recent_transcripts(&codex_dir()?.join("sessions"), days);
    let sessions = claude_files.len() + codex_files.len();
    let read = |file: &PathBuf, codex: bool| {
        let found = if codex { codex_changes(file, &go_on) } else { claude_changes(file, &history, &go_on) };
        ticket.count_files(1);
        found
    };
    let mut changes: Vec<Change> = claude_files
        .par_iter()
        .map(|f| (f, false))
        .chain(codex_files.par_iter().map(|f| (f, true)))
        .flat_map_iter(|(f, codex)| read(f, codex))
        .collect();
    ticket.check()?;
    let since = (chrono::Utc::now() - chrono::Duration::days(i64::from(days))).to_rfc3339();
    changes.retain(|c| c.time.as_str() >= since.as_str());
    changes.extend(vault_changes(&vault, days));

    let found = merge(changes);
    if let Ok(mut last) = LAST_SCAN.lock() {
        *last = Some(
            found
                .iter()
                .filter_map(|(e, o)| Some((e.id.clone(), (PathBuf::from(&e.path), o.clone()?))))
                .collect(),
        );
    }
    Ok(BlackBoxReport {
        entries: found.into_iter().map(|(e, _)| e).collect(),
        days,
        sessions,
        recording: hook::is_recording(),
        duration_ms: started.elapsed().as_millis() as u64,
    })
}

// ==================== Lấy lại ====================

/// Bản hiện tại được cất với phiên này, để việc lấy lại cũng lấy lại được.
const RESTORE_SESSION: &str = "syssweep-restore";

fn read_original(original: &Original, path: &Path) -> Option<Vec<u8>> {
    match original {
        Original::Copy(copy) => fs::read(copy).ok(),
        Original::Folder(_) => None,
        Original::Transcript { file, at } => {
            let mut reader = BufReader::new(File::open(file).ok()?);
            reader.seek(SeekFrom::Start(*at)).ok()?;
            let mut line = Vec::new();
            reader.read_until(b'\n', &mut line).ok()?;
            let line: Value = serde_json::from_slice(&line).ok()?;
            let text = match line.get("toolUseResult") {
                Some(done) => str_of(done, "originalFile")?.to_string(),
                None => {
                    let changes = line.get("payload")?.get("item")?.get("changes")?.as_object()?;
                    let wanted = norm(&path.to_string_lossy());
                    str_of(changes.iter().find(|(p, _)| norm(p) == wanted)?.1, "content")?.to_string()
                }
            };
            Some(like_current_file(text, path))
        }
    }
}

/// Bản ghi hội thoại bỏ mất `\r` và BOM, nên lấy theo tệp đang có trên ổ.
fn like_current_file(text: String, path: &Path) -> Vec<u8> {
    let current = fs::read(path).unwrap_or_default();
    let mut text = text;
    if !text.contains("\r\n") && memmem::find(&current, b"\r\n").is_some() {
        text = text.replace('\n', "\r\n");
    }
    let mut bytes = text.into_bytes();
    const BOM: &[u8] = &[0xEF, 0xBB, 0xBF];
    if current.starts_with(BOM) && !bytes.starts_with(BOM) {
        bytes.splice(0..0, BOM.iter().copied());
    }
    bytes
}

fn restore(vault: &Path, path: &Path, original: &Original) -> Result<String, String> {
    if is_protected_system_path(path) {
        return Err(tr!("Đây là vùng của Windows nên không ghi vào", "This is a Windows system area, so nothing was written"));
    }
    let shown = path.display();
    let failed = |e: std::io::Error| tr!("Không ghi được {shown}: {e}", "Could not write {shown}: {e}");
    if let Original::Folder(stored) = original {
        let mut back = 0;
        for file in files_in(stored, &|_| true) {
            let Ok(rel) = file.path.strip_prefix(stored) else { continue };
            let to = path.join(rel);
            // Tệp đã có lại rồi thì giữ bản đang có
            if to.exists() {
                continue;
            }
            fs::create_dir_all(to.parent().unwrap_or(path)).and_then(|()| fs::copy(&file.path, &to)).map_err(failed)?;
            back += 1;
        }
        return Ok(tr!("Đã lấy lại {back} tệp vào {shown}", "Files restored to {shown}: {back}"));
    }
    let content = read_original(original, path).ok_or_else(|| {
        tr!("Bản cũ không còn đọc được", "The earlier version can no longer be read")
    })?;
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.is_dir() || is_reparse_point(&meta) {
            return Err(tr!("{shown} giờ không còn là tệp thường", "{shown} is no longer a regular file"));
        }
        let kept = keep(vault, path, RESTORE_SESSION, "SysSweep", true)
            .filter(|k| k.stored.is_some())
            .ok_or_else(|| tr!("Không cất được bản hiện tại nên chưa đổi gì", "Could not save the current version, so nothing was changed"))?;
        add_kept(vault, &kept).map_err(failed)?;
    }
    let tmp = path.with_file_name(format!("{}.syssweep-tmp", path.file_name().unwrap_or_default().to_string_lossy()));
    fs::create_dir_all(path.parent().unwrap_or(path))
        .and_then(|()| fs::write(&tmp, content))
        .and_then(|()| fs::rename(&tmp, path))
        .map_err(failed)?;
    Ok(tr!("Đã lấy lại {shown}", "Restored {shown}"))
}

pub fn restore_black_box(id: String) -> Result<String, String> {
    ensure_same_account()?;
    let (path, original) = LAST_SCAN
        .lock()
        .ok()
        .and_then(|last| last.as_ref()?.get(&id).cloned())
        .ok_or_else(|| tr!("Danh sách đã cũ, hãy quét lại", "The list is out of date; scan again"))?;
    restore(&vault_dir()?, &path, &original)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::safe_delete::test_tree::TempTree;
    use serde_json::json;

    fn write_lines(path: &Path, lines: &[Value]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, lines.iter().map(|l| l.to_string() + "\n").collect::<String>()).unwrap();
    }

    fn edit(path: &str, original: Value, time: &str) -> Value {
        json!({"cwd": "D:\\du-an", "sessionId": "s1", "timestamp": time,
            "toolUseResult": {"filePath": path, "originalFile": original, "structuredPatch": []}})
    }

    #[test]
    fn first_edit_gives_the_content_before_the_session() {
        let t = TempTree::new("hd1");
        let log = t.0.join("s1.jsonl");
        write_lines(&log, &[
            json!({"cwd": "D:\\du-an", "sessionId": "s1", "type": "user"}),
            edit(r"D:\du-an\trong.txt", json!("x"), "2026-12-01T00:00:00Z"),
            edit(r"E:\ghi-chu\a.txt", json!("bản đầu\n"), "2026-12-01T00:00:01Z"),
            edit(r"E:\ghi-chu\a.txt", json!("bản hai\n"), "2026-12-01T00:00:02Z"),
        ]);
        let found = merge(claude_changes(&log, &t.0, &|| true));
        assert_eq!(found.len(), 1, "tệp trong dự án không tính");
        let (entry, original) = &found[0];
        assert_eq!((entry.changes, entry.action), (2, Action::Edited));
        let content = read_original(original.as_ref().unwrap(), Path::new(&entry.path)).unwrap();
        assert_eq!(content, "bản đầu\n".as_bytes());
    }

    #[test]
    fn exact_backup_of_claude_is_preferred() {
        let t = TempTree::new("hd2");
        let log = t.0.join("s1.jsonl");
        fs::create_dir_all(t.0.join("s1")).unwrap();
        fs::write(t.0.join(r"s1\ab@v1"), "nguyên byte\r\n").unwrap();
        let backup = |v: u32| json!({"type": "file-history-snapshot", "snapshot": {"trackedFileBackups": {
            "ghi-chu\\a.txt": {"backupFileName": format!("ab@v{v}"), "realParentDir": "E:\\ghi-chu"}}}});
        write_lines(&log, &[
            json!({"cwd": "D:\\du-an"}),
            backup(2),
            backup(1),
            edit(r"E:\ghi-chu\a.txt", Value::Null, "2026-12-01T00:00:01Z"),
        ]);
        let changes = claude_changes(&log, &t.0, &|| true);
        assert_eq!(changes[0].original, Some(Original::Copy(t.0.join("s1").join("ab@v1"))));
    }

    #[test]
    fn deleted_by_codex_comes_back_and_drafts_are_hidden() {
        let t = TempTree::new("hd3");
        let log = t.0.join("c.jsonl");
        let item = |time: &str, changes: Value| json!({"timestamp": time, "payload": {"type": "item_completed",
            "item": {"type": "FileChange", "status": "completed", "changes": changes}}});
        write_lines(&log, &[
            json!({"timestamp": "2026-12-01T00:00:00Z", "payload": {"id": "c1", "cwd": "D:\\du-an"}}),
            item("2026-12-01T00:00:01Z", json!({"E:\\cu.txt": {"type": "delete", "content": "nội dung cũ"}})),
            item("2026-12-01T00:00:02Z", json!({"E:\\nhap.txt": {"type": "add", "content": "x"}})),
            item("2026-12-01T00:00:03Z", json!({"E:\\nhap.txt": {"type": "delete", "content": "x"}})),
        ]);
        let found = merge(codex_changes(&log, &|| true));
        assert_eq!(found.len(), 1);
        let (entry, original) = &found[0];
        assert_eq!((entry.path.as_str(), entry.action), (r"E:\cu.txt", Action::Deleted));
        assert_eq!(read_original(original.as_ref().unwrap(), Path::new(r"E:\cu.txt")).unwrap(), "nội dung cũ".as_bytes());
    }

    #[test]
    fn restoring_keeps_the_current_version_and_line_endings() {
        let t = TempTree::new("hd4");
        let vault = t.0.join("kho");
        fs::create_dir_all(vault.join("tep")).unwrap();
        let log = t.0.join("s1.jsonl");
        let path = t.0.join("a.txt");
        fs::write(&path, "mới\r\n").unwrap();
        write_lines(&log, &[edit(&path.to_string_lossy(), json!("cũ\nhai\n"), "2026-12-01T00:00:01Z")]);
        restore(&vault, &path, &Original::Transcript { file: log, at: 0 }).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "cũ\r\nhai\r\n");

        let undo = vault_changes(&vault, 1).pop().unwrap();
        restore(&vault, &path, undo.original.as_ref().unwrap()).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "mới\r\n");
        assert!(restore(&vault, Path::new(r"C:\Windows\System32\a.txt"), &Original::Copy(path)).is_err());
    }

    #[test]
    fn restoring_a_folder_never_overwrites() {
        let t = TempTree::new("hd5");
        let stored = t.file(r"kho\a.txt", 1).parent().unwrap().to_path_buf();
        t.file(r"kho\sau\b.txt", 1);
        let target = t.0.join("anh");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("a.txt"), "bản mới").unwrap();
        restore(&t.0, &target, &Original::Folder(stored)).unwrap();
        assert_eq!(fs::read_to_string(target.join("a.txt")).unwrap(), "bản mới");
        assert!(target.join(r"sau\b.txt").is_file());
    }

    #[test]
    #[ignore = "chỉ đọc, xem thử trên máy thật"]
    fn show_real_black_box() {
        let r = scan_black_box(7).unwrap();
        let count = |a| r.entries.iter().filter(|e| e.action == a).count();
        println!("{} phiên, {} dòng: tạo {}, sửa {}, xóa {}, lấy lại được {}, {} ms", r.sessions, r.entries.len(),
            count(Action::Created), count(Action::Edited), count(Action::Deleted),
            r.entries.iter().filter(|e| e.restorable).count(), r.duration_ms);
        for e in r.entries.iter().take(25) {
            println!("{:?} {} {} lấy lại: {}, kho: {}", e.action, e.tool, e.path, e.restorable, e.in_repo);
        }
    }
}

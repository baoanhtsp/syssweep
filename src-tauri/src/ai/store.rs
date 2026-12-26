//! Hội thoại đã lưu và các mục tạo lại được của công cụ AI.
//!
//! Hội thoại là dữ liệu của người dùng nên chỉ nén, không xóa. Mục tạo lại được (bộ nhớ đệm, phiên
//! bản cũ, trình duyệt không gói nào dùng) mới cho xóa.

use super::{claude_dir, codex_dir, files_in, home, idle_for, norm, subdirs, FoundFile};
use crate::cleaner::{CleanItemResult, CleanResult};
use crate::disk::{AI_COMPRESS, AI_STORE_SCAN};
use crate::optimizer::process::{process_identity, process_tree};
use crate::util::safe_delete::delete_ai_temp;
use crate::util::{
    ensure_exclusions_ready, ensure_same_account, env_path, is_excluded_path, record_clean_history,
    system_time_to_iso, to_wide_null,
};
use crate::{tr, trs};
use rayon::prelude::*;
use serde::Serialize;
use std::fs::{self, File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};
use windows_sys::Win32::Foundation::{
    GetLastError, SetLastError, ERROR_OBJECT_NOT_EXTERNALLY_BACKED,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetCompressedFileSizeW, WofSetFileDataLocation, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
    FILE_SHARE_READ,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

const MIN_IDLE_DAYS: u32 = 3;
/// Nhỏ hơn mức này thì nén không bớt được cụm nào trên ổ.
const MIN_COMPRESS_BYTES: u64 = 16 * 1024;
const MIN_ITEM_BYTES: u64 = 5 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiConversationGroup {
    pub id: String,
    pub tool: String,
    pub path: String,
    pub total_bytes: u64,
    /// Chỗ thật sự chiếm trên ổ, sau khi nén.
    pub disk_bytes: u64,
    pub file_count: u64,
    pub compressible_files: u64,
    pub compressible_bytes: u64,
    pub compressed_files: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiStoreItem {
    pub path: String,
    pub name: String,
    pub tool: String,
    /// "cache" | "oldVersion" | "browser"
    pub kind: String,
    pub size_bytes: u64,
    pub file_count: u64,
    pub last_used: String,
    pub locked_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiStoreReport {
    pub conversations: Vec<AiConversationGroup>,
    pub items: Vec<AiStoreItem>,
    pub min_idle_days: u32,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompressResult {
    pub files: u64,
    pub skipped: u64,
    pub before_bytes: u64,
    pub after_bytes: u64,
    pub cancelled: bool,
}

// ==================== Hội thoại ====================

struct Source {
    id: &'static str,
    tool: &'static str,
    path: PathBuf,
}

fn sources() -> Result<Vec<Source>, String> {
    let gemini = home()?.join(".gemini");
    let codex = codex_dir()?;
    let all = [
        ("claude", "Claude", claude_dir()?.join("projects")),
        ("codex", "Codex", codex.join("sessions")),
        ("codex-archived", "Codex", codex.join("archived_sessions")),
        ("gemini", "Gemini CLI", gemini.join("tmp")),
        ("antigravity", trs!("Antigravity · nhật ký làm việc", "Antigravity · work logs"), gemini.join(r"antigravity\brain")),
        ("antigravity-chat", "Antigravity", gemini.join(r"antigravity\conversations")),
        ("antigravity-ide", trs!("Antigravity IDE · nhật ký làm việc", "Antigravity IDE · work logs"), gemini.join(r"antigravity-ide\brain")),
        ("antigravity-ide-chat", "Antigravity IDE", gemini.join(r"antigravity-ide\conversations")),
        ("antigravity-cli", "Antigravity CLI", gemini.join("antigravity-cli")),
        ("cursor", "Cursor", home()?.join(r".cursor\projects")),
    ];
    Ok(all
        .into_iter()
        .filter(|(_, _, path)| path.is_dir())
        .map(|(id, tool, path)| Source { id, tool, path })
        .collect())
}

/// Cơ sở dữ liệu được mở ghi thất thường nên không nén; ảnh, video vốn đã nén.
fn worth_compressing(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    ![
        ".db", ".sqlite", ".sqlite3", "-wal", "-shm", "-journal", ".lock", ".png", ".jpg", ".jpeg", ".webp",
        ".gif", ".mp4", ".webm", ".mp3", ".zip", ".gz", ".zst", ".exe", ".dll",
    ]
    .iter()
    .any(|end| name.ends_with(end))
}

fn size_on_disk(path: &Path) -> Option<u64> {
    let wide = to_wide_null(&path.to_string_lossy());
    let mut high = 0u32;
    unsafe {
        SetLastError(0);
        let low = GetCompressedFileSizeW(wide.as_ptr(), &mut high);
        (low != u32::MAX || GetLastError() == 0).then(|| (u64::from(high) << 32) | u64::from(low))
    }
}

struct Measured {
    file: FoundFile,
    size: u64,
    on_disk: u64,
}

impl Measured {
    fn of(file: FoundFile) -> Self {
        let size = file.meta.len();
        let on_disk = if size < MIN_COMPRESS_BYTES { size } else { size_on_disk(&file.path).unwrap_or(size) };
        Self { file, size, on_disk }
    }

    fn is_compressed(&self) -> bool {
        self.on_disk < self.size
    }

    fn can_compress(&self, idle: Duration) -> bool {
        self.size >= MIN_COMPRESS_BYTES
            && !self.is_compressed()
            && self.file.meta.modified().is_ok_and(|m| idle_for(m, idle))
            && worth_compressing(&self.file.path)
            && !is_excluded_path(&self.file.path)
    }
}

fn days(n: u32) -> Duration {
    Duration::from_secs(u64::from(n.max(MIN_IDLE_DAYS)) * 86_400)
}

/// Mở độc quyền phần ghi: tệp nào còn chương trình đang ghi thì không mở được và được bỏ qua.
fn open_exclusive(path: &Path) -> Option<File> {
    OpenOptions::new()
        .access_mode(FILE_GENERIC_READ | FILE_GENERIC_WRITE)
        .share_mode(FILE_SHARE_READ)
        .open(path)
        .ok()
}

fn compress_file(path: &Path) -> bool {
    const WOF_PROVIDER_FILE: u32 = 2;
    #[repr(C)]
    struct FileCompressionInfo {
        algorithm: u32,
        flags: u32,
    }
    const LZX: u32 = 1;
    let Some(file) = open_exclusive(path) else {
        return false;
    };
    let info = FileCompressionInfo { algorithm: LZX, flags: 0 };
    // SAFETY: `info` đúng khuôn WOF_FILE_COMPRESSION_INFO_V1 và sống hết lời gọi.
    let hr = unsafe {
        WofSetFileDataLocation(
            file.as_raw_handle() as _,
            WOF_PROVIDER_FILE,
            std::ptr::from_ref(&info).cast(),
            std::mem::size_of::<FileCompressionInfo>() as u32,
        )
    };
    hr >= 0
}

fn expand_file(path: &Path) -> bool {
    const FSCTL_DELETE_EXTERNAL_BACKING: u32 = 0x0009_0314;
    let Some(file) = open_exclusive(path) else {
        return false;
    };
    let mut returned = 0u32;
    // Mở để ghi thì Windows thường đã tự bung rồi, nên "không còn nén" cũng là xong.
    // SAFETY: mã điều khiển này không nhận hay trả bộ đệm nào.
    unsafe {
        DeviceIoControl(
            file.as_raw_handle() as _,
            FSCTL_DELETE_EXTERNAL_BACKING,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        ) != 0
            || GetLastError() == ERROR_OBJECT_NOT_EXTERNALLY_BACKED
    }
}

fn chosen_files(ids: &[String]) -> Result<Vec<FoundFile>, String> {
    ensure_same_account()?;
    ensure_exclusions_ready()?;
    let files: Vec<FoundFile> = sources()?
        .iter()
        .filter(|s| ids.iter().any(|id| id == s.id))
        .flat_map(|s| files_in(&s.path, &|_| true))
        .collect();
    if files.is_empty() {
        return Err(tr!("Chưa chọn nhóm hội thoại nào", "No conversation group selected"));
    }
    Ok(files)
}

fn rewrite(files: Vec<Measured>, change: fn(&Path) -> bool) -> Result<CompressResult, String> {
    let ticket = AI_COMPRESS.begin();
    let (done, skipped, before, after) =
        (AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0));
    // LZX dùng hết mọi nhân thì máy đứng, nên chừa lại ít nhất một nửa.
    let threads = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 6));
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().map_err(|e| e.to_string())?;
    pool.install(|| {
        files.par_iter().for_each(|f| {
            if ticket.cancelled() {
                return;
            }
            if change(&f.file.path) {
                done.fetch_add(1, Ordering::Relaxed);
                before.fetch_add(f.on_disk, Ordering::Relaxed);
                after.fetch_add(size_on_disk(&f.file.path).unwrap_or(f.on_disk), Ordering::Relaxed);
            } else {
                skipped.fetch_add(1, Ordering::Relaxed);
            }
            ticket.count_files(1);
        });
    });
    Ok(CompressResult {
        files: done.into_inner(),
        skipped: skipped.into_inner(),
        before_bytes: before.into_inner(),
        after_bytes: after.into_inner(),
        cancelled: ticket.cancelled(),
    })
}

pub fn compress_conversations(ids: Vec<String>, min_idle_days: u32) -> Result<CompressResult, String> {
    let idle = days(min_idle_days);
    let files: Vec<Measured> = chosen_files(&ids)?
        .into_par_iter()
        .map(Measured::of)
        .filter(|m| m.can_compress(idle))
        .collect();
    let result = rewrite(files, compress_file)?;
    if result.files > 0 {
        record_clean_history(
            "ai_compress",
            &tr!("Nén {} hội thoại AI cũ, không xóa tệp nào", "Compressed old AI conversations ({}), nothing deleted", result.files),
            result.before_bytes.saturating_sub(result.after_bytes),
            0,
            0,
            true,
        );
    }
    Ok(result)
}

pub fn expand_conversations(ids: Vec<String>) -> Result<CompressResult, String> {
    let files: Vec<Measured> = chosen_files(&ids)?
        .into_par_iter()
        .map(Measured::of)
        .filter(Measured::is_compressed)
        .collect();
    let needed: u64 = files.iter().map(|f| f.size - f.on_disk).sum();
    let free = crate::disk::list_drives()?
        .into_iter()
        .find(|d| files.first().is_some_and(|f| norm(&f.file.path.to_string_lossy()).starts_with(&norm(&d.letter))))
        .map_or(u64::MAX, |d| d.free_bytes);
    const HEADROOM: u64 = 2 * 1024 * 1024 * 1024;
    if free < needed.saturating_add(HEADROOM) {
        return Err(tr!("Ổ đĩa không đủ chỗ để bung các tệp này", "Not enough free space to expand these files"));
    }
    rewrite(files, expand_file)
}

// ==================== Mục tạo lại được ====================

struct Candidate {
    path: PathBuf,
    name: String,
    tool: &'static str,
    kind: &'static str,
    locked: Option<String>,
}

/// Đường dẫn (đã `norm`) của mọi chương trình đang chạy.
fn running_programs() -> Vec<String> {
    process_tree().iter().filter_map(|p| process_identity(p.pid)).map(|i| norm(&i.path)).collect()
}

const ELECTRON_CACHES: &[&str] = &[
    "Cache", "Code Cache", "GPUCache", "DawnCache", "DawnGraphiteCache", "DawnWebGPUCache",
    "GrShaderCache", "ShaderCache", "GPUPersistentCache", "CachedData", "logs",
];

fn app_caches(roaming: &Path, running: &[String]) -> Vec<Candidate> {
    let apps = [
        ("Claude", "Claude", "claude.exe"),
        ("Codex", "Codex", "codex.exe"),
        ("Cursor", "Cursor", "cursor.exe"),
        ("Windsurf", "Windsurf", "windsurf.exe"),
        ("Antigravity", "Antigravity", "antigravity.exe"),
        ("Antigravity IDE", "Antigravity IDE", "antigravity ide.exe"),
    ];
    apps.into_iter()
        .flat_map(|(tool, folder, exe)| {
            let open = running.iter().any(|p| p.ends_with(&format!("\\{exe}")));
            ELECTRON_CACHES.iter().map(move |cache| (tool, folder, open, cache))
        })
        .map(|(tool, folder, open, cache)| Candidate {
            path: roaming.join(folder).join(cache),
            name: format!("{tool} · {cache}"),
            tool,
            kind: "cache",
            locked: open.then(|| tr!("{tool} đang mở, đóng lại rồi quét lại", "{tool} is open; close it and scan again")),
        })
        .filter(|c| c.path.is_dir())
        .collect()
}

fn version_of(name: &str) -> Option<Vec<u64>> {
    let parts: Option<Vec<u64>> = name.split('.').map(|p| p.parse().ok()).collect();
    parts.filter(|p| p.len() >= 2)
}

/// Mọi phiên bản trừ bản mới nhất; bản đang chạy thì khóa.
fn old_versions(parent: &Path, prefix: &str, tool: &'static str, running: &[String]) -> Vec<Candidate> {
    let mut found: Vec<(Vec<u64>, PathBuf, String)> = fs::read_dir(parent)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let version = version_of(name.strip_prefix(prefix)?)?;
            Some((version, e.path(), name))
        })
        .collect();
    found.sort();
    found.pop();
    found
        .into_iter()
        .map(|(_, path, name)| {
            let root = norm(&path.to_string_lossy());
            Candidate {
                locked: running
                    .iter()
                    .any(|p| super::inside(p, &root))
                    .then(|| tr!("Phiên bản này đang chạy", "This version is running")),
                name: format!("{tool} {}", name.strip_prefix(prefix).unwrap_or(&name)),
                path,
                tool,
                kind: "oldVersion",
            }
        })
        .collect()
}

/// Thư mục trình duyệt mà một gói playwright-core cần, theo `browsers.json` của nó.
fn needed_browsers(package: &Path) -> Option<Vec<String>> {
    let text = fs::read_to_string(package.join("browsers.json")).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    let mut dirs = Vec::new();
    for browser in json.get("browsers")?.as_array()? {
        let name = browser.get("name")?.as_str()?.replace('-', "_");
        let overrides = browser.get("revisionOverrides").and_then(|o| o.as_object());
        let revisions = browser
            .get("revision")
            .into_iter()
            .chain(overrides.into_iter().flat_map(|o| o.values()))
            .filter_map(|r| r.as_str());
        dirs.extend(revisions.map(|r| format!("{name}-{r}")));
    }
    Some(dirs)
}

/// Playwright ghi mỗi gói đang dùng kho trình duyệt vào `.links`; chính nó cũng dọn theo danh sách này.
fn playwright_browsers(store: &Path) -> Vec<Candidate> {
    let mut users: Vec<(String, Vec<String>)> = Vec::new();
    for link in fs::read_dir(store.join(".links")).into_iter().flatten().flatten() {
        let Ok(target) = fs::read_to_string(link.path()) else { return Vec::new() };
        let package = PathBuf::from(target.trim());
        if !package.is_dir() {
            continue;
        }
        let Some(needed) = needed_browsers(&package) else { return Vec::new() };
        let owner = package
            .ancestors()
            .skip_while(|p| p.components().any(|c| c.as_os_str() == "node_modules"))
            .find_map(|p| p.file_name())
            .map_or_else(|| package.display().to_string(), |n| n.to_string_lossy().to_string());
        users.push((owner, needed));
    }
    if users.is_empty() {
        return Vec::new();
    }
    subdirs(store)
        .into_iter()
        .filter_map(|path| {
            let name = path.file_name()?.to_string_lossy().to_string();
            let (_, revision) = name.rsplit_once('-')?;
            revision.parse::<u64>().ok()?;
            let owners: Vec<&str> =
                users.iter().filter(|(_, needed)| needed.contains(&name)).map(|(o, _)| o.as_str()).collect();
            let owners = owners.join(", ");
            Some(Candidate {
                locked: (!owners.is_empty()).then(|| tr!("{owners} đang dùng", "Used by {owners}")),
                name: format!("Playwright {name}"),
                path,
                tool: "Playwright",
                kind: "browser",
            })
        })
        .collect()
}

fn candidates() -> Result<Vec<Candidate>, String> {
    let running = running_programs();
    let mut all = Vec::new();
    if let Some(roaming) = env_path("APPDATA") {
        all.extend(app_caches(&roaming, &running));
        all.extend(old_versions(&roaming.join(r"Claude\claude-code"), "", "Claude Code", &running));
    }
    if let Some(local) = env_path("LOCALAPPDATA") {
        all.extend(old_versions(&local.join("AnthropicClaude"), "app-", "Claude", &running));
        all.extend(playwright_browsers(&local.join("ms-playwright")));
    }
    all.extend(old_versions(&home()?.join(r".local\share\claude\versions"), "", "Claude Code", &running));
    for c in &mut all {
        if c.locked.is_none() && is_excluded_path(&c.path) {
            c.locked = Some(trs!("Nằm trong Vùng bảo vệ", "In Protected Folders").to_string());
        }
    }
    Ok(all)
}

pub fn scan_ai_store(min_idle_days: u32) -> Result<AiStoreReport, String> {
    let started = Instant::now();
    ensure_same_account()?;
    ensure_exclusions_ready()?;
    let idle = days(min_idle_days);
    let ticket = AI_STORE_SCAN.begin();
    let go_on = |n: u64| {
        ticket.count_files(n);
        !ticket.cancelled()
    };
    let (conversations, items) = rayon::join(
        || {
            sources().map(|list| {
                list.par_iter()
                    .map(|s| {
                        let files: Vec<Measured> =
                            files_in(&s.path, &go_on).into_par_iter().map(Measured::of).collect();
                        let compressible: Vec<&Measured> = files.iter().filter(|f| f.can_compress(idle)).collect();
                        AiConversationGroup {
                            id: s.id.to_string(),
                            tool: s.tool.to_string(),
                            path: s.path.to_string_lossy().to_string(),
                            total_bytes: files.iter().map(|f| f.size).sum(),
                            disk_bytes: files.iter().map(|f| f.on_disk).sum(),
                            file_count: files.len() as u64,
                            compressible_files: compressible.len() as u64,
                            compressible_bytes: compressible.iter().map(|f| f.size).sum(),
                            compressed_files: files.iter().filter(|f| f.is_compressed()).count() as u64,
                        }
                    })
                    .filter(|g| g.file_count > 0)
                    .collect::<Vec<_>>()
            })
        },
        || {
            candidates().map(|list| {
                list.into_par_iter()
                    .map(|c| {
                        let files = if c.path.is_dir() {
                            files_in(&c.path, &go_on)
                        } else {
                            fs::metadata(&c.path)
                                .map(|meta| vec![FoundFile { path: c.path.clone(), meta }])
                                .unwrap_or_default()
                        };
                        let last = files.iter().filter_map(|f| f.meta.modified().ok()).max();
                        AiStoreItem {
                            path: c.path.to_string_lossy().to_string(),
                            name: c.name,
                            tool: c.tool.to_string(),
                            kind: c.kind.to_string(),
                            size_bytes: files.iter().map(|f| f.meta.len()).sum(),
                            file_count: files.len() as u64,
                            last_used: system_time_to_iso(last.unwrap_or(SystemTime::UNIX_EPOCH)),
                            locked_reason: c.locked,
                        }
                    })
                    .filter(|i| i.size_bytes >= MIN_ITEM_BYTES)
                    .collect::<Vec<_>>()
            })
        },
    );
    let (mut conversations, mut items) = (conversations?, items?);
    ticket.check()?;
    conversations.sort_by_key(|g| std::cmp::Reverse(g.total_bytes));
    items.sort_by_key(|i| (i.locked_reason.is_some(), std::cmp::Reverse(i.size_bytes)));
    Ok(AiStoreReport {
        conversations,
        items,
        min_idle_days: min_idle_days.max(MIN_IDLE_DAYS),
        duration_ms: started.elapsed().as_millis() as u64,
    })
}

/// Xóa hẳn từng đường dẫn mà `check` cho phép, ghi vào lịch sử dọn.
pub(super) fn delete_checked(
    paths: &[String],
    source: &str,
    title: &str,
    check: impl Fn(&Path) -> Result<(), String>,
) -> Result<CleanResult, String> {
    if paths.is_empty() {
        return Err(tr!("Chưa chọn mục nào để xóa", "Nothing selected to delete"));
    }
    let started = Instant::now();
    let mut result = CleanResult::default();
    for path in paths.iter().map(PathBuf::from) {
        let mut item = CleanItemResult {
            id: path.to_string_lossy().to_string(),
            name: path.file_name().unwrap_or_default().to_string_lossy().to_string(),
            ..Default::default()
        };
        match check(&path).and_then(|()| delete_ai_temp(&path)) {
            Ok(tally) => {
                item.add_tally(tally, true);
                result.deleted_dirs += tally.dirs;
                if tally.skipped > 0 {
                    item.error = Some(tr!("Còn {} mục không xóa được", "{} items could not be deleted", tally.skipped));
                }
            }
            Err(reason) => {
                item.skipped = 1;
                item.error = Some(reason);
            }
        }
        result.push(item);
    }
    if result.deleted_files > 0 && !cfg!(test) {
        record_clean_history(source, title, result.freed_bytes, 0, result.deleted_files, true);
    }
    result.duration_ms = started.elapsed().as_millis() as u64;
    Ok(result)
}

pub fn delete_ai_store_items(paths: Vec<String>) -> Result<CleanResult, String> {
    ensure_same_account()?;
    ensure_exclusions_ready()?;
    let now = candidates()?;
    let title = trs!("Xóa bộ nhớ đệm và phiên bản cũ của công cụ AI", "Deleted AI tool caches and old versions");
    delete_checked(&paths, "ai_store", title, |path| {
        let found = now
            .iter()
            .find(|c| c.path == path)
            .ok_or_else(|| tr!("Mục này đã đổi, hãy quét lại", "This item changed; scan again"))?;
        found.locked.clone().map_or(Ok(()), Err)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::safe_delete::test_tree::TempTree;

    #[test]
    fn compressed_conversation_reads_the_same_and_keeps_its_date() {
        let t = TempTree::new("nen");
        let text = "{\"type\":\"user\",\"text\":\"xin chào\"}\n".repeat(20_000);
        let path = t.0.join("a.jsonl");
        fs::write(&path, &text).unwrap();
        t.age("a.jsonl", 24 * 30);
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        assert!(compress_file(&path));
        assert!(size_on_disk(&path).unwrap() < text.len() as u64 / 4);
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
        assert!(expand_file(&path));
        assert!(size_on_disk(&path).unwrap() >= text.len() as u64);
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }

    #[test]
    fn a_file_being_written_is_left_alone() {
        let t = TempTree::new("nenghi");
        let path = t.0.join("a.jsonl");
        fs::write(&path, "x".repeat(100_000)).unwrap();
        let _writer = OpenOptions::new().append(true).open(&path).unwrap();
        assert!(!compress_file(&path));
    }

    #[test]
    fn appending_to_a_compressed_conversation_still_works() {
        use std::io::Write;
        let t = TempTree::new("nenthem");
        let path = t.0.join("a.jsonl");
        fs::write(&path, "x".repeat(100_000)).unwrap();
        assert!(compress_file(&path));
        OpenOptions::new().append(true).open(&path).unwrap().write_all(b"moi").unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.len() == 100_003 && text.ends_with("xmoi"));
    }

    #[test]
    fn only_old_versions_are_offered_and_a_running_one_is_locked() {
        let t = TempTree::new("banc");
        for v in ["app-19.9.0", "app-19.10.0", "app-20.1.0", "packages"] {
            fs::create_dir(t.0.join(v)).unwrap();
        }
        let running = vec![norm(&t.0.join(r"app-19.9.0\claude.exe").to_string_lossy())];
        let found = old_versions(&t.0, "app-", "Claude", &running);
        let names: Vec<(&str, bool)> = found.iter().map(|c| (c.name.as_str(), c.locked.is_some())).collect();
        assert_eq!(names, [("Claude 19.9.0", true), ("Claude 19.10.0", false)]);
    }

    #[test]
    fn browser_needed_by_any_project_is_locked() {
        let t = TempTree::new("pw");
        let package = t.0.join(r"du-an\node_modules\playwright-core");
        fs::create_dir_all(&package).unwrap();
        let json = r#"{"browsers":[{"name":"chromium-headless-shell","revision":"12"},{"name":"webkit","revision":"9","revisionOverrides":{"mac12":"7"}}]}"#;
        fs::write(package.join("browsers.json"), json).unwrap();
        let store = t.0.join("ms-playwright");
        for d in [".links", "chromium_headless_shell-12", "chromium_headless_shell-11", "webkit-7"] {
            fs::create_dir_all(store.join(d)).unwrap();
        }
        fs::write(store.join(r".links\a"), package.to_string_lossy().as_bytes()).unwrap();
        let locked = |name: &str| {
            playwright_browsers(&store).into_iter().find(|c| c.path.ends_with(name)).unwrap().locked
        };
        assert!(locked("chromium_headless_shell-12").unwrap().contains("du-an"));
        assert!(locked("webkit-7").is_some());
        assert!(locked("chromium_headless_shell-11").is_none());

        // Không đọc được một gói thì không biết nó cần gì, nên không cho xóa mục nào
        fs::write(package.join("browsers.json"), "hong").unwrap();
        assert!(playwright_browsers(&store).is_empty());
    }

    #[test]
    #[ignore = "chỉ đọc, xem thử trên máy thật"]
    fn show_real_store() {
        let r = scan_ai_store(7).unwrap();
        for g in &r.conversations {
            println!("{:>7} MB, nén được {:>7} MB  {}", g.total_bytes >> 20, g.compressible_bytes >> 20, g.id);
        }
        for i in &r.items {
            println!("{:>5} MB {} — {}", i.size_bytes >> 20, i.name, i.locked_reason.as_deref().unwrap_or("xóa được"));
        }
        println!("{} ms", r.duration_ms);
    }
}

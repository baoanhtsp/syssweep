pub mod ai_temp;
pub mod breakdown;
pub mod growth;
pub mod recover;
pub mod space_log;

use crate::{tr, trs};
use crate::apps::installed_folders;
use crate::cleaner::{CleanItemResult, CleanResult};
use crate::util::safe_delete::{delete_path, is_blocked, real_path, Tally};
use crate::util::work::{is_project_listing, project_containing, project_inside};
use crate::util::{
    ensure_exclusions_ready, from_wide_slice, is_excluded_or_protected, is_path_in_exclusion_list,
    is_program_location, is_reparse_point, record_clean_history, system_time_to_iso, to_wide_null,
    ExclusionRule,
};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::AsRawHandle;
use std::sync::atomic::{AtomicU64, Ordering};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Instant, SystemTime};

use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetFileInformationByHandle, GetLogicalDrives,
    GetVolumeInformationW, BY_HANDLE_FILE_INFORMATION,
};

const LARGE_FILE_THRESHOLD_BYTES: u64 = 50 * 1024 * 1024; // 50 MiB
const DRIVE_UNKNOWN: u32 = 0;
const DRIVE_NO_ROOT_DIR: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveInfo {
    pub letter: String,
    pub label: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub used_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskScanResult {
    pub root_path: String,
    pub total_bytes: u64,
    pub total_files: u64,
    pub total_dirs: u64,
    /// Thư mục không đọc được (thiếu quyền...), dung lượng của chúng không có trong tổng.
    pub unreadable_dirs: u64,
    pub duration_ms: u64,
    pub children: Vec<DiskNode>,
    pub large_files: Vec<LargeFileEntry>,
    pub dev_junk_folders: Vec<DevJunkEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskNode {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub file_count: u64,
    pub percent_of_parent: f64,
    pub last_modified: String,
    pub is_protected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LargeFileEntry {
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub last_modified: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevJunkEntry {
    pub kind: String,
    pub path: String,
    pub size_bytes: u64,
    pub file_count: u64,
    pub days_since_modified: u64,
    /// Nằm trong dự án hoặc chỗ được bảo vệ: chỉ xem, không xóa được.
    pub is_protected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateScanResult {
    pub root_path: String,
    pub scanned_files: u64,
    pub duplicate_group_count: usize,
    pub wasted_bytes: u64,
    pub duration_ms: u64,
    pub groups: Vec<DuplicateGroup>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroup {
    pub sha256: String,
    pub size_bytes: u64,
    pub wasted_bytes: u64,
    pub files: Vec<DuplicateFileItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateFileItem {
    pub name: String,
    pub path: String,
    pub last_modified: String,
    pub keep_recommended: bool,
    /// Được tích sẵn để xóa: chỉ bản sao dữ liệu thường, không phải thành phần chương trình.
    pub auto_select: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateDeleteRequest {
    pub sha256: String,
    /// Mọi tệp của nhóm lúc quét.
    pub paths: Vec<String>,
    /// Các bản người dùng muốn chuyển vào Thùng rác.
    pub delete_paths: Vec<String>,
}

/// Một loại quét chỉ chạy một lượt: lượt mới hoặc nút Hủy làm lượt cũ dừng ở tệp kế tiếp.
pub(crate) struct ScanSlot {
    generation: AtomicU64,
    files: AtomicU64,
}

static DISK_SCAN: ScanSlot = ScanSlot::new();
static DUPLICATE_SCAN: ScanSlot = ScanSlot::new();
static AI_TEMP_SCAN: ScanSlot = ScanSlot::new();
pub(crate) static AI_STORE_SCAN: ScanSlot = ScanSlot::new();
pub(crate) static AI_COMPRESS: ScanSlot = ScanSlot::new();
pub(crate) static BLACK_BOX_SCAN: ScanSlot = ScanSlot::new();

/// Giao diện so đúng mã này nên không dịch.
const CANCELLED: &str = "SCAN_CANCELLED";

impl ScanSlot {
    const fn new() -> Self {
        Self {
            generation: AtomicU64::new(0),
            files: AtomicU64::new(0),
        }
    }

    pub(crate) fn begin(&'static self) -> ScanTicket {
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.files.store(0, Ordering::Relaxed);
        ScanTicket { slot: self, generation }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ScanTicket {
    slot: &'static ScanSlot,
    generation: u64,
}

impl ScanTicket {
    pub(crate) fn cancelled(&self) -> bool {
        self.slot.generation.load(Ordering::Relaxed) != self.generation
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        if self.cancelled() {
            Err(CANCELLED.to_string())
        } else {
            Ok(())
        }
    }

    pub(crate) fn count_files(&self, n: u64) {
        if !self.cancelled() {
            self.slot.files.fetch_add(n, Ordering::Relaxed);
        }
    }
}

fn scan_slot(kind: &str) -> Result<&'static ScanSlot, String> {
    match kind {
        "disk" => Ok(&DISK_SCAN),
        "duplicates" => Ok(&DUPLICATE_SCAN),
        "aiTemp" => Ok(&AI_TEMP_SCAN),
        "aiStore" => Ok(&AI_STORE_SCAN),
        "aiCompress" => Ok(&AI_COMPRESS),
        "blackBox" => Ok(&BLACK_BOX_SCAN),
        other => Err(tr!("Không có loại quét '{other}'", "Unknown scan type '{other}'")),
    }
}

pub fn cancel_scan(kind: &str) -> Result<(), String> {
    scan_slot(kind)?.generation.fetch_add(1, Ordering::SeqCst);
    Ok(())
}

/// Số tệp lượt quét hiện tại đã đi qua.
pub fn scan_progress(kind: &str) -> Result<u64, String> {
    Ok(scan_slot(kind)?.files.load(Ordering::Relaxed))
}

pub fn list_drives() -> Result<Vec<DriveInfo>, String> {
    let mask = unsafe { GetLogicalDrives() };
    let mut drives = Vec::new();

    for i in 0..26u32 {
        if (mask & (1 << i)) == 0 {
            continue;
        }
        let letter_char = (b'A' + i as u8) as char;
        let root = format!("{letter_char}:\\");
        let wide_root = to_wide_null(&root);

        let drive_type = unsafe { GetDriveTypeW(wide_root.as_ptr()) };
        if drive_type == DRIVE_UNKNOWN || drive_type == DRIVE_NO_ROOT_DIR {
            continue;
        }

        let mut free_avail: u64 = 0;
        let mut total_bytes: u64 = 0;
        let mut total_free: u64 = 0;
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide_root.as_ptr(),
                &mut free_avail,
                &mut total_bytes,
                &mut total_free,
            )
        };
        if ok == 0 || total_bytes == 0 {
            continue;
        }

        let mut vol_name = [0u16; 261];
        let mut fs_name = [0u16; 64];
        let mut serial: u32 = 0;
        let mut max_comp: u32 = 0;
        let mut flags: u32 = 0;
        let vol_ok = unsafe {
            GetVolumeInformationW(
                wide_root.as_ptr(),
                vol_name.as_mut_ptr(),
                vol_name.len() as u32,
                &mut serial,
                &mut max_comp,
                &mut flags,
                fs_name.as_mut_ptr(),
                fs_name.len() as u32,
            )
        };
        let label = if vol_ok != 0 {
            let s = from_wide_slice(&vol_name);
            if s.is_empty() {
                "Local Disk".to_string()
            } else {
                s
            }
        } else {
            "Local Disk".to_string()
        };

        drives.push(DriveInfo {
            letter: format!("{letter_char}:"),
            label,
            total_bytes,
            free_bytes: total_free,
            used_bytes: total_bytes.saturating_sub(total_free),
        });
    }

    Ok(drives)
}

fn match_dev_junk_kind(dir_name: &str) -> Option<&'static str> {
    match dir_name.to_lowercase().as_str() {
        "node_modules" => Some("node_modules"),
        "target" => Some("target"),
        "dist" => Some("dist"),
        ".next" => Some(".next"),
        "__pycache__" => Some("__pycache__"),
        "build" => Some("build"),
        _ => None,
    }
}

/// Chỉ nhận là rác lập trình khi chắc chắn dựng lại được: nằm ngoài nơi cài chương trình
/// và thư mục cha có dấu của một dự án thật.
fn is_valid_dev_junk_dir(path: &Path, kind: &str) -> bool {
    !is_program_location(path) && has_project_marker(path, kind)
}

const MAX_PROJECT_ANCESTORS: usize = 8;

fn has_project_marker(path: &Path, kind: &str) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    let has = |name: &str| parent.join(name).is_file();
    match kind {
        "__pycache__" => true,
        "target" => has("Cargo.toml") || path.join("CACHEDIR.TAG").is_file(),
        // Có tệp khóa thì cài lại ra đúng các gói cũ; bộ gói của npm cài chung hay của ứng dụng không có.
        "node_modules" => has("package.json") && has_lock_file_above(parent),
        ".next" => has("package.json"),
        "dist" | "build" => {
            [
                "package.json",
                "pyproject.toml",
                "setup.py",
                "build.gradle",
                "build.gradle.kts",
                "CMakeLists.txt",
            ]
            .iter()
            .any(|m| has(m))
                && is_git_ignored_by_name(parent, kind)
        }
        _ => false,
    }
}

fn has_lock_file_above(start: &Path) -> bool {
    const LOCK_FILES: &[&str] = &[
        "package-lock.json",
        "npm-shrinkwrap.json",
        "pnpm-lock.yaml",
        "yarn.lock",
        "bun.lock",
        "bun.lockb",
    ];
    start
        .ancestors()
        .take(MAX_PROJECT_ANCESTORS)
        .any(|dir| LOCK_FILES.iter().any(|f| dir.join(f).is_file()))
}

/// `dist`/`build` có thể là mã viết tay, nên chỉ nhận khi `.gitignore` của kho ghi rõ tên đó.
/// Có dòng phủ định (`!dist`) hoặc không thuộc kho git nào thì coi như không chắc.
fn is_git_ignored_by_name(project_dir: &Path, name: &str) -> bool {
    let mut ignored = false;
    for dir in project_dir.ancestors().take(MAX_PROJECT_ANCESTORS) {
        if let Ok(text) = fs::read_to_string(dir.join(".gitignore")) {
            for line in text.lines().map(str::trim) {
                let (negated, rule) = match line.strip_prefix('!') {
                    Some(rest) => (true, rest),
                    None => (false, line),
                };
                let anchored = rule.starts_with('/');
                let rule = rule.trim_start_matches("**/").trim_start_matches('/');
                let first = rule.split('/').next().unwrap_or("");
                if !first.eq_ignore_ascii_case(name) {
                    continue;
                }
                if negated {
                    return false;
                }
                let whole_dir = matches!(&rule[first.len()..], "" | "/" | "/*" | "/**");
                // `/dist` chỉ có nghĩa với thư mục ngang hàng tệp .gitignore đó.
                if whole_dir && (!anchored || dir == project_dir) {
                    ignored = true;
                }
            }
        }
        if dir.join(".git").exists() {
            return ignored;
        }
    }
    false
}

fn compute_days_since_modified(junk_path: &Path, junk_md: &fs::Metadata) -> u64 {
    let now = SystemTime::now();
    let junk_mtime = junk_md.modified().ok();
    let parent_mtime = junk_path
        .parent()
        .and_then(|p| fs::metadata(p).ok())
        .and_then(|m| m.modified().ok());
    let newest = match (junk_mtime, parent_mtime) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };
    newest
        .and_then(|t| now.duration_since(t).ok())
        .map(|d| d.as_secs() / 86_400)
        .unwrap_or(0)
}

#[derive(Default)]
struct ScanFindings {
    large_files: Vec<LargeFileEntry>,
    dev_junk: Vec<DevJunkEntry>,
}

struct DiskWalk {
    ticket: ScanTicket,
    /// Hỏi riêng từng đường dẫn, không truyền xuống con: `C:\Users\<tên>` khóa nhưng bên trong dọn được.
    is_blocked: fn(&Path) -> bool,
    /// Thư mục của phần mềm đang cài, xem `apps::installed_folders`.
    installed: Vec<String>,
    found: Mutex<ScanFindings>,
    /// Để so với lần quét sau, xem `growth`.
    seen: Mutex<Vec<growth::Seen>>,
}

/// Phần mềm đang cài mà `path` nằm trong đó, hoặc nằm bên trong `path`.
fn installed_app_at<'a>(path: &Path, installed: &'a [String]) -> Option<&'a str> {
    let path = path.to_string_lossy().to_lowercase();
    let inside = |inner: &str, outer: &str| inner.strip_prefix(outer).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'));
    installed.iter().map(String::as_str).find(|app| inside(&path, app) || inside(app, &path))
}

#[derive(Debug, Default, Clone, Copy)]
struct WalkTotals {
    bytes: u64,
    files: u64,
    dirs: u64,
    unreadable: u64,
    /// Bên trong có dự án hoặc chỗ được bảo vệ, nên không xóa được cả cụm.
    holds_protected: bool,
}

impl std::iter::Sum for WalkTotals {
    fn sum<I: Iterator<Item = Self>>(iter: I) -> Self {
        iter.fold(Self::default(), |a, b| Self {
            bytes: a.bytes.saturating_add(b.bytes),
            files: a.files + b.files,
            dirs: a.dirs + b.dirs,
            unreadable: a.unreadable + b.unreadable,
            holds_protected: a.holds_protected || b.holds_protected,
        })
    }
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string_lossy().to_string())
}

impl DiskWalk {
    fn note_size(&self, path: &Path, size: u64, is_file: bool) {
        let floor = if is_file { LARGE_FILE_THRESHOLD_BYTES } else { growth::MIN_DIR_BYTES };
        if size >= floor {
            if let Ok(mut seen) = self.seen.lock() {
                seen.push(growth::Seen { path: path.to_path_buf(), size, is_file });
            }
        }
    }

    fn blocked(&self, path: &Path) -> bool {
        (self.is_blocked)(path) || installed_app_at(path, &self.installed).is_some()
    }

    fn file(&self, path: &Path, md: &fs::Metadata, in_project: bool) -> WalkTotals {
        let size = md.len();
        self.note_size(path, size, true);
        if size >= LARGE_FILE_THRESHOLD_BYTES && !in_project && !self.blocked(path) {
            if let Ok(mut found) = self.found.lock() {
                found.large_files.push(LargeFileEntry {
                    name: name_of(path),
                    path: path.to_string_lossy().to_string(),
                    size_bytes: size,
                    last_modified: md.modified().map(system_time_to_iso).unwrap_or_default(),
                });
            }
        }
        WalkTotals { bytes: size, files: 1, ..Default::default() }
    }

    /// Cộng hết mọi tầng bên trong `path`, tính cả chính nó là một thư mục.
    fn dir(&self, path: &Path, md: &fs::Metadata, in_project: bool, inside_junk: bool) -> WalkTotals {
        let blocked = self.blocked(path);
        let junk_kind = if inside_junk || blocked {
            None
        } else {
            match_dev_junk_kind(&name_of(path)).filter(|k| is_valid_dev_junk_dir(path, k))
        };
        let mut totals = self.contents(path, in_project, inside_junk || junk_kind.is_some());
        if let Some(kind) = junk_kind.filter(|_| totals.bytes > 0) {
            if let Ok(mut found) = self.found.lock() {
                found.dev_junk.push(DevJunkEntry {
                    kind: kind.to_string(),
                    path: path.to_string_lossy().to_string(),
                    size_bytes: totals.bytes,
                    file_count: totals.files,
                    days_since_modified: compute_days_since_modified(path, md),
                    is_protected: in_project,
                });
            }
        }
        self.note_size(path, totals.bytes, false);
        totals.dirs += 1;
        totals.holds_protected |= in_project || blocked;
        totals
    }

    fn contents(&self, dir: &Path, in_project: bool, inside_junk: bool) -> WalkTotals {
        if self.ticket.cancelled() {
            return WalkTotals::default();
        }
        let Ok(rd) = fs::read_dir(dir) else {
            return WalkTotals { unreadable: 1, ..Default::default() };
        };
        let entries: Vec<_> = rd.flatten().collect();
        let names: Vec<_> = entries.iter().map(fs::DirEntry::file_name).collect();
        let is_project =
            !in_project && is_project_listing(dir, names.iter().map(|n| n.as_os_str()));
        let in_project = in_project || is_project;
        let mut subdirs = Vec::new();
        let here: WalkTotals = entries
            .iter()
            .filter_map(|entry| {
                let md = entry.metadata().ok().filter(|md| !is_reparse_point(md))?;
                let path = entry.path();
                if md.is_dir() {
                    subdirs.push((path, md));
                    return None;
                }
                Some(self.file(&path, &md, in_project))
            })
            .sum();
        self.ticket.count_files(here.files);
        let below: WalkTotals = subdirs
            .par_iter()
            .map(|(path, md)| self.dir(path, md, in_project, inside_junk))
            .sum();
        let mut total: WalkTotals = [here, below].into_iter().sum();
        total.holds_protected |= is_project;
        total
    }
}

/// `C:` → `C:\\`; đi qua junction hay tên ngắn thì đổi sang đường dẫn thật.
fn resolve_scan_root(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(tr!("Đường dẫn quét không được trống", "The folder path to scan cannot be empty"));
    }
    let typed = if trimmed.len() == 2 && trimmed.ends_with(':') {
        PathBuf::from(format!("{trimmed}\\"))
    } else {
        PathBuf::from(trimmed)
    };
    let md = fs::symlink_metadata(&typed)
        .map_err(|e| tr!("Không truy cập được thư mục '{trimmed}': {e}", "Could not open the folder '{trimmed}': {e}"))?;
    if !md.is_dir() || is_reparse_point(&md) {
        return Err(tr!("Đường dẫn không phải là thư mục: {trimmed}", "This path is not a folder: {trimmed}"));
    }
    Ok(real_path(&typed)
        .filter(|p| !p.to_string_lossy().starts_with(r"\\"))
        .unwrap_or(typed))
}

pub fn scan_directory(path: String, remember: bool) -> Result<DiskScanResult, String> {
    let started = Instant::now();
    let ticket = DISK_SCAN.begin();
    ensure_exclusions_ready()?;
    let root = resolve_scan_root(&path)?;
    let root_text = root.to_string_lossy().to_string();

    let entries: Vec<_> = fs::read_dir(&root)
        .map_err(|e| tr!(
            "Không đọc được danh sách tệp trong '{root_text}': {e}",
            "Could not list the files in '{root_text}': {e}"
        ))?
        .flatten()
        .filter_map(|e| e.metadata().ok().map(|md| (e.path(), md)))
        .filter(|(_, md)| !is_reparse_point(md))
        .collect();

    let in_project = project_containing(&root).is_some();
    let walk = DiskWalk {
        ticket,
        is_blocked: is_excluded_or_protected,
        installed: installed_folders(),
        found: Mutex::new(ScanFindings::default()),
        seen: Mutex::default(),
    };
    let scanned: Vec<(DiskNode, WalkTotals)> = entries
        .par_iter()
        .map(|(entry, md)| {
            let is_protected = in_project || walk.blocked(entry);
            let totals = if md.is_dir() {
                walk.dir(entry, md, in_project, false)
            } else {
                ticket.count_files(1);
                walk.file(entry, md, in_project)
            };
            let node = DiskNode {
                name: name_of(entry),
                path: entry.to_string_lossy().to_string(),
                is_dir: md.is_dir(),
                size_bytes: totals.bytes,
                file_count: totals.files,
                percent_of_parent: 0.0,
                last_modified: md.modified().map(system_time_to_iso).unwrap_or_default(),
                is_protected: is_protected || totals.holds_protected,
            };
            (node, totals)
        })
        .collect();
    ticket.check()?;

    let totals: WalkTotals = scanned.iter().map(|(_, t)| *t).sum();
    let mut children: Vec<DiskNode> = scanned.into_iter().map(|(node, _)| node).collect();
    for child in &mut children {
        if totals.bytes > 0 {
            let pct = (child.size_bytes as f64 / totals.bytes as f64) * 100.0;
            child.percent_of_parent = (pct * 10.0).round() / 10.0;
        }
    }
    children.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));

    growth::remember_scan(
        &root,
        walk.seen.into_inner().unwrap_or_default(),
        (totals.bytes, totals.files, totals.unreadable),
        remember,
    );
    let ScanFindings { mut large_files, mut dev_junk } = walk.found.into_inner().unwrap_or_default();
    large_files.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    large_files.truncate(30);
    dev_junk.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    dev_junk.truncate(50);

    Ok(DiskScanResult {
        root_path: root_text,
        total_bytes: totals.bytes,
        total_files: totals.files,
        total_dirs: totals.dirs,
        unreadable_dirs: totals.unreadable,
        duration_ms: started.elapsed().as_millis() as u64,
        children,
        large_files,
        dev_junk_folders: dev_junk,
    })
}

pub fn delete_paths(paths: Vec<String>, permanent: bool, leftovers: bool) -> Result<CleanResult, String> {
    let started = Instant::now();
    if paths.is_empty() {
        return Err(tr!("Chưa chọn đường dẫn nào để xóa", "Nothing is selected to delete"));
    }
    ensure_exclusions_ready()?;

    // Kiểm hết trước khi đụng tới ổ đĩa: có một mục bị cấm thì không xóa mục nào.
    let paths: Vec<PathBuf> = paths.iter().map(|p| PathBuf::from(p.trim())).collect();
    let installed = installed_folders();
    for path in &paths {
        if let Some(project) = project_containing(path) {
            return Err(tr!(
                "Không xóa {}: thuộc dự án {}. SysSweep không đụng vào tệp dự án.",
                "{} was not deleted because it belongs to project {}. SysSweep does not touch project files.",
                path.display(),
                project.display()
            ));
        }
        if is_blocked(path) {
            return Err(tr!(
                "Từ chối xóa đường dẫn hệ thống hoặc thuộc Vùng Bảo Vệ: {}",
                "System paths and Protected Folders cannot be deleted: {}",
                path.display()
            ));
        }
        if let Some(app) = installed_app_at(path, &installed) {
            return Err(tr!(
                "Không xóa {}: phần mềm đang cài ở {app}. Muốn bỏ thì gỡ ở trang Ứng dụng.",
                "{} was not deleted because an installed app is in {app}. Uninstall it from the Applications page.",
                path.display()
            ));
        }
        if let Some(project) = project_inside(path) {
            return Err(tr!(
                "Không xóa {}: bên trong có dự án {}.",
                "{} was not deleted because it contains project {}.",
                path.display(),
                project.display()
            ));
        }
    }

    let mut result = CleanResult::default();
    let mut deleted_names = Vec::new();
    for path in &paths {
        let mut item = CleanItemResult {
            id: path.to_string_lossy().to_string(),
            name: name_of(path),
            ..Default::default()
        };
        let problem = match fs::symlink_metadata(path) {
            Ok(md) if is_reparse_point(&md) => Some(tr!(
                "Là liên kết (symlink/junction) nên không xóa",
                "Not deleted because it is a link (symlink/junction)"
            )),
            Ok(_) => None,
            Err(e) => Some(tr!("Không truy cập được: {e}", "Could not open it: {e}")),
        };
        if problem.is_some() {
            item.skipped = 1;
            item.error = problem;
        } else {
            let tally = delete_path(path, permanent);
            item.add_tally(tally, permanent);
            result.deleted_dirs += tally.dirs;
            if !tally.is_empty() {
                deleted_names.push(item.name.clone());
            }
            if tally.skipped > 0 {
                item.error = Some(tr!(
                    "Còn {} mục không xóa được (đang được dùng, thiếu quyền hoặc được bảo vệ)",
                    "Items that could not be deleted (in use, no permission or protected): {}",
                    tally.skipped
                ));
            }
        }
        result.push(item);
    }

    if !deleted_names.is_empty() {
        let extra = match deleted_names.len() {
            n if n > 3 => tr!(" (+{} mục)", " (+{} more)", n - 3),
            _ => String::new(),
        };
        deleted_names.truncate(3);
        let (source, label) = if leftovers {
            ("leftovers", trs!("Dọn thư mục còn sót", "Cleaned leftover folders"))
        } else {
            ("disk_delete", trs!("Xóa từ trình phân tích", "Deleted from Disk Analyzer"))
        };
        record_clean_history(
            source,
            &format!("{label}: {}{extra}", deleted_names.join(", ")),
            result.freed_bytes,
            result.trashed_bytes,
            result.deleted_files,
            permanent,
        );
    }
    result.duration_ms = started.elapsed().as_millis() as u64;
    Ok(result)
}

// ==================== 3-Stage SHA-256 Duplicate File Finder ====================

#[derive(Debug, Clone)]
struct DupCandidate {
    path: PathBuf,
    size: u64,
    mtime: SystemTime,
}

/// Tệp chỉ có trên mây (OneDrive...): đọc nội dung là kéo cả tệp về máy.
fn is_cloud_only(md: &fs::Metadata) -> bool {
    const OFFLINE: u32 = 0x1000;
    const RECALL_ON_OPEN: u32 = 0x4_0000;
    const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
    md.file_attributes() & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0
}

fn collect_duplicate_candidates(
    ticket: ScanTicket,
    dir: &Path,
    min_bytes: u64,
    extra_exclusions: &[ExclusionRule],
    check_global: bool,
    out: &mut Vec<DupCandidate>,
    scanned_files: &mut u64,
) {
    if ticket.cancelled() {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let entries: Vec<_> = rd.flatten().collect();
    let names: Vec<_> = entries.iter().map(fs::DirEntry::file_name).collect();
    if check_global && is_project_listing(dir, names.iter().map(|n| n.as_os_str())) {
        return;
    }
    for entry in entries {
        let p = entry.path();
        if check_global && is_excluded_or_protected(&p) {
            continue;
        }
        if !extra_exclusions.is_empty() && is_path_in_exclusion_list(&p, extra_exclusions) {
            continue;
        }
        let Ok(md) = entry.metadata() else {
            continue;
        };
        if is_reparse_point(&md) || is_cloud_only(&md) {
            continue;
        }
        if md.is_file() {
            ticket.count_files(1);
            *scanned_files += 1;
            let sz = md.len();
            if sz >= min_bytes {
                let mtime = md.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                out.push(DupCandidate {
                    path: p,
                    size: sz,
                    mtime,
                });
            }
        } else if md.is_dir() {
            collect_duplicate_candidates(
                ticket,
                &p,
                min_bytes,
                extra_exclusions,
                check_global,
                out,
                scanned_files,
            );
        }
    }
}

fn partial_sha256_4kb(path: &Path, size: u64) -> Option<[u8; 32]> {
    let mut file = File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 4096];

    // First 4 KB
    let head_len = (size.min(4096)) as usize;
    file.read_exact(&mut buf[..head_len]).ok()?;
    hasher.update(&buf[..head_len]);

    // Last 4 KB (if file is larger than 4 KB)
    if size > 4096 {
        let tail_len = (size.min(8192) - 4096).min(4096) as usize;
        let seek_offset = -(tail_len as i64);
        file.seek(SeekFrom::End(seek_offset)).ok()?;
        file.read_exact(&mut buf[..tail_len]).ok()?;
        hasher.update(&buf[..tail_len]);
    }

    let digest = hasher.finalize();
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&digest);
    Some(arr)
}

fn full_sha256_hex(path: &Path) -> Option<String> {
    full_sha256_hex_until(path, || false)
}

fn full_sha256_hex_until(path: &Path, stop: impl Fn() -> bool) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        if stop() {
            return None;
        }
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    Some(hex)
}

/// (số sê-ri ổ, mã tệp): hai đường dẫn cùng mã là một tệp liên kết cứng, xóa không được thêm chỗ.
fn file_identity(path: &Path) -> Option<(u32, u64)> {
    let file = File::open(path).ok()?;
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle().cast(), &mut info) };
    (ok != 0).then(|| {
        (
            info.dwVolumeSerialNumber,
            (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
        )
    })
}

fn drop_hard_links(bucket: Vec<DupCandidate>) -> Vec<DupCandidate> {
    let mut seen = HashSet::new();
    bucket
        .into_iter()
        .filter(|c| match file_identity(&c.path) {
            Some(id) => seen.insert(id),
            None => true,
        })
        .collect()
}

/// Tệp là thành phần của chương trình: bản giống hệt ở nơi khác không thay thế được nó.
fn is_program_component(path: &Path) -> bool {
    const PROGRAM_EXTENSIONS: &[&str] = &[
        "dll", "exe", "sys", "ocx", "node", "pyd", "so", "jar", "asar", "pak", "msi", "cab", "lib",
    ];
    is_program_location(path)
        || path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .is_some_and(|e| PROGRAM_EXTENSIONS.contains(&e.as_str()))
}

fn scan_duplicates_internal(
    ticket: ScanTicket,
    root: &Path,
    display_root: String,
    min_bytes: u64,
    extra_exclusions: &[ExclusionRule],
    check_global: bool,
) -> Result<DuplicateScanResult, String> {
    let started = Instant::now();
    let root_md = fs::symlink_metadata(root)
        .map_err(|e| tr!(
            "Không truy cập được thư mục '{display_root}': {e}",
            "Could not open the folder '{display_root}': {e}"
        ))?;
    if is_reparse_point(&root_md) || !root_md.is_dir() {
        return Err(tr!("Đường dẫn không phải thư mục hợp lệ: {display_root}", "This path is not a valid folder: {display_root}"));
    }

    let mut candidates = Vec::new();
    let mut scanned_files = 0u64;
    collect_duplicate_candidates(
        ticket,
        root,
        min_bytes,
        extra_exclusions,
        check_global,
        &mut candidates,
        &mut scanned_files,
    );

    // Stage 1: Group by exact size_bytes (discard unique sizes)
    let mut by_size: HashMap<u64, Vec<DupCandidate>> = HashMap::new();
    for cand in candidates {
        by_size.entry(cand.size).or_default().push(cand);
    }
    let stage1_candidates: Vec<DupCandidate> = by_size
        .into_values()
        .filter(|bucket| bucket.len() >= 2)
        .flatten()
        .collect();

    // Stage 2: Parallel partial SHA-256 (first 4 KB + last 4 KB)
    let partial_hashed: Vec<((u64, [u8; 32]), DupCandidate)> = stage1_candidates
        .into_par_iter()
        .filter_map(|c| {
            if ticket.cancelled() {
                return None;
            }
            let h = partial_sha256_4kb(&c.path, c.size)?;
            Some(((c.size, h), c))
        })
        .collect();

    let mut by_partial: HashMap<(u64, [u8; 32]), Vec<DupCandidate>> = HashMap::new();
    for (key, cand) in partial_hashed {
        by_partial.entry(key).or_default().push(cand);
    }
    let stage2_candidates: Vec<DupCandidate> = by_partial
        .into_values()
        .filter(|bucket| bucket.len() >= 2)
        .flatten()
        .collect();

    // Stage 3: Parallel full SHA-256
    let full_hashed: Vec<((u64, String), DupCandidate)> = stage2_candidates
        .into_par_iter()
        .filter_map(|c| {
            let hex = full_sha256_hex_until(&c.path, || ticket.cancelled())?;
            Some(((c.size, hex), c))
        })
        .collect();

    ticket.check()?;

    let mut by_full: HashMap<(u64, String), Vec<DupCandidate>> = HashMap::new();
    for (key, cand) in full_hashed {
        by_full.entry(key).or_default().push(cand);
    }

    let mut groups: Vec<DuplicateGroup> = by_full
        .into_iter()
        .filter_map(|(key, mut bucket)| {
            // Oldest original first -> keepRecommended = true
            bucket.sort_by(|a, b| a.mtime.cmp(&b.mtime).then_with(|| a.path.cmp(&b.path)));
            let bucket = drop_hard_links(bucket);
            (bucket.len() >= 2).then_some((key, bucket))
        })
        .map(|((size_bytes, sha256), bucket)| {
            let wasted_bytes = size_bytes.saturating_mul((bucket.len() as u64).saturating_sub(1));
            let files: Vec<DuplicateFileItem> = bucket
                .into_iter()
                .enumerate()
                .map(|(idx, c)| {
                    let name = c
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    DuplicateFileItem {
                        name,
                        path: c.path.to_string_lossy().to_string(),
                        last_modified: system_time_to_iso(c.mtime),
                        keep_recommended: idx == 0,
                        auto_select: idx > 0 && !is_program_component(&c.path),
                    }
                })
                .collect();
            DuplicateGroup {
                sha256,
                size_bytes,
                wasted_bytes,
                files,
            }
        })
        .collect();

    groups.sort_by(|a, b| {
        b.wasted_bytes
            .cmp(&a.wasted_bytes)
            .then_with(|| b.size_bytes.cmp(&a.size_bytes))
    });
    groups.truncate(100);

    let duplicate_group_count = groups.len();
    let wasted_bytes: u64 = groups
        .iter()
        .fold(0u64, |acc, g| acc.saturating_add(g.wasted_bytes));

    Ok(DuplicateScanResult {
        root_path: display_root,
        scanned_files,
        duplicate_group_count,
        wasted_bytes,
        duration_ms: started.elapsed().as_millis() as u64,
        groups,
    })
}

pub fn scan_duplicates(
    root_path: String,
    min_size_mb: Option<u64>,
) -> Result<DuplicateScanResult, String> {
    ensure_exclusions_ready()?;
    let root = resolve_scan_root(&root_path)?;
    if let Some(project) = project_containing(&root) {
        return Err(tr!(
            "Thư mục này thuộc dự án {}. SysSweep không tìm tệp trùng để xóa trong dự án.",
            "This folder belongs to project {}. SysSweep does not look for duplicates to delete inside projects.",
            project.display()
        ));
    }
    let mb = min_size_mb.unwrap_or(1).clamp(1, 10_240);
    let min_bytes = mb.saturating_mul(1024 * 1024);
    let shown = root.to_string_lossy().to_string();
    scan_duplicates_internal(DUPLICATE_SCAN.begin(), &root, shown, min_bytes, &[], true)
}

/// Chuyển các bản trùng đã chọn vào Thùng rác. Mỗi nhóm được kiểm lại ngay trước khi xóa:
/// phải còn ít nhất một bản giữ lại đúng nội dung, và bản bị xóa phải chưa đổi từ lúc quét.
pub fn delete_duplicates(groups: Vec<DuplicateDeleteRequest>) -> Result<CleanResult, String> {
    ensure_exclusions_ready()?;
    let result = delete_duplicates_with(groups, |p| delete_path(p, false))?;
    if result.deleted_files > 0 {
        record_clean_history(
            "duplicates",
            &tr!("Xóa {} tệp trùng lặp", "Deleted duplicate files: {}", result.deleted_files),
            result.freed_bytes,
            result.trashed_bytes,
            result.deleted_files,
            false,
        );
    }
    Ok(result)
}

fn delete_duplicates_with(
    groups: Vec<DuplicateDeleteRequest>,
    remove: impl Fn(&Path) -> Tally,
) -> Result<CleanResult, String> {
    let started = Instant::now();
    if groups.iter().all(|g| g.delete_paths.is_empty()) {
        return Err(tr!("Chưa chọn tệp trùng nào để xóa", "No duplicate file is selected to delete"));
    }
    for raw in groups.iter().flat_map(|g| &g.delete_paths) {
        if is_blocked(Path::new(raw)) {
            return Err(tr!("Từ chối xóa tệp thuộc Vùng Bảo Vệ: {raw}", "Files in Protected Folders cannot be deleted: {raw}"));
        }
    }

    let mut result = CleanResult::default();
    for group in groups {
        let doomed: HashSet<String> = group.delete_paths.iter().map(|p| p.to_lowercase()).collect();
        let kept_ids: Vec<(u32, u64)> = group
            .paths
            .iter()
            .filter(|p| !doomed.contains(&p.to_lowercase()))
            .map(Path::new)
            .filter(|p| full_sha256_hex(p).as_deref() == Some(group.sha256.as_str()))
            .filter_map(file_identity)
            .collect();

        for raw in &group.delete_paths {
            let p = Path::new(raw);
            let problem = if kept_ids.is_empty() {
                Some(trs!("Không còn bản nào giữ lại đúng nội dung", "No remaining copy has the same content"))
            } else if fs::symlink_metadata(p).map_or(true, |md| is_reparse_point(&md) || !md.is_file())
            {
                Some(trs!("Tệp không còn ở vị trí cũ", "The file is no longer in its original place"))
            } else if full_sha256_hex(p).as_deref() != Some(group.sha256.as_str()) {
                Some(trs!("Nội dung tệp đã đổi từ lúc quét", "The file has changed since the scan"))
            } else {
                None
            };
            let mut item = CleanItemResult {
                id: raw.clone(),
                name: name_of(p),
                ..Default::default()
            };
            if problem.is_some() {
                item.skipped = 1;
                item.error = problem.map(str::to_string);
            } else {
                let tally = remove(p);
                item.add_tally(tally, false);
                if tally.files == 0 {
                    item.error = Some(tr!("Không chuyển được vào Thùng rác", "Could not move it to the Recycle Bin"));
                }
            }
            result.push(item);
        }
    }

    result.duration_ms = started.elapsed().as_millis() as u64;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mỗi bài một lượt riêng, để các bài chạy song song không hủy quét của nhau.
    fn own_ticket() -> ScanTicket {
        Box::leak(Box::new(ScanSlot::new())).begin()
    }
    use std::time::Duration;

    #[test]
    fn test_scan_duplicates_three_stage_sha256_and_exclusions() {
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("syssweep-dup-test-{nanos}"));
        let sub_normal = root.join("normal");
        let sub_excluded = root.join("protected_repo");
        fs::create_dir_all(&sub_normal).unwrap();
        fs::create_dir_all(&sub_excluded).unwrap();

        // Identical payload (> 16 KB to span both head 4KB and tail 4KB + middle bytes)
        let mut payload_a = vec![0x41u8; 16_384];
        payload_a[8192] = 0x99;

        // Same size, same head 4KB and tail 4KB, DIFFERENT middle byte -> tests Stage 3!
        let mut payload_same_ends = payload_a.clone();
        payload_same_ends[8192] = 0x55;

        // Unique size payload
        let payload_unique = vec![0x42u8; 12_000];

        let orig = root.join("a_original.bin");
        let copy1 = sub_normal.join("b_copy.bin");
        let diff_mid = sub_normal.join("c_diff_middle.bin");
        let uniq = root.join("d_unique.bin");
        let excl_copy = sub_excluded.join("e_excluded_copy.bin");

        fs::write(&orig, &payload_a).unwrap();
        fs::write(&copy1, &payload_a).unwrap();
        fs::write(&diff_mid, &payload_same_ends).unwrap();
        fs::write(&uniq, &payload_unique).unwrap();
        fs::write(&excl_copy, &payload_a).unwrap();

        // Make `orig` older by 10 hours so it is guaranteed to be keepRecommended = true
        let older = SystemTime::now() - Duration::from_secs(10 * 3600);
        fs::OpenOptions::new()
            .write(true)
            .open(&orig)
            .unwrap()
            .set_modified(older)
            .unwrap();

        let extra_exclusions = vec![ExclusionRule {
            id: "test-excl".to_string(),
            path: sub_excluded.to_string_lossy().to_string(),
            reason: "Test exclusion".to_string(),
            builtin: false,
            added_at: "2026-12-11T00:00:00+07:00".to_string(),
            kind: Default::default(),
        }];

        let res = scan_duplicates_internal(
            own_ticket(),
            &root,
            root.to_string_lossy().to_string(),
            1024,
            &extra_exclusions,
            true,
        )
        .expect("scan duplicates");

        // Excluded copy must NOT be counted or included
        assert_eq!(res.scanned_files, 4);
        assert_eq!(res.duplicate_group_count, 1);
        assert_eq!(res.wasted_bytes, 16_384);
        assert_eq!(res.groups.len(), 1);

        let grp = &res.groups[0];
        assert_eq!(grp.sha256.len(), 64);
        assert_eq!(grp.size_bytes, 16_384);
        assert_eq!(grp.files.len(), 2);
        assert_eq!(grp.files[0].name, "a_original.bin");
        assert!(grp.files[0].keep_recommended, "Oldest original must have keepRecommended=true");
        assert_eq!(grp.files[1].name, "b_copy.bin");
        assert!(!grp.files[1].keep_recommended, "Newer duplicate must have keepRecommended=false");

        let _ = fs::remove_dir_all(&root);
    }

    struct TempTree(PathBuf);

    impl TempTree {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let root = std::env::temp_dir().join(format!("syssweep-{tag}-{nanos}"));
            fs::create_dir_all(&root).unwrap();
            Self(root)
        }
        fn file(&self, rel: &str, content: &str) -> PathBuf {
            let p = self.0.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, content).unwrap();
            p
        }
        fn dir(&self, rel: &str) -> PathBuf {
            let p = self.0.join(rel);
            fs::create_dir_all(&p).unwrap();
            p
        }
    }

    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn test_dev_junk_requires_real_project() {
        let t = TempTree::new("marker");
        // Dự án thật, có tệp khóa và .gitignore
        t.file("web/.git/HEAD", "ref");
        t.file("web/.gitignore", "node_modules\n/dist\nbuild/\n");
        t.file("web/package.json", "{}");
        t.file("web/pnpm-lock.yaml", "");
        t.file("web/apps/a/package.json", "{}");
        assert!(has_project_marker(&t.dir("web/node_modules"), "node_modules"));
        assert!(has_project_marker(&t.dir("web/apps/a/node_modules"), "node_modules"));
        assert!(has_project_marker(&t.dir("web/dist"), "dist"));
        assert!(has_project_marker(&t.dir("web/apps/a/build"), "build"));
        assert!(
            !has_project_marker(&t.dir("web/apps/a/dist"), "dist"),
            "/dist chỉ áp cho thư mục gốc của kho"
        );

        // Ứng dụng chép tay: có package.json nhưng không có tệp khóa, không thuộc kho git
        t.file("app/package.json", "{}");
        assert!(!has_project_marker(&t.dir("app/node_modules"), "node_modules"));
        assert!(!has_project_marker(&t.dir("app/dist"), "dist"));

        // dist được đưa vào git thì không phải rác
        t.file("lib/.git/HEAD", "ref");
        t.file("lib/.gitignore", "dist\n!dist/keep.js\n");
        t.file("lib/package.json", "{}");
        assert!(!has_project_marker(&t.dir("lib/dist"), "dist"));

        // Thư mục tên target không phải của Cargo
        assert!(!has_project_marker(&t.dir("game/target"), "target"));
        t.file("rust/Cargo.toml", "");
        assert!(has_project_marker(&t.dir("rust/target"), "target"));
    }

    #[test]
    fn test_program_components_are_never_auto_selected() {
        for p in [
            r"C:\Users\A\AppData\Local\Programs\Zalo\Zalo-1\d3dcompiler_47.dll",
            r"D:\Game\bin\engine.dll",
            r"D:\duan\node_modules\x\data.json",
        ] {
            assert!(is_program_component(Path::new(p)), "{p}");
        }
        assert!(!is_program_component(Path::new(r"C:\Users\A\Downloads\anh (1).jpg")));
    }

    #[test]
    fn installed_apps_are_recognized_from_inside_and_outside() {
        let apps = vec![r"c:\users\a\appdata\local\programs\zalo".to_string()];
        let hit = |p: &str| installed_app_at(Path::new(p), &apps).is_some();
        assert!(hit(r"C:\Users\A\AppData\Local\Programs\Zalo"));
        assert!(hit(r"C:\Users\A\AppData\Local\Programs\Zalo\Zalo-1\Zalo.exe"));
        assert!(hit(r"C:\Users\A\AppData\Local\Programs"));
        assert!(!hit(r"C:\Users\A\AppData\Local\Programs\ZaloCu"));
        assert!(!hit(r"C:\Users\A\Downloads\ZaloSetup.exe"));
    }

    #[test]
    fn test_hard_links_are_not_duplicates() {
        let t = TempTree::new("hardlink");
        let a = t.file("a.bin", "noi dung");
        let b = t.0.join("b.bin");
        fs::hard_link(&a, &b).unwrap();
        let res = scan_duplicates_internal(
            own_ticket(),&t.0, String::new(), 1, &[], false).unwrap();
        assert_eq!(res.groups.len(), 0);
    }

    #[test]
    fn test_delete_duplicates_rechecks_before_removing() {
        let t = TempTree::new("dup-del");
        let a = t.file("a.txt", "giong nhau");
        let b = t.file("b.txt", "giong nhau");
        let c = t.file("c.txt", "giong nhau");
        let sha256 = full_sha256_hex(&a).unwrap();
        let s = |p: &PathBuf| p.to_string_lossy().to_string();
        let all = vec![s(&a), s(&b), s(&c)];
        // Xóa thẳng để bài kiểm không đổ rác vào Thùng rác thật
        let remove = |p: &Path| delete_path(p, true);
        let request = |delete_paths: Vec<String>| {
            vec![DuplicateDeleteRequest {
                sha256: sha256.clone(),
                paths: all.clone(),
                delete_paths,
            }]
        };

        // Chọn hết mọi bản: không xóa bản nào
        let res = delete_duplicates_with(request(all.clone()), remove).unwrap();
        assert_eq!((res.deleted_files, res.skipped_count), (0, 3));
        assert!(a.exists() && b.exists() && c.exists());

        // Bản đã sửa sau lúc quét thì giữ, bản còn nguyên thì xóa
        fs::write(&b, "da sua").unwrap();
        let res = delete_duplicates_with(request(vec![s(&b), s(&c)]), remove).unwrap();
        assert_eq!((res.deleted_files, res.skipped_count), (1, 1));
        assert!(a.exists() && b.exists() && !c.exists());

        // Bản giữ lại đã đổi nội dung: không còn bản gốc nào, không xóa
        let c = t.file("c.txt", "giong nhau");
        fs::write(&a, "goc bi sua").unwrap();
        let res = delete_duplicates_with(request(vec![s(&c)]), remove).unwrap();
        assert_eq!(res.deleted_files, 0);
        assert!(c.exists());

        assert!(delete_duplicates_with(request(vec![]), remove).is_err());
    }

    /// Lượt quét mới hủy lượt cũ, nên các bài có quét không được chạy cùng lúc.
    static ONE_SCAN: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn test_scan_counts_every_level() {
        let _one = ONE_SCAN.lock().unwrap_or_else(|e| e.into_inner());
        let t = TempTree::new("sau");
        let deep = (0..12).map(|i| format!("t{i}")).collect::<Vec<_>>().join("\\");
        t.file(&format!(r"{deep}\cuoi.txt"), "0123456789");
        t.file("dau.txt", "01234");
        let r = scan_directory(t.0.to_string_lossy().to_string(), false).unwrap();
        assert_eq!((r.total_bytes, r.total_files, r.total_dirs), (15, 2, 12));
        assert_eq!(r.unreadable_dirs, 0);
        assert_eq!(r.children[0].size_bytes, 10);
        assert!(scan_directory(t.0.join("khong-co").to_string_lossy().to_string(), false).is_err());
    }

    #[test]
    fn test_new_scan_or_cancel_stops_the_old_one() {
        static SLOT: ScanSlot = ScanSlot::new();
        let first = SLOT.begin();
        first.count_files(3);
        assert!(first.check().is_ok());
        let second = SLOT.begin();
        first.count_files(100);
        assert!(first.check().is_err() && second.check().is_ok());
        assert_eq!(SLOT.files.load(Ordering::Relaxed), 0);
        SLOT.generation.fetch_add(1, Ordering::SeqCst);
        assert_eq!(second.check(), Err(CANCELLED.to_string()));
        assert!(cancel_scan("bay ba").is_err());
    }

    #[test]
    fn test_compute_days_since_modified_for_dev_junk() {
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let proj = std::env::temp_dir().join(format!("syssweep-junk-age-{nanos}"));
        let nm = proj.join("node_modules");
        fs::create_dir_all(&nm).unwrap();
        let md = fs::symlink_metadata(&nm).unwrap();
        assert_eq!(compute_days_since_modified(&nm, &md), 0);
        let _ = fs::remove_dir_all(&proj);
    }

    #[test]
    fn test_delete_paths_rejects_empty_and_protected_paths() {
        assert!(delete_paths(vec![], true, false).is_err());
        assert!(delete_paths(vec![r"C:\Windows\Fonts\arial.ttf".to_string()], true, false).is_err());
        assert!(delete_paths(vec![r"C:\Program Files\App\bin.dll".to_string()], true, false).is_err());
        assert!(delete_paths(vec![r"D:\someproj\.env".to_string()], true, false).is_err());
        assert!(delete_paths(vec![r"D:\someproj\.env.local".to_string()], true, false).is_err());
    }

    #[test]
    fn a_locked_container_does_not_hide_what_is_inside() {
        use crate::util::safe_delete::test_tree::TempTree;
        let _one = ONE_SCAN.lock().unwrap_or_else(|e| e.into_inner());
        let t = TempTree::new("quet_ho_so");
        let big = |rel: &str| {
            let p = t.file(rel, 0);
            fs::OpenOptions::new().write(true).open(&p).unwrap().set_len(LARGE_FILE_THRESHOLD_BYTES).unwrap();
            p
        };
        let free = big(r"ho-so\tai-ve\phim.bin");
        big(r"ho-so\khoa\sau\khoa.bin");
        big(r"ho-so\du-an\nguon.bin");
        t.file(r"ho-so\du-an\.git\HEAD", 0);

        let walk = DiskWalk {
            ticket: DISK_SCAN.begin(),
            installed: Vec::new(),
            is_blocked: |p| p.ends_with("ho-so") || p.components().any(|c| c.as_os_str() == "khoa"),
            found: Mutex::new(ScanFindings::default()),
            seen: Mutex::default(),
        };
        let root = t.0.join("ho-so");
        let totals = walk.dir(&root, &fs::metadata(&root).unwrap(), false, false);
        assert!(totals.holds_protected);
        let found = walk.found.into_inner().unwrap().large_files;
        let paths: Vec<_> = found.iter().map(|f| PathBuf::from(&f.path)).collect();
        assert_eq!(paths, [free]);
    }

    #[test]
    fn projects_are_shown_locked_and_refused_for_deletion() {
        use crate::util::safe_delete::test_tree::TempTree;
        let _one = ONE_SCAN.lock().unwrap_or_else(|e| e.into_inner());
        let t = TempTree::new("quet_du_an");
        t.file(r"ngoai\kho\.git\HEAD", 0);
        let source = t.file(r"ngoai\kho\src\a.rs", 0);
        t.file(r"rac\b.txt", 0);

        let scan = scan_directory(t.0.to_string_lossy().to_string(), false).unwrap();
        let locked = |name: &str| scan.children.iter().find(|c| c.name == name).unwrap().is_protected;
        assert!(locked("ngoai") && !locked("rac"));

        let remove = |p: &Path| delete_paths(vec![p.to_string_lossy().to_string()], true, false);
        for p in [source.clone(), t.0.join(r"ngoai\kho"), t.0.join("ngoai")] {
            let err = remove(&p).unwrap_err();
            assert!(err.contains("dự án"), "{err}");
        }
        assert!(source.exists());
        assert!(scan_duplicates(t.0.join(r"ngoai\kho").to_string_lossy().to_string(), None).is_err());
    }
}

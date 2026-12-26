//! Trang "Dữ liệu AI": thứ do công cụ AI để lại trên máy.

pub mod blackbox;
pub mod hook;
pub mod models;
pub mod orphans;
pub mod store;

use crate::util::{env_path, is_reparse_point};
use rayon::prelude::*;
use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub(crate) fn home() -> Result<PathBuf, String> {
    env_path("USERPROFILE").ok_or_else(|| {
        crate::tr!("Không xác định được thư mục người dùng", "Could not find your user folder")
    })
}

pub(crate) fn claude_dir() -> Result<PathBuf, String> {
    Ok(match env_path("CLAUDE_CONFIG_DIR") {
        Some(dir) => dir,
        None => home()?.join(".claude"),
    })
}

pub(crate) fn codex_dir() -> Result<PathBuf, String> {
    Ok(match env_path("CODEX_HOME") {
        Some(dir) => dir,
        None => home()?.join(".codex"),
    })
}

/// Chữ thường, chỉ dùng `\`, để so đường dẫn và tìm trong dòng lệnh.
pub(crate) fn norm(text: &str) -> String {
    text.replace('/', "\\").to_lowercase()
}

/// `path` là `root` hoặc nằm trong đó; cả hai đã qua `norm`.
pub(crate) fn inside(path: &str, root: &str) -> bool {
    let root = root.trim_end_matches('\\');
    path.strip_prefix(root).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

pub(crate) fn idle_for(modified: SystemTime, at_least: Duration) -> bool {
    modified.elapsed().is_ok_and(|age| age >= at_least)
}

pub(crate) struct FoundFile {
    pub path: PathBuf,
    pub meta: Metadata,
}

/// Mọi tệp trong `dir`, không đi qua junction. `go_on` trả false thì dừng sớm.
pub(crate) fn files_in(dir: &Path, go_on: &(dyn Fn(u64) -> bool + Sync)) -> Vec<FoundFile> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        if is_reparse_point(&meta) {
            continue;
        }
        if meta.is_dir() {
            dirs.push(entry.path());
        } else {
            files.push(FoundFile { path: entry.path(), meta });
        }
    }
    if !go_on(files.len() as u64) {
        return files;
    }
    files.extend(dirs.par_iter().flat_map_iter(|d| files_in(d, go_on)).collect::<Vec<_>>());
    files
}

pub(crate) fn subdirs(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .filter(|e| e.metadata().is_ok_and(|m| m.is_dir() && !is_reparse_point(&m)))
                .map(|e| e.path())
                .collect()
        })
        .unwrap_or_default()
}

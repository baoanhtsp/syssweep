use crate::util::safe_delete::{
    clean_contents, cutoff_for, goes_through_link, is_old, measure_contents, DeleteOptions, Tally,
};
use crate::{tr, trs};
use crate::util::work::{self, is_project_dir};
use crate::util::{
    app_data_dir, ensure_exclusions_ready, ensure_same_account, env_path, is_admin,
    is_excluded_or_protected, is_reparse_point, now_iso, ps_quote, record_clean_history,
    run_command_hidden_timeout, run_powershell, run_powershell_timeout, run_program,
    needs_admin, system_time_to_iso, to_wide_null, recycle_bin_name,
};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use windows_sys::Win32::Foundation::S_OK;
use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows_sys::Win32::UI::Shell::{
    SHEmptyRecycleBinW, SHQueryRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI,
    SHERB_NOSOUND, SHQUERYRBINFO,
};

const AUTO_TEMP_TASK_NAME: &str = "SysSweep_AutoCleanTemp";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickCleanReport {
    pub scanned_at: String,
    pub total_bytes: u64,
    pub total_files: u64,
    pub categories: Vec<CleanCategory>,
    pub auto_temp_task: AutoTempSchedule,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanCategory {
    pub id: String,
    pub name: String,
    pub items: Vec<CleanItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanItem {
    pub id: String,
    pub category_id: String,
    pub name: String,
    pub description: String,
    pub paths: Vec<String>,
    pub size_bytes: u64,
    pub file_count: u64,
    pub dir_count: u64,
    pub recommended: bool,
    pub requires_admin: bool,
    pub warning_note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoTempSchedule {
    pub enabled: bool,
    pub task_name: String,
    pub older_than_days: u32,
    pub last_run_time: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CleanResult {
    pub freed_bytes: u64,
    /// Đã chuyển vào Thùng rác: ổ đĩa chưa trống thêm cho tới khi làm rỗng Thùng rác.
    pub trashed_bytes: u64,
    pub deleted_files: u64,
    pub deleted_dirs: u64,
    pub skipped_count: u64,
    pub duration_ms: u64,
    pub details: Vec<CleanItemResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CleanItemResult {
    pub id: String,
    pub name: String,
    pub freed_bytes: u64,
    pub trashed_bytes: u64,
    pub deleted_files: u64,
    pub skipped: u64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanPreviewResult {
    pub item_id: String,
    pub item_name: String,
    pub total_matched_files: u64,
    pub total_matched_bytes: u64,
    pub entries: Vec<PreviewFileEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewFileEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub last_modified: String,
    pub age_hours: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DismCleanupResult {
    pub success: bool,
    pub freed_bytes_estimate: u64,
    pub duration_ms: u64,
    pub output_summary: String,
}

struct CleanTargetSpec {
    id: &'static str,
    category_id: &'static str,
    name: &'static str,
    description: &'static str,
    paths: Vec<PathBuf>,
    recommended: bool,
    requires_admin: bool,
    warning_note: Option<String>,
    is_recycle_bin: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct AutoTempConfig {
    older_than_days: u32,
}

impl CleanItemResult {
    pub fn add_tally(&mut self, t: Tally, permanent: bool) {
        if permanent {
            self.freed_bytes += t.bytes;
        } else {
            self.trashed_bytes += t.bytes;
        }
        self.deleted_files += t.files;
        self.skipped += t.skipped;
    }
}

impl CleanResult {
    pub fn push(&mut self, item: CleanItemResult) {
        self.freed_bytes += item.freed_bytes;
        self.trashed_bytes += item.trashed_bytes;
        self.deleted_files += item.deleted_files;
        self.skipped_count += item.skipped;
        self.details.push(item);
    }
}

fn collect_chromium_cache_paths(user_data_dir: PathBuf) -> Vec<PathBuf> {
    let mut results = Vec::new();
    if !user_data_dir.is_dir() {
        return results;
    }

    // ONLY cache directories; NEVER touch Cookies, Login Data, History, Bookmarks, Web Data, etc.
    const SAFE_CACHE_SUBDIRS: [&str; 4] = ["Cache", "Code Cache", "GPUCache", "DawnCache"];

    let mut profile_dirs = Vec::new();
    if let Ok(entries) = fs::read_dir(&user_data_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if let Ok(md) = fs::symlink_metadata(&path) {
                if is_reparse_point(&md) || !md.is_dir() {
                    continue;
                }
            } else {
                continue;
            }
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if name.eq_ignore_ascii_case("Default")
                    || name.starts_with("Profile ")
                    || name.eq_ignore_ascii_case("Guest Profile")
                {
                    profile_dirs.push(path);
                }
            }
        }
    }

    // Also include top-level ShaderCache / GrShaderCache if present
    for top in ["GrShaderCache", "ShaderCache"] {
        let p = user_data_dir.join(top);
        if p.is_dir() {
            results.push(p);
        }
    }

    for profile in profile_dirs {
        for sub in SAFE_CACHE_SUBDIRS {
            let p = profile.join(sub);
            if let Ok(md) = fs::symlink_metadata(&p) {
                if !is_reparse_point(&md) && md.is_dir() {
                    results.push(p);
                }
            }
        }
    }

    results
}

fn collect_firefox_cache_paths(profiles_root: PathBuf) -> Vec<PathBuf> {
    let mut results = Vec::new();
    if !profiles_root.is_dir() {
        return results;
    }
    if let Ok(entries) = fs::read_dir(&profiles_root) {
        for entry in entries.flatten() {
            let path = entry.path().join("cache2");
            if let Ok(md) = fs::symlink_metadata(&path) {
                if !is_reparse_point(&md) && md.is_dir() {
                    results.push(path);
                }
            }
        }
    }
    results
}

fn existing_non_reparse_dirs(candidates: Vec<PathBuf>) -> Vec<PathBuf> {
    candidates
        .into_iter()
        .filter(|p| {
            fs::symlink_metadata(p)
                .map(|md| !is_reparse_point(&md) && md.is_dir())
                .unwrap_or(false)
        })
        .collect()
}

fn build_clean_targets(temp_orphaned_sids: usize) -> Vec<CleanTargetSpec> {
    let local = env_path("LOCALAPPDATA").unwrap_or_else(|| PathBuf::from(r"C:\Users\Default\AppData\Local"));
    let roaming = env_path("APPDATA").unwrap_or_else(|| PathBuf::from(r"C:\Users\Default\AppData\Roaming"));
    let program_data = env_path("ProgramData").unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    let windir = env_path("WINDIR").unwrap_or_else(|| PathBuf::from(r"C:\Windows"));

    let temp_warning = if temp_orphaned_sids > 0 {
        Some(tr!(
            "Có {temp_orphaned_sids} SID rác ACL trên %TEMP% (có thể dọn ở trang Tối ưu)",
            "Orphaned permissions (SIDs) on %TEMP%: {temp_orphaned_sids}. Remove them on the Windows Optimizer page"
        ))
    } else {
        None
    };

    let browser_note =
        Some(tr!(
            "Chỉ dọn Cache — giữ nguyên Cookie, Mật khẩu & Lịch sử đăng nhập",
            "Only the cache is cleaned. Cookies, passwords and sign-in history are kept"
        ));

    let dev_note = Some(
        tr!(
            "Không đụng tệp dự án. Đừng dọn khi đang cài gói; lần cài sau phải tải lại từ mạng",
            "Project files are not touched. Do not clean while installing packages; the next install has to download them again"
        ),
    );

    vec![
        // ========== SYSTEM ==========
        CleanTargetSpec {
            id: "user_temp",
            category_id: "system",
            name: trs!("Thư mục tạm người dùng (%TEMP%)", "User temp folder (%TEMP%)"),
            description: trs!(
                "Tệp tạm trong AppData\\Local\\Temp. Giữ nguyên tệp đang khóa, dự án và phiên làm việc của AI",
                "Temp files in AppData\\Local\\Temp. Files in use, projects and AI sessions are kept"
            ),
            paths: vec![local.join("Temp")],
            recommended: true,
            requires_admin: false,
            warning_note: temp_warning,
            is_recycle_bin: false,
        },
        CleanTargetSpec {
            id: "windows_temp",
            category_id: "system",
            name: trs!("Thư mục tạm hệ thống (Windows\\Temp)", "System temp folder (Windows\\Temp)"),
            description: trs!(
                "Tệp tạm do dịch vụ và bộ cài Windows tạo trong C:\\Windows\\Temp",
                "Temp files that Windows services and installers create in C:\\Windows\\Temp"
            ),
            paths: vec![windir.join("Temp")],
            recommended: true,
            requires_admin: true,
            warning_note: Some(tr!(
                "Cần quyền Administrator để dọn đầy đủ",
                "Administrator rights are needed to clean everything"
            )),
            is_recycle_bin: false,
        },
        CleanTargetSpec {
            id: "crash_dumps",
            category_id: "system",
            name: trs!("Báo cáo lỗi & Crash Dumps", "Error Reports & Crash Dumps"),
            description: trs!(
                "Tệp dump ứng dụng bị treo và báo cáo Windows Error Reporting",
                "Crash dump files of apps and Windows Error Reporting reports"
            ),
            paths: vec![
                local.join("CrashDumps"),
                program_data.join(r"Microsoft\Windows\WER\ReportArchive"),
                program_data.join(r"Microsoft\Windows\WER\ReportQueue"),
                program_data.join(r"Microsoft\Windows\WER\Temp"),
            ],
            recommended: true,
            requires_admin: false,
            warning_note: None,
            is_recycle_bin: false,
        },
        CleanTargetSpec {
            id: "recent_custom",
            category_id: "system",
            name: "Jump List & CustomDestinations",
            description: trs!(
                "Bộ đệm danh sách tệp mở gần đây trên Taskbar",
                "List of recently opened files shown in taskbar menus"
            ),
            paths: vec![roaming.join(r"Microsoft\Windows\Recent\CustomDestinations")],
            recommended: false,
            requires_admin: false,
            warning_note: Some(
                tr!(
                    "Có thể làm mất mục bạn đã ghim trong menu chuột phải trên thanh tác vụ",
                    "Items you pinned in taskbar right-click menus may be lost"
                ),
            ),
            is_recycle_bin: false,
        },
        CleanTargetSpec {
            id: "nvidia_dxcache",
            category_id: "system",
            name: trs!("Shader Cache đồ họa NVIDIA", "NVIDIA Shader Cache"),
            description: trs!(
                "Bộ đệm shader DirectX/OpenGL (NVIDIA tự tái tạo khi chơi game)",
                "DirectX/OpenGL shader cache (NVIDIA rebuilds it when you play)"
            ),
            paths: vec![local.join(r"NVIDIA\DXCache"), local.join(r"NVIDIA\GLCache")],
            recommended: true,
            requires_admin: false,
            warning_note: None,
            is_recycle_bin: false,
        },
        CleanTargetSpec {
            id: "recycle_bin",
            category_id: "system",
            name: recycle_bin_name(),
            description: trs!(
                "Làm rỗng hoàn toàn các tệp đã xóa trong Thùng rác trên mọi ổ đĩa",
                "Empties all deleted files from the Recycle Bin on every drive"
            ),
            paths: Vec::new(),
            recommended: false,
            requires_admin: false,
            warning_note: Some(tr!("Không thể hoàn tác sau khi làm rỗng Thùng rác", "Emptying the Recycle Bin cannot be undone")),
            is_recycle_bin: true,
        },
        // ========== WINDOWS DEEP (ADMIN) ==========
        CleanTargetSpec {
            id: "windows_update_cache",
            category_id: "windows_deep",
            name: trs!("Bộ đệm Windows Update (SoftwareDistribution)", "Windows Update Cache (SoftwareDistribution)"),
            description: trs!(
                "Tệp cài đặt cập nhật đã tải về trong C:\\Windows\\SoftwareDistribution\\Download",
                "Update files downloaded to C:\\Windows\\SoftwareDistribution\\Download"
            ),
            paths: vec![windir.join(r"SoftwareDistribution\Download")],
            recommended: false,
            requires_admin: true,
            warning_note: Some(
                tr!(
                    "Cần quyền Admin; dịch vụ cập nhật tạm dừng trong lúc dọn rồi chạy lại",
                    "Admin rights required. The update service is paused during cleaning and then started again"
                ),
            ),
            is_recycle_bin: false,
        },
        // ========== BROWSERS ==========
        CleanTargetSpec {
            id: "chrome_cache",
            category_id: "browsers",
            name: "Google Chrome Cache",
            description: trs!(
                "Bộ đệm trang web, mã JS và GPU của Google Chrome",
                "Google Chrome web page, JavaScript and GPU cache"
            ),
            paths: collect_chromium_cache_paths(local.join(r"Google\Chrome\User Data")),
            recommended: true,
            requires_admin: false,
            warning_note: browser_note.clone(),
            is_recycle_bin: false,
        },
        CleanTargetSpec {
            id: "edge_cache",
            category_id: "browsers",
            name: "Microsoft Edge Cache",
            description: trs!(
                "Bộ đệm trang web, mã JS và GPU của Microsoft Edge",
                "Microsoft Edge web page, JavaScript and GPU cache"
            ),
            paths: collect_chromium_cache_paths(local.join(r"Microsoft\Edge\User Data")),
            recommended: true,
            requires_admin: false,
            warning_note: browser_note.clone(),
            is_recycle_bin: false,
        },
        CleanTargetSpec {
            id: "coccoc_cache",
            category_id: "browsers",
            name: trs!("Cốc Cốc Cache", "Coc Coc Cache"),
            description: trs!("Bộ đệm trang web và GPU của trình duyệt Cốc Cốc", "Coc Coc browser web page and GPU cache"),
            paths: collect_chromium_cache_paths(local.join(r"CocCoc\Browser\User Data")),
            recommended: true,
            requires_admin: false,
            warning_note: browser_note.clone(),
            is_recycle_bin: false,
        },
        CleanTargetSpec {
            id: "brave_cache",
            category_id: "browsers",
            name: "Brave Browser Cache",
            description: trs!("Bộ đệm trang web và GPU của trình duyệt Brave", "Brave browser web page and GPU cache"),
            paths: collect_chromium_cache_paths(local.join(r"BraveSoftware\Brave-Browser\User Data")),
            recommended: true,
            requires_admin: false,
            warning_note: browser_note.clone(),
            is_recycle_bin: false,
        },
        CleanTargetSpec {
            id: "firefox_cache",
            category_id: "browsers",
            name: "Mozilla Firefox Cache",
            description: trs!("Bộ đệm cache2 của các hồ sơ Firefox", "cache2 folders of your Firefox profiles"),
            paths: collect_firefox_cache_paths(local.join(r"Mozilla\Firefox\Profiles")),
            recommended: true,
            requires_admin: false,
            warning_note: browser_note,
            is_recycle_bin: false,
        },
        // ========== DEV & AI ==========
        CleanTargetSpec {
            id: "pip_cache",
            category_id: "dev_ai",
            name: "Python pip Cache",
            description: trs!(
                "Gói wheel/tar tải về tạm của pip trong AppData\\Local\\pip\\cache",
                "Wheel/tar packages pip downloaded to AppData\\Local\\pip\\cache"
            ),
            paths: vec![local.join(r"pip\cache")],
            recommended: false,
            requires_admin: false,
            warning_note: dev_note.clone(),
            is_recycle_bin: false,
        },
        CleanTargetSpec {
            id: "npm_cache",
            category_id: "dev_ai",
            name: "Node.js npm Cache",
            description: trs!(
                "Gói đã tải về và nhật ký của npm (giữ _npx, nơi công cụ npx đang chạy)",
                "Packages npm downloaded and its logs (_npx is kept because npx tools run from it)"
            ),
            paths: [&local, &roaming]
                .into_iter()
                .flat_map(|d| ["_cacache", "_logs", "_prebuilds"].map(|s| d.join("npm-cache").join(s)))
                .collect(),
            recommended: false,
            requires_admin: false,
            warning_note: dev_note.clone(),
            is_recycle_bin: false,
        },
        CleanTargetSpec {
            id: "pnpm_cache",
            category_id: "dev_ai",
            name: trs!("Bộ đệm pnpm", "pnpm Cache"),
            description: trs!(
                "Thông tin gói pnpm đã tải (giữ kho gói và tệp khóa mà dự án đang dùng)",
                "Information about packages pnpm downloaded (the package store and lock files your projects use are kept)"
            ),
            paths: vec![local.join("pnpm-cache")],
            recommended: false,
            requires_admin: false,
            warning_note: dev_note.clone(),
            is_recycle_bin: false,
        },
        CleanTargetSpec {
            id: "uv_cache",
            category_id: "dev_ai",
            name: "uv Package Cache",
            description: trs!(
                "Nhờ chính uv gỡ phần không còn dùng, nên số giải phóng được thường nhỏ hơn số hiện ở đây",
                "uv itself removes what is no longer used, so the space freed is usually less than the size shown here"
            ),
            // STRICT RULE: NEVER touch %APPDATA%\uv
            paths: vec![local.join(r"uv\cache")],
            recommended: false,
            requires_admin: false,
            warning_note: Some(tr!(
                "Không chạy được từ cửa sổ Admin; giữ nguyên môi trường Python của uv",
                "Cannot run from an Admin window. uv's Python environments are kept"
            )),
            is_recycle_bin: false,
        },
        CleanTargetSpec {
            id: "nuget_cache",
            category_id: "dev_ai",
            name: ".NET NuGet v3 Cache",
            description: trs!(
                "Bộ đệm HTTP v3 của NuGet trong AppData\\Local\\NuGet\\v3-cache",
                "NuGet HTTP v3 cache in AppData\\Local\\NuGet\\v3-cache"
            ),
            paths: vec![local.join(r"NuGet\v3-cache")],
            recommended: false,
            requires_admin: false,
            warning_note: dev_note,
            is_recycle_bin: false,
        },
        CleanTargetSpec {
            id: "vscode_cache",
            category_id: "dev_ai",
            name: trs!("Bộ đệm VS Code", "VS Code Cache"),
            description: trs!(
                "Cache tạm của VS Code. Thư mục của Claude, Codex, Antigravity và các AI khác luôn được giữ nguyên",
                "VS Code temporary cache. Folders of Claude, Codex, Antigravity and other AI tools are always kept"
            ),
            paths: vec![roaming.join(r"Code\Cache"), roaming.join(r"Code\CachedData")],
            recommended: false,
            requires_admin: false,
            warning_note: Some(tr!("Đóng VS Code trước khi dọn", "Close VS Code before cleaning")),
            is_recycle_bin: false,
        },
    ]
}

/// Nơi dịch vụ và bộ cài đang chạy còn ghi tệp: chỉ dọn tệp đã đủ tuổi.
fn min_age_for(item_id: &str, min_age_hours: u32) -> u32 {
    match item_id {
        "user_temp" | "windows_temp" | "crash_dumps" => min_age_hours,
        _ => 0,
    }
}

fn entry_age_hours(md: &fs::Metadata, now: SystemTime) -> u64 {
    md.modified()
        .ok()
        .and_then(|m| now.duration_since(m).ok())
        .map(|d| d.as_secs() / 3600)
        .unwrap_or(0)
}

fn query_recycle_bin() -> (u64, u64) {
    unsafe {
        let mut info = SHQUERYRBINFO {
            cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
            i64Size: 0,
            i64NumItems: 0,
        };
        let hr = SHQueryRecycleBinW(std::ptr::null(), &mut info);
        if hr == S_OK {
            (info.i64Size.max(0) as u64, info.i64NumItems.max(0) as u64)
        } else {
            (0, 0)
        }
    }
}

const UPDATE_CACHE_ID: &str = "windows_update_cache";

/// Xóa bản cập nhật đang tải dở là làm hỏng nó, nên phải dừng dịch vụ trước. Dịch vụ nào dừng
/// không được thì trả lại nguyên trạng và bỏ qua mục này.
fn pause_if_needed(item_id: &str) -> Result<(), String> {
    if item_id != UPDATE_CACHE_ID {
        return Ok(());
    }
    run_powershell_timeout(
        r#"$ErrorActionPreference = 'Stop'
$stopped = @()
try {
    foreach ($n in 'wuauserv', 'bits') {
        $s = Get-Service -Name $n
        if ($s.Status -eq 'Stopped') { continue }
        $stopped += $n
        Stop-Service -InputObject $s -NoWait
        $s.WaitForStatus('Stopped', [TimeSpan]::FromSeconds(30))
    }
} catch {
    foreach ($n in $stopped) { Start-Service -Name $n -ErrorAction SilentlyContinue }
    throw
}"#,
        Duration::from_secs(120),
    )
    .map(|_| ())
    .map_err(|e| tr!(
        "Chưa dọn vì không tạm dừng được dịch vụ Windows Update: {e}",
        "Not cleaned because the Windows Update service could not be paused: {e}"
    ))
}

/// Hai dịch vụ này vốn do Windows tự bật khi cần, nên bật lại cả hai là vô hại.
fn resume_windows_update() -> Result<(), String> {
    run_powershell_timeout(
        "$ErrorActionPreference = 'Stop'\nforeach ($n in 'bits', 'wuauserv') { if ((Get-Service $n).StartType -ne 'Disabled') { Start-Service -Name $n } }",
        Duration::from_secs(120),
    )
    .map(|_| ())
    .map_err(|e| tr!(
        "Đã dọn xong nhưng chưa bật lại được dịch vụ Windows Update, hãy khởi động lại máy: {e}",
        "Cleaned, but the Windows Update service could not be started again. Restart the PC: {e}"
    ))
}

fn find_uv() -> Option<PathBuf> {
    let known = env_path("USERPROFILE")
        .into_iter()
        .flat_map(|h| [h.join(r".local\bin"), h.join(r".cargo\bin")]);
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .chain(known)
        .filter(|d| d.is_absolute())
        .map(|d| d.join("uv.exe"))
        .find(|p| p.is_file())
}

/// Môi trường của `uvx` nằm lẫn trong bộ đệm; chỉ uv biết cái nào đang chạy.
fn prune_uv_cache(paths: &[PathBuf], admin: bool) -> Result<Tally, String> {
    let Some(cache) = paths.iter().find(|p| p.is_dir()) else {
        return Ok(Tally::default());
    };
    if admin {
        // uv.exe nằm ở chỗ người dùng thường ghi được, không chạy nó bằng quyền Admin.
        return Err(tr!(
            "Mở SysSweep như bình thường (không dùng quyền Admin) để dọn mục này",
            "Open SysSweep normally (not as Admin) to clean this item"
        ));
    }
    let uv = find_uv().ok_or(trs!("Không tìm thấy uv.exe nên chưa dọn", "Not cleaned because uv.exe was not found"))?;
    let measure = || measure_folder(cache);
    let before = measure();
    run_program(
        &uv,
        &["cache", "prune", "--cache-dir", &cache.to_string_lossy()],
        Duration::from_secs(300),
    )
    .map_err(|e| tr!(
        "uv chưa dọn được, có thể đang có công cụ dùng uv chạy: {e}",
        "uv could not clean its cache. A tool that uses uv may be running: {e}"
    ))?;
    let after = measure();
    Ok(Tally {
        bytes: before.0.saturating_sub(after.0),
        files: before.1.saturating_sub(after.1),
        ..Tally::default()
    })
}

/// (dung lượng, số tệp) thật của cả cây, không áp luật bảo vệ.
fn measure_folder(dir: &Path) -> (u64, u64) {
    let Ok(rd) = fs::read_dir(dir) else {
        return (0, 0);
    };
    rd.flatten()
        .filter_map(|e| e.metadata().ok().map(|md| (e.path(), md)))
        .filter(|(_, md)| !is_reparse_point(md))
        .map(|(p, md)| if md.is_dir() { measure_folder(&p) } else { (md.len(), 1) })
        .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
}

fn empty_recycle_bin() -> Result<(u64, u64), String> {
    let (bytes_before, items_before) = query_recycle_bin();
    if items_before == 0 && bytes_before == 0 {
        return Ok((0, 0));
    }
    let hr = unsafe {
        SHEmptyRecycleBinW(
            std::ptr::null_mut(),
            std::ptr::null(),
            SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND,
        )
    };
    // 0x8000FFFF (E_UNEXPECTED) happens when Recycle Bin is already empty on some volumes
    if hr == S_OK || hr == -2147418113i32 {
        Ok((bytes_before, items_before))
    } else {
        Err(tr!(
            "Không làm rỗng được Thùng rác Windows (HRESULT: 0x{:08X})",
            "Could not empty the Windows Recycle Bin (HRESULT: 0x{:08X})",
            hr as u32
        ))
    }
}

fn quick_count_temp_orphaned_sids() -> usize {
    let script = r#"
$t = Join-Path $env:LOCALAPPDATA 'Temp'
if (-not (Test-Path $t)) { '0'; exit 0 }
$sids = (Get-Acl $t).Access |
  Where-Object { -not $_.IsInherited -and $_.IdentityReference.Value -match '^S-1-5-21-' } |
  Select-Object -ExpandProperty IdentityReference -Unique
@($sids).Count
"#;
    run_powershell(script)
        .ok()
        .and_then(|s| s.trim().parse::<usize>().ok())
        .unwrap_or(0)
}

fn load_auto_temp_config() -> AutoTempConfig {
    let Ok(dir) = app_data_dir() else {
        return AutoTempConfig { older_than_days: 2 };
    };
    let path = dir.join("auto-temp-config.json");
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<AutoTempConfig>(&s).ok())
        .filter(|c| c.older_than_days > 0)
        .unwrap_or(AutoTempConfig { older_than_days: 2 })
}

fn save_auto_temp_config(older_than_days: u32) {
    if let Ok(dir) = app_data_dir() {
        let cfg = AutoTempConfig { older_than_days };
        if let Ok(json) = serde_json::to_string_pretty(&cfg) {
            let _ = fs::write(dir.join("auto-temp-config.json"), json);
        }
    }
}

pub fn query_auto_temp_schedule() -> AutoTempSchedule {
    let cfg = load_auto_temp_config();
    let script = format!(
        r#"
$task = Get-ScheduledTask -TaskName {name} -ErrorAction SilentlyContinue
if ($null -eq $task) {{
  @{{ enabled = $false; lastRunTime = $null }} | ConvertTo-Json -Compress
  exit 0
}}
$info = Get-ScheduledTaskInfo -TaskName {name} -ErrorAction SilentlyContinue
$lastRun = $null
if ($info -and $info.LastRunTime -and $info.LastRunTime.Year -gt 2000) {{
  $lastRun = $info.LastRunTime.ToString('o')
}}
@{{
  enabled = ($task.State.ToString() -ne 'Disabled')
  lastRunTime = $lastRun
}} | ConvertTo-Json -Compress
"#,
        name = ps_quote(AUTO_TEMP_TASK_NAME)
    );

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct TaskQuery {
        enabled: bool,
        last_run_time: Option<String>,
    }

    let parsed = run_powershell(&script)
        .ok()
        .and_then(|s| serde_json::from_str::<TaskQuery>(&s).ok());

    if parsed.as_ref().is_some_and(|q| q.enabled) {
        refresh_auto_clean_script(cfg.older_than_days);
    }

    match parsed {
        Some(q) => AutoTempSchedule {
            enabled: q.enabled,
            task_name: AUTO_TEMP_TASK_NAME.to_string(),
            older_than_days: cfg.older_than_days,
            last_run_time: q.last_run_time,
        },
        None => AutoTempSchedule {
            enabled: false,
            task_name: AUTO_TEMP_TASK_NAME.to_string(),
            older_than_days: cfg.older_than_days,
            last_run_time: None,
        },
    }
}

/// Kịch bản chạy lúc 03:00. Đi từng thư mục bằng tay để không theo junction, xét tuổi từng tệp,
/// và dừng hẳn khi không đọc được danh sách Vùng Bảo Vệ.
fn auto_clean_script(days: u32) -> String {
    // Có BOM để PowerShell 5.1 đọc đúng UTF-8
    format!("\u{feff}{}", auto_clean_script_body(days))
}

/// Giữ phiên làm việc của công cụ AI và dự án (hay bản sao dự án) nằm trong Temp. Tuổi thư mục phải
/// xét trước khi dọn, vì xóa tệp bên trong làm ngày sửa của nó thành hôm nay.
fn auto_clean_script_body(days: u32) -> String {
    format!(
        r#"# SysSweep: {header}
$ErrorActionPreference = 'SilentlyContinue'
$tempDir = Join-Path $env:LOCALAPPDATA 'Temp'
if (-not (Test-Path -LiteralPath $tempDir)) {{ exit 0 }}
$cutoff = (Get-Date).AddDays(-{days})

{work_rules}
$excludedPrefixes = New-Object System.Collections.Generic.List[string]
$store = Join-Path (Join-Path $env:LOCALAPPDATA 'SysSweep') 'exclusions.json'
$rules = $null
$found = $false
foreach ($file in @($store, "$store.bak")) {{
    if (-not (Test-Path -LiteralPath $file)) {{ continue }}
    $found = $true
    try {{
        $rules = @(Get-Content -LiteralPath $file -Raw -Encoding UTF8 -ErrorAction Stop | ConvertFrom-Json -ErrorAction Stop)
        break
    }} catch {{ $rules = $null }}
}}
if ($found -and $null -eq $rules) {{ exit 1 }}
foreach ($r in $rules) {{
    foreach ($one in @($r)) {{
        if ($one -and $one.path) {{
            $norm = ([string]$one.path).Trim().Replace('/', '\').TrimEnd('\').ToLowerInvariant()
            if ($norm.Length -gt 0) {{ [void]$excludedPrefixes.Add($norm) }}
        }}
    }}
}}

function Test-Excluded([string]$fullPath) {{
    $norm = $fullPath.Trim().Replace('/', '\').TrimEnd('\').ToLowerInvariant()
    if ($norm.Length -eq 0) {{ return $true }}
    $leaf = [System.IO.Path]::GetFileName($norm)
    if ($leaf -eq '.env' -or $leaf.StartsWith('.env.')) {{ return $true }}
    foreach ($prefix in $excludedPrefixes) {{
        if ($norm -eq $prefix -or $norm.StartsWith($prefix + '\')) {{ return $true }}
    }}
    return $false
}}

function Test-AiFolder([string]$name) {{
    foreach ($p in $aiPrefixes) {{
        if ($name.StartsWith($p, [StringComparison]::OrdinalIgnoreCase)) {{ return $true }}
    }}
    return $false
}}

function Clear-OldFiles([string]$dirPath) {{
    $children = @(Get-ChildItem -LiteralPath $dirPath -Force)
    $isTop = $dirPath -eq $tempDir
    if (-not $isTop -and @($children | Where-Object {{ $projectMarkers -contains $_.Name }}).Count -gt 0) {{ return }}
    foreach ($child in $children) {{
        if ($isTop -and (Test-AiFolder $child.Name)) {{ continue }}
        if (Test-Excluded $child.FullName) {{ continue }}
        if (($child.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {{ continue }}
        $old = ($child.LastWriteTime -lt $cutoff) -and ($child.CreationTime -lt $cutoff)
        if ($child.PSIsContainer) {{
            Clear-OldFiles $child.FullName
            if ($old -and @(Get-ChildItem -LiteralPath $child.FullName -Force).Count -eq 0) {{
                [System.IO.Directory]::Delete($child.FullName)
            }}
        }} elseif ($old) {{
            Remove-Item -LiteralPath $child.FullName -Force
        }}
    }}
}}

if (Test-Excluded $tempDir) {{ exit 0 }}
Clear-OldFiles $tempDir
"#,
        header = trs!(
            "tự dọn Temp (tệp này do SysSweep tạo, sửa tay sẽ bị ghi đè)",
            "automatic Temp cleanup (SysSweep creates this file; manual changes are overwritten)"
        ),
        work_rules = work::powershell_rules()
    )
}

/// Máy đã bật lịch từ bản cũ vẫn giữ kịch bản cũ trên ổ; thay bằng bản hiện tại.
fn refresh_auto_clean_script(days: u32) {
    let Ok(path) = app_data_dir().map(|d| d.join("auto-clean-temp.ps1")) else {
        return;
    };
    let script = auto_clean_script(days);
    if fs::read_to_string(&path).is_ok_and(|current| current != script) {
        let _ = fs::write(&path, script);
    }
}

pub fn set_auto_temp_schedule(
    enabled: bool,
    older_than_days: u32,
) -> Result<AutoTempSchedule, String> {
    ensure_same_account()?;
    let days = older_than_days.clamp(1, 365);
    let data_dir = app_data_dir()?;
    let script_path = data_dir.join("auto-clean-temp.ps1");

    if !enabled {
        let ps = format!(
            r#"
$t = Get-ScheduledTask -TaskName {name} -ErrorAction SilentlyContinue
if ($t) {{
  Unregister-ScheduledTask -TaskName {name} -Confirm:$false -ErrorAction Stop
}}
"#,
            name = ps_quote(AUTO_TEMP_TASK_NAME)
        );
        run_powershell(&ps)?;
        save_auto_temp_config(days);
        return Ok(AutoTempSchedule {
            enabled: false,
            task_name: AUTO_TEMP_TASK_NAME.to_string(),
            older_than_days: days,
            last_run_time: None,
        });
    }

    fs::write(&script_path, auto_clean_script(days))
        .map_err(|e| tr!(
            "Không ghi được script tự động dọn Temp: {e}",
            "Could not write the automatic Temp cleanup script: {e}"
        ))?;

    let script_path_str = script_path.to_string_lossy().to_string();
    let arg_str = format!(
        "-NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -File \"{}\"",
        script_path_str
    );

    let register_ps = format!(
        r#"
$action = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument {arg}
$trigger = New-ScheduledTaskTrigger -Daily -At 03:00
$settings = New-ScheduledTaskSettingsSet -StartWhenAvailable -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit (New-TimeSpan -Minutes 15)
$existing = Get-ScheduledTask -TaskName {name} -ErrorAction SilentlyContinue
if ($existing) {{
  Unregister-ScheduledTask -TaskName {name} -Confirm:$false -ErrorAction SilentlyContinue
}}
Register-ScheduledTask -TaskName {name} -Action $action -Trigger $trigger -Settings $settings -Description {description} -Force | Out-Null
"#,
        name = ps_quote(AUTO_TEMP_TASK_NAME),
        arg = ps_quote(&arg_str),
        description = ps_quote(trs!(
            "SysSweep tu dong don tep tam cu trong Local Temp",
            "SysSweep deletes old temp files in Local Temp automatically"
        ))
    );

    run_powershell(&register_ps)?;
    save_auto_temp_config(days);
    Ok(query_auto_temp_schedule())
}

pub fn scan_quick_clean(temp_min_age_hours: Option<u32>) -> Result<QuickCleanReport, String> {
    let min_age = temp_min_age_hours.unwrap_or(24);
    ensure_exclusions_ready()?;
    let (temp_orphaned_sids, auto_temp_task) =
        rayon::join(quick_count_temp_orphaned_sids, query_auto_temp_schedule);

    let specs = build_clean_targets(temp_orphaned_sids);

    let scanned_items: Vec<CleanItem> = specs
        .into_par_iter()
        .map(|spec| {
            if spec.is_recycle_bin {
                let (bytes, files) = query_recycle_bin();
                return CleanItem {
                    id: spec.id.to_string(),
                    category_id: spec.category_id.to_string(),
                    name: spec.name.to_string(),
                    description: spec.description.to_string(),
                    paths: vec!["Recycle Bin".to_string()],
                    size_bytes: bytes,
                    file_count: files,
                    dir_count: 0,
                    recommended: spec.recommended,
                    requires_admin: spec.requires_admin,
                    warning_note: spec.warning_note,
                };
            }

            let valid_paths = existing_non_reparse_dirs(spec.paths);
            let item_age = min_age_for(spec.id, min_age);
            let older_than = cutoff_for(item_age);
            let total: Tally = valid_paths
                .iter()
                .map(|p| measure_contents(p, older_than))
                .sum();

            CleanItem {
                id: spec.id.to_string(),
                category_id: spec.category_id.to_string(),
                name: spec.name.to_string(),
                description: spec.description.to_string(),
                paths: valid_paths
                    .iter()
                    .map(|p| p.to_string_lossy().to_string())
                    .collect(),
                size_bytes: total.bytes,
                file_count: total.files,
                dir_count: total.dirs,
                recommended: spec.recommended,
                requires_admin: spec.requires_admin,
                warning_note: spec.warning_note,
            }
        })
        .collect();

    let mut total_bytes = 0u64;
    let mut total_files = 0u64;
    for item in &scanned_items {
        total_bytes = total_bytes.saturating_add(item.size_bytes);
        total_files = total_files.saturating_add(item.file_count);
    }

    let category_defs = [
        ("system", trs!("Hệ thống Windows", "Windows System")),
        ("windows_deep", trs!("Dọn sâu Windows (Admin)", "Windows Deep Clean (Admin)")),
        ("browsers", trs!("Bộ nhớ đệm Trình duyệt", "Browser Caches")),
        ("dev_ai", trs!("Bộ đệm công cụ lập trình", "Developer Tool Caches")),
    ];

    let categories: Vec<CleanCategory> = category_defs
        .into_iter()
        .map(|(cat_id, cat_name)| CleanCategory {
            id: cat_id.to_string(),
            name: cat_name.to_string(),
            items: scanned_items
                .iter()
                .filter(|i| i.category_id == cat_id)
                .cloned()
                .collect(),
        })
        .collect();

    Ok(QuickCleanReport {
        scanned_at: now_iso(),
        total_bytes,
        total_files,
        categories,
        auto_temp_task,
    })
}

pub fn run_quick_clean(
    item_ids: Vec<String>,
    permanent: bool,
    temp_min_age_hours: Option<u32>,
) -> Result<CleanResult, String> {
    let started = Instant::now();
    let min_age = temp_min_age_hours.unwrap_or(24);
    ensure_exclusions_ready()?;

    let mut selected: Vec<CleanTargetSpec> = build_clean_targets(0)
        .into_iter()
        .filter(|s| item_ids.iter().any(|id| id == s.id))
        .collect();
    if selected.iter().any(|s| !s.requires_admin) {
        ensure_same_account()?;
    }
    // Làm rỗng Thùng rác trước, để các mục vừa chuyển vào trong chính lượt này không mất theo.
    selected.sort_by_key(|s| !s.is_recycle_bin);

    let admin = is_admin();
    let mut result = CleanResult::default();
    let mut cleaned_names = Vec::new();
    for spec in selected {
        let mut detail = CleanItemResult {
            id: spec.id.to_string(),
            name: spec.name.to_string(),
            ..Default::default()
        };
        if spec.is_recycle_bin {
            match empty_recycle_bin() {
                Ok((bytes, files)) => {
                    detail.freed_bytes = bytes;
                    detail.deleted_files = files;
                }
                Err(err) => detail.error = Some(err),
            }
        } else if spec.id == "uv_cache" {
            match prune_uv_cache(&spec.paths, admin) {
                Ok(tally) => detail.add_tally(tally, true),
                Err(err) => {
                    detail.skipped = 1;
                    detail.error = Some(err);
                }
            }
        } else if let Err(err) = pause_if_needed(spec.id) {
            detail.skipped = 1;
            detail.error = Some(err);
        } else {
            let opts = DeleteOptions::new(permanent, min_age_for(spec.id, min_age));
            let mut tally = Tally::default();
            for dir in existing_non_reparse_dirs(spec.paths) {
                // Chạy quyền quản trị mà đi qua junction thì có thể bị dẫn sang chỗ của người khác.
                if admin && goes_through_link(&dir) {
                    detail.error = Some(tr!(
                        "Bỏ qua {} vì đường dẫn đi qua một liên kết. Chạy không nâng quyền để dọn mục này.",
                        "Skipped {} because its path goes through a link. Run without Admin rights to clean this item.",
                        dir.display()
                    ));
                    tally.skipped += 1;
                } else {
                    tally = tally + clean_contents(&dir, opts);
                }
            }
            detail.add_tally(tally, permanent);
            result.deleted_dirs += tally.dirs;
            if spec.id == UPDATE_CACHE_ID {
                if let Err(err) = resume_windows_update() {
                    detail.error = Some(err);
                }
            }
        }
        if detail.freed_bytes + detail.trashed_bytes + detail.deleted_files > 0 {
            cleaned_names.push(spec.name);
        }
        result.push(detail);
    }

    if !cleaned_names.is_empty() {
        record_clean_history(
            "quick_clean",
            &tr!("Dọn rác nhanh: {}", "Quick Clean: {}", cleaned_names.join(", ")),
            result.freed_bytes,
            result.trashed_bytes,
            result.deleted_files,
            permanent,
        );
    }
    result.duration_ms = started.elapsed().as_millis() as u64;
    Ok(result)
}

pub fn preview_clean_item(
    item_id: String,
    temp_min_age_hours: Option<u32>,
    limit: Option<usize>,
) -> Result<CleanPreviewResult, String> {
    let min_age = temp_min_age_hours.unwrap_or(24);
    let max_entries = limit.unwrap_or(100).clamp(1, 500);

    let specs = build_clean_targets(0);
    let spec = specs
        .into_iter()
        .find(|s| s.id == item_id.trim())
        .ok_or_else(|| tr!("Không tìm thấy mục dọn dẹp: {item_id}", "Cleanup item not found: {item_id}"))?;

    if spec.is_recycle_bin {
        let (bytes, files) = query_recycle_bin();
        return Ok(CleanPreviewResult {
            item_id: spec.id.to_string(),
            item_name: spec.name.to_string(),
            total_matched_files: files,
            total_matched_bytes: bytes,
            entries: Vec::new(),
        });
    }

    let older_than = cutoff_for(min_age_for(spec.id, min_age));
    let valid_paths = existing_non_reparse_dirs(spec.paths);
    let now = SystemTime::now();

    let mut all_children = Vec::new();
    for dir in valid_paths {
        if let Ok(rd) = fs::read_dir(&dir) {
            for e in rd.flatten() {
                all_children.push(e.path());
            }
        }
    }

    let collected: Vec<(PreviewFileEntry, u64)> = all_children
        .par_iter()
        .filter_map(|p| {
            if is_excluded_or_protected(p) || is_project_dir(p) {
                return None;
            }
            let md = fs::symlink_metadata(p).ok()?;
            if is_reparse_point(&md) {
                return None;
            }
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| p.to_string_lossy().to_string());
            let last_modified = md.modified().map(system_time_to_iso).unwrap_or_default();
            let age_hours = entry_age_hours(&md, now);

            if md.is_file() {
                if !is_old(&md, older_than) {
                    return None;
                }
                let sz = md.len();
                Some((
                    PreviewFileEntry {
                        name,
                        path: p.to_string_lossy().to_string(),
                        is_dir: false,
                        size_bytes: sz,
                        last_modified,
                        age_hours,
                    },
                    1u64,
                ))
            } else if md.is_dir() {
                let inside = measure_contents(p, older_than);
                if inside.files == 0 && !is_old(&md, older_than) {
                    return None;
                }
                Some((
                    PreviewFileEntry {
                        name,
                        path: p.to_string_lossy().to_string(),
                        is_dir: true,
                        size_bytes: inside.bytes,
                        last_modified,
                        age_hours,
                    },
                    inside.files,
                ))
            } else {
                None
            }
        })
        .collect();

    let mut total_matched_files = 0u64;
    let mut total_matched_bytes = 0u64;
    let mut entries = Vec::with_capacity(collected.len());
    for (entry, fcount) in collected {
        total_matched_bytes = total_matched_bytes.saturating_add(entry.size_bytes);
        total_matched_files = total_matched_files.saturating_add(fcount);
        entries.push(entry);
    }

    entries.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    entries.truncate(max_entries);

    Ok(CleanPreviewResult {
        item_id: spec.id.to_string(),
        item_name: spec.name.to_string(),
        total_matched_files,
        total_matched_bytes,
        entries,
    })
}

fn system_drive_free_bytes() -> u64 {
    let sys_drive = std::env::var("SystemDrive")
        .unwrap_or_else(|_| "C:".to_string())
        .trim()
        .trim_end_matches(['\\', '/'])
        .to_string();
    let root = format!("{sys_drive}\\");
    let wide = to_wide_null(&root);
    let mut free_avail: u64 = 0;
    let mut total: u64 = 0;
    let mut total_free: u64 = 0;
    let ok = unsafe {
        GetDiskFreeSpaceExW(wide.as_ptr(), &mut free_avail, &mut total, &mut total_free)
    };
    if ok != 0 {
        total_free
    } else {
        0
    }
}

pub fn run_dism_cleanup() -> Result<DismCleanupResult, String> {
    if !is_admin() {
        return Err(
            needs_admin(tr!(
                "Dọn kho thành phần WinSxS bằng DISM yêu cầu chạy SysSweep với quyền Administrator.",
                "Cleaning the WinSxS component store with DISM requires running SysSweep as Administrator."
            )),
        );
    }

    static RUNNING: AtomicBool = AtomicBool::new(false);
    if RUNNING.swap(true, Ordering::SeqCst) {
        return Err(tr!(
            "DISM đang chạy từ lần bấm trước, hãy chờ xong rồi thử lại.",
            "DISM is still running from your last click. Wait for it to finish, then try again."
        ));
    }

    let started = Instant::now();
    let free_before = system_drive_free_bytes();

    let output = run_command_hidden_timeout(
        "DISM.exe",
        &["/Online", "/Cleanup-Image", "/StartComponentCleanup"],
        Duration::from_secs(2 * 3600),
    );
    RUNNING.store(false, Ordering::SeqCst);

    let free_after = system_drive_free_bytes();
    let freed_estimate = free_after.saturating_sub(free_before);
    let duration_ms = started.elapsed().as_millis() as u64;

    match output {
        Ok(stdout) => {
            let summary_lines: Vec<&str> = stdout
                .lines()
                .map(|l| l.trim())
                .filter(|l| !l.is_empty() && !l.starts_with('['))
                .collect();
            let output_summary = if summary_lines.is_empty() {
                tr!("DISM /StartComponentCleanup đã hoàn tất thành công.", "DISM /StartComponentCleanup completed successfully.")
            } else {
                let tail_start = summary_lines.len().saturating_sub(4);
                summary_lines[tail_start..].join(" | ")
            };

            record_clean_history(
                "dism",
                trs!(
                    "Dọn kho thành phần Windows (DISM /StartComponentCleanup)",
                    "Cleaned the Windows component store (DISM /StartComponentCleanup)"
                ),
                freed_estimate,
                0,
                0,
                true,
            );

            Ok(DismCleanupResult {
                success: true,
                freed_bytes_estimate: freed_estimate,
                duration_ms,
                output_summary,
            })
        }
        Err(err) => Err(tr!("DISM dọn WinSxS không thành công: {err}", "DISM could not clean WinSxS: {err}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_uv_cache_never_targets_roaming_appdata() {
        let targets = build_clean_targets(0);
        let uv = targets
            .iter()
            .find(|t| t.id == "uv_cache")
            .expect("uv_cache target exists");
        for p in &uv.paths {
            let s = p.to_string_lossy().to_lowercase();
            assert!(
                s.contains(r"local\uv\cache"),
                "uv_cache must only target Local\\uv\\cache, got {s}"
            );
            assert!(
                !s.contains(r"roaming\uv"),
                "uv_cache must NEVER touch Roaming\\uv, got {s}"
            );
        }
    }

    #[test]
    fn test_browser_targets_never_include_cookies_or_login_data() {
        let targets = build_clean_targets(0);
        for t in targets.iter().filter(|t| t.category_id == "browsers") {
            for p in &t.paths {
                let s = p.to_string_lossy().to_lowercase();
                assert!(!s.contains("cookies"));
                assert!(!s.contains("login data"));
                assert!(!s.contains("history"));
            }
        }
    }

    #[test]
    fn test_windows_deep_update_cache_target_configured_safely() {
        let targets = build_clean_targets(0);
        let wu = targets
            .iter()
            .find(|t| t.id == "windows_update_cache")
            .expect("windows_update_cache target exists");
        assert_eq!(wu.category_id, "windows_deep");
        assert!(wu.requires_admin);
        assert!(!wu.recommended);
        assert!(wu
            .paths
            .iter()
            .any(|p| p.to_string_lossy().to_lowercase().ends_with(r"softwaredistribution\download")));
    }

    #[test]
    fn no_clean_target_reaches_ai_tools_projects_or_npx() {
        for target in build_clean_targets(0) {
            for p in &target.paths {
                let s = p.to_string_lossy().to_lowercase();
                for word in ["claude", "codex", "antigravity", "gemini", "cursor", "_npx", "locks", ".git"] {
                    assert!(!s.contains(word), "{}: {s}", target.id);
                }
                if target.id != "user_temp" && target.id != "windows_temp" {
                    assert!(!is_project_dir(p), "{}: {s}", target.id);
                }
            }
            if target.category_id == "dev_ai" {
                assert!(!target.recommended, "{}", target.id);
            }
        }
    }

    #[test]
    fn test_running_software_folders_keep_recent_files() {
        assert_eq!(min_age_for("windows_temp", 24), 24);
        assert_eq!(min_age_for("crash_dumps", 24), 24);
        assert_eq!(min_age_for("chrome_cache", 24), 0);
    }

    #[test]
    fn test_scheduled_script_checks_every_file_and_stops_on_broken_list() {
        use crate::util::safe_delete::test_tree::TempTree;
        let t = TempTree::new("lich");
        let old = t.file(r"Temp\viec\sau\cu.log", 96);
        let fresh = t.file(r"Temp\viec\sau\moi.log", 1);
        let env = t.file(r"Temp\viec\.env", 96);
        let kept = t.file(r"Temp\Giữ lại\a.txt", 96);
        let gone = t.file(r"Temp\bo\a.txt", 96);
        t.age(r"Temp\bo", 96);
        let project = t.file(r"Temp\ban-sao\src\a.txt", 96);
        t.file(r"Temp\ban-sao\.git", 96);
        let ai = t.file(r"Temp\claude\phien\a.txt", 96);
        let script = t.0.join("don.ps1");
        fs::write(&script, auto_clean_script(2)).unwrap();
        let run = || {
            std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
                .arg(&script)
                .env("LOCALAPPDATA", &t.0)
                .status()
                .unwrap()
                .code()
        };

        let store = t.file(r"SysSweep\exclusions.json", 0);
        fs::write(&store, "[{ hỏng").unwrap();
        assert_eq!(run(), Some(1));
        assert!(old.exists() && gone.exists(), "danh sách hỏng thì không xóa gì");

        let rule = serde_json::json!([{ "path": kept.parent().unwrap() }]);
        fs::write(store.with_extension("json.bak"), rule.to_string()).unwrap();
        assert_eq!(run(), Some(0));
        assert!(!old.exists() && !gone.parent().unwrap().exists());
        assert!(fresh.exists() && env.exists() && kept.exists());
        assert!(project.exists() && ai.exists(), "tệp dự án và phiên AI trong Temp");
    }

    #[test]
    fn test_preview_clean_item_rejects_unknown_id() {
        let err = preview_clean_item("non_existent_target".to_string(), Some(24), Some(50));
        assert!(err.is_err());
    }
}

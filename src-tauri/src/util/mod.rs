pub mod icons;
pub mod lang;
mod process;
pub mod safe_delete;
pub mod sqlite;
pub mod work;

pub use process::{command_exe, command_target_missing, 
    run_command_hidden, run_command_hidden_timeout, run_powershell, run_powershell_timeout, run_program,
    run_tool, system_dir, windows_dir, ToolOutput,
};

use crate::{tr, trs};
use chrono::{DateTime, Local};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::SystemTime;

use windows_sys::Win32::Foundation::{
    CloseHandle, LocalFree, ERROR_ACCESS_DENIED, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, HANDLE,
};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{
    GetSecurityDescriptorOwner, GetTokenInformation, TokenElevation, TokenUser, OWNER_SECURITY_INFORMATION, PSID,
    TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegEnumKeyExW, RegEnumValueW, RegGetKeySecurity, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW, HKEY, KEY_READ, KEY_WRITE, REG_BINARY, REG_DWORD, REG_EXPAND_SZ,
    REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

static ROLLBACK_LOCK: Mutex<()> = Mutex::new(());
static EXCLUSIONS_LOCK: Mutex<()> = Mutex::new(());
/// `Err` khi danh sách không đọc được: lúc đó mọi đường dẫn đều coi là được bảo vệ.
static EXCLUSIONS_CACHE: RwLock<Option<Result<Vec<String>, String>>> = RwLock::new(None);
static CLEAN_HISTORY_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExclusionsReport {
    pub builtin_rules: Vec<ExclusionRule>,
    pub user_rules: Vec<ExclusionRule>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExclusionRule {
    pub id: String,
    pub path: String,
    pub reason: String,
    pub builtin: bool,
    pub added_at: String,
    #[serde(default)]
    pub kind: RuleKind,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RuleKind {
    #[default]
    User,
    System,
    /// Dự án nhận ra trên máy, và dự án đăng ký trong Agent Hub nếu có.
    Project,
    Ai,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CleanHistoryReport {
    pub total_freed_bytes_all_time: u64,
    pub total_files_deleted_all_time: u64,
    pub entries: Vec<CleanHistoryEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CleanHistoryEntry {
    pub id: String,
    pub timestamp: String,
    pub source: String,
    pub summary: String,
    pub freed_bytes: u64,
    /// Đã chuyển vào Thùng rác, chưa trả lại chỗ trống.
    #[serde(default)]
    pub trashed_bytes: u64,
    pub deleted_files: u64,
    pub permanent: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportReportResult {
    pub file_path: String,
    pub format: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RollbackEntry {
    pub id: String,
    pub timestamp: String,
    pub category: String,
    pub target: String,
    pub description: String,
    pub previous_value: String,
    pub new_value: String,
    pub can_revert: bool,
    /// Bản ghi được ghi trước khi đổi; còn `true` là chưa biết chắc thay đổi đã xong hay chưa.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pending: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<RollbackSnapshot>,
}

/// Phần trạng thái cũ không gói được trong `previous_value`. Bản ghi trước 1.2.0 không có.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct RollbackSnapshot {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service: Option<ServiceSnapshot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_backup: Option<TaskBackupRef>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct ServiceSnapshot {
    pub was_running: bool,
    pub delayed_auto_start: bool,
    /// Dịch vụ phụ thuộc đang chạy lúc đó, bị dừng lây.
    pub dependents: Vec<String>,
}

/// Trỏ tới bản lưu XML của tác vụ đã xóa trong registry.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct TaskBackupRef {
    pub id: String,
    /// `true`: nằm trong HKLM, chỉ quản trị viên ghi được.
    pub machine: bool,
}

pub fn to_wide_null(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

pub fn from_wide_slice(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

/// Số viết kiểu Việt Nam: dấu phẩy ngăn phần thập phân.
pub fn decimal(value: f64, digits: usize) -> String {
    let text = format!("{value:.digits$}");
    if lang::is_english() { text } else { text.replace('.', ",") }
}

pub fn now_iso() -> String {
    Local::now().to_rfc3339()
}

pub fn system_time_to_iso(t: SystemTime) -> String {
    let dt: DateTime<Local> = t.into();
    dt.to_rfc3339()
}

/// Deserializes a JSON value that may be `null`, a single item `T`, or an array `Vec<T>`
/// (guards against Windows PowerShell 5.1 `ConvertTo-Json` single-element unwrapping).
pub fn deserialize_vec_or_single<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let val = serde_json::Value::deserialize(deserializer)?;
    match val {
        serde_json::Value::Null => Ok(Vec::new()),
        serde_json::Value::Array(arr) => arr
            .into_iter()
            .map(|v| serde_json::from_value(v).map_err(serde::de::Error::custom))
            .collect(),
        other => serde_json::from_value(other)
            .map(|item| vec![item])
            .map_err(serde::de::Error::custom),
    }
}

pub fn env_path(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

pub fn app_data_dir() -> Result<PathBuf, String> {
    let base = env_path("LOCALAPPDATA")
        .ok_or_else(|| tr!(
            "Không xác định được biến môi trường LOCALAPPDATA",
            "The LOCALAPPDATA environment variable is not set"
        ))?;
    let dir = base.join("SysSweep");
    if !dir.exists() {
        fs::create_dir_all(&dir)
            .map_err(|e| tr!("Không tạo được thư mục dữ liệu SysSweep: {e}", "Could not create the SysSweep data folder: {e}"))?;
    }
    Ok(dir)
}

pub fn is_reparse_point(md: &fs::Metadata) -> bool {
    (md.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
}

/// Đánh dấu câu lỗi sửa được bằng cách mở lại với quyền quản trị. Giao diện hiện nút nâng quyền theo
/// ký tự ẩn này (`src/lib/elevation.ts`) chứ không đọc câu, nên đổi chữ hay ngôn ngữ không mất nút.
pub fn needs_admin(message: String) -> String {
    message + "\u{2060}"
}

pub fn is_admin() -> bool {
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut return_len: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut return_len,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

/// Đối số ghi người bấm "Mở lại quyền Admin", để bản chạy quyền quản trị biết mình có đang ở
/// đúng tài khoản không.
pub(crate) const CALLER_FLAG: &str = "--nguoi-goi";

struct Caller {
    sid: String,
    local_app_data: PathBuf,
}

fn parse_caller(args: &[String]) -> Option<Caller> {
    let at = args.iter().position(|a| a == CALLER_FLAG)?;
    let sid = args.get(at + 1).filter(|s| s.starts_with("S-1-"))?;
    Some(Caller {
        sid: sid.clone(),
        local_app_data: PathBuf::from(args.get(at + 2)?),
    })
}

/// Người gọi, chỉ khi khác tài khoản đang chạy.
fn other_caller() -> Option<&'static Caller> {
    static CALLER: OnceLock<Option<Caller>> = OnceLock::new();
    CALLER
        .get_or_init(|| {
            parse_caller(&std::env::args().collect::<Vec<_>>())
                .filter(|c| current_user_sid().is_some_and(|me| me != c.sid))
        })
        .as_ref()
}

/// Vùng Bảo Vệ người gọi đã khai vẫn phải có tác dụng khi chạy bằng tài khoản quản trị khác.
fn caller_exclusions() -> Vec<PathBuf> {
    let Some(caller) = other_caller() else {
        return Vec::new();
    };
    load_store::<Vec<ExclusionRule>>(&caller.local_app_data.join(r"SysSweep\exclusions.json"))
        .ok()
        .flatten()
        .unwrap_or_default()
        .into_iter()
        .map(|r| PathBuf::from(r.path))
        .collect()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountMismatch {
    pub running_as: String,
    pub called_by: String,
}

pub fn account_mismatch() -> Option<AccountMismatch> {
    // ...\Users\<tên>\AppData\Local
    let called_by = other_caller()?
        .local_app_data
        .ancestors()
        .nth(2)
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    Some(AccountMismatch {
        running_as: std::env::var("USERNAME").unwrap_or_default(),
        called_by,
    })
}

/// Chặn việc thuộc về riêng một người dùng khi đang chạy bằng tài khoản khác với người bấm.
pub fn ensure_same_account() -> Result<(), String> {
    match account_mismatch() {
        None => Ok(()),
        Some(m) => Err(tr!(
            "SysSweep đang chạy bằng tài khoản {}, không phải {}. Việc này chỉ có tác dụng với tài khoản đang chạy nên đã bị khóa; hãy mở SysSweep bình thường (không nâng quyền) để làm.",
            "SysSweep is running as {}, not {}. This only affects the account it runs as, so it is locked. Open SysSweep normally (not as administrator) to do it.",
            m.running_as, m.called_by
        )),
    }
}

fn current_user_sid() -> Option<String> {
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        // TOKEN_USER chứa con trỏ nên vùng nhớ phải canh theo 8 byte
        let mut buf = [0u64; 32];
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenUser,
            buf.as_mut_ptr().cast(),
            std::mem::size_of_val(&buf) as u32,
            &mut len,
        );
        CloseHandle(token);
        if ok == 0 {
            return None;
        }
        let user = &*buf.as_ptr().cast::<TOKEN_USER>();
        sid_text(user.User.Sid)
    }
}

/// # Safety
/// `sid` phải trỏ tới một SID còn sống.
unsafe fn sid_text(sid: PSID) -> Option<String> {
    let mut text: *mut u16 = std::ptr::null_mut();
    if ConvertSidToStringSidW(sid, &mut text) == 0 {
        return None;
    }
    let units = (0..).take_while(|&i| *text.add(i) != 0).count();
    let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, units));
    LocalFree(text.cast());
    Some(sid)
}

/// SID của tài khoản sở hữu khóa registry; khóa phải mở với quyền đọc.
pub fn reg_key_owner(hkey: HKEY) -> Option<String> {
    unsafe {
        let mut buf = [0u64; 64];
        let mut len = std::mem::size_of_val(&buf) as u32;
        if RegGetKeySecurity(hkey, OWNER_SECURITY_INFORMATION, buf.as_mut_ptr().cast(), &mut len) != ERROR_SUCCESS {
            return None;
        }
        let (mut owner, mut defaulted) = (std::ptr::null_mut(), 0);
        let ok = GetSecurityDescriptorOwner(buf.as_mut_ptr().cast(), &mut owner, &mut defaulted) != 0;
        if ok && !owner.is_null() { sid_text(owner) } else { None }
    }
}

/// Bản Portable: nâng quyền cho chính tệp Portable để nó giải nén vào Program Files. Bản đã giải
/// nén trong LOCALAPPDATA thì phần mềm quyền thường thay được, không được chạy bằng quyền cao.
fn portable_launcher() -> Option<PathBuf> {
    let unpacked = std::env::current_exe().ok()?;
    let folder = unpacked.parent()?.file_name()?.to_string_lossy().to_string();
    if !folder.starts_with("portable-") {
        return None;
    }
    env_path("SYSSWEEP_PORTABLE").filter(|p| p.is_file())
}

pub fn relaunch_as_admin() -> Result<bool, String> {
    let exe = match portable_launcher() {
        Some(launcher) => launcher,
        None => std::env::current_exe()
            .map_err(|e| tr!("Không xác định được đường dẫn ứng dụng: {e}", "Could not find the path of the application: {e}"))?,
    };
    let exe_str = exe
        .to_str()
        .ok_or_else(|| tr!("Đường dẫn ứng dụng không hợp lệ", "The application path is not valid"))?;

    let verb = to_wide_null("runas");
    let file = to_wide_null(exe_str);
    let params = match (current_user_sid(), env_path("LOCALAPPDATA")) {
        (Some(sid), Some(dir)) => format!(
            "{CALLER_FLAG} {sid} \"{}\"",
            dir.to_string_lossy().trim_end_matches('\\')
        ),
        _ => String::new(),
    };
    let params = to_wide_null(&params);

    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            params.as_ptr(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };

    let code = result as isize;
    if code > 32 {
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(350));
            std::process::exit(0);
        });
        Ok(true)
    } else if code == 5 {
        // User declined UAC prompt (SE_ERR_ACCESSDENIED)
        Ok(false)
    } else {
        Err(tr!(
            "Không thể khởi chạy với quyền Administrator (mã {code})",
            "Could not start with Administrator rights (code {code})"
        ))
    }
}

pub fn open_in_explorer(path: String) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err(tr!("Đường dẫn trống", "The path is empty"));
    }
    let p = Path::new(trimmed);
    if !p.exists() {
        return Err(tr!("Đường dẫn không tồn tại: {trimmed}", "This path does not exist: {trimmed}"));
    }

    let mut cmd = Command::new(windows_dir().join("explorer.exe"));
    if p.is_file() {
        cmd.arg(format!("/select,{trimmed}"));
    } else {
        cmd.arg(trimmed);
    }
    cmd.spawn()
        .map_err(|e| tr!("Không mở được File Explorer: {e}", "Could not open File Explorer: {e}"))?;
    Ok(())
}

const PROJECT_URL: &str = "https://github.com/baoanhtsp/syssweep";

/// Mở trang của SysSweep trong trình duyệt. Chỉ nhận tên trang, không nhận địa chỉ từ giao diện.
pub fn open_project_page(page: &str) -> Result<(), String> {
    let url = match page {
        "home" => PROJECT_URL.to_string(),
        "releases" => format!("{PROJECT_URL}/releases/latest"),
        "issues" => format!("{PROJECT_URL}/issues"),
        // Windows File Recovery của Microsoft trong Microsoft Store
        "winfr" => "ms-windows-store://pdp/?ProductId=9N26S50LN705".to_string(),
        other => return Err(tr!("Không có trang '{other}'", "Unknown page '{other}'")),
    };
    // Qua Explorer thì trình duyệt mở bằng quyền thường, kể cả khi SysSweep đang có quyền Admin.
    Command::new(windows_dir().join("explorer.exe"))
        .arg(url)
        .spawn()
        .map(drop)
        .map_err(|e| tr!("Không mở được trình duyệt: {e}", "Could not open the browser: {e}"))
}

/// PowerShell coi cả dấu nháy cong (U+2018..U+201B) là dấu đóng chuỗi như `'`,
/// nên phải nhân đôi mọi loại; bỏ sót là chuỗi bị đóng sớm và phần sau chạy như lệnh.
fn is_ps_single_quote(c: char) -> bool {
    matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}')
}

pub fn ps_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for c in s.chars().filter(|c| *c != '\0') {
        out.push(c);
        if is_ps_single_quote(c) {
            out.push(c);
        }
    }
    out.push('\'');
    out
}

/// `true` khi đường dẫn nằm trong nơi chứa chương trình đã cài hoặc dữ liệu công cụ
/// (AppData, ProgramData, Program Files, thư mục bắt đầu bằng dấu chấm, `resources\app`...).
/// Tệp ở đó là một phần của ứng dụng: không được gợi ý hay tích sẵn để xóa.
pub fn is_program_location(path: &Path) -> bool {
    const PROGRAM_DIRS: &[&str] = &[
        "appdata",
        "programdata",
        "program files",
        "program files (x86)",
        "windows",
        "windowsapps",
        "node_modules",
        "site-packages",
        "scoop",
        "chocolatey",
        "steamapps",
        "$recycle.bin",
    ];
    let Some(parent) = path.parent() else {
        return true;
    };
    let parts: Vec<String> = parent
        .components()
        .filter_map(|c| match c {
            Component::Normal(n) => Some(n.to_string_lossy().to_lowercase()),
            _ => None,
        })
        .collect();
    parts
        .iter()
        .any(|p| p.starts_with('.') || PROGRAM_DIRS.contains(&p.as_str()))
        || parts
            .windows(2)
            .any(|w| w[0] == "resources" && w[1].starts_with("app"))
}

pub fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;

        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn encode_utf16le_base64(script: &str) -> String {
    let mut bytes = Vec::with_capacity(script.len() * 2);
    for unit in script.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    encode_base64(&bytes)
}

pub fn normalize_path_for_protection(path: &Path) -> Option<String> {
    let raw = path.to_string_lossy().trim().to_string();
    if raw.is_empty() {
        return None;
    }

    // Reject parent traversal explicitly
    for comp in path.components() {
        if matches!(comp, Component::ParentDir) {
            return None;
        }
    }

    let mut s = raw.replace('/', "\\");
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        s = stripped.to_string();
    }
    while s.contains(r"\\") && !s.starts_with(r"\\") {
        s = s.replace(r"\\", r"\");
    }
    // Strip trailing backslashes except drive root like "C:\"
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    if s.len() == 2 && s.as_bytes()[1] == b':' {
        s.push('\\');
    }
    Some(s.to_lowercase())
}

fn path_matches_subtree(norm: &str, prefix: &str) -> bool {
    match norm.strip_prefix(prefix) {
        Some(rest) => rest.is_empty() || prefix.ends_with('\\') || rest.starts_with('\\'),
        None => false,
    }
}

pub fn is_protected_system_path(path: &Path) -> bool {
    static ENV_ROOTS: OnceLock<ProtectionRoots> = OnceLock::new();
    ENV_ROOTS
        .get_or_init(|| {
            let cloud = ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"]
                .iter()
                .filter_map(|v| env_path(v))
                .collect::<Vec<_>>();
            ProtectionRoots::new(
                env_path("USERPROFILE").as_deref(),
                env_path("SystemDrive").as_deref(),
                &cloud,
            )
        })
        .protects(path)
}

pub fn is_protected_system_path_with_profile(
    path: &Path,
    user_profile: Option<&Path>,
    system_drive: Option<&Path>,
) -> bool {
    ProtectionRoots::new(user_profile, system_drive, &[]).protects(path)
}

/// Chỗ trong ổ hệ thống cấm xóa bất cứ thứ gì bên trong (tính từ sau `c:\`).
const SYSTEM_SUBTREES: &[&str] = &[
    "windows",
    "program files",
    "program files (x86)",
    "programdata\\microsoft",
    // Dữ liệu cơ sở dữ liệu của máy chủ cài trên máy
    "programdata\\mysql",
    "programdata\\mariadb",
    "programdata\\mongodb",
    "programdata\\docker",
    "programdata\\dockerdesktop",
    "recovery",
    "boot",
    "efi",
    "users\\default",
    "users\\default user",
    "users\\all users",
];

/// Ngoại lệ dọn được bên trong các chỗ trên (chỉ mục con, không phải chính thư mục).
const SYSTEM_CLEANABLE: &[&str] = &[
    "windows\\temp\\",
    "windows\\softwaredistribution\\download\\",
    "windows\\logs\\cbs\\",
    "windows\\logs\\dism\\",
    "windows\\logs\\mosetup\\",
    "windows\\logs\\windowsupdate\\",
    "windows\\minidump\\",
    "windows\\livekernelreports\\",
    // Bản tải cũ do `optimizer::repair` để riêng ra, và hàng đợi in
    "windows\\softwaredistribution\\download.syssweep\\",
    "windows\\system32\\spool\\printers\\",
    "programdata\\microsoft\\windows\\wer\\reportarchive\\",
    "programdata\\microsoft\\windows\\wer\\reportqueue\\",
    "programdata\\microsoft\\windows\\wer\\temp\\",
];

/// Có ở gốc mọi ổ đĩa.
const DRIVE_SUBTREES: &[&str] = &[
    "$recycle.bin",
    "system volume information",
    "windowsapps",
    "pagefile.sys",
    "swapfile.sys",
    "hiberfil.sys",
    "bootmgr",
    // Bộ máy chủ web tại chỗ: `data` bên trong là cơ sở dữ liệu của các dự án
    "laragon",
    "xampp",
    "wamp",
    "wamp64",
    "inetpub",
    "msys64",
    "cygwin64",
];

/// `C:\Python310`: Python cài cho mọi người dùng.
fn is_python_install(in_drive: &str) -> bool {
    in_drive
        .split('\\')
        .next()
        .and_then(|top| top.strip_prefix("python"))
        .is_some_and(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
}

/// Thư mục trong hồ sơ người dùng: cấm xóa chính nó, bên trong thì được.
const PROFILE_EXACT: &[&str] = &[
    "",
    "desktop",
    "documents",
    "pictures",
    "videos",
    "music",
    "downloads",
    "appdata",
    "appdata\\local",
    "appdata\\roaming",
    "appdata\\locallow",
];

/// Khóa, mật khẩu, phiên đăng nhập trong hồ sơ người dùng: cấm xóa cả bên trong.
const PROFILE_SUBTREES: &[&str] = &[
    "onedrive",
    ".ssh",
    ".gnupg",
    ".aws",
    ".azure",
    ".kube",
    ".docker",
    ".config",
    ".password-store",
    "appdata\\roaming\\gnupg",
    "appdata\\roaming\\microsoft\\protect",
    "appdata\\roaming\\microsoft\\credentials",
    "appdata\\roaming\\microsoft\\crypto",
    "appdata\\roaming\\microsoft\\vault",
    "appdata\\roaming\\microsoft\\systemcertificates",
    "appdata\\local\\microsoft\\credentials",
    "appdata\\local\\microsoft\\vault",
    "appdata\\roaming\\mozilla\\firefox",
    "appdata\\roaming\\thunderbird",
];

/// Tin nhắn và phiên đăng nhập của phần mềm nhắn tin, thư của Outlook: chỉ thư mục đệm bên trong xóa được.
const CHAT_DATA: &[&str] = &[
    "appdata\\roaming\\zalodata",
    "appdata\\roaming\\telegram desktop",
    "appdata\\roaming\\viberpc",
    "appdata\\roaming\\signal",
    "appdata\\roaming\\skype",
    "appdata\\local\\packages\\5319275a.whatsappdesktop_cv1g1gvanyjgm",
    "appdata\\local\\microsoft\\outlook",
];

/// Hồ sơ trình duyệt nhân Chromium nằm trong `User Data`: chỉ các thư mục đệm này xóa được,
/// phần còn lại là mật khẩu, cookie, dấu trang.
const BROWSER_CACHE_DIRS: &[&str] = &[
    "cache",
    "code cache",
    "gpucache",
    "shadercache",
    "grshadercache",
    "graphitedawncache",
    "dawncache",
    "dawngraphitecache",
    "dawnwebgpucache",
    "cachestorage",
    "scriptcache",
    "gpupersistentcache",
    "media_cache",
];

struct ProtectionRoots {
    sys_drive: String,
    profile: Option<String>,
    cloud: Vec<String>,
}

impl ProtectionRoots {
    fn new(profile: Option<&Path>, system_drive: Option<&Path>, cloud: &[PathBuf]) -> Self {
        Self {
            sys_drive: system_drive
                .and_then(|d| d.to_str())
                .map(|s| s.trim().trim_end_matches(['\\', '/']).to_lowercase())
                .filter(|s| s.len() == 2 && s.ends_with(':'))
                .unwrap_or_else(|| "c:".to_string()),
            profile: profile.and_then(normalize_path_for_protection),
            cloud: cloud
                .iter()
                .filter_map(|p| normalize_path_for_protection(p))
                .filter(|p| p.len() > 3)
                .collect(),
        }
    }

    fn protects(&self, path: &Path) -> bool {
        // Rỗng hoặc chứa `..` thì luôn từ chối
        let Some(norm) = normalize_path_for_protection(path) else {
            return true;
        };
        let bytes = norm.as_bytes();
        if bytes.len() <= 3
            || !bytes[0].is_ascii_alphabetic()
            || bytes[1] != b':'
            || bytes[2] != b'\\'
        {
            return true;
        }
        let in_drive = &norm[3..];

        let file_name = norm.rsplit('\\').next().unwrap_or_default();
        if file_name == ".env" || file_name.starts_with(".env.") {
            return true;
        }
        // Ổ ảo chứa cả một hệ điều hành hay dữ liệu Docker, WSL
        if file_name.ends_with(".vhdx") || file_name.ends_with(".vhd") {
            return true;
        }
        if DRIVE_SUBTREES.iter().any(|d| path_matches_subtree(in_drive, d))
            || is_python_install(in_drive)
            || self.cloud.iter().any(|c| path_matches_subtree(&norm, c))
        {
            return true;
        }

        if norm.starts_with(&self.sys_drive) {
            if SYSTEM_CLEANABLE.iter().any(|p| in_drive.starts_with(p)) {
                return false;
            }
            if in_drive == "programdata"
                || in_drive == "users"
                || SYSTEM_SUBTREES.iter().any(|d| path_matches_subtree(in_drive, d))
            {
                return true;
            }
            // Mọi tài khoản trên máy, không chỉ tài khoản đang chạy SysSweep
            if let Some(rest) = in_drive.strip_prefix("users\\") {
                let inside = rest.split_once('\\').map_or("", |(_, inside)| inside);
                if protects_in_profile(inside) {
                    return true;
                }
            }
        }

        self.profile
            .as_deref()
            .and_then(|p| norm.strip_prefix(p))
            .filter(|rest| rest.is_empty() || rest.starts_with('\\'))
            .is_some_and(|rest| protects_in_profile(rest.trim_start_matches('\\')))
    }
}

/// `inside` là phần đường dẫn sau `C:\Users\<tên>\`.
fn protects_in_profile(inside: &str) -> bool {
    if PROFILE_EXACT.contains(&inside)
        || work::is_tool_data(inside)
        || PROFILE_SUBTREES.iter().any(|d| path_matches_subtree(inside, d))
        // Thư mục OneDrive của công ty: "OneDrive - Tên công ty"
        || inside.starts_with("onedrive - ")
        // Registry của tài khoản: hỏng là không đăng nhập được
        || inside.starts_with("ntuser.")
        || inside.starts_with("appdata\\local\\microsoft\\windows\\usrclass.dat")
    {
        return true;
    }
    if CHAT_DATA.iter().any(|d| path_matches_subtree(inside, d)) {
        return !inside.split('\\').any(|part| BROWSER_CACHE_DIRS.contains(&part));
    }
    if let Some((_, in_browser)) = inside
        .strip_prefix("appdata\\local\\")
        .and_then(|local| local.split_once("\\user data"))
        .filter(|(_, rest)| rest.is_empty() || rest.starts_with('\\'))
    {
        return !in_browser.split('\\').any(|part| BROWSER_CACHE_DIRS.contains(&part));
    }
    false
}

// ==================== Kho tệp JSON ====================

/// Ghi ra tệp tạm rồi đổi tên, nên mất điện giữa chừng vẫn còn nguyên bản cũ.
/// Bản `.bak` ghi sau cùng, luôn giống bản chính.
pub fn save_store<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<(), String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let json = serde_json::to_string_pretty(value)
        .map_err(|e| tr!("Không tạo được nội dung {name}: {e}", "Could not create the contents of {name}: {e}"))?;
    for target in [path.to_path_buf(), path.with_extension("json.bak")] {
        let tmp = target.with_extension("tmp");
        let written = fs::File::create(&tmp).and_then(|mut f| {
            f.write_all(json.as_bytes())?;
            f.sync_all()
        });
        written
            .and_then(|_| fs::rename(&tmp, &target))
            .map_err(|e| tr!("Không ghi được {name}: {e}", "Could not write {name}: {e}"))?;
    }
    Ok(())
}

/// `Ok(None)` khi chưa từng có tệp. Bản chính hỏng thì dùng bản `.bak`; hỏng cả hai thì báo lỗi
/// chứ không coi như danh sách trống.
pub fn load_store<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    let read = |p: &Path| -> Result<Option<T>, String> {
        match fs::read_to_string(p) {
            Ok(text) => serde_json::from_str(&text).map(Some).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    };
    let main = read(path);
    if let Ok(Some(value)) = main {
        return Ok(Some(value));
    }
    match (main, read(&path.with_extension("json.bak"))) {
        (_, Ok(Some(value))) => Ok(Some(value)),
        (Ok(_), Ok(None)) => Ok(None),
        (Err(e), _) | (_, Err(e)) => Err(tr!(
            "Không đọc được {}: {e}",
            "Could not read {}: {e}",
            path.file_name().unwrap_or_default().to_string_lossy()
        )),
    }
}

// ==================== User Exclusions Store ====================

fn exclusions_store_path() -> Result<PathBuf, String> {
    Ok(app_data_dir()?.join("exclusions.json"))
}

fn build_builtin_exclusion_rules() -> Vec<ExclusionRule> {
    let sys_drive = env_path("SystemDrive")
        .and_then(|d| d.to_str().map(|s| s.trim().trim_end_matches(['\\', '/']).to_string()))
        .filter(|s| s.len() == 2 && s.ends_with(':'))
        .unwrap_or_else(|| "C:".to_string());
    let profile = env_path("USERPROFILE")
        .map(|p| p.to_string_lossy().trim_end_matches('\\').to_string())
        .unwrap_or_else(|| r"C:\Users\Default".to_string());

    let defs = [
        (
            "builtin-windows",
            format!("{sys_drive}\\Windows"),
            trs!(
                "Toàn bộ hệ điều hành Windows (chỉ cho phép dọn bên trong Temp & SoftwareDistribution\\Download)",
                "The whole Windows folder (only Temp and SoftwareDistribution\\Download inside it can be cleaned)"
            ),
        ),
        (
            "builtin-program-files",
            format!("{sys_drive}\\Program Files"),
            trs!(
                "Thư mục cài đặt ứng dụng 64-bit — gỡ qua mục Ứng dụng",
                "64-bit application folder. Uninstall apps from the Applications page"
            ),
        ),
        (
            "builtin-program-files-x86",
            format!("{sys_drive}\\Program Files (x86)"),
            trs!(
                "Thư mục cài đặt ứng dụng 32-bit — gỡ qua mục Ứng dụng",
                "32-bit application folder. Uninstall apps from the Applications page"
            ),
        ),
        (
            "builtin-recovery-boot",
            format!("{sys_drive}\\Recovery, {sys_drive}\\Boot, {sys_drive}\\System Volume Information"),
            trs!("Phân vùng khởi động, khôi phục & dữ liệu hệ thống lõi", "Boot and recovery partitions and core system data"),
        ),
        (
            "builtin-dev-servers",
            format!("{sys_drive}\\laragon, xampp, wamp64, inetpub, Python3xx, ProgramData\\MySQL"),
            trs!(
                "Máy chủ web và cơ sở dữ liệu cài trên máy, Python cài chung",
                "Local web servers and databases, and shared Python installs"
            ),
        ),
        (
            "builtin-onedrive",
            tr!("{profile}\\OneDrive, OneDrive - <công ty>", "{profile}\\OneDrive, OneDrive - <company>"),
            trs!(
                "Dữ liệu đồng bộ đám mây OneDrive, kể cả khi đặt ở ổ khác",
                "OneDrive synced files, even when stored on another drive"
            ),
        ),
        (
            "builtin-ssh-gnupg",
            format!("{profile}\\.ssh, .gnupg, .aws, .azure, .kube, .docker, .config"),
            trs!("Khóa riêng tư và tài khoản dịch vụ đám mây", "Private keys and cloud service accounts"),
        ),
        (
            "builtin-browser-profiles",
            format!("{profile}\\AppData\\...\\User Data, Mozilla\\Firefox"),
            trs!(
                "Mật khẩu, cookie, dấu trang của trình duyệt (chỉ cho phép dọn thư mục cache)",
                "Browser passwords, cookies and bookmarks (only cache folders can be cleaned)"
            ),
        ),
        (
            "builtin-chat-data",
            format!("{profile}\\AppData\\...\\ZaloData, Telegram Desktop, Viber, Signal, Skype, WhatsApp, Outlook"),
            trs!(
                "Tin nhắn, thư và phiên đăng nhập (chỉ cho phép dọn thư mục cache)",
                "Messages, mail and sign-in sessions (only cache folders can be cleaned)"
            ),
        ),
        (
            "builtin-virtual-disks",
            "**\\*.vhdx, *.vhd".to_string(),
            trs!(
                "Ổ ảo chứa cả hệ Linux (WSL) hoặc dữ liệu Docker",
                "Virtual disks holding a whole Linux system (WSL) or Docker data"
            ),
        ),
        (
            "builtin-windows-secrets",
            format!("{profile}\\AppData\\...\\Microsoft\\Protect, Credentials, Vault; {sys_drive}\\ProgramData\\Microsoft"),
            trs!(
                "Khóa giải mã và mật khẩu Windows đã lưu, dữ liệu hệ thống",
                "Windows decryption keys, saved passwords and system data"
            ),
        ),
        (
            "builtin-other-users",
            tr!("{sys_drive}\\Users\\<tài khoản khác>", "{sys_drive}\\Users\\<other accounts>"),
            trs!("Hồ sơ của các tài khoản khác trên máy", "Profiles of the other accounts on this PC"),
        ),
        (
            "builtin-ai-agents",
            tr!(
                "{profile}\\.claude, .codex, .gemini và mọi thư mục bắt đầu bằng dấu chấm",
                "{profile}\\.claude, .codex, .gemini and every folder starting with a dot"
            ),
            trs!(
                "Cấu hình, bộ nhớ, phiên làm việc của trợ lý AI và bộ công cụ lập trình",
                "Settings, memory and sessions of AI assistants and developer tools"
            ),
        ),
        (
            "builtin-ai-appdata",
            format!("{profile}\\AppData\\...\\Claude, Codex, Antigravity, Cursor, npm, Docker, Temp\\claude"),
            trs!(
                "Dữ liệu ứng dụng AI, phiên làm việc AI trong Temp, công cụ lập trình đã cài",
                "AI app data, AI sessions in Temp, and installed developer tools"
            ),
        ),
        (
            "builtin-project-markers",
            tr!(
                "Mọi thư mục có .git, AGENTS.md, CLAUDE.md, GEMINI.md, package.json...",
                "Any folder with .git, AGENTS.md, CLAUDE.md, GEMINI.md, package.json..."
            ),
            trs!(
                "Dự án nằm ở bất cứ đâu, kể cả trong Temp, đều được nhận ra và giữ nguyên",
                "Projects are recognized and kept wherever they are, even in Temp"
            ),
        ),
        (
            "builtin-uv-roaming",
            format!("{profile}\\AppData\\Roaming\\uv"),
            trs!(
                "Môi trường Python & công cụ uv (chỉ dọn cache ở Local\\uv\\cache)",
                "Python environments and uv tools (only the cache in Local\\uv\\cache can be cleaned)"
            ),
        ),
        (
            "builtin-env-files",
            "**\\.env & **\\.env.*".to_string(),
            trs!(
                "Mọi tệp biến môi trường và khóa bí mật .env trên máy",
                "All .env files with environment variables and secrets on this PC"
            ),
        ),
    ];

    defs.into_iter()
        .map(|(id, path, reason)| ExclusionRule {
            id: id.to_string(),
            path,
            reason: reason.to_string(),
            builtin: true,
            added_at: tr!("Mặc định hệ thống", "Built in"),
            kind: match id {
                "builtin-ai-agents" | "builtin-ai-appdata" | "builtin-uv-roaming" => RuleKind::Ai,
                "builtin-project-markers" => RuleKind::Project,
                _ => RuleKind::System,
            },
        })
        .chain(work_rules())
        .collect()
}

fn work_rules() -> Vec<ExclusionRule> {
    let roots = match work::work_roots() {
        Ok(roots) => roots,
        Err(_) => return Vec::new(),
    };
    let rule = |tag: &str, i: usize, path: &Path, reason: &str| ExclusionRule {
        id: format!("builtin-{tag}-{i}"),
        path: path.to_string_lossy().to_string(),
        reason: reason.to_string(),
        builtin: true,
        added_at: tr!("Tự nhận ra", "Found automatically"),
        kind: RuleKind::Project,
    };
    let group = |tag: &'static str, reason: &'static str, paths: &[PathBuf]| {
        paths.iter().enumerate().map(|(i, p)| rule(tag, i, p, reason)).collect::<Vec<_>>()
    };
    [
        group("workspace", trs!(
            "Thư mục chứa nhiều dự án của bạn, khóa toàn bộ bên trong",
            "Folder holding several of your projects. Everything inside is locked"
        ), &roots.workspaces),
        group("hub", trs!("Dữ liệu của Agent Hub", "Agent Hub data"), &roots.hubs),
        group("project", trs!("Dự án đăng ký trong Agent Hub", "Project registered in Agent Hub"), &roots.projects),
    ]
    .concat()
}

fn load_or_init_user_exclusions_locked() -> Result<Vec<ExclusionRule>, String> {
    let store_path = exclusions_store_path()?;
    if let Some(rules) = load_store(&store_path)? {
        return Ok(rules);
    }

    let initial = Vec::new();
    save_store(&store_path, &initial)?;
    Ok(initial)
}

/// Đường dẫn của luật tự thêm, trừ khi có luật khác cũng khóa đúng chỗ đó.
fn seeded_prefix(rules: &[ExclusionRule]) -> Option<String> {
    let norm = |r: &ExclusionRule| normalize_path_for_protection(Path::new(&r.path));
    let seeded = rules.iter().find(|r| r.id == SEEDED_RULE).and_then(norm)?;
    let also_by_user = rules.iter().any(|r| r.id != SEEDED_RULE && norm(r).as_ref() == Some(&seeded));
    (!also_by_user).then_some(seeded)
}

fn update_exclusions_cache(rules: &Result<Vec<ExclusionRule>, String>) {
    if let Ok(mut guard) = SEEDED_PREFIX.write() {
        *guard = rules.as_ref().ok().and_then(|rules| seeded_prefix(rules));
    }
    let prefixes = rules.as_ref().map_err(Clone::clone).map(|rules| {
        rules
            .iter()
            .map(|r| PathBuf::from(&r.path))
            // Vùng khai qua junction thì bảo vệ cả chỗ thật
            .flat_map(|p| [safe_delete::real_path(&p), Some(p)])
            .flatten()
            .chain(caller_exclusions())
            .filter_map(|p| normalize_path_for_protection(&p))
            .collect::<HashSet<_>>()
            .into_iter()
            .collect::<Vec<_>>()
    });
    if let Ok(mut guard) = EXCLUSIONS_CACHE.write() {
        *guard = Some(prefixes);
    }
}

/// Gọi trước mọi việc xóa hay quét: báo lỗi rõ khi không đọc được Vùng Bảo Vệ.
pub fn ensure_exclusions_ready() -> Result<(), String> {
    work::refresh_work_roots()?;
    if let Ok(guard) = EXCLUSIONS_CACHE.read() {
        if matches!(guard.as_ref(), Some(Ok(_))) {
            return Ok(());
        }
    }
    let _lock = lock_exclusions()?;
    let rules = load_or_init_user_exclusions_locked();
    update_exclusions_cache(&rules);
    rules.map(|_| ()).map_err(|e| {
        tr!(
            "Đã khóa việc xóa vì danh sách Vùng Bảo Vệ bị hỏng. Mở trang Vùng bảo vệ để tạo lại. ({e})",
            "Deletion is locked because the Protected Folders list is damaged. Open the Protected Folders page to recreate it. ({e})"
        )
    })
}

fn lock_exclusions() -> Result<std::sync::MutexGuard<'static, ()>, String> {
    EXCLUSIONS_LOCK
        .lock()
        .map_err(|_| tr!("Lỗi đồng bộ danh sách Vùng Bảo Vệ", "Could not access the Protected Folders list"))
}

fn exclusions_report(user_rules: Vec<ExclusionRule>) -> ExclusionsReport {
    ExclusionsReport {
        builtin_rules: build_builtin_exclusion_rules(),
        user_rules,
    }
}

fn store_exclusions_locked(rules: Vec<ExclusionRule>) -> Result<ExclusionsReport, String> {
    save_store(&exclusions_store_path()?, &rules)?;
    update_exclusions_cache(&Ok(rules.clone()));
    Ok(exclusions_report(rules))
}

/// Tạo lại danh sách khi cả hai bản đều hỏng; tệp hỏng được đổi tên giữ lại để còn tra.
pub fn reset_broken_exclusions() -> Result<ExclusionsReport, String> {
    let _guard = lock_exclusions()?;
    if let Ok(rules) = load_or_init_user_exclusions_locked() {
        return Ok(exclusions_report(rules));
    }
    let path = exclusions_store_path()?;
    let stamp = Local::now().format("%Y%m%d-%H%M%S");
    for (file, tag) in [(path.clone(), ""), (path.with_extension("json.bak"), "-bak")] {
        if file.exists() {
            fs::rename(&file, path.with_file_name(format!("exclusions-hong-{stamp}{tag}.json")))
                .map_err(|e| tr!("Không cất được tệp hỏng: {e}", "Could not set the damaged file aside: {e}"))?;
        }
    }
    let rules = load_or_init_user_exclusions_locked();
    update_exclusions_cache(&rules);
    rules.map(exclusions_report)
}

pub fn is_path_in_exclusion_list(path: &Path, rules: &[ExclusionRule]) -> bool {
    let Some(norm) = normalize_path_for_protection(path) else {
        return true;
    };
    rules.iter().any(|r| {
        normalize_path_for_protection(Path::new(&r.path))
            .map(|prefix| path_matches_subtree(&norm, &prefix))
            .unwrap_or(false)
    })
}

/// Luật mà bản 1.6 trở về trước tự thêm lần chạy đầu. Bản mới không thêm nữa, chỉ còn nhận ra luật cũ.
const SEEDED_RULE: &str = "excl-seed-baoanh";

static SEEDED_PREFIX: RwLock<Option<String>> = RwLock::new(None);

/// Luật tự thêm không khóa tệp tạm của Claude nằm bên trong; vùng người dùng tự thêm thì luôn khóa.
fn seeded_allows(prefix: &str, norm: &str) -> bool {
    SEEDED_PREFIX.read().is_ok_and(|s| s.as_deref() == Some(prefix)) && work::is_claude_temp(norm)
}

pub fn is_excluded_path(path: &Path) -> bool {
    let Some(norm) = normalize_path_for_protection(path) else {
        return true;
    };
    if work::is_in_work_roots(&norm) {
        return true;
    }
    let check = || {
        let guard = EXCLUSIONS_CACHE.read().ok()?;
        match guard.as_ref()? {
            Ok(prefixes) => Some(
                prefixes.iter().any(|p| path_matches_subtree(&norm, p) && !seeded_allows(p, &norm)),
            ),
            Err(_) => Some(true),
        }
    };
    // Không đọc được danh sách thì coi như được bảo vệ, thà không xóa còn hơn xóa nhầm.
    check().unwrap_or_else(|| ensure_exclusions_ready().is_err() || check().unwrap_or(true))
}

pub fn is_excluded_or_protected(path: &Path) -> bool {
    is_protected_system_path(path)
        || is_excluded_path(path)
        || normalize_path_for_protection(path).is_none_or(|norm| work::is_claude_temp(&norm))
}

pub fn is_excluded_or_protected_with_rules(
    path: &Path,
    user_profile: Option<&Path>,
    system_drive: Option<&Path>,
    user_rules: &[ExclusionRule],
) -> bool {
    is_protected_system_path_with_profile(path, user_profile, system_drive)
        || is_path_in_exclusion_list(path, user_rules)
}

pub fn get_exclusions() -> Result<ExclusionsReport, String> {
    let _guard = lock_exclusions()?;
    let rules = load_or_init_user_exclusions_locked();
    update_exclusions_cache(&rules);
    rules.map(exclusions_report)
}

pub fn add_exclusion(path: String, reason: String) -> Result<ExclusionsReport, String> {
    let trimmed = path.trim().trim_end_matches(['\\', '/']).to_string();
    let display_path = if trimmed.len() == 2 && trimmed.ends_with(':') {
        format!("{trimmed}\\")
    } else {
        trimmed
    };
    let Some(norm_new) = normalize_path_for_protection(Path::new(&display_path)) else {
        return Err(tr!(
            "Đường dẫn Vùng Bảo Vệ không hợp lệ (trống hoặc chứa '..')",
            "This path cannot be protected (it is empty or contains '..')"
        ));
    };
    let bytes = norm_new.as_bytes();
    if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || bytes[2] != b'\\' {
        return Err(tr!(
            "Đường dẫn Vùng Bảo Vệ phải là đường dẫn tuyệt đối (VD: D:\\DuAn)",
            "Enter a full path (e.g. D:\\Projects)"
        ));
    }
    // Gõ sai một chữ mà vẫn nhận thì người dùng tưởng thư mục thật đã được khóa
    fs::symlink_metadata(&display_path).map_err(|_| {
        tr!(
            "Không thấy thư mục {display_path}. Kiểm lại đường dẫn, hoặc cắm ổ đĩa rồi thêm.",
            "Folder {display_path} was not found. Check the path, or connect the drive and try again."
        )
    })?;

    let clean_reason = if reason.trim().is_empty() {
        tr!("Thư mục được người dùng bảo vệ", "Protected by you")
    } else {
        reason.trim().to_string()
    };

    let _guard = lock_exclusions()?;
    let mut user_rules = load_or_init_user_exclusions_locked()?;

    let duplicate = user_rules.iter().any(|r| {
        normalize_path_for_protection(Path::new(&r.path))
            .map(|existing| existing == norm_new)
            .unwrap_or(false)
    });
    if duplicate {
        return Err(tr!(
            "Đường dẫn này đã có trong Vùng Bảo Vệ: {display_path}",
            "This path is already in Protected Folders: {display_path}"
        ));
    }

    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    user_rules.push(ExclusionRule {
        id: format!("excl-{nanos}"),
        path: display_path,
        reason: clean_reason,
        builtin: false,
        added_at: now_iso(),
        kind: Default::default(),
    });
    store_exclusions_locked(user_rules)
}

pub fn remove_exclusion(id: String) -> Result<ExclusionsReport, String> {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return Err(tr!("Mã quy tắc Vùng Bảo Vệ không được trống", "The protection rule ID cannot be empty"));
    }
    if trimmed.starts_with("builtin-") {
        return Err(tr!("Không thể gỡ quy tắc bảo vệ hệ thống mặc định", "Built-in protection rules cannot be removed"));
    }

    let _guard = lock_exclusions()?;
    let mut user_rules = load_or_init_user_exclusions_locked()?;
    let before = user_rules.len();
    user_rules.retain(|r| r.id != trimmed);
    if user_rules.len() == before {
        return Err(tr!("Không tìm thấy quy tắc Vùng Bảo Vệ: {trimmed}", "Protection rule not found: {trimmed}"));
    }

    store_exclusions_locked(user_rules)
}

// ==================== Clean History Store ====================

/// Tên mục Thùng rác trong `summary` của lịch sử dọn, theo từng ngôn ngữ đã có thể ghi.
/// Bản tiếng Việt viết bằng mã vì `test/language.test.ts` chỉ nhận chữ Việt nằm trong `tr!`.
const RECYCLE_BIN_NAMES: [&str; 2] = ["Th\u{f9}ng r\u{e1}c Windows", "Windows Recycle Bin"];

pub fn recycle_bin_name() -> &'static str {
    trs!("Thùng rác Windows", "Windows Recycle Bin")
}

fn clean_history_store_path() -> Result<PathBuf, String> {
    Ok(app_data_dir()?.join("clean-history.json"))
}

fn load_clean_history_locked() -> CleanHistoryReport {
    let mut report = clean_history_store_path()
        .and_then(|p| load_store::<CleanHistoryReport>(&p))
        .ok()
        .flatten()
        .unwrap_or(CleanHistoryReport {
            total_freed_bytes_all_time: 0,
            total_files_deleted_all_time: 0,
            entries: Vec::new(),
        });
    split_old_trash_entries(&mut report);
    report
}

/// Bản 1.1.1 trở về trước ghi cả phần mới chuyển vào Thùng rác là "đã giải phóng".
/// Lượt có làm rỗng Thùng rác thì không tách được nên giữ nguyên.
fn split_old_trash_entries(report: &mut CleanHistoryReport) {
    for e in &mut report.entries {
        if !e.permanent
            && e.trashed_bytes == 0
            && e.freed_bytes > 0
            && !RECYCLE_BIN_NAMES.iter().any(|name| e.summary.contains(name))
        {
            e.trashed_bytes = std::mem::take(&mut e.freed_bytes);
            report.total_freed_bytes_all_time = report
                .total_freed_bytes_all_time
                .saturating_sub(e.trashed_bytes);
        }
    }
}

pub fn record_clean_history(
    source: &str,
    summary: &str,
    freed_bytes: u64,
    trashed_bytes: u64,
    deleted_files: u64,
    permanent: bool,
) {
    let Ok(_guard) = CLEAN_HISTORY_LOCK.lock() else {
        return;
    };
    let mut report = load_clean_history_locked();
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    report.entries.insert(
        0,
        CleanHistoryEntry {
            id: format!("ch-{nanos}"),
            timestamp: now_iso(),
            source: source.to_string(),
            summary: summary.to_string(),
            freed_bytes,
            trashed_bytes,
            deleted_files,
            permanent,
        },
    );
    report.entries.truncate(500);
    report.total_freed_bytes_all_time = report
        .total_freed_bytes_all_time
        .saturating_add(freed_bytes);
    report.total_files_deleted_all_time = report
        .total_files_deleted_all_time
        .saturating_add(deleted_files);
    let _ = clean_history_store_path().and_then(|p| save_store(&p, &report));
}

pub fn get_clean_history() -> Result<CleanHistoryReport, String> {
    let _guard = CLEAN_HISTORY_LOCK
        .lock()
        .map_err(|_| tr!("Lỗi đồng bộ lịch sử dọn dẹp", "Could not access the cleaning history"))?;
    Ok(load_clean_history_locked())
}

// ==================== Health Report Export ====================

fn html_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn format_bytes_human(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

fn resolve_report_output_dir() -> Result<PathBuf, String> {
    if let Some(profile) = env_path("USERPROFILE") {
        let desktop = profile.join("Desktop");
        if desktop.is_dir() {
            return Ok(desktop);
        }
        let docs = profile.join("Documents");
        if docs.is_dir() {
            return Ok(docs);
        }
        if fs::create_dir_all(&docs).is_ok() {
            return Ok(docs);
        }
    }
    app_data_dir()
}

/// `2026-12-26T05:56:38+07:00` → `05:56 26/12/2026` hoặc `26 Dec 2026 05:56`; chuỗi dạng khác giữ nguyên.
pub fn readable_time(iso: &str) -> String {
    readable_time_in(iso, lang::is_english())
}

fn readable_time_in(iso: &str, english: bool) -> String {
    const MONTHS: [&str; 12] =
        ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let parts = (iso.get(..4), iso.get(5..7), iso.get(8..10), iso.get(11..16));
    let ((Some(y), Some(m), Some(d), Some(hm)), Some(b'T')) = (parts, iso.as_bytes().get(10)) else {
        return iso.to_string();
    };
    if !english {
        return format!("{hm} {d}/{m}/{y}");
    }
    let month = m.parse::<usize>().ok().and_then(|m| MONTHS.get(m.checked_sub(1)?));
    match month {
        Some(month) => format!("{} {month} {y} {hm}", d.trim_start_matches('0')),
        None => iso.to_string(),
    }
}

pub fn export_health_report(format: String) -> Result<ExportReportResult, String> {
    let fmt = format.trim().to_lowercase();
    if fmt != "html" && fmt != "json" {
        return Err(tr!(
            "Định dạng báo cáo không hỗ trợ '{format}'. Chỉ hỗ trợ 'html' hoặc 'json'",
            "Unsupported report format '{format}'. Use 'html' or 'json'"
        ));
    }

    let overview = crate::overview::get_system_overview().ok();
    let boot = crate::optimizer::get_boot_diagnostics().ok();
    let security = crate::security::run_security_audit().ok();
    let drives = crate::security::get_drive_health().ok();
    let clean_history = get_clean_history().ok();
    let exclusions = get_exclusions().ok();

    let out_dir = resolve_report_output_dir()?;
    let stamp = Local::now().format("%Y%m%d-%H%M%S").to_string();
    let generated_at = now_iso();
    let file_name = format!("SysSweep-Report-{stamp}.{fmt}");
    let out_path = out_dir.join(file_name);

    let content = if fmt == "json" {
        let payload = serde_json::json!({
            "generatedAt": generated_at,
            "appVersion": env!("CARGO_PKG_VERSION"),
            "overview": overview,
            "bootDiagnostics": boot,
            "securityAudit": security,
            "driveHealth": drives,
            "cleanHistory": clean_history,
            "exclusions": exclusions,
        });
        serde_json::to_string_pretty(&payload)
            .map_err(|e| tr!("Không tạo được nội dung JSON báo cáo: {e}", "Could not create the JSON report: {e}"))?
    } else {
        render_health_report_html(
            &generated_at,
            overview.as_ref(),
            boot.as_ref(),
            security.as_ref(),
            drives.as_ref(),
            clean_history.as_ref(),
            exclusions.as_ref(),
        )
    };

    fs::write(&out_path, content.as_bytes())
        .map_err(|e| tr!(
            "Không ghi được tệp báo cáo tại '{}': {e}",
            "Could not write the report to '{}': {e}",
            out_path.display()
        ))?;

    Ok(ExportReportResult {
        file_path: out_path.to_string_lossy().to_string(),
        format: fmt,
        size_bytes: content.len() as u64,
    })
}

fn check_label(state: crate::security::protection::CheckState) -> &'static str {
    use crate::security::protection::CheckState;
    match state {
        CheckState::On => trs!("Bật", "On"),
        CheckState::Off => trs!("Tắt", "Off"),
        CheckState::Unknown => trs!("Không kiểm được", "Could not check"),
    }
}

fn render_health_report_html(
    generated_at: &str,
    overview: Option<&crate::overview::SystemOverview>,
    boot: Option<&crate::optimizer::BootDiagnostics>,
    security: Option<&crate::security::SecurityReport>,
    drives: Option<&crate::security::DriveHealthReport>,
    clean_history: Option<&CleanHistoryReport>,
    exclusions: Option<&ExclusionsReport>,
) -> String {
    let score = overview.map(|o| o.health_score).unwrap_or(0);
    let score_color = if score >= 85 {
        "#16a34a"
    } else if score >= 65 {
        "#d97706"
    } else {
        "#dc2626"
    };

    let computer_name = overview
        .map(|o| html_escape(&o.computer_name))
        .unwrap_or_else(|| "Windows PC".to_string());
    let os_name = overview
        .map(|o| html_escape(&o.os_name))
        .unwrap_or_else(|| "Windows".to_string());
    let cpu_name = overview
        .map(|o| html_escape(&o.cpu_name))
        .unwrap_or_else(|| tr!("Không rõ", "Unknown"));

    let mut alerts_html = String::new();
    if let Some(ov) = overview {
        if ov.alerts.is_empty() {
            alerts_html.push_str(trs!(
                "<p class='ok'>Không có cảnh báo nào — hệ thống ở trạng thái rất tốt.</p>",
                "<p class='ok'>No alerts. The system is in great shape.</p>"
            ));
        } else {
            alerts_html.push_str("<ul>");
            for a in &ov.alerts {
                let badge = match a.severity.as_str() {
                    "danger" => "badge-danger",
                    "warn" => "badge-warn",
                    _ => "badge-info",
                };
                alerts_html.push_str(&format!(
                    "<li><span class='badge {badge}'>{}</span> <strong>{}</strong> — {}</li>",
                    match badge {
                        "badge-danger" => trs!("NGHIÊM TRỌNG", "CRITICAL"),
                        "badge-warn" => trs!("CẢNH BÁO", "WARNING"),
                        _ => trs!("THÔNG TIN", "INFO"),
                    },
                    html_escape(&a.title),
                    html_escape(&a.detail)
                ));
            }
            alerts_html.push_str("</ul>");
        }
    }

    let mut boot_html = String::new();
    if let Some(b) = boot {
        let welcome_txt = b
            .latest_welcome_seconds
            .map(|s| tr!("{s:.2} giây", "{s:.2} seconds"))
            .unwrap_or_else(|| tr!("Chưa ghi nhận", "Not recorded"));
        boot_html.push_str(&tr!(
            "<p>Khởi động gần nhất: <strong>{}</strong> | Thời gian Welcome: <strong>{}</strong> | SID mồ côi trên %TEMP%: <strong>{}</strong> | Lỗi khởi động: <strong>{}</strong></p>",
            "<p>Last boot: <strong>{}</strong> | Welcome time: <strong>{}</strong> | Orphaned SIDs on %TEMP%: <strong>{}</strong> | Boot errors: <strong>{}</strong></p>",
            html_escape(&readable_time(&b.last_boot_time)),
            welcome_txt,
            b.temp_orphaned_sids.len(),
            b.boot_errors.len()
        ));
        if !b.boot_errors.is_empty() {
            boot_html.push_str(trs!(
                "<table><thead><tr><th>Thời điểm</th><th>Nhật ký</th><th>Mã lỗi</th><th>Nguồn</th><th>Chi tiết</th></tr></thead><tbody>",
                "<table><thead><tr><th>Time</th><th>Log</th><th>Event ID</th><th>Source</th><th>Details</th></tr></thead><tbody>"
            ));
            for e in b.boot_errors.iter().take(15) {
                boot_html.push_str(&format!(
                    "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                    html_escape(&readable_time(&e.timestamp)),
                    html_escape(&e.log_name),
                    e.event_id,
                    html_escape(&e.provider),
                    html_escape(&e.message),
                ));
            }
            boot_html.push_str("</tbody></table>");
        }
    }

    let mut sec_html = String::new();
    if let Some(s) = security {
        let verdict_label = match s.verdict.as_str() {
            "clean" => (trs!("AN TOÀN", "SAFE"), "badge-ok"),
            "attention" => (trs!("CẦN LƯU Ý", "NEEDS ATTENTION"), "badge-warn"),
            "unknown" => (trs!("CHƯA KIỂM ĐỦ", "NOT FULLY CHECKED"), "badge-warn"),
            _ => (trs!("RỦI RO CAO", "HIGH RISK"), "badge-danger"),
        };
        let fw_summary: Vec<String> = s
            .firewall
            .iter()
            .map(|f| format!("{}: {}", f.name, if f.enabled { trs!("Bật", "On") } else { trs!("Tắt", "Off") }))
            .collect();
        sec_html.push_str(&tr!(
            "<p>Đánh giá tổng thể: <span class='badge {}'>{}</span> | Diệt virus: <strong>{}</strong> | Tường lửa: <strong>{} ({})</strong> | Proxy: <strong>{}</strong></p>",
            "<p>Overall: <span class='badge {}'>{}</span> | Antivirus: <strong>{}</strong> | Firewall: <strong>{} ({})</strong> | Proxy: <strong>{}</strong></p>",
            verdict_label.1,
            verdict_label.0,
            check_label(s.antivirus_state),
            check_label(s.firewall_state),
            html_escape(&fw_summary.join(", ")),
            if s.proxy_enabled { html_escape(&s.proxy_server) } else { tr!("Không bật", "Off") },
        ));
        sec_html.push_str(&tr!(
            "<p>Tiến trình chưa ký số: <strong>{}</strong> (cần xem lại: <strong>{}</strong>) | Đường dẫn bất thường: <strong>{}</strong> | Mục Hosts tùy chỉnh: <strong>{}</strong> | Mối đe dọa gần đây: <strong>{}</strong></p>",
            "<p>Unsigned processes: <strong>{}</strong> (to review: <strong>{}</strong>) | Unusual paths: <strong>{}</strong> | Custom hosts entries: <strong>{}</strong> | Recent threats: <strong>{}</strong></p>",
            s.unsigned_processes.len(),
            s.unsigned_processes.iter().filter(|p| p.needs_review && !p.is_trusted).count(),
            s.unusual_path_processes.len(),
            s.hosts_custom_entries.len(),
            s.recent_threats.len(),
        ));
    }

    let mut disks_html = String::new();
    if let Some(d) = drives {
        disks_html.push_str(trs!(
            "<table><thead><tr><th>Ổ vật lý</th><th>Loại</th><th>Giao tiếp</th><th>Dung lượng</th><th>Tình trạng</th><th>Nhiệt độ</th></tr></thead><tbody>",
            "<table><thead><tr><th>Physical disk</th><th>Type</th><th>Interface</th><th>Size</th><th>Health</th><th>Temperature</th></tr></thead><tbody>"
        ));
        for pd in &d.physical_disks {
            let temp = pd
                .temperature_c
                .map(|t| format!("{t}°C"))
                .unwrap_or_else(|| "—".to_string());
            disks_html.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                html_escape(&pd.friendly_name),
                html_escape(&pd.media_type),
                html_escape(&pd.bus_type),
                format_bytes_human(pd.size_bytes),
                html_escape(&pd.health_status),
                temp
            ));
        }
        disks_html.push_str("</tbody></table>");
    }

    let mut history_html = String::new();
    if let Some(ch) = clean_history {
        history_html.push_str(&tr!(
            "<p>Tổng dung lượng đã giải phóng: <strong>{}</strong> | Tổng số tệp đã dọn: <strong>{}</strong></p>",
            "<p>Total space freed: <strong>{}</strong> | Total files cleaned: <strong>{}</strong></p>",
            format_bytes_human(ch.total_freed_bytes_all_time),
            ch.total_files_deleted_all_time
        ));
        if !ch.entries.is_empty() {
            history_html.push_str(trs!(
                "<table><thead><tr><th>Thời gian</th><th>Nguồn</th><th>Nội dung</th><th>Giải phóng</th><th>Vào Thùng rác</th><th>Tệp</th></tr></thead><tbody>",
                "<table><thead><tr><th>Time</th><th>Source</th><th>Summary</th><th>Freed</th><th>To Recycle Bin</th><th>Files</th></tr></thead><tbody>"
            ));
            for item in ch.entries.iter().take(20) {
                history_html.push_str(&format!(
                    "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                    html_escape(&item.timestamp),
                    html_escape(&item.source),
                    html_escape(&item.summary),
                    format_bytes_human(item.freed_bytes),
                    format_bytes_human(item.trashed_bytes),
                    item.deleted_files
                ));
            }
            history_html.push_str("</tbody></table>");
        }
    }

    let mut excl_html = String::new();
    if let Some(ex) = exclusions {
        excl_html.push_str("<ul>");
        for r in &ex.user_rules {
            excl_html.push_str(&format!(
                "<li><code>{}</code> — {}</li>",
                html_escape(&r.path),
                html_escape(&r.reason)
            ));
        }
        if ex.user_rules.is_empty() {
            excl_html.push_str(trs!(
                "<li>Chưa có Vùng Bảo Vệ người dùng bổ sung (các lớp bảo vệ hệ thống &amp; AI mặc định vẫn đang bật).</li>",
                "<li>You have not added any Protected Folders (the built-in system &amp; AI protection is still on).</li>"
            ));
        }
        excl_html.push_str("</ul>");
    }

    let specs_grid = if let Some(ov) = overview {
        tr!(
            "<div class='grid'>\
             <div class='card'><div class='lbl'>CPU</div><div class='val'>{cpu_name}</div><div class='sub'>{} nhân / {} luồng • Tải {:.0}%</div></div>\
             <div class='card'><div class='lbl'>Bộ nhớ RAM</div><div class='val'>{:.1} / {:.1} GB</div><div class='sub'>Còn trống {:.1} GB</div></div>\
             <div class='card'><div class='lbl'>Ổ đĩa hệ thống</div><div class='val'>Trống {:.1} GB</div><div class='sub'>Tổng dung lượng {:.1} GB</div></div>\
             <div class='card'><div class='lbl'>Power Plan</div><div class='val'>{}</div><div class='sub'>Min CPU AC: {}%</div></div>\
             </div>",
            "<div class='grid'>\
             <div class='card'><div class='lbl'>CPU</div><div class='val'>{cpu_name}</div><div class='sub'>{} cores / {} threads • Load {:.0}%</div></div>\
             <div class='card'><div class='lbl'>Memory (RAM)</div><div class='val'>{:.1} / {:.1} GB</div><div class='sub'>{:.1} GB free</div></div>\
             <div class='card'><div class='lbl'>System drive</div><div class='val'>{:.1} GB free</div><div class='sub'>{:.1} GB total</div></div>\
             <div class='card'><div class='lbl'>Power Plan</div><div class='val'>{}</div><div class='sub'>Min CPU AC: {}%</div></div>\
             </div>",
            ov.cpu_cores,
            ov.cpu_threads,
            ov.cpu_load_percent,
            ov.ram_used_gb,
            ov.ram_total_gb,
            ov.ram_free_gb,
            ov.system_drive_free_gb,
            ov.system_drive_total_gb,
            html_escape(&ov.power_plan_name),
            ov.min_cpu_percent
        )
    } else {
        String::new()
    };

    format!(
        r#"<!DOCTYPE html>
<html lang="{lang}">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>{title} — SysSweep v{version}</title>
<style>
  :root {{ --bg:#f8fafc; --card:#ffffff; --text:#0f172a; --muted:#475569; --border:#e2e8f0; }}
  * {{ box-sizing:border-box; }}
  body {{ margin:0; padding:32px; background:var(--bg); color:var(--text); font-family:'Segoe UI',system-ui,-apple-system,sans-serif; line-height:1.55; }}
  .container {{ max-width:980px; margin:0 auto; background:var(--card); border:1px solid var(--border); border-radius:16px; padding:32px; box-shadow:0 4px 20px rgba(15,23,42,.06); }}
  .header {{ display:flex; justify-content:space-between; align-items:center; gap:16px; border-bottom:2px solid var(--border); padding-bottom:20px; margin-bottom:24px; }}
  .title h1 {{ margin:0 0 6px; font-size:24px; }}
  .meta {{ color:var(--muted); font-size:13px; }}
  .score {{ text-align:center; min-width:110px; padding:12px 16px; border-radius:14px; background:#f1f5f9; border:2px solid {score_color}; }}
  .score .num {{ font-size:32px; font-weight:800; color:{score_color}; line-height:1; }}
  .score .cap {{ font-size:12px; color:var(--muted); margin-top:4px; }}
  h2 {{ margin:26px 0 12px; font-size:17px; border-left:4px solid #2563eb; padding-left:10px; }}
  .grid {{ display:grid; grid-template-columns:repeat(auto-fit,minmax(200px,1fr)); gap:12px; margin-bottom:16px; }}
  .card {{ border:1px solid var(--border); border-radius:10px; padding:14px; background:#f8fafc; }}
  .lbl {{ font-size:12px; color:var(--muted); text-transform:uppercase; letter-spacing:.04em; }}
  .val {{ font-size:16px; font-weight:700; margin:4px 0; }}
  .sub {{ font-size:12px; color:var(--muted); }}
  table {{ width:100%; border-collapse:collapse; margin-top:10px; font-size:13px; }}
  th, td {{ border:1px solid var(--border); padding:8px 10px; text-align:left; vertical-align:top; }}
  th {{ background:#f1f5f9; font-weight:600; }}
  .badge {{ display:inline-block; padding:2px 8px; border-radius:999px; font-size:11px; font-weight:700; }}
  .badge-ok {{ background:#dcfce7; color:#166534; }}
  .badge-info {{ background:#dbeafe; color:#1e40af; }}
  .badge-warn {{ background:#fef3c7; color:#92400e; }}
  .badge-danger {{ background:#fee2e2; color:#991b1b; }}
  .ok {{ color:#15803d; font-weight:600; }}
  code {{ background:#f1f5f9; padding:2px 6px; border-radius:4px; font-size:12px; }}
  .footer {{ margin-top:28px; padding-top:14px; border-top:1px solid var(--border); font-size:12px; color:var(--muted); text-align:center; }}
  @media print {{ body {{ background:#fff; padding:0; }} .container {{ box-shadow:none; border:none; padding:12px; }} }}
</style>
</head>
<body>
<div class="container">
  <div class="header">
    <div class="title">
      <h1>{heading} — SysSweep v{version}</h1>
      <div class="meta">{computer}: <strong>{computer_name}</strong> • {os}: <strong>{os_name}</strong><br/>{exported_at}: {generated_at}</div>
    </div>
    <div class="score">
      <div class="num">{score}/100</div>
      <div class="cap">{score_label}</div>
    </div>
  </div>

  <h2>1. {hardware}</h2>
  {specs_grid}

  <h2>2. {alerts}</h2>
  {alerts_html}

  <h2>3. {boot_title}</h2>
  {boot_html}

  <h2>4. {security_title}</h2>
  {sec_html}

  <h2>5. {disks}</h2>
  {disks_html}

  <h2>6. {history}</h2>
  {history_html}

  <h2>7. {protected}</h2>
  {excl_html}

  <div class="footer">{footer} SysSweep v{version} — {tagline}</div>
</div>
</body>
</html>"#,
        title = trs!("Báo cáo sức khỏe hệ thống", "System health report"),
        heading = trs!("Báo cáo Sức khỏe Hệ thống", "System Health Report"),
        computer = trs!("Máy tính", "Computer"),
        os = trs!("Hệ điều hành", "Operating system"),
        exported_at = trs!("Thời điểm xuất báo cáo", "Report created"),
        score_label = trs!("Điểm sức khỏe", "Health score"),
        hardware = trs!("Thông số phần cứng &amp; Hiệu năng", "Hardware &amp; Performance"),
        alerts = trs!("Cảnh báo hệ thống", "System Alerts"),
        boot_title = trs!("Chẩn đoán khởi động &amp; %TEMP% ACL", "Boot Diagnostics &amp; %TEMP% ACL"),
        security_title = trs!("Kiểm tra Bảo mật", "Security Audit"),
        disks = trs!("Sức khỏe Ổ đĩa Vật lý", "Physical Disk Health"),
        history = trs!("Lịch sử Dọn dẹp", "Cleaning History"),
        protected = trs!("Vùng Bảo Vệ Người dùng (Exclusions)", "Your Protected Folders"),
        footer = trs!("Xuất tự động bởi", "Created automatically by"),
        lang = trs!("vi", "en"),
        tagline = trs!("Công cụ dọn rác, tối ưu và kiểm tra bảo mật Windows", "Windows cleanup, tuning and security checks"),
        generated_at = html_escape(&readable_time(generated_at)),
        version = env!("CARGO_PKG_VERSION")
    )
}

// ==================== Rollback Store ====================

const ROLLBACK_LIMIT: usize = 200;

/// Nội dung một bản hoàn tác, chuẩn bị xong trước khi đổi bất cứ thứ gì.
pub struct RollbackDraft {
    pub category: &'static str,
    pub target: String,
    pub description: String,
    pub previous_value: String,
    pub new_value: String,
    pub snapshot: Option<RollbackSnapshot>,
}

fn rollback_store_path() -> Result<PathBuf, String> {
    Ok(app_data_dir()?.join("rollback.json"))
}

fn lock_rollback() -> Result<std::sync::MutexGuard<'static, ()>, String> {
    ROLLBACK_LOCK
        .lock()
        .map_err(|_| tr!("Lỗi đồng bộ lịch sử hoàn tác", "Could not access the rollback history"))
}

fn unique_nanos() -> u128 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

fn load_rollback_entries(path: &Path) -> Result<Vec<RollbackEntry>, String> {
    match load_store(path) {
        Ok(entries) => Ok(entries.unwrap_or_default()),
        // Không mở được chưa phải là hỏng: để nguyên tệp và báo lỗi.
        Err(e) if path.exists() && fs::read(path).is_err() => Err(e),
        Err(e) => {
            // Cất tệp hỏng sang bên thay vì ghi đè: trong đó vẫn còn trạng thái cũ để cứu tay.
            for file in [path.to_path_buf(), path.with_extension("json.bak")] {
                if file.exists() {
                    let kind = file.extension().unwrap_or_default().to_string_lossy();
                    let aside = path.with_file_name(format!("rollback-hong-{}.{kind}", unique_nanos()));
                    fs::rename(&file, &aside).map_err(|_| {
                        tr!(
                            "Lịch sử hoàn tác bị hỏng và không cất sang bên được: {e}",
                            "The rollback history is damaged and could not be set aside: {e}"
                        )
                    })?;
                }
            }
            Ok(Vec::new())
        }
    }
}

fn update_rollback_entries(
    path: &Path,
    edit: impl FnOnce(&mut Vec<RollbackEntry>),
) -> Result<(), String> {
    let _guard = lock_rollback()?;
    let mut entries = load_rollback_entries(path)?;
    edit(&mut entries);
    save_store(path, &entries)
}

/// Ghi bản hoàn tác rồi mới chạy `change`; ghi không được thì không đổi gì.
///
/// `change` lỗi thì hỏi `unchanged`: chắc chắn chưa đổi thì gỡ bản ghi, còn lại giữ bản ghi
/// ở dạng chưa rõ để người dùng vẫn hoàn tác được phần đã lỡ đổi.
pub fn with_rollback<T>(
    draft: RollbackDraft,
    change: impl FnOnce() -> Result<T, String>,
    unchanged: impl FnOnce() -> bool,
) -> Result<T, String> {
    with_rollback_at(&rollback_store_path()?, draft, change, unchanged)
}

fn with_rollback_at<T>(
    path: &Path,
    draft: RollbackDraft,
    change: impl FnOnce() -> Result<T, String>,
    unchanged: impl FnOnce() -> bool,
) -> Result<T, String> {
    let id = format!("rb-{}", unique_nanos());
    let entry = RollbackEntry {
        id: id.clone(),
        timestamp: now_iso(),
        category: draft.category.to_string(),
        target: draft.target,
        description: draft.description,
        previous_value: draft.previous_value,
        new_value: draft.new_value,
        can_revert: true,
        pending: true,
        snapshot: draft.snapshot,
    };
    update_rollback_entries(path, |entries| {
        entries.insert(0, entry);
        entries.truncate(ROLLBACK_LIMIT);
    })
    .map_err(|e| tr!(
        "Chưa đổi gì vì không ghi được bản hoàn tác. {e}",
        "Nothing was changed because the rollback record could not be written. {e}"
    ))?;

    match change() {
        Ok(value) => {
            // Ghi hỏng ở đây thì bản ghi vẫn còn ở dạng chưa rõ và vẫn hoàn tác được.
            let _ = update_rollback_entries(path, |entries| {
                if let Some(e) = entries.iter_mut().find(|e| e.id == id) {
                    e.pending = false;
                }
            });
            Ok(value)
        }
        Err(err) if unchanged() => {
            let _ = update_rollback_entries(path, |entries| entries.retain(|e| e.id != id));
            Err(err)
        }
        Err(err) => Err(tr!(
            "{err} Có thể đã đổi được một phần; xem Lịch sử hoàn tác để trả lại như cũ.",
            "{err} Part of the change may have been made. Open Rollback History to put it back."
        )),
    }
}

pub fn get_rollback_history() -> Result<Vec<RollbackEntry>, String> {
    let _guard = lock_rollback()?;
    let mut entries = load_rollback_entries(&rollback_store_path()?)?;
    for e in entries.iter_mut().filter(|e| e.pending) {
        e.description.push_str(trs!(" (chưa rõ đã đổi xong hay chưa)", " (not known whether this change finished)"));
    }
    Ok(entries)
}

pub fn revert_rollback_entry(id: &str) -> Result<String, String> {
    let path = rollback_store_path()?;
    let entry = {
        let _guard = lock_rollback()?;
        load_rollback_entries(&path)?
            .into_iter()
            .find(|e| e.id == id)
            .ok_or_else(|| tr!("Không tìm thấy bản ghi hoàn tác: {id}", "Rollback record not found: {id}"))?
    };

    if !entry.can_revert {
        return Err(tr!(
            "Mục này không thể hoàn tác hoặc đã được hoàn tác trước đó",
            "This change cannot be reverted, or was already reverted"
        ));
    }

    let snapshot = entry.snapshot.clone().unwrap_or_default();
    let message = match entry.category.as_str() {
        "startup" => {
            let prev_enabled = entry.previous_value == "enabled";
            crate::optimizer::apply_startup_toggle(&entry.target, prev_enabled, false)?;
            tr!(
                "Đã khôi phục mục khởi động {} về trạng thái {}",
                "Startup entry {} is {} again",
                entry.target,
                if prev_enabled { trs!("Bật", "enabled") } else { trs!("Tắt", "disabled") }
            )
        }
        "service" => crate::optimizer::restore_service(
            &entry.target,
            &entry.previous_value,
            snapshot.service.as_ref(),
        )?,
        "power" => {
            crate::optimizer::apply_power_plan(&entry.previous_value, false)?;
            tr!("Đã khôi phục Power Plan về GUID {}", "Switched back to the power plan with GUID {}", entry.previous_value)
        }
        "task" => {
            if let Some(backup) = &snapshot.task_backup {
                crate::optimizer::restore_deleted_task(backup)?
            } else {
                let (task_path, task_name) = entry
                    .target
                    .split_once('|')
                    .ok_or_else(|| tr!("Đích của tác vụ hẹn giờ không hợp lệ", "The scheduled task target is not valid"))?;
                let enable = entry.previous_value == "enabled";
                crate::optimizer::set_task_enabled(task_path, task_name, enable)?;
                tr!(
                    "Đã khôi phục tác vụ {task_path}{task_name} về trạng thái {}",
                    "Scheduled task {task_path}{task_name} is {} again",
                    if enable { trs!("Bật", "enabled") } else { trs!("Tắt", "disabled") }
                )
            }
        }
        "tweak" => crate::optimizer::tweaks::restore_tweaks(&entry.previous_value)?,
        "menu" => crate::optimizer::menus::restore_menu(&entry.previous_value)?,
        other => {
            return Err(tr!("Không hỗ trợ hoàn tác cho loại: {other}", "This kind of change cannot be reverted: {other}"));
        }
    };

    update_rollback_entries(&path, |entries| {
        if let Some(item) = entries.iter_mut().find(|e| e.id == id) {
            item.can_revert = false;
            item.pending = false;
            item.description = tr!("{} (Đã hoàn tác)", "{} (Reverted)", item.description);
        }
    })?;

    Ok(message)
}

#[cfg(test)]
mod rollback_tests {
    use super::*;

    fn temp_store(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("syssweep-rb-{name}-{}", unique_nanos()));
        fs::create_dir_all(&dir).unwrap();
        dir.join("rollback.json")
    }

    fn draft() -> RollbackDraft {
        RollbackDraft {
            category: "service",
            target: "Spooler".to_string(),
            description: "Đổi chế độ dịch vụ".to_string(),
            previous_value: "Auto".to_string(),
            new_value: "Disabled".to_string(),
            snapshot: Some(RollbackSnapshot {
                service: Some(ServiceSnapshot {
                    was_running: true,
                    delayed_auto_start: true,
                    dependents: vec!["Fax".to_string()],
                }),
                task_backup: None,
            }),
        }
    }

    #[test]
    fn only_the_seeded_rule_makes_room_for_claude_temp() {
        let rule = |id: &str, path: &str| ExclusionRule {
            id: id.into(),
            path: path.into(),
            reason: String::new(),
            builtin: false,
            added_at: String::new(),
            kind: Default::default(),
        };
        let seed = rule(SEEDED_RULE, r"D:\viec");
        assert_eq!(seeded_prefix(std::slice::from_ref(&seed)).as_deref(), Some(r"d:\viec"));
        assert_eq!(seeded_prefix(&[seed, rule("excl-1", r"D:\Viec")]), None);
        assert_eq!(seeded_prefix(&[rule("excl-1", r"D:\viec")]), None);
    }

    #[test]
    fn entry_is_on_disk_before_the_change_runs() {
        let path = temp_store("truoc");
        with_rollback_at(
            &path,
            draft(),
            || {
                let during = load_rollback_entries(&path)?;
                assert_eq!(during.len(), 1);
                assert!(during[0].pending);
                Ok(())
            },
            || panic!("không được hỏi khi đổi thành công"),
        )
        .unwrap();
        let after = load_rollback_entries(&path).unwrap();
        assert!(!after[0].pending && after[0].can_revert);
        assert_eq!(after[0].snapshot, draft().snapshot);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn failed_change_removes_entry_only_when_nothing_changed() {
        let path = temp_store("hong");
        let fail = || Err::<(), _>("thiếu quyền".to_string());
        let err = with_rollback_at(&path, draft(), fail, || true).unwrap_err();
        assert_eq!(err, "thiếu quyền");
        assert!(load_rollback_entries(&path).unwrap().is_empty());

        let err = with_rollback_at(&path, draft(), fail, || false).unwrap_err();
        assert!(err.contains("một phần"));
        let kept = load_rollback_entries(&path).unwrap();
        assert!(kept[0].pending && kept[0].can_revert);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn nothing_changes_when_the_entry_cannot_be_written() {
        let path = temp_store("khong-ghi");
        fs::create_dir(&path).unwrap();
        let res = with_rollback_at::<()>(&path, draft(), || panic!("không được đổi"), || true);
        assert!(res.unwrap_err().starts_with("Chưa đổi gì"));
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn old_file_still_reads_and_broken_file_is_kept_aside() {
        let path = temp_store("cu");
        fs::write(
            &path,
            r#"[{"id":"rb-1","timestamp":"2026-12-11T08:00:00+07:00","category":"service",
               "target":"gupdate","description":"d","previousValue":"Auto","newValue":"Manual",
               "canRevert":true}]"#,
        )
        .unwrap();
        let old = load_rollback_entries(&path).unwrap();
        assert!(!old[0].pending && old[0].snapshot.is_none());

        fs::write(&path, "{hỏng").unwrap();
        assert!(load_rollback_entries(&path).unwrap().is_empty());
        let dir = path.parent().unwrap();
        let kept = fs::read_dir(dir).unwrap().flatten().any(|e| {
            e.file_name().to_string_lossy().starts_with("rollback-hong-")
        });
        assert!(kept, "tệp hỏng phải được cất lại");
        fs::remove_dir_all(dir).unwrap();
    }
}

// ==================== Win32 Registry Helpers ====================

pub struct RegKeyGuard(pub HKEY);

impl Drop for RegKeyGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                RegCloseKey(self.0);
            }
        }
    }
}

pub fn reg_open_key(root: HKEY, subkey: &str, access: u32) -> Option<RegKeyGuard> {
    let wide = to_wide_null(subkey);
    let mut handle: HKEY = std::ptr::null_mut();
    let status = unsafe { RegOpenKeyExW(root, wide.as_ptr(), 0, access, &mut handle) };
    if status == ERROR_SUCCESS {
        Some(RegKeyGuard(handle))
    } else {
        None
    }
}

pub fn reg_create_key(root: HKEY, subkey: &str, access: u32) -> Result<RegKeyGuard, String> {
    let wide = to_wide_null(subkey);
    let mut handle: HKEY = std::ptr::null_mut();
    let status = unsafe {
        RegCreateKeyExW(
            root,
            wide.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            access | KEY_WRITE,
            std::ptr::null(),
            &mut handle,
            std::ptr::null_mut(),
        )
    };
    if status == ERROR_SUCCESS {
        Ok(RegKeyGuard(handle))
    } else {
        let message = tr!(
            "Không mở/tạo được khóa Registry '{subkey}' (mã lỗi {status}; có thể cần quyền Administrator)",
            "Could not open or create the registry key '{subkey}' (error code {status}; Administrator rights may be needed)"
        );
        Err(if status == ERROR_ACCESS_DENIED { needs_admin(message) } else { message })
    }
}

pub fn reg_enum_subkeys(hkey: HKEY) -> Vec<String> {
    let mut result = Vec::new();
    let mut index: u32 = 0;
    let mut name_buf = vec![0u16; 512];
    loop {
        let mut len = name_buf.len() as u32;
        let status = unsafe {
            RegEnumKeyExW(
                hkey,
                index,
                name_buf.as_mut_ptr(),
                &mut len,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if status == ERROR_NO_MORE_ITEMS {
            break;
        }
        if status == ERROR_SUCCESS {
            result.push(String::from_utf16_lossy(&name_buf[..len as usize]));
        }
        index += 1;
    }
    result
}

pub fn reg_enum_string_values(hkey: HKEY) -> Vec<(String, String)> {
    let mut result = Vec::new();
    let mut index: u32 = 0;
    let mut name_buf = vec![0u16; 512];
    let mut data_buf = vec![0u8; 4096];
    loop {
        let mut name_len = name_buf.len() as u32;
        let mut data_len = data_buf.len() as u32;
        let mut val_type: u32 = 0;
        let status = unsafe {
            RegEnumValueW(
                hkey,
                index,
                name_buf.as_mut_ptr(),
                &mut name_len,
                std::ptr::null_mut(),
                &mut val_type,
                data_buf.as_mut_ptr(),
                &mut data_len,
            )
        };
        if status == ERROR_NO_MORE_ITEMS {
            break;
        }
        if status == ERROR_SUCCESS && (val_type == REG_SZ || val_type == REG_EXPAND_SZ) {
            let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            let u16_slice: Vec<u16> = data_buf[..data_len as usize]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let val = from_wide_slice(&u16_slice);
            if !name.is_empty() {
                result.push((name, val));
            }
        }
        index += 1;
    }
    result
}

pub fn reg_enum_binary_values(hkey: HKEY) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    let mut name_buf = vec![0u16; 2048];
    let mut data_buf = vec![0u8; 4096];
    for index in 0.. {
        let mut name_len = name_buf.len() as u32;
        let mut data_len = data_buf.len() as u32;
        let mut kind = 0u32;
        let status = unsafe {
            RegEnumValueW(
                hkey,
                index,
                name_buf.as_mut_ptr(),
                &mut name_len,
                std::ptr::null_mut(),
                &mut kind,
                data_buf.as_mut_ptr(),
                &mut data_len,
            )
        };
        if status == ERROR_NO_MORE_ITEMS || (status != ERROR_SUCCESS && status != ERROR_MORE_DATA) {
            break;
        }
        if status == ERROR_SUCCESS && kind == REG_BINARY {
            let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            found.push((name, data_buf[..data_len as usize].to_vec()));
        }
    }
    found
}

pub fn reg_query_string(hkey: HKEY, name: &str) -> Option<String> {
    let wide_name = to_wide_null(name);
    let mut val_type: u32 = 0;
    let mut size: u32 = 0;
    let status = unsafe {
        RegQueryValueExW(
            hkey,
            wide_name.as_ptr(),
            std::ptr::null_mut(),
            &mut val_type,
            std::ptr::null_mut(),
            &mut size,
        )
    };
    if status != ERROR_SUCCESS || size == 0 || (val_type != REG_SZ && val_type != REG_EXPAND_SZ) {
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    let status = unsafe {
        RegQueryValueExW(
            hkey,
            wide_name.as_ptr(),
            std::ptr::null_mut(),
            &mut val_type,
            buf.as_mut_ptr(),
            &mut size,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let u16_slice: Vec<u16> = buf[..size as usize]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    Some(from_wide_slice(&u16_slice))
}

pub fn reg_query_dword(hkey: HKEY, name: &str) -> Option<u32> {
    let wide_name = to_wide_null(name);
    let mut val_type: u32 = 0;
    let mut val: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegQueryValueExW(
            hkey,
            wide_name.as_ptr(),
            std::ptr::null_mut(),
            &mut val_type,
            (&mut val as *mut u32).cast(),
            &mut size,
        )
    };
    if status == ERROR_SUCCESS && val_type == REG_DWORD {
        Some(val)
    } else {
        None
    }
}

pub fn reg_query_binary(hkey: HKEY, name: &str) -> Option<Vec<u8>> {
    let wide_name = to_wide_null(name);
    let mut val_type: u32 = 0;
    let mut size: u32 = 0;
    let status = unsafe {
        RegQueryValueExW(
            hkey,
            wide_name.as_ptr(),
            std::ptr::null_mut(),
            &mut val_type,
            std::ptr::null_mut(),
            &mut size,
        )
    };
    if status != ERROR_SUCCESS || size == 0 || val_type != REG_BINARY {
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    let status = unsafe {
        RegQueryValueExW(
            hkey,
            wide_name.as_ptr(),
            std::ptr::null_mut(),
            &mut val_type,
            buf.as_mut_ptr(),
            &mut size,
        )
    };
    if status == ERROR_SUCCESS {
        buf.truncate(size as usize);
        Some(buf)
    } else {
        None
    }
}

pub fn reg_set_binary(hkey: HKEY, name: &str, data: &[u8]) -> Result<(), String> {
    let wide_name = to_wide_null(name);
    let status = unsafe {
        RegSetValueExW(
            hkey,
            wide_name.as_ptr(),
            0,
            REG_BINARY,
            data.as_ptr(),
            data.len() as u32,
        )
    };
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(tr!(
            "Không ghi được giá trị Registry '{name}' (mã lỗi {status})",
            "Could not write the registry value '{name}' (error code {status})"
        ))
    }
}

pub fn reg_read_string_path(root: HKEY, subkey: &str, value_name: &str) -> Option<String> {
    let key = reg_open_key(root, subkey, KEY_READ)?;
    reg_query_string(key.0, value_name)
}

pub fn reg_read_dword_path(root: HKEY, subkey: &str, value_name: &str) -> Option<u32> {
    let key = reg_open_key(root, subkey, KEY_READ)?;
    reg_query_dword(key.0, value_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ps_quote_escapes_single_quotes_and_injection() {
        assert_eq!(ps_quote("normal"), "'normal'");
        assert_eq!(ps_quote("O'Brien"), "'O''Brien'");
        assert_eq!(
            ps_quote("foo'; Remove-Item -Recurse C:\\; '"),
            "'foo''; Remove-Item -Recurse C:\\; '''"
        );
        assert_eq!(ps_quote("$(calc.exe)`n$env:PATH"), "'$(calc.exe)`n$env:PATH'");
        assert_eq!(ps_quote("abc\0def"), "'abcdef'");
        for q in ['\u{2018}', '\u{2019}', '\u{201A}', '\u{201B}'] {
            assert_eq!(ps_quote(&format!("Bao{q}s")), format!("'Bao{q}{q}s'"));
        }
    }

    /// Chạy PowerShell thật (chỉ in chuỗi) để chắc rằng không ký tự nháy nào đóng được chuỗi.
    #[test]
    fn test_ps_quote_survives_real_powershell() {
        for q in ['\'', '\u{2018}', '\u{2019}', '\u{201A}', '\u{201B}'] {
            let name = format!("A{q}; Write-Output CHEN #");
            let out = run_powershell(&format!("Write-Output {}", ps_quote(&name)))
                .expect("PowerShell chạy được");
            assert_eq!(out, name);
        }
    }

    #[test]
    fn test_is_program_location() {
        for p in [
            r"C:\Users\A\AppData\Local\Programs\antigravity\resources\app.asar.unpacked\node_modules",
            r"C:\Users\A\AppData\Roaming\npm\node_modules",
            r"C:\Users\A\.vscode\extensions\x\dist",
            r"D:\Apps\Cong Cu\resources\app\dist",
            r"D:\duan\node_modules\goi\dist",
        ] {
            assert!(is_program_location(Path::new(p)), "{p}");
        }
        for p in [
            r"D:\duan\node_modules",
            r"C:\Users\A\code\web\.next",
            r"C:\Users\A\Downloads\phim.mp4",
        ] {
            assert!(!is_program_location(Path::new(p)), "{p}");
        }
    }

    #[test]
    fn test_encode_base64_standard() {
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"f"), "Zg==");
        assert_eq!(encode_base64(b"fo"), "Zm8=");
        assert_eq!(encode_base64(b"foo"), "Zm9v");
        assert_eq!(encode_base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn test_is_protected_system_path_blocks_critical_and_allows_safe() {
        let profile = Path::new(r"C:\Users\Admin");
        let sys_drive = Path::new("C:");

        // Must block drive roots, system dirs, user profile & core user folders
        let blocked = [
            r"C:\",
            r"C:",
            r"D:\",
            r"c:\windows",
            r"C:\Windows\",
            r"C:\Windows\System32",
            r"C:\Windows\System32\drivers",
            r"C:\Program Files",
            r"C:\Program Files (x86)\",
            r"C:\ProgramData",
            r"C:\Users",
            r"C:\Users\Admin",
            r"c:\users\admin\",
            r"C:\Users\Admin\Desktop",
            r"C:\Users\Admin\Documents\",
            r"C:\Users\Admin\Pictures",
            r"C:\Users\Admin\AppData",
            r"C:\Users\Admin\AppData\Local",
            r"C:\Users\Admin\AppData\Roaming",
            r"C:\Users\Admin\..\Windows",
            r"",
            r"relative\path",
            r"C:\Users\Admin\AppData\Local\Packages\Canonical.Ubuntu_79\LocalState\ext4.vhdx",
            r"D:\may-ao\Win.VHD",
            r"C:\Users\Admin\AppData\Roaming\ZaloData",
            r"C:\Users\Admin\AppData\Roaming\ZaloData\Database\_production\1\Media.db",
            r"C:\Users\Admin\AppData\Roaming\Telegram Desktop\tdata\key_datas",
        ];
        for p in blocked {
            assert!(
                is_protected_system_path_with_profile(Path::new(p), Some(profile), Some(sys_drive)),
                "Expected protected path to be blocked: {p}"
            );
        }

        // Safe user subdirectories / project junk should be allowed
        let allowed = [
            r"C:\Users\Admin\AppData\Local\Temp\old_junk",
            r"C:\Users\Admin\Downloads\installer.exe",
            r"D:\projects\myapp\node_modules",
            r"C:\Windows\Temp\some_temp_file.tmp",
            r"C:\Users\Admin\Desktop\old-shortcut.lnk",
            r"C:\Users\Admin\AppData\Roaming\ZaloData\Cache\Cache_Data\f_1",
            r"C:\Users\Admin\Documents\Zalo Received Files\phim.mp4",
        ];
        for p in allowed {
            assert!(
                !is_protected_system_path_with_profile(Path::new(p), Some(profile), Some(sys_drive)),
                "Expected safe path to be allowed: {p}"
            );
        }
    }

    #[test]
    fn test_rollback_entry_json_round_trip() {
        let entry = RollbackEntry {
            id: "rb-12345".to_string(),
            timestamp: "2026-12-11T08:00:00+07:00".to_string(),
            category: "startup".to_string(),
            target: "HKCU::Discord".to_string(),
            description: "Tắt tự khởi động Discord".to_string(),
            previous_value: "enabled".to_string(),
            new_value: "disabled".to_string(),
            can_revert: true,
            pending: false,
            snapshot: None,
        };
        let json = serde_json::to_string(&entry).expect("serialize");
        assert!(json.contains("\"previousValue\":\"enabled\""));
        assert!(json.contains("\"newValue\":\"disabled\""));
        assert!(json.contains("\"canRevert\":true"));
        let decoded: RollbackEntry = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(decoded, entry);
    }

    #[test]
    fn test_deserialize_vec_or_single_handles_null_single_and_array() {
        #[derive(Deserialize)]
        struct Wrapper {
            #[serde(default, deserialize_with = "deserialize_vec_or_single")]
            items: Vec<String>,
        }
        let a: Wrapper = serde_json::from_str(r#"{"items":null}"#).unwrap();
        assert!(a.items.is_empty());
        let b: Wrapper = serde_json::from_str(r#"{"items":"S-1-5-21-1"}"#).unwrap();
        assert_eq!(b.items, vec!["S-1-5-21-1"]);
        let c: Wrapper = serde_json::from_str(r#"{"items":["a","b"]}"#).unwrap();
        assert_eq!(c.items, vec!["a", "b"]);
    }

    #[test]
    fn test_deep_subtree_and_ai_and_env_protection() {
        let profile = Path::new(r"C:\Users\Admin");
        let sys_drive = Path::new("C:");
        let user_rules = vec![ExclusionRule {
            id: SEEDED_RULE.to_string(),
            path: r"D:\viec".to_string(),
            reason: "Các dự án".to_string(),
            builtin: false,
            added_at: "2026-12-11T00:00:00+07:00".to_string(),
            kind: Default::default(),
        }];

        let must_block = [
            r"C:\Program Files\Foo\bar.dll",
            r"C:\Program Files (x86)\Legacy\app.exe",
            r"C:\Windows\Fonts\a.ttf",
            r"C:\Windows\Temp",
            r"C:\Windows\SoftwareDistribution\Download",
            r"C:\Windows\SoftwareDistribution\DataStore\DataStore.edb",
            r"C:\Windows\SoftwareDistribution\Download.syssweep",
            r"C:\Windows\System32\spool\PRINTERS",
            r"C:\Windows\System32\spool\drivers\x64\a.dll",
            r"C:\Recovery\WindowsRE\winre.wim",
            r"C:\Boot\BCD",
            r"C:\$Recycle.Bin\S-1-5-21",
            r"C:\Users\Admin\OneDrive\Docs\contract.docx",
            r"C:\Users\Admin\.ssh\id_ed25519",
            r"C:\Users\Admin\.gnupg\secring.gpg",
            r"C:\Users\Admin\AppData\Roaming\uv\python\cpython",
            r"C:\Users\Admin\.gemini\brain\x",
            r"C:\Users\Admin\.claude\settings.json",
            r"C:\Users\Admin\.codex\auth.json",
            r"C:\Users\Admin\.codex\.tmp\a",
            r"C:\Users\Admin\AppData\Local\Temp\claude\s\1\a.txt",
            r"D:\projects\app\.env",
            r"D:\projects\app\.env.local",
            r"D:\projects\app\.env.production",
            r"D:\viec",
            r"D:\viec\web\node_modules",
        ];
        for p in must_block {
            assert!(
                is_excluded_or_protected_with_rules(
                    Path::new(p),
                    Some(profile),
                    Some(sys_drive),
                    &user_rules
                ),
                "Expected path to be blocked: {p}"
            );
        }

        let must_allow = [
            r"C:\Windows\Temp\a.tmp",
            r"C:\Windows\SoftwareDistribution\Download\wu_pkg.cab",
            r"C:\Windows\SoftwareDistribution\Download.syssweep\wu_pkg.cab",
            r"C:\Windows\System32\spool\PRINTERS\00002.SPL",
            r"C:\Users\Admin\AppData\Local\uv\cache\wheel.whl",
            r"D:\projects\app\node_modules",
            r"D:\projects\app\env.txt",
        ];
        for p in must_allow {
            assert!(
                !is_excluded_or_protected_with_rules(
                    Path::new(p),
                    Some(profile),
                    Some(sys_drive),
                    &user_rules
                ),
                "Expected path to be allowed: {p}"
            );
        }
    }

    #[test]
    fn test_exclusion_list_prefix_boundaries_and_normalization() {
        let rules = vec![ExclusionRule {
            id: "r1".to_string(),
            path: r"D:\viec".to_string(),
            reason: "projects".to_string(),
            builtin: false,
            added_at: "2026-12-11T00:00:00+07:00".to_string(),
            kind: Default::default(),
        }];
        assert!(is_path_in_exclusion_list(Path::new(r"d:\VIEC"), &rules));
        assert!(is_path_in_exclusion_list(Path::new(r"D:/viec/syssweep/src"), &rules));
        assert!(
            !is_path_in_exclusion_list(Path::new(r"D:\viec2\temp.txt"), &rules),
            "Sibling directory sharing prefix characters must NOT be matched"
        );
        assert!(
            !is_path_in_exclusion_list(Path::new(r"D:\other\file.txt"), &rules)
        );
    }

    #[test]
    fn test_v11_structs_camel_case_and_html_report_escaping() {
        let history = CleanHistoryReport {
            total_freed_bytes_all_time: 1024,
            total_files_deleted_all_time: 3,
            entries: vec![CleanHistoryEntry {
                id: "ch-1".to_string(),
                timestamp: "2026-12-11T10:00:00+07:00".to_string(),
                source: "quick_clean".to_string(),
                summary: "Dọn <script>alert(1)</script>".to_string(),
                freed_bytes: 1024,
                trashed_bytes: 0,
                deleted_files: 3,
                permanent: true,
            }],
        };
        let json = serde_json::to_string(&history).expect("serialize");
        assert!(json.contains("\"totalFreedBytesAllTime\":1024"));
        assert!(json.contains("\"totalFilesDeletedAllTime\":3"));
        assert!(json.contains("\"deletedFiles\":3"));

        let html = render_health_report_html(
            "2026-12-11T10:00:00+07:00",
            None,
            None,
            None,
            None,
            Some(&history),
            None,
        );
        assert!(html.contains(concat!("SysSweep v", env!("CARGO_PKG_VERSION"))));
        assert!(!html.contains("<script>alert(1)</script>"));
        assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    }

    #[test]
    fn test_secrets_and_profiles_are_protected() {
        let onedrive = PathBuf::from(r"E:\Cong ty\OneDrive - ABC");
        let roots = ProtectionRoots::new(
            Some(Path::new(r"C:\Users\Admin")),
            Some(Path::new("C:")),
            &[onedrive],
        );
        for p in [
            r"C:\Users\Admin\AppData\Roaming\Microsoft\Protect\S-1-5-21\key",
            r"C:\Users\Admin\AppData\Local\Google\Chrome\User Data",
            r"C:\Users\Admin\AppData\Local\Google\Chrome\User Data\Default\Login Data",
            r"C:\Users\Admin\AppData\Local\CocCoc\Browser\User Data\Default\Network\Cookies",
            r"C:\Users\Admin\AppData\Roaming\Mozilla\Firefox\Profiles\a.default\logins.json",
            r"C:\Users\Admin\.aws\credentials",
            r"C:\Users\Admin\.kube\config",
            r"C:\Users\Admin\OneDrive - Cong ty ABC\hop-dong.docx",
            r"E:\Cong ty\OneDrive - ABC\so.xlsx",
            r"C:\Users\Khac",
            r"C:\Users\Khac\.ssh\id_rsa",
            r"C:\Users\Default\NTUSER.DAT",
            r"C:\ProgramData\Microsoft\Crypto\RSA\x",
            r"C:\ProgramData\Microsoft\Windows\WER\ReportQueue",
            r"D:\$RECYCLE.BIN\S-1-5-21",
            r"D:\pagefile.sys",
            r"C:\Users\Admin\NTUSER.DAT",
            r"C:\Users\Admin\ntuser.dat.LOG1",
            r"C:\Users\Khac\AppData\Local\Microsoft\Windows\UsrClass.dat",
            r"C:\laragon\data\mysql-8.4\ibdata1",
            r"D:\xampp\mysql\data",
            r"C:\ProgramData\MySQL\MySQL Server 8.0\Data",
            r"C:\Python310\Lib\__pycache__",
        ] {
            assert!(roots.protects(Path::new(p)), "phải chặn: {p}");
        }
        for p in [
            r"C:\Users\Admin\AppData\Local\Google\Chrome\User Data\Default\Cache\Cache_Data",
            r"C:\Users\Admin\AppData\Local\Google\Chrome\User Data\ShaderCache",
            r"C:\Users\Admin\AppData\Local\Mozilla\Firefox\Profiles\a\cache2",
            r"C:\Users\Admin\AppData\Roaming\Microsoft\Windows\Recent\CustomDestinations\a",
            r"C:\ProgramData\Microsoft\Windows\WER\ReportQueue\AppCrash_x",
            r"C:\ProgramData\Garena",
            r"C:\Windows.old\Windows\x",
            r"C:\Users\Admin\onedriver-notes.txt",
            r"C:\Users\Admin\ntuser-ghi-chu.txt",
            r"C:\laragon-cu\a.txt",
            r"C:\python-bai-tap\a.py",
        ] {
            assert!(!roots.protects(Path::new(p)), "phải cho dọn: {p}");
        }
    }

    #[test]
    fn mistyped_folder_is_refused_and_times_read_naturally() {
        let err = add_exclusion(r"C:\khong-co-thu-muc-nay".to_string(), String::new()).unwrap_err();
        assert!(err.contains("Không thấy"), "{err}");
        assert_eq!(readable_time("2026-12-26T05:56:38.09+07:00"), "05:56 26/12/2026");
        assert_eq!(readable_time("chưa rõ"), "chưa rõ");
        assert_eq!(readable_time_in("2026-12-06T05:56:38.09+07:00", true), "6 Dec 2026 05:56");
        assert_eq!(readable_time_in("2026-13-06T05:56:38", true), "2026-13-06T05:56:38");
    }

    fn temp_store(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "syssweep_kho_{tag}_{}",
            SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir.join("exclusions.json")
    }

    #[test]
    fn test_store_survives_damage_and_never_reads_damage_as_empty() {
        let path = temp_store("hong");
        assert_eq!(load_store::<Vec<String>>(&path), Ok(None));
        save_store(&path, &["a"]).unwrap();
        save_store(&path, &["a", "b"]).unwrap();
        fs::write(&path, "[\"a\", ").unwrap();
        let expect = Ok(Some(vec!["a".to_string(), "b".to_string()]));
        assert_eq!(load_store::<Vec<String>>(&path), expect);
        fs::remove_file(&path).unwrap();
        assert_eq!(load_store::<Vec<String>>(&path), expect);
        fs::write(&path, "").unwrap();
        fs::write(path.with_extension("json.bak"), "hỏng").unwrap();
        assert!(load_store::<Vec<String>>(&path).is_err());
        // Bản 1.1.1 chưa có .bak: tệp chính hỏng cũng phải báo lỗi
        fs::remove_file(path.with_extension("json.bak")).unwrap();
        assert!(load_store::<Vec<String>>(&path).is_err());
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn test_old_history_separates_trash_from_freed() {
        let entry = |summary: &str, freed: u64, permanent: bool| {
            serde_json::json!({
                "id": "x", "timestamp": "", "source": "quick_clean", "summary": summary,
                "freedBytes": freed, "deletedFiles": 1, "permanent": permanent
            })
        };
        let mut r: CleanHistoryReport = serde_json::from_value(serde_json::json!({
            "totalFreedBytesAllTime": 111, "totalFilesDeletedAllTime": 3,
            "entries": [
                entry("Dọn rác nhanh: Temp", 1, false),
                entry("Dọn rác nhanh: Temp", 10, true),
                entry("Dọn rác nhanh: Thùng rác Windows", 100, false),
            ]
        }))
        .unwrap();
        for _ in 0..2 {
            split_old_trash_entries(&mut r);
            assert_eq!(r.total_freed_bytes_all_time, 110);
            assert_eq!((r.entries[0].freed_bytes, r.entries[0].trashed_bytes), (0, 1));
            assert_eq!(r.entries[2].freed_bytes, 100);
        }
    }

    #[test]
    fn test_caller_argument() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let c = parse_caller(&args(&["app.exe", CALLER_FLAG, "S-1-5-21-9", r"C:\Users\An\AppData\Local"]))
            .unwrap();
        assert_eq!(c.sid, "S-1-5-21-9");
        assert!(parse_caller(&args(&["app.exe"])).is_none());
        assert!(parse_caller(&args(&["app.exe", CALLER_FLAG, "bậy", "x"])).is_none());
        assert!(current_user_sid().unwrap().starts_with("S-1-"));
        assert!(account_mismatch().is_none());
    }
}

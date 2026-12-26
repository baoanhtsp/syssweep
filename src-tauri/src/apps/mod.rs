pub mod force_remove;
pub mod install_watch;
mod last_used;
mod source;
mod uninstall;
pub mod updates;

pub use uninstall::uninstall_win32_app;

use crate::{tr, trs};
use crate::util::work::{is_work_app, is_work_data_folder, project_inside};
use crate::util::{
    command_exe, env_path, is_excluded_or_protected, is_reparse_point, now_iso, ps_quote, reg_enum_subkeys,
    reg_open_key, reg_query_dword, reg_query_string, run_powershell, run_powershell_timeout, system_time_to_iso,
};
use chrono::{Datelike, Local};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
};

const UNINSTALL_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";

/// Tên phạm vi (phần đầu của mã ứng dụng), gốc registry, khóa con, quyền mở.
pub(crate) const UNINSTALL_HIVES: [(&str, HKEY, &str, u32); 3] = [
    ("HKLM64", HKEY_LOCAL_MACHINE, UNINSTALL_KEY, KEY_READ | KEY_WOW64_64KEY),
    ("HKLM32", HKEY_LOCAL_MACHINE, UNINSTALL_KEY, KEY_READ | KEY_WOW64_32KEY),
    ("HKCU", HKEY_CURRENT_USER, UNINSTALL_KEY, KEY_READ),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Win32App {
    pub id: String,
    pub name: String,
    pub publisher: String,
    pub version: String,
    pub install_date: Option<String>,
    pub size_bytes: u64,
    pub uninstall_string: String,
    pub quiet_uninstall_string: Option<String>,
    pub tag: String,
    pub tag_reason: Option<String>,
    /// Công cụ AI, lập trình hoặc phần mềm của dự án: gỡ đi có thể làm dự án ngừng chạy.
    pub work_related: bool,
    /// Tệp có hình của phần mềm; rỗng khi không tìm thấy.
    pub icon_source: String,
    /// Lần người dùng mở gần nhất; `None` là Windows không ghi lại, không phải chưa từng dùng.
    pub last_used: Option<String>,
    /// Trình gỡ đã mất: chỉ còn cách dọn bằng `force_remove`.
    pub uninstaller_missing: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UwpApp {
    pub name: String,
    pub package_full_name: String,
    pub publisher: String,
    pub version: String,
    pub friendly_label: String,
    pub is_recommended_bloat: bool,
    pub bloat_reason: Option<String>,
    pub icon_source: String,
    /// Màu nền ứng dụng tự chọn cho logo, dạng `#rrggbb`; rỗng khi để Windows chọn.
    pub icon_color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UwpRemoveFailure {
    pub name: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UwpRemoveResult {
    pub removed: Vec<String>,
    pub failed: Vec<UwpRemoveFailure>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftoverScanResult {
    pub scanned_at: String,
    pub total_bytes: u64,
    pub items: Vec<LeftoverItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftoverItem {
    pub id: String,
    pub folder_name: String,
    pub path: String,
    pub location: String,
    pub size_bytes: u64,
    pub file_count: u64,
    /// Lần sửa gần nhất của bất kỳ tệp nào bên trong, không phải của riêng thư mục.
    pub last_modified: String,
    pub reason: String,
    /// Có tệp vừa được ghi trong 90 ngày: có thể ứng dụng vẫn đang dùng.
    pub recently_used: bool,
}

fn is_core_runtime_or_redist(name: &str) -> bool {
    let lower = name.to_lowercase();
    let skip_patterns = [
        "microsoft visual c++",
        "microsoft .net",
        "microsoft asp.net",
        "microsoft windows desktop runtime",
        "windows software development kit",
        "windows sdk",
        "microsoft edge webview2 runtime",
        "microsoft update health tools",
        "update for windows",
        "security update for",
        "hotfix for",
        "directx",
        "vulkan run time",
        "openal",
    ];
    skip_patterns.iter().any(|p| lower.contains(p))
}

fn format_install_date(raw: Option<String>) -> Option<String> {
    let s = raw?.trim().to_string();
    if s.len() == 8 && s.chars().all(|c| c.is_ascii_digit()) {
        Some(format!("{}-{}-{}", &s[0..4], &s[4..6], &s[6..8]))
    } else if !s.is_empty() {
        Some(s)
    } else {
        None
    }
}

/// Có đúng cả từ, không phải mảnh của từ khác ("aura" nằm trong "restaurant").
fn contains_words(text: &str, words: &str) -> bool {
    text.match_indices(words).any(|(i, _)| {
        let edge = |c: Option<char>| c.map_or(true, |c| !c.is_alphanumeric());
        edge(text[..i].chars().next_back()) && edge(text[i + words.len()..].chars().next())
    })
}

/// Vài gói MSI khai lệnh gỡ là `/I{mã}`, chạy lên lại ra màn sửa chữa; đổi sang `/X` để gỡ thật.
fn effective_uninstall_command(raw: &str, is_msi: bool) -> String {
    let fix = || {
        let (exe, args) = split_uninstall_cmd(raw).filter(|_| is_msi)?;
        let file = exe.rsplit('\\').next()?.to_lowercase();
        let rest = args.strip_prefix("/I").or_else(|| args.strip_prefix("/i"))?.trim_start();
        (matches!(file.as_str(), "msiexec" | "msiexec.exe") && rest.starts_with('{'))
            .then(|| format!("{exe} /X{rest}"))
    };
    fix().unwrap_or_else(|| raw.to_string())
}

fn classify_win32_tag(
    name: &str,
    publisher: &str,
    size_bytes: u64,
    install_date: Option<&str>,
) -> (String, Option<String>) {
    let combined = format!("{} {}", name.to_lowercase(), publisher.to_lowercase());

    let mentions = |k: &&str| contains_words(&combined, k);
    let rgb_keywords = [
        "aura",
        "armoury crate",
        "rgb fusion",
        "gigabyte control center",
        "msi center",
        "dragon center",
        "mystic light",
        "corsair icue",
        "razer synapse",
        "razer chroma",
        "razer cortex",
        "logitech g hub",
        "steelseries gg",
        "nzxt cam",
        "l-connect",
        "nahimic",
        "sonic studio",
        "patriot viper rgb",
        "polychrome",
    ];
    if rgb_keywords.iter().any(mentions) {
        return (
            "rgb_hardware".to_string(),
            Some(
                tr!(
                    "Phần mềm điều khiển RGB/phần cứng — thường chạy nhiều dịch vụ nền nặng",
                    "RGB/hardware control software. Often runs several heavy background services"
                ),
            ),
        );
    }

    let conflict_keywords = [
        "mcafee",
        "norton",
        "avast",
        "avg antivirus",
        "ccleaner",
        "driver booster",
        "iobit",
        "advanced systemcare",
        "bytefence",
        "segurazo",
    ];
    if conflict_keywords.iter().any(mentions) {
        return (
            "conflict".to_string(),
            Some(
                tr!(
                    "Có thể xung đột với Windows Defender hoặc chạy tác vụ nền quảng cáo",
                    "May conflict with Windows Defender or run ads in the background"
                ),
            ),
        );
    }

    let heavy_threshold: u64 = 1500 * 1024 * 1024; // ~1.5 GB
    if size_bytes >= heavy_threshold {
        return (
            "old_or_heavy".to_string(),
            Some(tr!("Chiếm nhiều chỗ", "Takes a lot of space")),
        );
    }

    if let Some(date_str) = install_date {
        if let Some(year_str) = date_str.get(0..4) {
            if let Ok(year) = year_str.parse::<i32>() {
                let current_year = Local::now().year();
                if current_year - year >= 3 && year >= 2005 {
                    return (
                        "old_or_heavy".to_string(),
                        Some(tr!(
                            "Đã cài từ năm {year} — kiểm tra xem còn sử dụng không",
                            "Installed in {year}. Check whether you still use it"
                        )),
                    );
                }
            }
        }
    }

    ("normal".to_string(), None)
}

fn read_uninstall_string(app_key: HKEY) -> Option<String> {
    let raw = reg_query_string(app_key, "UninstallString")?;
    let is_msi = reg_query_dword(app_key, "WindowsInstaller") == Some(1);
    Some(effective_uninstall_command(raw.trim(), is_msi)).filter(|s| !s.is_empty())
}

fn scan_uninstall_hive(
    root: HKEY,
    scope_label: &str,
    subkey: &str,
    access: u32,
    launches: &last_used::Launches,
    seen: &mut HashSet<String>,
    out: &mut Vec<Win32App>,
) {
    let Some(parent) = reg_open_key(root, subkey, access) else {
        return;
    };
    for key_name in reg_enum_subkeys(parent.0) {
        let full_sub = format!("{subkey}\\{key_name}");
        let Some(app_key) = reg_open_key(root, &full_sub, access) else {
            continue;
        };

        // Skip SystemComponent == 1
        if reg_query_dword(app_key.0, "SystemComponent").unwrap_or(0) == 1 {
            continue;
        }
        // Skip child patches/updates
        if reg_query_string(app_key.0, "ParentKeyName")
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false)
        {
            continue;
        }
        if let Some(rel) = reg_query_string(app_key.0, "ReleaseType") {
            let rl = rel.to_lowercase();
            if rl.contains("update") || rl.contains("hotfix") {
                continue;
            }
        }

        let Some(display_name) = reg_query_string(app_key.0, "DisplayName")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        else {
            continue;
        };

        if is_core_runtime_or_redist(&display_name) {
            continue;
        }

        let uninstall_string = read_uninstall_string(app_key.0).unwrap_or_default();
        if uninstall_string.is_empty() {
            continue;
        }

        let version = reg_query_string(app_key.0, "DisplayVersion")
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let dedup_key = format!("{}::{}", display_name.to_lowercase(), version.to_lowercase());
        if !seen.insert(dedup_key) {
            continue;
        }

        let publisher = reg_query_string(app_key.0, "Publisher")
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| tr!("Không rõ", "Unknown"));
        let install_date = format_install_date(reg_query_string(app_key.0, "InstallDate"));
        let size_kb = reg_query_dword(app_key.0, "EstimatedSize").unwrap_or(0) as u64;
        let size_bytes = size_kb.saturating_mul(1024);
        let quiet_uninstall_string = reg_query_string(app_key.0, "QuietUninstallString")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let (tag, tag_reason) =
            classify_win32_tag(&display_name, &publisher, size_bytes, install_date.as_deref());

        let icon = reg_query_string(app_key.0, "DisplayIcon").unwrap_or_default();
        let folder = reg_query_string(app_key.0, "InstallLocation").unwrap_or_default();
        out.push(Win32App {
            id: format!("{scope_label}::{key_name}"),
            work_related: is_work_app(&display_name, &uninstall_string),
            uninstaller_missing: force_remove::is_offered(&display_name, &uninstall_string),
            last_used: launches.last_used(&display_name, &icon, &folder),
            icon_source: source::icon_source(&display_name, &icon, &folder, &uninstall_string),
            name: display_name,
            publisher,
            version,
            install_date,
            size_bytes,
            uninstall_string,
            quiet_uninstall_string,
            tag,
            tag_reason,
        });
    }
}

/// Thư mục cài của phần mềm có trong danh sách ứng dụng (chữ thường, không có `\` ở cuối). Phần mềm mà
/// tệp gỡ đã mất thì không tính, để người dùng còn xóa tay được. Chỗ vốn đã khóa cũng bỏ qua, nên một
/// tệp gỡ nằm lẻ trong Downloads hay gốc ổ đĩa không khóa cả thư mục đó.
pub fn installed_folders() -> Vec<String> {
    let mut found = HashSet::new();
    for (_, root, subkey, access) in UNINSTALL_HIVES {
        let Some(parent) = reg_open_key(root, subkey, access) else {
            continue;
        };
        for key_name in reg_enum_subkeys(parent.0) {
            let Some(app) = reg_open_key(root, &format!("{subkey}\\{key_name}"), access) else {
                continue;
            };
            let location = reg_query_string(app.0, "InstallLocation").unwrap_or_default();
            found.extend(install_folders_of(&location, &read_uninstall_string(app.0).unwrap_or_default()));
        }
    }
    found.into_iter().collect()
}

fn install_folders_of(location: &str, uninstall: &str) -> Vec<String> {
    if uninstall.is_empty() {
        return Vec::new();
    }
    let uninstaller = command_exe(uninstall).map(PathBuf::from);
    if uninstaller.as_ref().is_some_and(|exe| !exe.is_file()) {
        return Vec::new();
    }
    let own_dir = uninstaller.and_then(|exe| exe.parent().map(Path::to_path_buf));
    [Some(PathBuf::from(location.trim().trim_matches('"').to_lowercase())), own_dir]
        .into_iter()
        .flatten()
        .filter(|dir| dir.is_dir() && !dir.ends_with("temp") && !is_excluded_or_protected(dir))
        .map(|dir| dir.to_string_lossy().trim_end_matches('\\').to_string())
        .collect()
}

pub fn list_win32_apps() -> Result<Vec<Win32App>, String> {
    let launches = last_used::read_launches();
    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    for (label, root, subkey, access) in UNINSTALL_HIVES {
        scan_uninstall_hive(root, label, subkey, access, &launches, &mut seen, &mut apps);
    }

    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(apps)
}

/// Splits an uninstall command line into `(executable, arguments)` safely.
pub fn split_uninstall_cmd(cmd: &str) -> Option<(String, String)> {
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Some(rest) = trimmed.strip_prefix('"') {
        let end_quote = rest.find('"')?;
        let exe = rest[..end_quote].trim().to_string();
        if exe.is_empty() {
            return None;
        }
        let args = rest[end_quote + 1..].trim().to_string();
        return Some((exe, args));
    }

    // Unquoted path: try splitting after known executable extensions first (handles unquoted paths with spaces)
    let lower = trimmed.to_lowercase();
    for ext in [".exe", ".msi", ".bat", ".cmd"] {
        if let Some(idx) = lower.find(ext) {
            let end = idx + ext.len();
            let next_char = trimmed.as_bytes().get(end).copied();
            if next_char.is_none() || next_char == Some(b' ') || next_char == Some(b'\t') {
                let exe = trimmed[..end].trim().to_string();
                let args = trimmed[end..].trim().to_string();
                if !exe.is_empty() {
                    return Some((exe, args));
                }
            }
        }
    }

    // Fallback: split on first whitespace
    match trimmed.split_once(char::is_whitespace) {
        Some((exe, args)) => Some((exe.trim().to_string(), args.trim().to_string())),
        None => Some((trimmed.to_string(), String::new())),
    }
}

// ==================== UWP / Microsoft Store Apps ====================

fn is_protected_uwp_app(name: &str) -> bool {
    let lower = name.to_lowercase();
    let protected = [
        "microsoft.windowsstore",
        "microsoft.windowscalculator",
        "microsoft.windowsnotepad",
        "microsoft.windows.photos",
        "microsoft.paint",
        "microsoft.windowsterminal",
        "microsoft.screensketch",
        "microsoft.desktopappinstaller",
        "microsoft.storepurchaseapp",
        "microsoft.secHealthui",
        "microsoft.sechealthui",
        "canonicalgrouplimited",
        "ubuntu",
        "wsl",
        "nvidiacorp",
        "realtek",
        "intel",
        "amd",
        "heifimageextension",
        "vp9videoextensions",
        "webpimageextension",
        "av1videoextension",
        "mpeg2videoextension",
        "rawimageextension",
        "vclibs",
        "ui.xaml",
        "net.native",
        "windowsappruntime",
    ];
    protected.iter().any(|p| lower.contains(p))
}

fn classify_uwp_bloat(name: &str) -> (String, bool, Option<String>) {
    if is_protected_uwp_app(name) {
        return (friendly_uwp_name(name), false, None);
    }

    let lower = name.to_lowercase();
    let exact_rules: &[(&str, &str, &str)] = &[
        (
            "microsoft.yourphone",
            trs!("Phone Link (Liên kết điện thoại)", "Phone Link"),
            trs!(
                "Chạy nền thường xuyên nếu bạn không đồng bộ điện thoại với PC",
                "Often runs in the background, not needed if you do not link a phone to this PC"
            ),
        ),
        (
            "microsoftwindows.crossdevice",
            "Cross Device Experience Host",
            trs!(
                "Dịch vụ đồng bộ thiết bị chéo chạy nền không cần thiết",
                "Syncs with your other devices in the background, usually not needed"
            ),
        ),
        (
            "microsoft.549981c3f5f10",
            "Cortana",
            trs!("Trợ lý Cortana đã ngừng hỗ trợ trên Windows", "Cortana is no longer supported on Windows"),
        ),
        (
            "microsoft.windowsmaps",
            trs!("Windows Maps (Bản đồ)", "Windows Maps"),
            trs!("Ứng dụng bản đồ mặc định ít dùng trên máy tính", "Built-in maps app, rarely used on a PC"),
        ),
        (
            "microsoft.bingweather",
            trs!("MSN Weather (Thời tiết)", "MSN Weather"),
            trs!("Ứng dụng thời tiết/tin tức tích hợp sẵn chạy nền", "Built-in weather and news app that runs in the background"),
        ),
        (
            "microsoft.bingnews",
            trs!("Microsoft News (Tin tức)", "Microsoft News"),
            trs!("Ứng dụng tin tức cài sẵn trên Windows", "News app that comes with Windows"),
        ),
        (
            "microsoft.microsoftsolitairecollection",
            "Microsoft Solitaire Collection",
            trs!("Game xếp bài cài sẵn kèm quảng cáo", "Built-in card game with ads"),
        ),
        (
            "microsoft.mixedreality.portal",
            "Mixed Reality Portal",
            trs!(
                "Chỉ cần thiết nếu bạn sử dụng kính thực tế ảo Windows MR",
                "Only needed if you use a Windows Mixed Reality headset"
            ),
        ),
        (
            "microsoft.microsoft3dviewer",
            "3D Viewer",
            trs!("Trình xem mô hình 3D cài sẵn ít sử dụng", "Built-in 3D model viewer, rarely used"),
        ),
        (
            "microsoft.print3d",
            "Print 3D",
            trs!("Công cụ in 3D mặc định ít sử dụng", "Built-in 3D printing tool, rarely used"),
        ),
        (
            "microsoft.gethelp",
            trs!("Get Help (Nhận trợ giúp)", "Get Help"),
            trs!("Ứng dụng hỗ trợ trực tuyến cài sẵn của Microsoft", "Microsoft's built-in online support app"),
        ),
        (
            "microsoft.getstarted",
            trs!("Microsoft Tips (Mẹo Windows)", "Microsoft Tips"),
            trs!("Ứng dụng giới thiệu tính năng Windows cho người mới", "Introduces Windows features to new users"),
        ),
        (
            "microsoft.windowsfeedbackhub",
            trs!("Feedback Hub (Trung tâm phản hồi)", "Feedback Hub"),
            trs!("Ứng dụng gửi phản hồi lỗi cho Microsoft", "Sends problem reports to Microsoft"),
        ),
        (
            "microsoft.wallet",
            "Microsoft Pay / Wallet",
            trs!("Ví thanh toán Microsoft ít dùng tại Việt Nam", "Microsoft payment wallet, rarely used"),
        ),
        (
            "dtsinc.dtssoundunbound",
            "DTS Sound Unbound",
            trs!(
                "Ứng dụng âm thanh hãng cài sẵn kèm khuyến mãi mua bản quyền",
                "Preinstalled audio app that promotes a paid license"
            ),
        ),
        (
            "ksystemsharehostenus",
            "KSystemShareHost",
            trs!("Thành phần chia sẻ/OEM cài sẵn không cần thiết", "Preinstalled sharing/OEM component, not needed"),
        ),
    ];

    for (pkg, label, reason) in exact_rules {
        if lower == *pkg {
            return (label.to_string(), true, Some(reason.to_string()));
        }
    }

    // Hai gói này lo phần đăng nhập cho nhiều trò chơi (Minecraft...), không riêng ứng dụng Xbox.
    if matches!(lower.as_str(), "microsoft.xboxidentityprovider" | "microsoft.xbox.tcui") {
        return (friendly_uwp_name(name), false, None);
    }
    if lower.starts_with("microsoft.xbox") {
        return (
            friendly_uwp_name(name),
            true,
            Some(tr!(
                "Thành phần Xbox / Game Overlay — an toàn để gỡ nếu không dùng Xbox App",
                "Xbox / Game Overlay component. Safe to remove if you do not use the Xbox app"
            )),
        );
    }

    if lower.starts_with("a-volute.") {
        return (
            friendly_uwp_name(name),
            true,
            Some(tr!(
                "Ứng dụng hiệu ứng âm thanh Nahimic/A-Volute cài sẵn OEM",
                "Preinstalled Nahimic/A-Volute audio effects app from the PC maker"
            )),
        );
    }

    (friendly_uwp_name(name), false, None)
}

fn friendly_uwp_name(raw: &str) -> String {
    let parts: Vec<&str> = raw.split('.').filter(|p| !p.is_empty()).collect();
    // Đuôi như "Stable", "5", "0-x64" không cho biết là ứng dụng gì
    let vague = |p: &str| {
        !p.chars().any(char::is_lowercase)
            || p.contains("-x")
            || ["stable", "source", "main", "singleton", "client", "app", "desktop"]
                .contains(&p.to_lowercase().as_str())
    };
    match parts.as_slice() {
        [] | [_] => raw.to_string(),
        [.., tail] if !vague(tail) => tail.to_string(),
        [_, rest @ ..] => rest.join(" "),
    }
}

/// Thành phần chạy nền cho ứng dụng khác, không phải ứng dụng: gỡ là ứng dụng khác hỏng.
fn is_store_runtime(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.contains(".winappruntime.") || lower == "microsoft.winget.source"
}

pub fn list_uwp_apps() -> Result<Vec<UwpApp>, String> {
    let script = r#"
$pkgs = Get-AppxPackage -ErrorAction SilentlyContinue | Where-Object {
    -not $_.IsFramework -and -not $_.NonRemovable -and -not $_.IsResourcePackage
} | ForEach-Object {
    [PSCustomObject]@{
        name = [string]$_.Name
        packageFullName = [string]$_.PackageFullName
        publisher = if ($_.Publisher) { [string]$_.Publisher } else { '' }
        version = if ($_.Version) { [string]$_.Version } else { '' }
        installLocation = [string]$_.InstallLocation
    }
}
@($pkgs) | ConvertTo-Json -Depth 3 -Compress
"#;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct RawUwp {
        name: String,
        package_full_name: String,
        publisher: String,
        version: String,
        #[serde(default)]
        install_location: String,
    }

    let out = run_powershell(script)?;
    if out.is_empty() || out == "null" {
        return Ok(Vec::new());
    }
    let val: serde_json::Value = serde_json::from_str(&out)
        .map_err(|e| tr!("Không phân tích được danh sách ứng dụng UWP: {e}", "Could not read the list of Store apps: {e}"))?;
    let raw_list: Vec<RawUwp> = if val.is_array() {
        serde_json::from_value(val).unwrap_or_default()
    } else if val.is_object() {
        serde_json::from_value::<RawUwp>(val)
            .map(|x| vec![x])
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    let mut apps: Vec<UwpApp> = raw_list
        .into_par_iter()
        .filter(|r| !is_store_runtime(&r.name))
        .map(|r| {
            let (friendly_label, is_recommended_bloat, bloat_reason) = classify_uwp_bloat(&r.name);
            let (icon_source, icon_color) = source::store_logo(&r.install_location).unwrap_or_default();
            UwpApp {
                name: r.name,
                package_full_name: r.package_full_name,
                publisher: r.publisher,
                version: r.version,
                friendly_label,
                is_recommended_bloat,
                bloat_reason,
                icon_source,
                icon_color,
            }
        })
        .collect();

    apps.sort_by(|a, b| {
        b.is_recommended_bloat
            .cmp(&a.is_recommended_bloat)
            .then_with(|| a.friendly_label.to_lowercase().cmp(&b.friendly_label.to_lowercase()))
    });

    Ok(apps)
}

pub fn remove_uwp_apps(package_names: Vec<String>) -> Result<UwpRemoveResult, String> {
    if package_names.is_empty() {
        return Ok(UwpRemoveResult {
            removed: Vec::new(),
            failed: Vec::new(),
        });
    }

    let listed: HashSet<String> =
        list_uwp_apps()?
            .into_iter()
            .flat_map(|app| [app.name.to_lowercase(), app.package_full_name.to_lowercase()])
            .collect();
    let mut removed = Vec::new();
    let mut failed = Vec::new();

    for raw in package_names {
        let pkg = raw.trim().to_string();
        if pkg.is_empty() {
            continue;
        }
        // Chặn cả ký tự đại diện như `*`, thứ mà Get-AppxPackage hiểu là "mọi gói".
        if !listed.contains(&pkg.to_lowercase()) {
            failed.push(UwpRemoveFailure {
                name: pkg,
                error: tr!("Không có trong danh sách ứng dụng vừa đọc", "Not in the app list that was just read"),
            });
            continue;
        }
        if is_protected_uwp_app(&pkg) {
            failed.push(UwpRemoveFailure {
                name: pkg,
                error: tr!(
                    "Ứng dụng hệ thống thiết yếu được bảo vệ, không cho phép gỡ",
                    "Protected system app that Windows needs. It cannot be removed"
                ),
            });
            continue;
        }

        let ps = format!(
            r#"
$ErrorActionPreference = 'Stop'
$target = {pkg}
$found = Get-AppxPackage -Name $target -ErrorAction SilentlyContinue
if (-not $found) {{
    $found = Get-AppxPackage -ErrorAction SilentlyContinue | Where-Object {{ $_.PackageFullName -eq $target }}
}}
if (-not $found) {{
    throw ({not_found} + $target)
}}
$found | Remove-AppxPackage -ErrorAction Stop
"#,
            pkg = ps_quote(&pkg),
            not_found = ps_quote(trs!("Không tìm thấy gói ", "Package not found: "))
        );

        match run_powershell_timeout(&ps, std::time::Duration::from_secs(300)) {
            Ok(_) => removed.push(pkg),
            Err(err) => failed.push(UwpRemoveFailure {
                name: pkg,
                error: err,
            }),
        }
    }

    Ok(UwpRemoveResult { removed, failed })
}

// ==================== App Leftover Scanner (Revo Pro style) ====================

const LEFTOVER_MIN_SIZE_BYTES: u64 = 100 * 1024; // 100 KB

const KNOWN_UNINSTALLED_VENDORS: &[&str] = &[
    "razer",
    "gigabyte",
    "aorus",
    "piriform",
    "ccleaner",
    "gologin",
    "multilogin",
    "riot games",
    "patriot",
    "dts",
    "a-volute",
    "sonic studio",
    "nahimic",
    "mcafee",
    "norton",
    "avast",
    "iobit",
];

fn normalize_app_token(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

pub fn is_safe_whitelisted_leftover_folder(folder_name: &str) -> bool {
    let lower = folder_name.trim().to_lowercase();
    if lower.is_empty() {
        return true;
    }
    // Skip dot-folders, GUID caches, Windows USO/regid folders
    if lower.starts_with('.')
        || (lower.starts_with('{') && lower.ends_with('}'))
        || lower.starts_with("regid.")
        || lower.starts_with("uso")
        || lower.starts_with("microsoft")
        || lower.starts_with("windows")
        || lower.starts_with("pnpm-")
    {
        return true;
    }

    const SAFE_WHITELIST: &[&str] = &[
        "microsoft",
        "windows",
        "temp",
        "tmp",
        "packages",
        "programs",
        "nvidia",
        "nvidia corporation",
        "intel",
        "amd",
        "realtek",
        "google",
        "anthropic",
        "anthropicclaude",
        "claude",
        "antigravity",
        "openai",
        "codex",
        "cursor",
        "code",
        "vscode",
        "git",
        "githubdesktop",
        "node",
        "npm",
        "npm-cache",
        "pnpm",
        "pnpm-cache",
        "pnpm-store",
        "pip",
        "uv",
        "python",
        "rustup",
        "cargo",
        "nuget",
        "ms-playwright",
        "corsair",
        "logitech",
        "lghub",
        "zalo",
        "zalodata",
        "telegram desktop",
        "tailscale",
        "wireguard",
        "laragon",
        "unikey",
        "lightshot",
        "obs-studio",
        "syssweep",
        "d3dscache",
        "elevateddiagnostics",
        "connecteddevicesplatform",
        "comms",
        "publishers",
        "speech",
        "squirreltemp",
        "crashdumps",
        "package cache",
        "ssh",
        "docker",
        "wsl",
        "winget",
        "fancontrol",
        "apple",
        "apple computer",
        "kingsoft",
        "capcut",
        "tiktok live studio",
        "ultraviewer",
        "vb",
        "winrar",
        "notepad++",
        "vlc",
        "videolan",
        "localsend",
        "application data",
        "desktop",
        "documents",
        "start menu",
        "templates",
        "fontconfig",
        "iconcache",
        "mozilla",
        "bravesoftware",
        "coccoc",
        "chromium",
        "yarn",
        "bun",
        "deno",
        "go",
        "golang",
        "java",
        "oracle",
        "jetbrains",
        "steam",
        "discord",
        "spotify",
        "7-zip",
        "everything",
        "powertoys",
        "windsurf",
        "ollama",
        "huggingface",
        "cache",
        "caches",
        "logs",
        "cef",
        "webview2",
        "ebwebview",
        "default",
        "public",
        "all users",
        "program files",
        "common files",
        "installshield installation information",
        "windowsapps",
    ];

    // So cả dạng bỏ dấu gạch, dấu cách: "OBS Studio" và "obs-studio" là một ứng dụng
    let norm = normalize_app_token(&lower);
    norm.contains("syssweep")
        || SAFE_WHITELIST
            .iter()
            .any(|w| lower == *w || normalize_app_token(w) == norm)
}

pub fn is_known_vendor_leftover_hint(folder_name: &str) -> bool {
    let lower = folder_name.trim().to_lowercase();
    KNOWN_UNINSTALLED_VENDORS
        .iter()
        .any(|kw| match kw.len() {
            // Từ ngắn như "dts" dễ trùng giữa một tên khác, chỉ nhận khi đứng riêng
            0..=4 => lower.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == *kw),
            _ => lower.contains(kw),
        })
}

const LEFTOVER_RECENT_DAYS: u64 = 90;

struct FolderUsage {
    size_bytes: u64,
    file_count: u64,
    newest: Option<SystemTime>,
}

fn measure_folder_usage(dir: &Path) -> FolderUsage {
    let mut usage = FolderUsage {
        size_bytes: 0,
        file_count: 0,
        newest: None,
    };
    let mut pending = vec![dir.to_path_buf()];
    while let Some(current) = pending.pop() {
        let Ok(rd) = fs::read_dir(&current) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            let Ok(md) = fs::symlink_metadata(&path) else {
                continue;
            };
            if is_reparse_point(&md) {
                continue;
            }
            if md.is_dir() {
                pending.push(path);
            } else if md.is_file() {
                usage.size_bytes = usage.size_bytes.saturating_add(md.len());
                usage.file_count += 1;
                usage.newest = usage.newest.max(md.modified().ok());
            }
        }
    }
    usage
}

/// Vừa được ghi trong ngần này ngày thì có phần mềm đang chạy dùng nó, không phải còn sót.
const LEFTOVER_ALIVE_DAYS: u64 = 7;

fn is_recent(newest: Option<SystemTime>, now: SystemTime, days: u64) -> bool {
    newest.is_some_and(|t| now.duration_since(t).map_or(true, |age| age.as_secs() < days * 86_400))
}

/// Các đường dẫn cho thấy một thư mục còn được dùng: tiến trình đang chạy, mọi biến môi trường
/// (PATH, ANDROID_HOME, ChocolateyInstall...), và tệp chạy còn tồn tại mà dịch vụ, mục khởi động,
/// lịch chạy hay lối tắt trỏ tới. Lối tắt cũ trỏ tới tệp đã mất thì không tính. Tính cả tệp của
/// trình điều khiển: có phần mềm để trình điều khiển trong ProgramData (CPUID đi kèm iCUE).
///
/// `with_shortcuts`: lối tắt có tính là đang dùng không. Lúc xóa hẳn một phần mềm thì không, vì lối
/// tắt của chính nó cũng bị xóa theo.
fn collect_in_use_paths(with_shortcuts: bool) -> Result<Vec<String>, String> {
    let mut paths: Vec<String> = std::env::vars_os()
        .flat_map(|(_, v)| {
            v.to_string_lossy()
                .split(';')
                .map(|s| s.trim().trim_matches('"').to_lowercase())
                .collect::<Vec<_>>()
        })
        .collect();
    // Không hỏi được Windows thì báo lỗi, không đoán bừa rằng không ai dùng
    let out = run_powershell(
        r#"
Get-CimInstance Win32_Process | Where-Object ExecutablePath | ForEach-Object { 'P|' + $_.ExecutablePath }
Get-CimInstance Win32_SystemDriver | Where-Object PathName | ForEach-Object { 'P|' + ($_.PathName -replace '^\\\?\?\\', '') }
$cmds = @(Get-CimInstance Win32_Service | ForEach-Object PathName) +
  @(Get-CimInstance Win32_StartupCommand | ForEach-Object Command) +
  @(Get-ScheduledTask | ForEach-Object { $_.Actions } | ForEach-Object Execute)
$dirs = 'Programs','CommonPrograms','DesktopDirectory','CommonDesktopDirectory' | ForEach-Object { [Environment]::GetFolderPath($_) }
$dirs += Join-Path $env:APPDATA 'Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar'
$shell = New-Object -ComObject WScript.Shell
$links = @(Get-ChildItem -LiteralPath ($dirs | Where-Object { $_ -and (Test-Path -LiteralPath $_) }) -Filter *.lnk -Recurse -ErrorAction SilentlyContinue |
  ForEach-Object { $shell.CreateShortcut($_.FullName).TargetPath })
$cmds | Where-Object { $_ } | ForEach-Object { 'C|' + [Environment]::ExpandEnvironmentVariables($_) } | Sort-Object -Unique
$links | Where-Object { $_ } | ForEach-Object { 'L|' + [Environment]::ExpandEnvironmentVariables($_) } | Sort-Object -Unique
"#,
    )?;
    for line in out.lines().map(str::trim) {
        if let Some(path) = line.strip_prefix("P|") {
            paths.push(path.to_lowercase());
        } else if let Some(exe) = line.strip_prefix("C|").or(line.strip_prefix("L|").filter(|_| with_shortcuts)).and_then(command_exe) {
            if Path::new(&exe).is_file() {
                paths.push(exe);
            }
        }
    }
    paths.retain(|p| p.contains(":\\"));
    Ok(paths)
}

/// Phần mềm để dữ liệu dưới tên hãng, còn tệp chạy mang tên khác: (tên thư mục, dấu hiệu ở tệp chạy).
const RENAMED_VENDORS: &[(&str, &str)] = &[("a-volute", "nahimic"), ("a-volute", "sonicstudio")];

fn folder_is_in_use(folder: &Path, in_use: &[String]) -> bool {
    let dir = folder.to_string_lossy().to_lowercase();
    let renamed = RENAMED_VENDORS
        .iter()
        .any(|(name, sign)| dir.ends_with(&format!("\\{name}")) && in_use.iter().any(|p| p.contains(sign)));
    if renamed {
        return true;
    }
    let prefix = format!("{dir}\\");
    in_use.iter().any(|p| *p == dir || p.starts_with(&prefix))
}

fn collect_all_installed_registry_tokens(
    root: HKEY,
    subkey: &str,
    access: u32,
    tokens: &mut Vec<String>,
) {
    let Some(parent) = reg_open_key(root, subkey, access) else {
        return;
    };
    for key_name in reg_enum_subkeys(parent.0) {
        let full_sub = format!("{subkey}\\{key_name}");
        let Some(app_key) = reg_open_key(root, &full_sub, access) else {
            continue;
        };
        for field in ["DisplayName", "Publisher", "InstallLocation"] {
            if let Some(val) = reg_query_string(app_key.0, field) {
                let norm = normalize_app_token(&val);
                if norm.len() >= 3 {
                    tokens.push(norm);
                }
                // Also collect individual words >= 3 chars (e.g. "Adobe Acrobat" -> "adobe", "acrobat")
                for part in val.split(|c: char| !c.is_ascii_alphanumeric()) {
                    let pnorm = part.to_ascii_lowercase();
                    if pnorm.len() >= 3
                        && !matches!(
                            pnorm.as_str(),
                            "inc"
                                | "llc"
                                | "ltd"
                                | "corp"
                                | "corporation"
                                | "software"
                                | "systems"
                                | "technologies"
                                | "technology"
                                | "program"
                                | "files"
                                | "app"
                                | "apps"
                                | "the"
                                | "for"
                                | "and"
                                | "x64"
                                | "x86"
                                | "win32"
                                | "win64"
                                | "windows"
                                | "setup"
                                | "installer"
                                | "version"
                                | "runtime"
                                | "update"
                                | "service"
                                | "client"
                                | "desktop"
                                | "studio"
                                | "pro"
                                | "free"
                                | "edition"
                        )
                    {
                        tokens.push(pnorm);
                    }
                }
            }
        }
    }
}

fn folder_matches_installed_apps(folder_name: &str, installed_tokens: &HashSet<String>) -> bool {
    let norm = normalize_app_token(folder_name);
    if norm.len() < 3 {
        return true; // Too short/ambiguous to flag safely
    }
    if installed_tokens.contains(&norm) {
        return true;
    }
    // Check substring relationship for sufficiently specific names (>= 4 chars)
    if norm.len() >= 4 {
        for tok in installed_tokens {
            if tok.len() >= 4 && (tok.contains(&norm) || norm.contains(tok)) {
                return true;
            }
        }
    }
    false
}

pub fn scan_app_leftovers() -> Result<LeftoverScanResult, String> {
    // 1. Gather all installed Win32 (including runtimes/system components) & UWP tokens
    let mut raw_tokens = Vec::new();
    let subkey = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    collect_all_installed_registry_tokens(
        HKEY_LOCAL_MACHINE,
        subkey,
        KEY_READ | KEY_WOW64_64KEY,
        &mut raw_tokens,
    );
    collect_all_installed_registry_tokens(
        HKEY_LOCAL_MACHINE,
        subkey,
        KEY_READ | KEY_WOW64_32KEY,
        &mut raw_tokens,
    );
    collect_all_installed_registry_tokens(
        HKEY_CURRENT_USER,
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
        KEY_READ,
        &mut raw_tokens,
    );

    if raw_tokens.is_empty() {
        return Err(
            tr!(
                "Không đọc được danh sách phần mềm đã cài nên không thể biết thư mục nào là tàn dư",
                "The list of installed apps could not be read, so SysSweep cannot tell which folders are leftovers"
            ),
        );
    }

    if let Ok(uwp_apps) = list_uwp_apps() {
        for u in uwp_apps {
            let n = normalize_app_token(&u.name);
            if n.len() >= 3 {
                raw_tokens.push(n);
            }
            let fl = normalize_app_token(&u.friendly_label);
            if fl.len() >= 3 {
                raw_tokens.push(fl);
            }
            for seg in u.name.split('.') {
                let s = normalize_app_token(seg);
                if s.len() >= 3 {
                    raw_tokens.push(s);
                }
            }
        }
    }

    let installed_tokens: HashSet<String> = raw_tokens.into_iter().collect();

    // 2. Collect top-level candidate directories from AppData\Local, AppData\Roaming, ProgramData
    let mut scan_roots: Vec<(&'static str, PathBuf)> = Vec::new();
    if let Some(local) = env_path("LOCALAPPDATA") {
        scan_roots.push(("AppData\\Local", local));
    }
    if let Some(roaming) = env_path("APPDATA") {
        scan_roots.push(("AppData\\Roaming", roaming));
    }
    if let Some(prog_data) = env_path("ProgramData") {
        scan_roots.push(("ProgramData", prog_data));
    }

    let in_use = collect_in_use_paths(true)?;
    let mut candidates: Vec<(&'static str, String, PathBuf)> = Vec::new();
    for (location, root) in scan_roots {
        let Ok(rd) = fs::read_dir(&root) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            if is_excluded_or_protected(&path) {
                continue;
            }
            let Ok(md) = fs::symlink_metadata(&path) else {
                continue;
            };
            if is_reparse_point(&md) || !md.is_dir() {
                continue;
            }
            let Some(folder_name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if is_safe_whitelisted_leftover_folder(folder_name) || is_work_data_folder(folder_name) {
                continue;
            }
            if folder_matches_installed_apps(folder_name, &installed_tokens) {
                continue;
            }
            if folder_is_in_use(&path, &in_use) {
                continue;
            }
            candidates.push((location, folder_name.to_string(), path));
        }
    }

    // 3. Measure sizes in parallel and apply threshold / known-vendor rules
    let now = SystemTime::now();
    let mut items: Vec<LeftoverItem> = candidates
        .into_par_iter()
        .filter_map(|(location, folder_name, path)| {
            if project_inside(&path).is_some() {
                return None;
            }
            let is_known_vendor = is_known_vendor_leftover_hint(&folder_name);
            let FolderUsage {
                size_bytes,
                file_count,
                newest,
            } = measure_folder_usage(&path);
            if !is_known_vendor && size_bytes <= LEFTOVER_MIN_SIZE_BYTES {
                return None;
            }
            if is_recent(newest, now, LEFTOVER_ALIVE_DAYS) {
                return None;
            }
            let reason = if is_known_vendor {
                tr!(
                    "Tên giống phần mềm hay để lại tàn dư, không thấy trong danh sách đã cài",
                    "Named like an app that often leaves folders behind, and not in the installed list"
                )
            } else {
                tr!(
                    "Không khớp tên phần mềm nào đã cài; vẫn có thể là dữ liệu của ứng dụng không cần cài đặt",
                    "Matches no installed app. It may still be data from a portable app"
                )
            };
            let id = format!("leftover::{}::{}", location, folder_name.to_lowercase());
            Some(LeftoverItem {
                id,
                folder_name,
                path: path.to_string_lossy().to_string(),
                location: location.to_string(),
                size_bytes,
                file_count,
                last_modified: newest.map(system_time_to_iso).unwrap_or_default(),
                reason,
                recently_used: is_recent(newest, now, LEFTOVER_RECENT_DAYS),
            })
        })
        .collect();

    // Thư mục có thể còn dùng xếp cuối
    items.sort_by(|a, b| {
        a.recently_used
            .cmp(&b.recently_used)
            .then_with(|| b.size_bytes.cmp(&a.size_bytes))
    });
    let total_bytes: u64 = items
        .iter()
        .fold(0u64, |acc, item| acc.saturating_add(item.size_bytes));

    Ok(LeftoverScanResult {
        scanned_at: now_iso(),
        total_bytes,
        items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_folders_need_a_working_uninstaller() {
        let dir = std::env::temp_dir().join(format!("syssweep-noi-cai-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let uninstaller = dir.join("go.exe");
        let command = format!("\"{}\" /currentuser", uninstaller.display());
        assert!(install_folders_of("", &command).is_empty(), "tệp gỡ đã mất");
        fs::write(&uninstaller, b"x").unwrap();
        assert_eq!(install_folders_of("", &command), [dir.to_string_lossy().to_lowercase()]);
        assert!(install_folders_of("", "").is_empty());
        assert!(install_folders_of(r"C:\", "winget uninstall x").is_empty(), "gốc ổ đĩa không bao giờ là nơi cài");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn test_split_uninstall_cmd_quoted_and_unquoted() {
        assert_eq!(
            split_uninstall_cmd(r#""C:\Program Files\My App\unins000.exe" /SILENT /NORESTART"#),
            Some((
                r"C:\Program Files\My App\unins000.exe".to_string(),
                "/SILENT /NORESTART".to_string()
            ))
        );
        assert_eq!(
            split_uninstall_cmd(r#""C:\App\uninstall.exe""#),
            Some((r"C:\App\uninstall.exe".to_string(), "".to_string()))
        );
        assert_eq!(
            split_uninstall_cmd("MsiExec.exe /I{1234-5678}"),
            Some(("MsiExec.exe".to_string(), "/I{1234-5678}".to_string()))
        );
        assert_eq!(
            split_uninstall_cmd(r"C:\Program Files\Old Tool\uninstall.exe /S"),
            Some((
                r"C:\Program Files\Old Tool\uninstall.exe".to_string(),
                "/S".to_string()
            ))
        );
        assert_eq!(split_uninstall_cmd("   "), None);
    }

    #[test]
    fn store_names_are_readable_and_runtimes_hidden() {
        for (raw, shown) in [
            ("Microsoft.MicrosoftEdge.Stable", "MicrosoftEdge Stable"),
            ("AppleInc.iTunes", "iTunes"),
            ("Microsoft.Windows.Photos", "Photos"),
            ("CanonicalGroupLimited.Ubuntu", "Ubuntu"),
        ] {
            assert_eq!(friendly_uwp_name(raw), shown);
        }
        assert!(is_store_runtime("MicrosoftCorporationII.WinAppRuntime.Main.1.5"));
        assert!(is_store_runtime("Microsoft.WinAppRuntime.DDLM.5001.373.1736.0-x6"));
        assert!(!is_store_runtime("AppleInc.iTunes"));
    }

    #[test]
    fn test_uwp_bloat_classification_protects_essentials() {
        let essentials = [
            "Microsoft.WindowsStore",
            "Microsoft.WindowsCalculator",
            "Microsoft.WindowsNotepad",
            "Microsoft.Windows.Photos",
            "Microsoft.Paint",
            "Microsoft.WindowsTerminal",
            "Microsoft.ScreenSketch",
            "CanonicalGroupLimited.Ubuntu22.04LTS",
            "NVIDIACorp.NVIDIAControlPanel",
            "RealtekSemiconductorCorp.RealtekAudioControl",
            "Microsoft.XboxIdentityProvider",
            "Microsoft.Xbox.TCUI",
        ];
        for pkg in essentials {
            let (_, is_bloat, _) = classify_uwp_bloat(pkg);
            assert!(!is_bloat, "Essential UWP app must NOT be marked bloat: {pkg}");
        }

        let bloats = [
            "Microsoft.YourPhone",
            "MicrosoftWindows.CrossDevice",
            "Microsoft.549981C3F5F10",
            "Microsoft.MicrosoftSolitaireCollection",
            "Microsoft.XboxGamingOverlay",
            "DTSInc.DTSSoundUnbound",
            "A-Volute.Nahimic",
        ];
        for pkg in bloats {
            let (_, is_bloat, reason) = classify_uwp_bloat(pkg);
            assert!(is_bloat, "Expected bloatware to be flagged: {pkg}");
            assert!(reason.is_some());
        }
    }

    #[test]
    fn tags_match_whole_words_only() {
        let tag = |name: &str| classify_win32_tag(name, "", 0, None).0;
        assert_eq!(tag("Restaurant Manager"), "normal");
        assert_eq!(tag("ASUS AURA Creator"), "rgb_hardware");
        assert_eq!(tag("Avast Free Antivirus"), "conflict");
    }

    #[test]
    fn msi_repair_commands_become_uninstall_commands() {
        let fixed = |raw| effective_uninstall_command(raw, true);
        assert_eq!(fixed("MsiExec.exe /I{12-34}"), "MsiExec.exe /X{12-34}");
        assert_eq!(fixed("msiexec /i {12-34} /qb"), "msiexec /X{12-34} /qb");
        for same in ["MsiExec.exe /X{12-34}", r#""C:\App\unins.exe" /I{12}"#, "MsiExec.exe /IC:\\a.msi", ""] {
            assert_eq!(fixed(same), same);
        }
        assert_eq!(effective_uninstall_command("MsiExec.exe /I{1}", false), "MsiExec.exe /I{1}");
    }

    #[test]
    fn test_leftover_safety_whitelist_protects_essentials_and_ai_tools() {
        let must_protect = [
            "Microsoft",
            "Windows",
            "Temp",
            "Packages",
            "NVIDIA",
            "Intel",
            "AMD",
            "Realtek",
            "Google",
            "AnthropicClaude",
            "Claude",
            "Antigravity",
            "Codex",
            "Cursor",
            "Code",
            "Git",
            "npm-cache",
            "pnpm-cache",
            "pip",
            "uv",
            "Python",
            "NuGet",
            "Zalo",
            "ZaloData",
            "Telegram Desktop",
            "Tailscale",
            "Laragon",
            "UniKey",
            "SysSweep",
            "CrashDumps",
            "Package Cache",
            "regid.1991-06.com.microsoft",
            "USOShared",
            ".cache",
            "{12345678-ABCD-1234-ABCD-1234567890AB}",
            "CapCut",
            "WinRAR",
            "VLC",
            "LocalSend",
        ];
        for name in must_protect {
            assert!(
                is_safe_whitelisted_leftover_folder(name),
                "Leftover whitelist MUST protect essential folder: {name}"
            );
        }

        let known_leftovers = [
            "Razer",
            "Gigabyte",
            "AORUS",
            "Piriform",
            "CCleaner",
            "GoLogin",
            "Riot Games",
            "Nahimic",
            "IObit",
        ];
        for name in known_leftovers {
            assert!(
                !is_safe_whitelisted_leftover_folder(name),
                "Known uninstalled vendor should not be in safety whitelist: {name}"
            );
            assert!(
                is_known_vendor_leftover_hint(name),
                "Expected known uninstalled vendor hint: {name}"
            );
        }
    }

    #[test]
    fn test_leftover_never_flags_own_or_renamed_folders() {
        for name in ["ObsStudio", "obs studio", "vn.baoanh.syssweep", "SysSweep", "OBS Studio"] {
            assert!(is_safe_whitelisted_leftover_folder(name), "{name}");
        }
        assert!(is_known_vendor_leftover_hint("DTS"));
        assert!(!is_known_vendor_leftover_hint("birdtsong"));
    }

    #[test]
    fn test_leftover_in_use_and_recent_detection() {
        let in_use = vec![
            r"c:\programdata\chocolatey\bin".to_string(),
            r"c:\users\a\appdata\local\android\sdk".to_string(),
        ];
        assert!(folder_is_in_use(Path::new(r"C:\ProgramData\chocolatey"), &in_use));
        assert!(folder_is_in_use(Path::new(r"C:\Users\A\AppData\Local\Android"), &in_use));
        assert!(!folder_is_in_use(Path::new(r"C:\ProgramData\choco"), &in_use));

        let now = SystemTime::now();
        let days = |n: u64| Some(now - std::time::Duration::from_secs(n * 86_400));
        assert!(is_recent(days(1), now, 90));
        assert!(!is_recent(days(91), now, 90));
        assert!(!is_recent(None, now, 90));

        // Trình điều khiển đang chạy nằm trong ProgramData; hãng để dữ liệu dưới tên khác tệp chạy
        let drivers = vec![
            r"c:\programdata\cpuid software\sdk\cr4eupsimtkak8".to_string(),
            r"c:\windows\system32\nahimicservice.exe".to_string(),
        ];
        assert!(folder_is_in_use(Path::new(r"C:\ProgramData\CPUID Software"), &drivers));
        assert!(folder_is_in_use(Path::new(r"C:\ProgramData\A-Volute"), &drivers));
        assert!(!folder_is_in_use(Path::new(r"C:\ProgramData\A-Volute"), &drivers[..1]));
    }
}

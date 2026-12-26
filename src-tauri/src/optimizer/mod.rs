pub mod cpu;
pub mod crashes;
pub mod drivers;
pub mod menus;
pub mod monitor;
pub mod process;
pub mod tweaks;
pub mod watch;
pub mod repair;

use crate::{tr, trs};
use crate::util::work::is_work_related;
use crate::util::{
    app_data_dir, command_target_missing, decimal, env_path, is_admin, now_iso, ps_quote, reg_create_key, reg_enum_string_values,
    reg_enum_subkeys, reg_open_key, reg_query_binary, reg_query_dword, reg_set_binary,
    run_command_hidden, run_powershell, run_powershell_timeout, to_wide_null, windows_dir, with_rollback, RollbackDraft,
    RollbackSnapshot, ServiceSnapshot, TaskBackupRef,
};
use chrono::DateTime;
use process::{classify_core_process, process_identity, CoreProcess, ProcessIdentity};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use windows_sys::Win32::System::Registry::{
    RegDeleteValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY,
    KEY_WOW64_64KEY,
};
use windows_sys::Win32::System::SystemInformation::{
    GetSystemInfo, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO,
};

/// Dịch vụ dừng hoặc chạy lại có thể chờ từng dịch vụ phụ thuộc.
const SERVICE_TIMEOUT: Duration = Duration::from_secs(300);

const SUB_PROCESSOR_GUID: &str = "54533251-82be-4824-96c1-47b60b740d00";
const PROCTHROTTLEMIN_GUID: &str = "893dee8e-2bef-41e0-89c6-b55d0929964c";
const PROCTHROTTLEMAX_GUID: &str = "bc5038f7-23e0-4960-96da-33abaf5935ec";
const HIGH_PERF_GUID: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
const ULTIMATE_PERF_GUID: &str = "e9a42b02-d5df-448d-aa00-03f14749eb61";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BootDiagnostics {
    pub last_boot_time: String,
    pub latest_welcome_seconds: Option<f64>,
    #[serde(default, deserialize_with = "crate::util::deserialize_vec_or_single")]
    pub welcome_history: Vec<WelcomeLogonEntry>,
    /// Lỗi trong 10 phút đầu sau khi bật máy.
    pub boot_errors: Vec<BootErrorEntry>,
    /// Ứng dụng sập, dịch vụ lỗi về sau: không phải lỗi khởi động.
    pub runtime_errors: Vec<BootErrorEntry>,
    /// `false`: Windows không cho đọc nhật ký, danh sách rỗng không có nghĩa là không có lỗi.
    pub events_readable: bool,
    pub temp_path: String,
    pub temp_acl_count: usize,
    #[serde(default, deserialize_with = "crate::util::deserialize_vec_or_single")]
    pub temp_orphaned_sids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WelcomeLogonEntry {
    pub timestamp: String,
    pub duration_seconds: f64,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BootErrorEntry {
    pub timestamp: String,
    pub log_name: String,
    pub event_id: u32,
    pub provider: String,
    pub message: String,
    pub related_service: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AclCleanResult {
    pub removed_count: usize,
    pub remaining_ace_count: usize,
    #[serde(default)]
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupItem {
    pub id: String,
    pub name: String,
    pub command: String,
    pub scope: String,
    pub enabled: bool,
    pub requires_admin: bool,
    pub category: String,
    /// `false`: chỉ liệt kê, SysSweep không bật/tắt được loại này.
    pub can_toggle: bool,
    /// Đang phục vụ dự án hoặc công cụ AI, lập trình.
    #[serde(default)]
    pub work_related: bool,
    /// Tệp chạy không còn trên máy.
    #[serde(default)]
    pub missing: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledTaskItem {
    pub task_path: String,
    pub task_name: String,
    pub state: String,
    pub enabled: bool,
    pub action: String,
    pub author: String,
    /// Tác vụ lưu mật khẩu tài khoản: xóa rồi thì phải tự nhập lại mật khẩu mới dựng lại được.
    #[serde(default)]
    pub needs_password: bool,
    /// Đang phục vụ dự án hoặc công cụ AI, lập trình.
    #[serde(default)]
    pub work_related: bool,
    /// Tệp chạy không còn trên máy.
    #[serde(default)]
    pub missing: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceItem {
    pub name: String,
    pub display_name: String,
    pub state: String,
    pub start_mode: String,
    pub path_name: String,
    pub is_error_prone: bool,
    pub note: Option<String>,
    /// Tên hiển thị của các dịch vụ đang chạy sẽ dừng theo nếu dừng dịch vụ này.
    pub running_dependents: Vec<String>,
    /// Đổi chế độ được nhưng không dừng được; `None` khi không có lỗi.
    pub stop_error: Option<String>,
    /// Đang phục vụ dự án hoặc công cụ AI, lập trình.
    #[serde(default)]
    pub work_related: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PowerPlanReport {
    pub plans: Vec<PowerPlanItem>,
    pub active_guid: String,
    pub min_processor_state_ac: u32,
    pub max_processor_state_ac: u32,
    pub high_idle_heat_warning: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PowerPlanItem {
    pub guid: String,
    pub name: String,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessMonitorReport {
    pub sampled_at: String,
    pub total_cpu_percent: f64,
    pub ram_used_gb: f64,
    pub ram_total_gb: f64,
    pub high_cpu_alert: Option<String>,
    pub processes: Vec<LiveProcessItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveProcessItem {
    pub pid: u32,
    pub name: String,
    pub cpu_percent: f64,
    pub ram_mb: f64,
    pub path: String,
    /// Rỗng khi Windows không cho đọc; tiến trình đó không dừng được từ đây.
    pub started_at: String,
    pub is_protected_system: bool,
    /// Mang tên tiến trình Windows nhưng tệp nằm sai chỗ.
    pub is_impostor: bool,
    /// Đang phục vụ dự án hoặc công cụ AI, lập trình.
    #[serde(default)]
    pub work_related: bool,
}

// ==================== Boot Diagnostics & Temp ACL ====================

const BOOT_WINDOW_MINUTES: i64 = 10;

/// Đặt `$lastBoot`, `$rawEvents`, `$eventsReadable`. Hai khoảng thời gian đọc riêng để hàng
/// chục lỗi về sau không đẩy lỗi lúc khởi động ra khỏi giới hạn số sự kiện.
pub(crate) const BOOT_EVENTS_PS: &str = r#"
$os = Get-CimInstance Win32_OperatingSystem -ErrorAction SilentlyContinue
$lastBoot = if ($os -and $os.LastBootUpTime) { $os.LastBootUpTime } else {
    (Get-Date).AddSeconds(-[Diagnostics.Stopwatch]::GetTimestamp() / [Diagnostics.Stopwatch]::Frequency)
}
$bootEnd = $lastBoot.AddMinutes(10)
$eventsReadable = $true
$rawEvents = New-Object System.Collections.ArrayList
$queries = @(
    @{ LogName = 'System'; Id = @(7000, 7023, 7034); StartTime = $lastBoot; EndTime = $bootEnd },
    @{ LogName = 'System'; Id = @(7000, 7023, 7034); StartTime = $bootEnd },
    @{ LogName = 'Application'; ProviderName = 'Application Error'; Id = 1000; StartTime = $lastBoot; EndTime = $bootEnd },
    @{ LogName = 'Application'; ProviderName = 'Application Error'; Id = 1000; StartTime = $bootEnd },
    @{ LogName = 'Application'; Id = 6006; StartTime = $lastBoot; EndTime = $bootEnd }
)
foreach ($query in $queries) {
    try {
        foreach ($ev in (Get-WinEvent -FilterHashtable $query -MaxEvents 25 -ErrorAction Stop)) {
            $msg = if ($ev.Message) { ($ev.Message -split "`r?`n")[0].Trim() } else { "Event ID $($ev.Id)" }
            if ($msg.Length -gt 240) { $msg = $msg.Substring(0, 240) + '...' }
            [void]$rawEvents.Add([PSCustomObject]@{
                timestamp = $ev.TimeCreated.ToString('o')
                logName = [string]$ev.LogName
                eventId = [int]$ev.Id
                provider = [string]$ev.ProviderName
                message = $msg
                relatedService = if ($ev.Properties.Count -gt 0) { [string]$ev.Properties[0].Value } else { $null }
            })
        }
    } catch {
        if ($_.FullyQualifiedErrorId -notlike 'NoMatching*') { $eventsReadable = $false }
    }
}
"#;

/// Tách lỗi lúc khởi động với sự cố về sau, mỗi bên mới nhất trước.
pub(crate) fn split_boot_events(
    events: Vec<BootErrorEntry>,
    last_boot: &str,
) -> (Vec<BootErrorEntry>, Vec<BootErrorEntry>) {
    let boot = DateTime::parse_from_rfc3339(last_boot).ok();
    // Nhiều phần mềm dùng lại hai số này cho việc khác; chỉ nhận đúng nguồn của Windows.
    let relevant = events.into_iter().filter(|e| match e.event_id {
        1000 => e.provider == "Application Error",
        6006 => e.provider.ends_with("Winlogon"),
        // Driver Wi-Fi của Intel ghi chú thích gỡ lỗi bằng chính số 7023
        7000 | 7023 | 7034 => e.provider == "Service Control Manager",
        _ => true,
    });
    let (mut early, mut later): (Vec<_>, Vec<_>) = relevant.partition(|e| {
        match (boot, DateTime::parse_from_rfc3339(&e.timestamp)) {
            (Some(boot), Ok(at)) => (at - boot).num_seconds() < BOOT_WINDOW_MINUTES * 60,
            _ => false,
        }
    });
    early.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
    later.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
    (early, later)
}

pub fn get_boot_diagnostics() -> Result<BootDiagnostics, String> {
    let script = r#"

# 1. Pair Event ID 1 (start) & 2 (end) from User Profile Service/Operational
$welcomeList = New-Object System.Collections.ArrayList
try {
    $profEvents = Get-WinEvent -FilterHashtable @{
        LogName = 'Microsoft-Windows-User Profile Service/Operational'
        Id = @(1, 2)
    } -MaxEvents 120 -ErrorAction SilentlyContinue | Sort-Object TimeCreated

    $pendingStart = $null
    foreach ($ev in $profEvents) {
        if ($ev.Id -eq 1) {
            $pendingStart = $ev.TimeCreated
        } elseif ($ev.Id -eq 2 -and $null -ne $pendingStart) {
            $dur = ($ev.TimeCreated - $pendingStart).TotalSeconds
            if ($dur -ge 0 -and $dur -le 600) {
                $rounded = [math]::Round($dur, 2)
                $st = if ($rounded -lt 10) { 'fast' } elseif ($rounded -le 30) { 'warn' } else { 'slow' }
                [void]$welcomeList.Add([PSCustomObject]@{
                    timestamp = $ev.TimeCreated.ToString('o')
                    durationSeconds = $rounded
                    status = $st
                })
            }
            $pendingStart = $null
        }
    }
} catch {}

$recentWelcome = @($welcomeList | Select-Object -Last 12)
[array]::Reverse($recentWelcome)
$latestWelcome = if ($recentWelcome.Count -gt 0) { $recentWelcome[0].durationSeconds } else { $null }

# 2. %LOCALAPPDATA%\Temp ACL & orphaned S-1-5-21-... SIDs
$tempPath = Join-Path $env:LOCALAPPDATA 'Temp'
$aclCount = 0
$orphans = @()
if (Test-Path -LiteralPath $tempPath) {
    try {
        $acl = Get-Acl -LiteralPath $tempPath
        $aclCount = @($acl.Access).Count
        $orphans = @(
            $acl.Access |
            Where-Object { -not $_.IsInherited -and $_.IdentityReference.Value -match '^S-1-5-21-' } |
            ForEach-Object { $_.IdentityReference.Value } |
            Select-Object -Unique
        )
    } catch {}
}

[PSCustomObject]@{
    lastBootTime = $lastBoot.ToString('o')
    latestWelcomeSeconds = $latestWelcome
    welcomeHistory = $recentWelcome
    events = @($rawEvents)
    eventsReadable = $eventsReadable
    tempPath = $tempPath
    tempAclCount = $aclCount
    tempOrphanedSids = $orphans
} | ConvertTo-Json -Depth 5 -Compress
"#;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct RawDiagnostics {
        last_boot_time: String,
        latest_welcome_seconds: Option<f64>,
        #[serde(default, deserialize_with = "crate::util::deserialize_vec_or_single")]
        welcome_history: Vec<WelcomeLogonEntry>,
        #[serde(default, deserialize_with = "crate::util::deserialize_vec_or_single")]
        events: Vec<BootErrorEntry>,
        events_readable: bool,
        temp_path: String,
        temp_acl_count: usize,
        #[serde(default, deserialize_with = "crate::util::deserialize_vec_or_single")]
        temp_orphaned_sids: Vec<String>,
    }

    let out = run_powershell(&format!("{BOOT_EVENTS_PS}{script}"))?;
    let raw: RawDiagnostics = serde_json::from_str(&out)
        .map_err(|e| tr!(
            "Không phân tích được kết quả chẩn đoán khởi động: {e}",
            "Could not read the boot diagnostics result: {e}"
        ))?;
    let (mut boot_errors, mut runtime_errors) = split_boot_events(raw.events, &raw.last_boot_time);
    boot_errors.truncate(30);
    runtime_errors.truncate(30);

    Ok(BootDiagnostics {
        last_boot_time: raw.last_boot_time,
        latest_welcome_seconds: raw.latest_welcome_seconds,
        welcome_history: raw.welcome_history,
        boot_errors,
        runtime_errors,
        events_readable: raw.events_readable,
        temp_path: raw.temp_path,
        temp_acl_count: raw.temp_acl_count,
        temp_orphaned_sids: raw.temp_orphaned_sids,
    })
}

pub fn clean_temp_orphaned_sids() -> Result<AclCleanResult, String> {
    let temp = env_path("LOCALAPPDATA")
        .ok_or_else(|| tr!("Không tìm thấy thư mục Temp: ", "Temp folder not found: "))?
        .join("Temp");
    clean_orphaned_sids_in(&temp)
}

/// `RemoveAccessRuleSpecific` không trả về gì, nên đếm riêng chứ không dùng kết quả của nó.
fn clean_orphaned_sids_in(folder: &Path) -> Result<AclCleanResult, String> {
    let not_found = ps_quote(trs!("Không tìm thấy thư mục Temp: ", "Temp folder not found: "));
    let folder = ps_quote(&folder.to_string_lossy());
    let script = format!("$notFound = {not_found}\n$tempPath = {folder}\n") + r#"
$ErrorActionPreference = 'Stop'
if (-not (Test-Path -LiteralPath $tempPath)) {
    throw ($notFound + $tempPath)
}
$acl = Get-Acl -LiteralPath $tempPath
$rulesToRemove = New-Object System.Collections.ArrayList

foreach ($rule in $acl.Access) {
    if ($rule.IsInherited) { continue }
    $idVal = $rule.IdentityReference.Value
    if ($idVal -notmatch '^S-1-5-21-') { continue }

    # Confirm SID is truly unresolvable (orphaned)
    $isOrphaned = $false
    try {
        $sid = New-Object System.Security.Principal.SecurityIdentifier($idVal)
        [void]$sid.Translate([System.Security.Principal.NTAccount])
    } catch {
        $isOrphaned = $true
    }

    if ($isOrphaned) {
        [void]$rulesToRemove.Add($rule)
    }
}

$removed = 0
foreach ($r in $rulesToRemove) {
    $acl.RemoveAccessRuleSpecific($r)
    $removed++
}

if ($removed -gt 0) {
    Set-Acl -LiteralPath $tempPath -AclObject $acl
}

$updated = Get-Acl -LiteralPath $tempPath
$remaining = @($updated.Access).Count

[PSCustomObject]@{
    removedCount = $removed
    remainingAceCount = $remaining
} | ConvertTo-Json -Compress
"#;

    // Windows ghi lại quyền cho từng tệp bên trong; thư mục tạm hàng trăm nghìn tệp cần vài phút
    let out = run_powershell_timeout(&script, SERVICE_TIMEOUT)?;
    let mut result = serde_json::from_str::<AclCleanResult>(&out)
        .map_err(|e| tr!(
            "Không phân tích được kết quả dọn SID ACL: {e}",
            "Could not read the %TEMP% permission cleanup result: {e}"
        ))?;
    result.message = match result.removed_count {
        0 => tr!("Thư mục tạm không còn quyền sót nào.", "The temp folder has no leftover permissions."),
        n => tr!(
            "Đã gỡ {n} quyền của tài khoản đã xóa khỏi thư mục tạm. Quyền của tài khoản đang dùng giữ nguyên.",
            "Permissions of deleted accounts removed from the temp folder: {n}. Existing accounts were not changed."
        ),
    };
    Ok(result)
}

// ==================== Startup Items ====================

pub fn startup_approved_is_enabled(bytes: Option<&[u8]>) -> bool {
    match bytes {
        None => true,
        Some([]) => true,
        Some(b) => b[0] == 2 || b[0] == 6,
    }
}

pub fn make_startup_approved_bytes(enabled: bool) -> [u8; 12] {
    let mut data = [0u8; 12];
    if enabled {
        data[0] = 0x02;
    } else {
        data[0] = 0x03;
        // Fill Windows FILETIME (100-ns intervals since 1601-01-01) in bytes 4..12
        let unix_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let filetime = (unix_secs + 11_644_473_600u64).saturating_mul(10_000_000);
        data[4..12].copy_from_slice(&filetime.to_le_bytes());
    }
    data
}

fn classify_startup_category(name: &str, command: &str) -> String {
    let combined = format!("{} {}", name.to_lowercase(), command.to_lowercase());
    let system_hints = [
        "securityhealth",
        "windows defender",
        "onedrive",
        "ctfmon",
        "system32\\cmd",
        "microsoft\\edge",
        "microsoft\\windows",
    ];
    if system_hints.iter().any(|h| combined.contains(h)) {
        return "system".to_string();
    }

    let hardware_hints = [
        "nvidia",
        "nvbackend",
        "amd",
        "radeon",
        "intel",
        "realtek",
        "rtk",
        "audio",
        "nahimic",
        "dts",
        "logitech",
        "lghub",
        "razer",
        "synapse",
        "corsair",
        "icue",
        "asus",
        "armoury",
        "aura",
        "gigabyte",
        "msi",
        "steelseries",
        "rgb",
        "bluetooth",
    ];
    if hardware_hints.iter().any(|h| combined.contains(h)) {
        return "hardware".to_string();
    }

    "app".to_string()
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_ONCE_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
const APPROVED_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
const STORE_STARTUP_KEY: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";

/// Nơi Windows ghi trạng thái bật/tắt của từng loại mục khởi động.
struct ApprovedStore {
    root: HKEY,
    subkey: &'static str,
    view: u32,
}

/// `None`: Windows không có công tắc cho loại này (RunOnce, ứng dụng Store).
fn approved_store(scope: &str) -> Option<ApprovedStore> {
    let (root, subkey, view) = match scope {
        "HKCU" => (HKEY_CURRENT_USER, "Run", 0),
        "HKLM" => (HKEY_LOCAL_MACHINE, "Run", KEY_WOW64_64KEY),
        "HKLM32" => (HKEY_LOCAL_MACHINE, "Run32", KEY_WOW64_64KEY),
        "StartupFolder" => (HKEY_CURRENT_USER, "StartupFolder", 0),
        "CommonStartup" => (HKEY_LOCAL_MACHINE, "StartupFolder", KEY_WOW64_64KEY),
        _ => return None,
    };
    Some(ApprovedStore { root, subkey, view })
}

fn startup_item(scope: &str, name: String, command: String, enabled: bool) -> StartupItem {
    StartupItem {
        id: format!("{scope}::{name}"),
        category: classify_startup_category(&name, &command),
        work_related: is_work_related(&name, &command),
        missing: command_target_missing(&command),
        name,
        command,
        // Ba phạm vi RunOnce gộp chung một nhãn; mã mục vẫn phân biệt.
        scope: if scope.starts_with("RunOnce") { "RunOnce" } else { scope }.to_string(),
        enabled,
        requires_admin: scope.starts_with("HKLM") || scope == "CommonStartup",
        can_toggle: approved_store(scope).is_some(),
    }
}

/// Ghép danh sách (tên, lệnh) với công tắc của phạm vi đó.
fn push_startup_entries(
    items: &mut Vec<StartupItem>,
    scope: &str,
    entries: impl IntoIterator<Item = (String, String)>,
) {
    let approved = approved_store(scope).and_then(|s| {
        reg_open_key(s.root, &format!("{APPROVED_KEY}\\{}", s.subkey), KEY_READ | s.view)
    });
    for (name, command) in entries {
        let bytes = approved.as_ref().and_then(|k| reg_query_binary(k.0, &name));
        let enabled = startup_approved_is_enabled(bytes.as_deref());
        items.push(startup_item(scope, name, command, enabled));
    }
}

fn startup_folder_entries(dir: &Path) -> Vec<(String, String)> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    rd.flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_str()?.to_string();
            (!name.eq_ignore_ascii_case("desktop.ini"))
                .then(|| (name, entry.path().to_string_lossy().to_string()))
        })
        .collect()
}

/// Giá trị State của ứng dụng Store: 2 và 4 là đang bật (4 do chính sách), còn lại là tắt.
fn store_startup_enabled(state: u32) -> bool {
    matches!(state, 2 | 4)
}

/// "AppleInc.AppleDevices_nzyj5cx40ttqa" thành "AppleDevices".
fn store_app_label(package_family: &str) -> &str {
    let name = package_family.split('_').next().unwrap_or(package_family);
    name.rsplit('.').next().unwrap_or(name)
}

fn store_startup_items() -> Vec<StartupItem> {
    let Some(root) = reg_open_key(HKEY_CURRENT_USER, STORE_STARTUP_KEY, KEY_READ) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for package in reg_enum_subkeys(root.0) {
        let Some(app) = reg_open_key(root.0, &package, KEY_READ) else {
            continue;
        };
        for task in reg_enum_subkeys(app.0) {
            let Some(state) =
                reg_open_key(app.0, &task, KEY_READ).and_then(|k| reg_query_dword(k.0, "State"))
            else {
                continue;
            };
            let command = format!("{package}\\{task}");
            let mut item = startup_item(
                "StoreApp",
                store_app_label(&package).to_string(),
                command.clone(),
                store_startup_enabled(state),
            );
            item.id = format!("StoreApp::{command}");
            items.push(item);
        }
    }
    items
}

pub fn list_startup_items() -> Result<Vec<StartupItem>, String> {
    let mut items = Vec::new();

    for (scope, root, subkey, view) in [
        ("HKCU", HKEY_CURRENT_USER, RUN_KEY, 0),
        ("HKLM", HKEY_LOCAL_MACHINE, RUN_KEY, KEY_WOW64_64KEY),
        ("HKLM32", HKEY_LOCAL_MACHINE, RUN_KEY, KEY_WOW64_32KEY),
        ("RunOnceHKCU", HKEY_CURRENT_USER, RUN_ONCE_KEY, 0),
        ("RunOnceHKLM", HKEY_LOCAL_MACHINE, RUN_ONCE_KEY, KEY_WOW64_64KEY),
        ("RunOnceHKLM32", HKEY_LOCAL_MACHINE, RUN_ONCE_KEY, KEY_WOW64_32KEY),
    ] {
        if let Some(key) = reg_open_key(root, subkey, KEY_READ | view) {
            push_startup_entries(&mut items, scope, reg_enum_string_values(key.0));
        }
    }

    for (scope, base) in [("StartupFolder", "APPDATA"), ("CommonStartup", "ProgramData")] {
        if let Some(base) = env_path(base) {
            let dir = base.join(r"Microsoft\Windows\Start Menu\Programs\Startup");
            push_startup_entries(&mut items, scope, startup_folder_entries(&dir));
        }
    }

    items.extend(store_startup_items());

    items.sort_by(|a, b| {
        b.enabled
            .cmp(&a.enabled)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    Ok(items)
}

pub fn toggle_startup_item(id: String, enabled: bool) -> Result<StartupItem, String> {
    apply_startup_toggle(&id, enabled, true)
}

pub fn apply_startup_toggle(
    id: &str,
    enabled: bool,
    record_rollback: bool,
) -> Result<StartupItem, String> {
    let (scope, name) = id
        .split_once("::")
        .ok_or_else(|| tr!("Mã mục khởi động không hợp lệ: {id}", "The startup entry ID is not valid: {id}"))?;
    let store = approved_store(scope).ok_or_else(|| {
        tr!(
            "SysSweep chỉ liệt kê loại mục khởi động này, không bật/tắt được: {id}",
            "SysSweep only lists this kind of startup entry and cannot turn it on or off: {id}"
        )
    })?;
    let existing = list_startup_items()?
        .into_iter()
        .find(|i| i.id == id)
        .ok_or_else(|| tr!("Không tìm thấy mục khởi động: {id}", "Startup entry not found: {id}"))?;

    let write = || {
        let subkey = format!("{APPROVED_KEY}\\{}", store.subkey);
        let key = reg_create_key(store.root, &subkey, store.view)?;
        reg_set_binary(key.0, name, &make_startup_approved_bytes(enabled))
    };
    if record_rollback && existing.enabled != enabled {
        let label = |on: bool| if on { "enabled" } else { "disabled" }.to_string();
        with_rollback(
            RollbackDraft {
                category: "startup",
                target: id.to_string(),
                description: tr!(
                    "{} khởi động cùng Windows: {name} ({scope})",
                    "{} at startup: {name} ({scope})",
                    if enabled { trs!("Bật", "Turned on") } else { trs!("Tắt", "Turned off") }
                ),
                previous_value: label(existing.enabled),
                new_value: label(enabled),
                snapshot: None,
            },
            write,
            // Ghi một giá trị registry hoặc được trọn vẹn, hoặc không đổi gì.
            || true,
        )?;
    } else {
        write()?;
    }

    Ok(StartupItem {
        enabled,
        ..existing
    })
}

// ==================== Third-Party Scheduled Tasks ====================

pub fn list_third_party_tasks() -> Result<Vec<ScheduledTaskItem>, String> {
    let script = r#"
$tasks = Get-ScheduledTask -ErrorAction SilentlyContinue |
    Where-Object { $_.TaskPath -notlike '\Microsoft\*' } |
    ForEach-Object {
        $act = ''
        if ($_.Actions -and $_.Actions.Count -gt 0) {
            $first = $_.Actions[0]
            if ($first.Execute) {
                $act = "$($first.Execute) $($first.Arguments)".Trim()
            }
        }
        $st = $_.State.ToString()
        [PSCustomObject]@{
            taskPath = [string]$_.TaskPath
            taskName = [string]$_.TaskName
            state = $st
            enabled = ($st -ne 'Disabled')
            action = $act
            author = if ($_.Author) { [string]$_.Author } else { '' }
            needsPassword = ("$($_.Principal.LogonType)" -in @('Password', 'InteractiveOrPassword'))
        }
    }
@($tasks) | ConvertTo-Json -Depth 3 -Compress
"#;

    let out = run_powershell(script)?;
    if out.is_empty() || out == "null" {
        return Ok(Vec::new());
    }
    let val: serde_json::Value = serde_json::from_str(&out)
        .map_err(|e| tr!(
            "Không đọc được danh sách tác vụ hẹn giờ: {e}",
            "Could not read the list of scheduled tasks: {e}"
        ))?;
    let mut items: Vec<ScheduledTaskItem> = if val.is_array() {
        serde_json::from_value(val).unwrap_or_default()
    } else if val.is_object() {
        serde_json::from_value::<ScheduledTaskItem>(val)
            .map(|x| vec![x])
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    for item in &mut items {
        item.work_related = is_work_related(&item.task_name, &item.action);
        item.missing = command_target_missing(&item.action);
    }
    items.sort_by(|a, b| {
        b.enabled
            .cmp(&a.enabled)
            .then_with(|| a.task_name.to_lowercase().cmp(&b.task_name.to_lowercase()))
    });
    Ok(items)
}

const TASK_BACKUP_KEY: &str = r"SOFTWARE\SysSweep\DeletedTasks";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TaskState {
    enabled: bool,
    needs_password: bool,
    xml: String,
}

/// Bản lưu của tác vụ đã xóa, giữ trong registry dưới dạng JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TaskBackup {
    path: String,
    name: String,
    needs_password: bool,
    xml: String,
}

/// Lấy đúng một tác vụ vào `$t`. So bằng `-eq` vì tham số `-TaskName` hiểu `[ ]` là ký tự đại diện.
fn find_task_ps(task_path: &str, task_name: &str) -> String {
    format!(
        r#"$ErrorActionPreference = 'Stop'
$p = {}
$n = {}
$t = @(Get-ScheduledTask | Where-Object {{ $_.TaskPath -eq $p -and $_.TaskName -eq $n }})
if ($t.Count -ne 1) {{ throw ({not_found} + $p + $n) }}
$t = $t[0]
"#,
        ps_quote(task_path),
        ps_quote(task_name),
        not_found = ps_quote(trs!("Không tìm thấy tác vụ ", "Task not found: "))
    )
}

fn read_task(task_path: &str, task_name: &str) -> Result<TaskState, String> {
    let script = find_task_ps(task_path, task_name)
        + r#"
[PSCustomObject]@{
    enabled = ("$($t.State)" -ne 'Disabled')
    needsPassword = ("$($t.Principal.LogonType)" -in @('Password', 'InteractiveOrPassword'))
    xml = [string]($t | Export-ScheduledTask)
} | ConvertTo-Json -Compress
"#;
    let state: TaskState = serde_json::from_str(&run_powershell(&script)?)
        .map_err(|e| tr!(
            "Không đọc được cấu hình tác vụ {task_name}: {e}",
            "Could not read the settings of task {task_name}: {e}"
        ))?;
    if state.xml.trim().is_empty() {
        return Err(tr!(
            "Windows không xuất được cấu hình tác vụ {task_name}",
            "Windows could not export the settings of task {task_name}"
        ));
    }
    Ok(state)
}

fn task_backup_root(machine: bool) -> (HKEY, u32) {
    if machine {
        (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY)
    } else {
        (HKEY_CURRENT_USER, 0)
    }
}

/// Bản lưu của phiên quản trị nằm ở HKLM để phần mềm quyền thường không sửa được XML rồi chờ
/// người dùng bấm Hoàn tác bằng quyền quản trị.
fn save_task_backup(backup: &TaskBackup) -> Result<TaskBackupRef, String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let reference = TaskBackupRef {
        id: format!("task-{nanos}"),
        machine: is_admin(),
    };
    let json = serde_json::to_vec(backup)
        .map_err(|e| tr!("Không tạo được bản lưu tác vụ: {e}", "Could not create the backup copy of the task: {e}"))?;
    let (root, view) = task_backup_root(reference.machine);
    let key = reg_create_key(root, TASK_BACKUP_KEY, view)?;
    reg_set_binary(key.0, &reference.id, &json)?;
    Ok(reference)
}

fn load_task_backup(reference: &TaskBackupRef) -> Result<TaskBackup, String> {
    let (root, view) = task_backup_root(reference.machine);
    reg_open_key(root, TASK_BACKUP_KEY, KEY_READ | view)
        .and_then(|key| reg_query_binary(key.0, &reference.id))
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or_else(|| tr!(
            "Không còn bản lưu của tác vụ này nên không dựng lại được",
            "The backup copy of this task is gone, so it cannot be restored"
        ))
}

fn delete_task_backup(reference: &TaskBackupRef) {
    let (root, view) = task_backup_root(reference.machine);
    if let Ok(key) = reg_create_key(root, TASK_BACKUP_KEY, view) {
        unsafe { RegDeleteValueW(key.0, to_wide_null(&reference.id).as_ptr()) };
    }
}

fn check_task_target(task_path: &str, task_name: &str) -> Result<(), String> {
    if task_name.trim().is_empty() {
        return Err(tr!("Tên tác vụ hẹn giờ không được trống", "The scheduled task name cannot be empty"));
    }
    if task_path.trim().to_lowercase().starts_with(r"\microsoft\") {
        return Err(tr!("Không cho phép tác động lên tác vụ hệ thống của Microsoft", "Microsoft system tasks cannot be changed"));
    }
    Ok(())
}

pub fn manage_scheduled_task(
    task_path: String,
    task_name: String,
    action: String,
) -> Result<String, String> {
    check_task_target(&task_path, &task_name)?;
    let draft = |description: String, previous: &str, new: &str| RollbackDraft {
        category: "task",
        target: format!("{task_path}|{task_name}"),
        description,
        previous_value: previous.to_string(),
        new_value: new.to_string(),
        snapshot: None,
    };

    let enable = match action.as_str() {
        "enable" => true,
        "disable" => false,
        "delete" => return delete_scheduled_task(&task_path, &task_name, draft),
        _ => {
            return Err(tr!(
                "Hành động không hợp lệ '{action}'. Chỉ hỗ trợ disable, enable hoặc delete",
                "Invalid action '{action}'. Use disable, enable or delete"
            ));
        }
    };

    let before = read_task(&task_path, &task_name)?;
    let verb = if enable { trs!("bật", "Enabled") } else { trs!("tắt", "Disabled") };
    if before.enabled != enable {
        let label = |on: bool| if on { "enabled" } else { "disabled" };
        with_rollback(
            draft(
                tr!("Đã {verb} tác vụ hẹn giờ {task_name}", "{verb} scheduled task {task_name}"),
                label(before.enabled),
                label(enable),
            ),
            || set_task_enabled(&task_path, &task_name, enable),
            || read_task(&task_path, &task_name).is_ok_and(|now| now.enabled == before.enabled),
        )?;
    }
    Ok(tr!("Đã {verb} tác vụ định kỳ {task_name}", "{verb} scheduled task {task_name}"))
}

pub fn set_task_enabled(task_path: &str, task_name: &str, enable: bool) -> Result<(), String> {
    check_task_target(task_path, task_name)?;
    let verb = if enable { "Enable" } else { "Disable" };
    let script = find_task_ps(task_path, task_name)
        + &format!("$t | {verb}-ScheduledTask -ErrorAction Stop | Out-Null");
    run_powershell(&script).map(|_| ())
}

fn delete_scheduled_task(
    task_path: &str,
    task_name: &str,
    draft: impl Fn(String, &str, &str) -> RollbackDraft,
) -> Result<String, String> {
    let before = read_task(task_path, task_name)?;
    let reference = save_task_backup(&TaskBackup {
        path: task_path.to_string(),
        name: task_name.to_string(),
        needs_password: before.needs_password,
        xml: before.xml,
    })
    .map_err(|e| tr!(
        "Chưa xóa vì không lưu được bản sao tác vụ. {e}",
        "Not deleted because a backup copy of the task could not be saved. {e}"
    ))?;

    let mut entry = draft(tr!("Đã xóa tác vụ hẹn giờ {task_name}", "Deleted scheduled task {task_name}"), "existed", "deleted");
    entry.snapshot = Some(RollbackSnapshot {
        task_backup: Some(reference.clone()),
        ..Default::default()
    });
    with_rollback(
        entry,
        || {
            let script = find_task_ps(task_path, task_name)
                + "$t | Unregister-ScheduledTask -Confirm:$false -ErrorAction Stop";
            run_powershell(&script)
        },
        || {
            let still_there = read_task(task_path, task_name).is_ok();
            if still_there {
                delete_task_backup(&reference);
            }
            still_there
        },
    )?;
    Ok(tr!(
        "Đã xóa tác vụ định kỳ {task_name}. Dựng lại được trong Lịch sử hoàn tác.",
        "Deleted scheduled task {task_name}. You can restore it from Rollback History."
    ))
}

/// Tên tệp an toàn cho Windows, giữ nguyên chữ có dấu.
fn safe_file_name(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_alphanumeric() || " -_.".contains(c) { c } else { '_' })
        .take(80)
        .collect()
}

/// Xuất XML để người dùng tự nhập vào Task Scheduler, là nơi duy nhất nhập lại được mật khẩu.
fn export_task_xml(backup: &TaskBackup) -> Result<String, String> {
    let dir = app_data_dir()?.join("tac-vu-da-xoa");
    let file = dir.join(format!("{}.xml", safe_file_name(&backup.name)));
    // Phần đầu XML của Windows khai UTF-16 nên tệp phải đúng bảng mã đó.
    let bytes: Vec<u8> = std::iter::once(0xFEFFu16)
        .chain(backup.xml.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    fs::create_dir_all(&dir)
        .and_then(|_| fs::write(&file, bytes))
        .map_err(|e| tr!("Không xuất được cấu hình tác vụ: {e}", "Could not export the task settings: {e}"))?;
    Ok(file.to_string_lossy().to_string())
}

pub fn restore_deleted_task(reference: &TaskBackupRef) -> Result<String, String> {
    if is_admin() && !reference.machine {
        return Err(
            tr!(
                "Tác vụ này được xóa bằng quyền thường, bản lưu nằm ở chỗ phần mềm khác sửa được. \
             Hãy mở SysSweep bằng quyền thường rồi bấm Hoàn tác.",
                "This task was deleted without Admin rights, so its backup copy is stored where other programs can change it. \
             Open SysSweep normally (not as Admin), then click Revert."
            ),
        );
    }
    let backup = load_task_backup(reference)?;
    if backup.needs_password {
        let file = export_task_xml(&backup)?;
        return Err(tr!(
            "Tác vụ {} chạy bằng tài khoản có mật khẩu, SysSweep không giữ mật khẩu nên không tự dựng lại được. \
             Mở Task Scheduler, chọn Import Task, mở tệp {file} rồi nhập mật khẩu.",
            "Task {} runs with a stored password. SysSweep does not keep passwords, so it cannot restore the task by itself. \
             Open Task Scheduler, choose Import Task, open {file} and enter the password.",
            backup.name
        ));
    }

    // PowerShell tự đọc bản lưu: XML dài sẽ vượt giới hạn độ dài dòng lệnh.
    let script = format!(
        r#"$ErrorActionPreference = 'Stop'
$bytes = (Get-Item -LiteralPath '{hive}:\{TASK_BACKUP_KEY}').GetValue({id})
$b = [Text.Encoding]::UTF8.GetString($bytes) | ConvertFrom-Json
Register-ScheduledTask -TaskPath $b.path -TaskName $b.name -Xml $b.xml -ErrorAction Stop | Out-Null
"#,
        hive = if reference.machine { "HKLM" } else { "HKCU" },
        id = ps_quote(&reference.id)
    );
    run_powershell(&script)?;
    delete_task_backup(reference);
    Ok(tr!("Đã dựng lại tác vụ {}{}", "Restored task {}{}", backup.path, backup.name))
}

// ==================== Third-Party Services ====================

/// Dịch vụ của Windows và lá chắn bảo mật: không liệt kê và không cho đổi.
fn is_windows_service(name: &str, path_name: &str, win_dir: &Path) -> bool {
    const SHIELDS: &[&str] = &[
        "windefend", "wdnissvc", "mdcoresvc", "sense", "wscsvc", "securityhealthservice",
        "webthreatdefsvc", "webthreatdefusersvc", "mpssvc", "bfe",
    ];
    let name = name.trim().to_lowercase();
    if SHIELDS.contains(&name.as_str()) {
        return true;
    }
    let win = win_dir.to_string_lossy().to_lowercase();
    let path = path_name
        .trim()
        .trim_start_matches('"')
        .replace('/', "\\")
        .to_lowercase()
        .replace("%systemroot%", &win)
        .replace("%windir%", &win);
    let path = path.trim_start_matches(r"\??\");
    path.is_empty()
        || path.starts_with(r"\systemroot\")
        || path.contains(r"\microsoft\windows defender")
        || path.contains(r"\windows defender")
        || ["system32", "syswow64", "servicing"]
            .iter()
            .any(|d| path.starts_with(&format!(r"{win}\{d}\")))
}

/// Dịch vụ dừng vì lỗi. 0 là dừng bình thường, 1077 là chưa được gọi lần nào từ khi bật máy.
fn stopped_with_error(state: &str, start_mode: &str, exit_code: u32) -> bool {
    start_mode.eq_ignore_ascii_case("Auto")
        && state.eq_ignore_ascii_case("Stopped")
        && !matches!(exit_code, 0 | 1077)
}

fn annotate_service(
    name: &str,
    display_name: &str,
    state: &str,
    start_mode: &str,
    exit_code: u32,
) -> (bool, Option<String>) {
    let combined = format!("{} {}", name.to_lowercase(), display_name.to_lowercase());
    let known_heavy = [
        ("lightingservice", trs!(
            "Dịch vụ điều khiển đèn RGB — thường gây tải CPU nền hoặc lỗi khởi động",
            "RGB lighting service. Often uses CPU in the background or fails at startup"
        )),
        ("armoury", trs!(
            "Dịch vụ ASUS Armoury Crate — chạy nhiều tiến trình nền",
            "ASUS Armoury Crate service. Runs many background processes"
        )),
        ("asuscertservice", trs!("Dịch vụ ASUS bổ trợ — có thể chuyển sang Thủ công", "ASUS helper service. Can be set to Manual")),
        ("nahimic", trs!(
            "Dịch vụ hiệu ứng âm thanh Nahimic — hay gây xung đột ứng dụng",
            "Nahimic audio effects service. Often conflicts with other apps"
        )),
        ("razer", trs!(
            "Dịch vụ điều khiển thiết bị Razer — chỉ cần khi dùng Synapse",
            "Razer device service. Only needed when you use Synapse"
        )),
        ("corsair", trs!(
            "Dịch vụ Corsair iCUE — tiêu tốn RAM/CPU nền",
            "Corsair iCUE service. Uses RAM and CPU in the background"
        )),
        ("nvtelemetry", trs!(
            "Dịch vụ gửi dữ liệu chẩn đoán NVIDIA Telemetry",
            "NVIDIA Telemetry service that sends diagnostic data"
        )),
        ("gupdate", trs!("Dịch vụ tự động cập nhật Google", "Google automatic update service")),
        ("googleupdater", trs!("Dịch vụ tự động cập nhật Google", "Google automatic update service")),
        ("adobearmservice", trs!("Dịch vụ cập nhật nền Adobe Acrobat", "Adobe Acrobat background update service")),
        ("bonjour", trs!(
            "Dịch vụ mạng nội bộ Apple Bonjour — ít dùng trên Windows",
            "Apple Bonjour local network service. Rarely needed on Windows"
        )),
        ("edgeupdate", trs!("Dịch vụ tự động cập nhật Microsoft Edge", "Microsoft Edge automatic update service")),
    ];
    for (kw, note) in known_heavy {
        if combined.contains(kw) {
            return (true, Some(note.to_string()));
        }
    }
    if stopped_with_error(state, start_mode, exit_code) {
        return (
            true,
            Some(tr!(
                "Đặt Tự động nhưng đã dừng vì lỗi (mã {exit_code})",
                "Set to Automatic but stopped because of an error (code {exit_code})"
            )),
        );
    }
    (false, None)
}

pub fn list_third_party_services() -> Result<Vec<ServiceItem>, String> {
    let script = r#"
$winDir = $env:SystemRoot.ToLowerInvariant()
$svcs = Get-CimInstance Win32_Service -ErrorAction SilentlyContinue | Where-Object {
    $p = if ($_.PathName) { $_.PathName.Trim().Trim('"').ToLowerInvariant() } else { '' }
    if ([string]::IsNullOrWhiteSpace($p)) { return $false }
    # Exclude core Windows binaries under C:\Windows\
    if ($p.StartsWith("$winDir\system32\") -or $p.StartsWith("$winDir\syswow64\") -or $p.StartsWith("$winDir\servicing\") -or $p.StartsWith("\systemroot\")) {
        return $false
    }
    return $true
} | ForEach-Object {
    [PSCustomObject]@{
        name = [string]$_.Name
        displayName = if ($_.DisplayName) { [string]$_.DisplayName } else { [string]$_.Name }
        state = if ($_.State) { [string]$_.State } else { 'Stopped' }
        startMode = if ($_.StartMode) { [string]$_.StartMode } else { 'Manual' }
        pathName = if ($_.PathName) { [string]$_.PathName } else { '' }
        exitCode = [uint32]$_.ExitCode
        runningDependents = @(
            (Get-Service -Name ([WildcardPattern]::Escape($_.Name)) -ErrorAction SilentlyContinue).DependentServices |
                Where-Object { $_ -and $_.Status -ne 'Stopped' } | ForEach-Object { [string]$_.DisplayName }
        )
    }
}
@($svcs) | ConvertTo-Json -Depth 3 -Compress
"#;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct RawService {
        name: String,
        display_name: String,
        state: String,
        start_mode: String,
        path_name: String,
        #[serde(default)]
        exit_code: u32,
        #[serde(default, deserialize_with = "crate::util::deserialize_vec_or_single")]
        running_dependents: Vec<String>,
    }

    let out = run_powershell(script)?;
    if out.is_empty() || out == "null" {
        return Ok(Vec::new());
    }
    let val: serde_json::Value = serde_json::from_str(&out)
        .map_err(|e| tr!("Không phân tích được danh sách dịch vụ: {e}", "Could not read the list of services: {e}"))?;
    let raw_list: Vec<RawService> = if val.is_array() {
        serde_json::from_value(val).unwrap_or_default()
    } else if val.is_object() {
        serde_json::from_value::<RawService>(val)
            .map(|x| vec![x])
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    let win_dir = windows_dir();
    let mut items: Vec<ServiceItem> = raw_list
        .into_iter()
        .filter(|r| !is_windows_service(&r.name, &r.path_name, &win_dir))
        .map(|r| {
            let (is_error_prone, note) =
                annotate_service(&r.name, &r.display_name, &r.state, &r.start_mode, r.exit_code);
            ServiceItem {
                work_related: is_work_related(&r.name, &r.path_name),
                name: r.name,
                display_name: r.display_name,
                state: r.state,
                start_mode: r.start_mode,
                path_name: r.path_name,
                is_error_prone,
                note,
                running_dependents: r.running_dependents,
                stop_error: None,
            }
        })
        .collect();

    items.sort_by(|a, b| {
        b.is_error_prone
            .cmp(&a.is_error_prone)
            .then_with(|| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()))
    });

    Ok(items)
}

pub fn set_service_start_mode(
    name: String,
    start_mode: String,
    stop_now: bool,
) -> Result<ServiceItem, String> {
    let name = name.trim();
    let mode = StartMode::parse(&start_mode)?;
    let before = read_service_state(name)?;
    if is_windows_service(&before.name, &before.path_name, &windows_dir()) {
        return Err(tr!(
            "{} là dịch vụ của Windows hoặc lá chắn bảo mật, SysSweep không đổi dịch vụ này.",
            "{} is a Windows service or a security shield. SysSweep does not change it.",
            before.display_name
        ));
    }
    // Chế độ cũ phải thuộc loại đặt lại được, nếu không thì hoàn tác sẽ hỏng.
    StartMode::parse(&before.start_mode)?;
    let will_stop = stop_now && before.state != "Stopped";

    let change = || change_service(&before.name, mode, will_stop);
    let stop_error = if before.start_mode == mode.wmi_name() && !will_stop {
        None
    } else {
        with_rollback(
            RollbackDraft {
                category: "service",
                target: before.name.clone(),
                description: tr!(
                    "Đổi chế độ dịch vụ {} từ {} sang {}{}",
                    "Changed service {} from {} to {}{}",
                    before.display_name,
                    before.start_mode,
                    mode.wmi_name(),
                    if will_stop { trs!(" và dừng dịch vụ", " and stopped it") } else { "" }
                ),
                previous_value: before.start_mode.clone(),
                new_value: mode.wmi_name().to_string(),
                snapshot: Some(RollbackSnapshot {
                    service: Some(before.snapshot()),
                    ..Default::default()
                }),
            },
            change,
            || read_service_state(&before.name).is_ok_and(|now| now == before),
        )?
    };

    // Thay đổi đã xong: đọc lại hỏng thì vẫn báo xong với chế độ mới, không báo lỗi oan.
    let after = read_service_state(&before.name).unwrap_or(ServiceState {
        start_mode: mode.wmi_name().to_string(),
        ..before
    });
    let (is_error_prone, note) = annotate_service(
        &after.name,
        &after.display_name,
        &after.state,
        &after.start_mode,
        after.exit_code,
    );
    Ok(ServiceItem {
        work_related: is_work_related(&after.name, &after.path_name),
        name: after.name,
        display_name: after.display_name,
        state: after.state,
        start_mode: after.start_mode,
        path_name: after.path_name,
        is_error_prone,
        note,
        running_dependents: after.dependents,
        stop_error,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StartMode {
    Auto,
    Manual,
    Disabled,
}

impl StartMode {
    fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_lowercase().as_str() {
            "auto" | "automatic" => Ok(Self::Auto),
            "manual" => Ok(Self::Manual),
            "disabled" => Ok(Self::Disabled),
            _ => Err(tr!(
                "Chế độ khởi động không hợp lệ '{raw}'. Chỉ hỗ trợ Auto, Manual hoặc Disabled",
                "Invalid start mode '{raw}'. Use Auto, Manual or Disabled"
            )),
        }
    }

    fn wmi_name(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Manual => "Manual",
            Self::Disabled => "Disabled",
        }
    }

    fn powershell_name(self) -> &'static str {
        match self {
            Self::Auto => "Automatic",
            _ => self.wmi_name(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ServiceState {
    name: String,
    display_name: String,
    state: String,
    start_mode: String,
    path_name: String,
    #[serde(default)]
    exit_code: u32,
    delayed_auto_start: bool,
    #[serde(default, deserialize_with = "crate::util::deserialize_vec_or_single")]
    dependents: Vec<String>,
}

impl ServiceState {
    fn snapshot(&self) -> ServiceSnapshot {
        ServiceSnapshot {
            was_running: self.state != "Stopped",
            delayed_auto_start: self.delayed_auto_start,
            dependents: self.dependents.clone(),
        }
    }
}

/// `Get-Service -Name` hiểu `[ ]` là ký tự đại diện nên phải thoát.
const GET_SERVICE_PS: &str =
    "function Get-Svc($n) { Get-Service -Name ([WildcardPattern]::Escape($n)) -ErrorAction Stop }\n";

fn read_service_state(name: &str) -> Result<ServiceState, String> {
    if name.is_empty() {
        return Err(tr!("Tên dịch vụ không được trống", "The service name cannot be empty"));
    }
    let not_found = ps_quote(trs!("Không tìm thấy dịch vụ ", "Service not found: "));
    let script = format!("$ErrorActionPreference = 'Stop'\n$svcName = {}\n$notFound = {not_found}\n{GET_SERVICE_PS}", ps_quote(name))
        + r#"
$w = Get-CimInstance Win32_Service -Filter ("Name='" + $svcName.Replace('\', '\\').Replace("'", "\'") + "'")
if ($null -eq $w) { throw ($notFound + $svcName) }
$delayed = (Get-ItemProperty -LiteralPath "HKLM:\SYSTEM\CurrentControlSet\Services\$svcName" -Name DelayedAutostart -ErrorAction SilentlyContinue).DelayedAutostart
[PSCustomObject]@{
    name = [string]$w.Name
    displayName = [string]$w.DisplayName
    state = [string]$w.State
    startMode = [string]$w.StartMode
    pathName = [string]$w.PathName
    exitCode = [uint32]$w.ExitCode
    delayedAutoStart = ($delayed -eq 1)
    dependents = @((Get-Svc $svcName).DependentServices | Where-Object { $_ -and $_.Status -ne 'Stopped' } | ForEach-Object { [string]$_.Name })
} | ConvertTo-Json -Compress
"#;
    serde_json::from_str(&run_powershell(&script)?)
        .map_err(|e| tr!("Không đọc được trạng thái dịch vụ {name}: {e}", "Could not read the state of service {name}: {e}"))
}

/// Đổi chế độ rồi dừng nếu được yêu cầu. Dừng không được thì trả lý do chứ không coi là lỗi:
/// chế độ khởi động đã đổi xong.
fn change_service(name: &str, mode: StartMode, stop: bool) -> Result<Option<String>, String> {
    let mut script = format!(
        "$ErrorActionPreference = 'Stop'\n$svcName = {}\n{GET_SERVICE_PS}Set-Service -Name $svcName -StartupType {}\n",
        ps_quote(name),
        mode.powershell_name()
    );
    if stop {
        script.push_str(
            r#"try {
    $s = Get-Svc $svcName
    Stop-Service -InputObject $s -Force -NoWait
    $s.WaitForStatus('Stopped', [TimeSpan]::FromSeconds(20))
} catch { $_.Exception.Message }
"#,
        );
    }
    let stop_error = run_powershell_timeout(&script, SERVICE_TIMEOUT)?;
    Ok((!stop_error.is_empty()).then_some(stop_error))
}

/// Dịch vụ cần chạy lại khi hoàn tác: chính nó trước, rồi các dịch vụ phụ thuộc theo thứ tự
/// ngược với lúc dừng.
fn services_to_restart(name: &str, mode: StartMode, snapshot: &ServiceSnapshot) -> Vec<String> {
    if !snapshot.was_running || mode == StartMode::Disabled {
        return Vec::new();
    }
    std::iter::once(name.to_string())
        .chain(snapshot.dependents.iter().rev().cloned())
        .collect()
}

/// Trả dịch vụ về chế độ cũ và chạy lại nếu trước đó đang chạy. Bản ghi cũ không có
/// `snapshot` thì chỉ trả được chế độ khởi động.
pub fn restore_service(
    name: &str,
    previous_mode: &str,
    snapshot: Option<&ServiceSnapshot>,
) -> Result<String, String> {
    let mode = StartMode::parse(previous_mode)?;
    match snapshot {
        // Set-Service không phân biệt được "Tự động" với "Tự động (trễ)".
        Some(s) if mode == StartMode::Auto => {
            let start = if s.delayed_auto_start { "delayed-auto" } else { "auto" };
            run_command_hidden("sc.exe", &["config", name, "start=", start])?;
        }
        _ => {
            change_service(name, mode, false)?;
        }
    }

    let restart = snapshot
        .map(|s| services_to_restart(name, mode, s))
        .unwrap_or_default();
    if restart.is_empty() {
        return Ok(tr!("Đã khôi phục dịch vụ {name} về chế độ {previous_mode}", "Service {name} is back to {previous_mode}"));
    }
    let names: Vec<String> = restart.iter().map(|n| ps_quote(n)).collect();
    let script = format!("{GET_SERVICE_PS}$names = @({})\n", names.join(", "))
        + r#"foreach ($n in $names) {
    try {
        $s = Get-Svc $n
        if ($s.Status -ne 'Running') { Start-Service -InputObject $s -ErrorAction Stop }
    } catch { "${n}: $($_.Exception.Message)" }
}
"#;
    let failed = run_powershell_timeout(&script, SERVICE_TIMEOUT)?;
    if failed.is_empty() {
        Ok(tr!(
            "Đã khôi phục dịch vụ {name} về chế độ {previous_mode} và cho chạy lại",
            "Service {name} is back to {previous_mode} and running again"
        ))
    } else {
        Err(tr!(
            "Đã trả {name} về chế độ {previous_mode} nhưng chưa chạy lại được: {failed}",
            "Service {name} is back to {previous_mode} but could not be started again: {failed}"
        ))
    }
}

// ==================== Power Plans ====================

fn is_valid_guid(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() != 5 {
        return false;
    }
    let expected_lens = [8, 4, 4, 4, 12];
    parts
        .iter()
        .zip(expected_lens)
        .all(|(p, len)| p.len() == len && p.chars().all(|c| c.is_ascii_hexdigit()))
}

fn parse_powercfg_list(output: &str) -> Vec<PowerPlanItem> {
    let mut plans = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        let active = trimmed.ends_with('*');
        // Find GUID token in line
        let guid = trimmed
            .split_whitespace()
            .find(|tok| is_valid_guid(tok))
            .map(|s| s.to_lowercase());
        let Some(guid) = guid else {
            continue;
        };
        let name = if let (Some(open), Some(close)) = (trimmed.find('('), trimmed.rfind(')')) {
            if close > open {
                trimmed[open + 1..close].trim().to_string()
            } else {
                guid.clone()
            }
        } else {
            guid.clone()
        };
        plans.push(PowerPlanItem { guid, name, active });
    }
    plans
}

fn parse_powercfg_ac_index(output: &str) -> Option<u32> {
    for line in output.lines() {
        let lower = line.to_lowercase();
        if lower.contains("ac") && lower.contains("0x") {
            if let Some(pos) = lower.rfind("0x") {
                let hex_part: String = line[pos + 2..]
                    .chars()
                    .take_while(|c| c.is_ascii_hexdigit())
                    .collect();
                if let Ok(val) = u32::from_str_radix(&hex_part, 16) {
                    return Some(val);
                }
            }
        }
    }
    None
}

fn logical_processor_count() -> u32 {
    unsafe {
        let mut info: SYSTEM_INFO = std::mem::zeroed();
        GetSystemInfo(&mut info);
        info.dwNumberOfProcessors
    }
}

pub fn list_power_plans() -> Result<PowerPlanReport, String> {
    let list_out = run_command_hidden("powercfg.exe", &["/list"])?;
    let plans = parse_powercfg_list(&list_out);
    let active_item = plans.iter().find(|p| p.active);
    let active_guid = active_item
        .map(|p| p.guid.clone())
        .unwrap_or_default();
    let active_name = active_item
        .map(|p| p.name.clone())
        .unwrap_or_default();

    let min_out = run_command_hidden(
        "powercfg.exe",
        &[
            "/query",
            "SCHEME_CURRENT",
            SUB_PROCESSOR_GUID,
            PROCTHROTTLEMIN_GUID,
        ],
    )
    .unwrap_or_default();
    let max_out = run_command_hidden(
        "powercfg.exe",
        &[
            "/query",
            "SCHEME_CURRENT",
            SUB_PROCESSOR_GUID,
            PROCTHROTTLEMAX_GUID,
        ],
    )
    .unwrap_or_default();

    let min_ac = parse_powercfg_ac_index(&min_out).unwrap_or(5);
    let max_ac = parse_powercfg_ac_index(&max_out).unwrap_or(100);
    let cores = logical_processor_count();

    let is_high_perf = active_guid.eq_ignore_ascii_case(HIGH_PERF_GUID)
        || active_guid.eq_ignore_ascii_case(ULTIMATE_PERF_GUID)
        || active_name.to_lowercase().contains("high performance")
        || active_name.to_lowercase().contains("ultimate performance");

    let high_idle_heat_warning = is_high_perf && min_ac >= 90 && cores >= 8;

    Ok(PowerPlanReport {
        plans,
        active_guid,
        min_processor_state_ac: min_ac,
        max_processor_state_ac: max_ac,
        high_idle_heat_warning,
    })
}

pub fn set_power_plan(guid: String) -> Result<PowerPlanReport, String> {
    apply_power_plan(&guid, true)
}

pub fn apply_power_plan(guid: &str, record_rollback: bool) -> Result<PowerPlanReport, String> {
    let trimmed = guid.trim().to_lowercase();
    if !is_valid_guid(&trimmed) {
        return Err(tr!("GUID Power Plan không hợp lệ: {guid}", "The power plan GUID is not valid: {guid}"));
    }

    let activate = || run_command_hidden("powercfg.exe", &["/setactive", &trimmed]).map(|_| ());
    let before = list_power_plans()?;
    let already_active = before.active_guid.eq_ignore_ascii_case(&trimmed);
    if !record_rollback || already_active {
        activate()?;
        return list_power_plans();
    }
    if before.active_guid.is_empty() {
        return Err(tr!(
            "Không đọc được gói nguồn đang dùng nên chưa đổi gì",
            "Nothing was changed because the current power plan could not be read"
        ));
    }

    let new_name = before
        .plans
        .iter()
        .find(|p| p.guid.eq_ignore_ascii_case(&trimmed))
        .map_or(trimmed.as_str(), |p| p.name.as_str());
    with_rollback(
        RollbackDraft {
            category: "power",
            target: "PowerPlan".to_string(),
            description: tr!("Chuyển Power Plan sang {new_name}", "Switched power plan to {new_name}"),
            previous_value: before.active_guid.clone(),
            new_value: trimmed.clone(),
            snapshot: None,
        },
        activate,
        || list_power_plans().is_ok_and(|now| now.active_guid == before.active_guid),
    )?;
    list_power_plans()
}

// ==================== Live Process Monitor ====================

fn read_ram_usage_gb() -> (f64, f64) {
    unsafe {
        let mut status: MEMORYSTATUSEX = std::mem::zeroed();
        status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut status) != 0 {
            let gb = 1024.0 * 1024.0 * 1024.0;
            let total = (status.ullTotalPhys as f64 / gb * 100.0).round() / 100.0;
            let avail = (status.ullAvailPhys as f64 / gb * 100.0).round() / 100.0;
            let used = ((total - avail).max(0.0) * 100.0).round() / 100.0;
            return (used, total);
        }
    }
    (0.0, 0.0)
}

pub fn list_top_processes() -> Result<ProcessMonitorReport, String> {
    let (ram_used_gb, ram_total_gb) = read_ram_usage_gb();

    crate::overview::wait_for_temp_scan();
    let sample = cpu::sample(Duration::from_secs(1))?;
    let own_pid = std::process::id();
    let own_webviews = process::own_webview_pids();
    let win_dir = windows_dir();
    let cores = logical_processor_count();
    let processes: Vec<LiveProcessItem> = sample
        .processes
        .into_iter()
        .map(|p| {
            // PID có thể vừa được cấp lại từ lúc đo: chỉ nhận danh tính khi khớp giờ bắt đầu.
            let identity = process_identity(p.pid)
                .filter(|i| i.started_at == p.started_at.to_string())
                .unwrap_or(ProcessIdentity { path: String::new(), started_at: String::new() });
            let core = classify_core_process(&p.name, &identity.path, &win_dir);
            LiveProcessItem {
                work_related: is_work_related(&p.name, &identity.path),
                pid: p.pid,
                name: p.name,
                cpu_percent: p.cpu_percent,
                ram_mb: p.ram_mb,
                path: identity.path,
                started_at: identity.started_at,
                is_protected_system: p.pid == own_pid
                    || own_webviews.contains(&p.pid)
                    || core == CoreProcess::Genuine,
                is_impostor: core == CoreProcess::Impostor,
            }
        })
        .collect();

    let high_cpu_alert = high_cpu_alert(&processes, cores);

    Ok(ProcessMonitorReport {
        sampled_at: now_iso(),
        total_cpu_percent: sample.total_percent,
        ram_used_gb,
        ram_total_gb,
        high_cpu_alert,
        processes,
    })
}

/// Báo khi một tiến trình ăn hơn 25% cả máy hoặc hơn 3 nhân (máy nhiều nhân khó chạm mốc 25%).
fn high_cpu_alert(processes: &[LiveProcessItem], cores: u32) -> Option<String> {
    let p = processes
        .iter()
        .find(|p| {
            let busy_cores = p.cpu_percent / 100.0 * f64::from(cores);
            !p.is_protected_system && (p.cpu_percent > 25.0 || busy_cores > 3.0)
        })?;
    let hint = if p.is_impostor {
        trs!(
            " Tên giống tiến trình Windows nhưng tệp nằm sai chỗ, hãy quét virus tệp này.",
            " It is named like a Windows process but the file is in the wrong place. Scan this file for malware."
        )
    } else {
        ""
    };
    Some(tr!(
        "Cảnh báo: Tiến trình '{}' (PID {}) đang chiếm {}% CPU toàn máy, tương đương {} luồng!{hint}",
        "Warning: '{}' (PID {}) is using {}% of the total CPU, equal to {} threads!{hint}",
        p.name,
        p.pid,
        decimal(p.cpu_percent, 1),
        decimal(p.cpu_percent / 100.0 * f64::from(cores), 1)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_cpu_alert_covers_fake_system_process() {
        let item = |name: &str, protected, impostor| LiveProcessItem {
            pid: 7,
            name: name.to_string(),
            cpu_percent: 60.0,
            ram_mb: 1.0,
            path: String::new(),
            started_at: String::new(),
            is_protected_system: protected,
            is_impostor: impostor,
            work_related: false,
        };
        assert!(high_cpu_alert(&[item("svchost", true, false)], 8).is_none());
        let alert = high_cpu_alert(&[item("svchost", false, true)], 8).unwrap();
        assert!(alert.contains("sai chỗ"));
        let light = LiveProcessItem { cpu_percent: 12.0, ..item("app", false, false) };
        assert!(high_cpu_alert(std::slice::from_ref(&light), 8).is_none());
        assert!(high_cpu_alert(&[light], 36).is_some(), "4,3 luồng trên máy 36 luồng");
    }

    #[test]
    fn windows_and_defender_services_are_out_of_reach() {
        let win = Path::new(r"C:\Windows");
        for (name, path) in [
            ("Spooler", r"C:\Windows\System32\spoolsv.exe"),
            ("X", r#""C:\WINDOWS\system32\svchost.exe" -k netsvcs"#),
            ("Y", r"%SystemRoot%\System32\a.exe"),
            ("WinDefend", r#""C:\ProgramData\Microsoft\Windows Defender\Platform\4.18\MsMpEng.exe""#),
            ("Sense", r#""C:\Program Files\Windows Defender Advanced Threat Protection\MsSense.exe""#),
            ("Rong", ""),
        ] {
            assert!(is_windows_service(name, path, win), "{name}");
        }
        assert!(!is_windows_service("edgeupdate", r#""C:\Program Files (x86)\Microsoft\EdgeUpdate\u.exe" /svc"#, win));
        assert!(!is_windows_service("Gia", r"C:\Windows\System32x\a.exe", win));
    }

    #[test]
    fn only_a_failed_stop_counts_as_an_error() {
        assert!(!stopped_with_error("Stopped", "Auto", 0));
        assert!(!stopped_with_error("Stopped", "Auto", 1077));
        assert!(stopped_with_error("Stopped", "Auto", 1067));
        assert!(!stopped_with_error("Stopped", "Manual", 1067));
    }

    #[test]
    fn permissions_of_deleted_accounts_are_really_removed() {
        let dir = std::env::temp_dir().join(format!("SysSweepThuSid-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("giu.txt"), "giu").unwrap();
        let folder = ps_quote(&dir.to_string_lossy());
        let seed = format!("$t = {folder}\n")
            + r#"
$a = Get-Acl -LiteralPath $t
foreach ($n in 1..2) {
    $sid = New-Object System.Security.Principal.SecurityIdentifier("S-1-5-21-111111111-222222222-333333333-100$n")
    $a.AddAccessRule((New-Object System.Security.AccessControl.FileSystemAccessRule($sid, 'Read', 'ContainerInherit,ObjectInherit', 'None', 'Allow'))) }
Set-Acl -LiteralPath $t -AclObject $a
"#;
        run_powershell(&seed).unwrap();
        let first = clean_orphaned_sids_in(&dir);
        let second = clean_orphaned_sids_in(&dir);
        let kept = std::fs::read_to_string(dir.join("giu.txt")).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let (first, second) = (first.unwrap(), second.unwrap());
        assert_eq!((first.removed_count, second.removed_count), (2, 0));
        assert_eq!(first.remaining_ace_count, second.remaining_ace_count);
        assert_eq!(kept, "giu");
    }

    #[test]
    fn boot_errors_are_only_the_first_ten_minutes() {
        let event = |time: &str, id, provider: &str| BootErrorEntry {
            timestamp: format!("2026-12-26T{time}.0000000+07:00"),
            log_name: "Application".to_string(),
            event_id: id,
            provider: provider.to_string(),
            message: String::new(),
            related_service: None,
        };
        let (boot, later) = split_boot_events(
            vec![
                event("08:01:00", 7000, "Service Control Manager"),
                event("08:09:59", 1000, "Application Error"),
                event("08:10:00", 1000, "Application Error"),
                event("15:00:00", 7034, "Service Control Manager"),
                event("08:02:00", 1000, "Codex"),
                event("08:03:00", 6006, "ESENT"),
                event("08:01:30", 7023, "Netwtw10"),
                event("16:00:00", 1000, "Microsoft-Windows-Perflib"),
            ],
            "2026-12-26T08:00:00.0000000+07:00",
        );
        let ids = |v: &[BootErrorEntry]| v.iter().map(|e| e.event_id).collect::<Vec<_>>();
        assert_eq!(ids(&boot), [1000, 7000]);
        assert_eq!(ids(&later), [7034, 1000]);
    }

    #[test]
    fn startup_sources_without_a_windows_switch_are_list_only() {
        for scope in ["HKCU", "HKLM", "HKLM32", "StartupFolder", "CommonStartup"] {
            assert!(startup_item(scope, "a".into(), "b".into(), true).can_toggle, "{scope}");
        }
        for scope in ["RunOnceHKCU", "RunOnceHKLM", "RunOnceHKLM32", "StoreApp"] {
            assert!(!startup_item(scope, "a".into(), "b".into(), true).can_toggle, "{scope}");
        }
        assert!(startup_item("CommonStartup", "a".into(), "b".into(), true).requires_admin);
        assert_eq!(startup_item("RunOnceHKLM", "a".into(), "b".into(), true).scope, "RunOnce");
        assert!(apply_startup_toggle("StoreApp::a\\b", false, true).is_err());
    }

    #[test]
    fn store_startup_state_and_label() {
        assert_eq!(
            [0, 1, 2, 3, 4].map(store_startup_enabled),
            [false, false, true, false, true]
        );
        assert_eq!(store_app_label("AppleInc.AppleDevices_nzyj5cx40ttqa"), "AppleDevices");
        assert_eq!(store_app_label("Spotify"), "Spotify");
    }

    #[test]
    fn reverting_a_service_restarts_it_then_its_dependents() {
        let snapshot = ServiceSnapshot {
            was_running: true,
            delayed_auto_start: false,
            dependents: vec!["C".to_string(), "B".to_string()],
        };
        assert_eq!(services_to_restart("A", StartMode::Auto, &snapshot), ["A", "B", "C"]);
        // Dịch vụ Disabled không khởi động được, dù lúc trước đang chạy dở.
        assert!(services_to_restart("A", StartMode::Disabled, &snapshot).is_empty());
        let stopped = ServiceSnapshot { was_running: false, ..snapshot };
        assert!(services_to_restart("A", StartMode::Auto, &stopped).is_empty());
    }

    #[test]
    fn microsoft_tasks_are_refused_and_backup_round_trips() {
        assert!(check_task_target(r"\Microsoft\Windows\Defrag\", "ScheduledDefrag").is_err());
        assert!(check_task_target(r"\", " ").is_err());
        assert!(check_task_target(r"\", "Bao’s backup").is_ok());

        let backup = TaskBackup {
            path: r"\".to_string(),
            name: "Bao’s backup [1]".to_string(),
            needs_password: true,
            xml: "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n<Task/>".to_string(),
        };
        let bytes = serde_json::to_vec(&backup).unwrap();
        assert_eq!(serde_json::from_slice::<TaskBackup>(&bytes).unwrap(), backup);
        assert_eq!(safe_file_name(r"Sao lưu\C:*"), "Sao lưu_C__");
    }

    /// Chỉ đọc: chạy hai kịch bản đọc trạng thái trên máy thật để bắt lỗi cú pháp PowerShell.
    #[test]
    fn read_only_scripts_parse_on_this_machine() {
        let rpc = read_service_state("RpcSs").expect("RpcSs luôn có trên Windows");
        assert_eq!(rpc.name, "RpcSs");
        assert!(rpc.snapshot().was_running);
        let missing = read_service_state("Không có 'dịch vụ’ này").unwrap_err();
        assert!(missing.contains("Không tìm thấy dịch vụ"), "{missing}");
    }

    #[test]
    fn test_startup_approved_byte_logic() {
        assert!(startup_approved_is_enabled(None));
        assert!(startup_approved_is_enabled(Some(&[])));
        assert!(startup_approved_is_enabled(Some(&[0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])));
        assert!(startup_approved_is_enabled(Some(&[0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])));
        assert!(!startup_approved_is_enabled(Some(&[0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])));
        assert!(!startup_approved_is_enabled(Some(&[0x07, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])));

        let en = make_startup_approved_bytes(true);
        assert_eq!(en[0], 0x02);
        assert!(startup_approved_is_enabled(Some(&en)));

        let dis = make_startup_approved_bytes(false);
        assert_eq!(dis[0], 0x03);
        assert!(!startup_approved_is_enabled(Some(&dis)));
    }

    #[test]
    fn test_parse_powercfg_outputs() {
        let sample_list = "\
Existing Power Schemes (* Active)
-----------------------------------
Power Scheme GUID: 381b4222-f694-41f0-9685-ff5bb260df2e  (Balanced)
Power Scheme GUID: 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c  (High performance) *
";
        let plans = parse_powercfg_list(sample_list);
        assert_eq!(plans.len(), 2);
        assert_eq!(plans[0].name, "Balanced");
        assert!(!plans[0].active);
        assert_eq!(plans[1].guid, "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c");
        assert_eq!(plans[1].name, "High performance");
        assert!(plans[1].active);

        let sample_query = "\
    Current AC Power Setting Index: 0x00000064
    Current DC Power Setting Index: 0x00000005
";
        assert_eq!(parse_powercfg_ac_index(sample_query), Some(100));
    }

    #[test]
    fn test_is_valid_guid() {
        assert!(is_valid_guid("381b4222-f694-41f0-9685-ff5bb260df2e"));
        assert!(!is_valid_guid("381b4222-f694-41f0-9685-ff5bb260df2e; calc"));
        assert!(!is_valid_guid("not-a-guid"));
    }
}

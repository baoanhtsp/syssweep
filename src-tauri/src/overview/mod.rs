use crate::util::safe_delete::{cutoff_for, measure_contents};
use crate::{tr, trs};
use crate::disk::list_drives;
use crate::optimizer::cpu::total_percent;
use crate::optimizer::{list_power_plans, split_boot_events, BootErrorEntry, BOOT_EVENTS_PS};
use crate::security::protection::{CheckState, ProtectionProbe, PROTECTION_PS};
use crate::security::{read_physical_disks, PhysicalDiskInfo};
use crate::util::{app_data_dir, decimal, env_path, is_admin, load_store, run_powershell, save_store};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemOverview {
    pub is_admin: bool,
    pub os_name: String,
    pub computer_name: String,
    pub cpu_name: String,
    pub cpu_cores: u32,
    pub cpu_threads: u32,
    pub cpu_load_percent: f64,
    pub ram_total_gb: f64,
    pub ram_used_gb: f64,
    pub ram_free_gb: f64,
    pub system_drive_free_gb: f64,
    pub system_drive_total_gb: f64,
    pub power_plan_name: String,
    pub power_plan_guid: String,
    pub min_cpu_percent: u32,
    pub last_welcome_seconds: Option<f64>,
    pub temp_file_count: u64,
    pub temp_size_bytes: u64,
    pub temp_orphaned_sids: usize,
    /// Lỗi trong 10 phút đầu sau khi bật máy.
    pub boot_error_count: usize,
    /// Ứng dụng sập, dịch vụ lỗi về sau.
    pub runtime_error_count: usize,
    pub boot_events_readable: bool,
    pub antivirus_state: CheckState,
    pub other_antivirus: Vec<String>,
    pub firewall_state: CheckState,
    pub health_score: u32,
    pub alerts: Vec<OverviewAlert>,
    /// Cảnh báo người dùng đã bỏ qua: không trừ điểm.
    pub ignored_alerts: Vec<OverviewAlert>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverviewAlert {
    pub id: String,
    pub severity: String,
    pub title: String,
    pub detail: String,
    pub target_page: String,
    /// Thẻ cần mở trong trang Tối ưu.
    pub target_tab: Option<String>,
    /// Số điểm sức khỏe bị trừ, 0 nếu chỉ nhắc.
    pub points: u32,
    pub can_ignore: bool,
}

const DISK_FAILING: &str = "disk-failing";

/// Tình trạng xấu nhất trong các ổ, kèm tên ổ đó.
#[derive(Debug, Clone)]
pub enum DiskHealth {
    Fine,
    Warning(String),
    Failing(String),
    Unreadable,
}

impl DiskHealth {
    fn of(disks: &Result<Vec<PhysicalDiskInfo>, String>) -> Self {
        let Ok(disks) = disks else {
            return Self::Unreadable;
        };
        let find = |status: &str| {
            disks
                .iter()
                .find(|d| d.health_status.trim().eq_ignore_ascii_case(status))
                .map(|d| d.friendly_name.clone())
        };
        find("Unhealthy")
            .map(Self::Failing)
            .or_else(|| find("Warning").map(Self::Warning))
            .unwrap_or(Self::Fine)
    }
}

#[derive(Debug, Clone)]
pub struct HealthInputs {
    pub antivirus: CheckState,
    pub firewall: CheckState,
    pub system_drive_free_gb: f64,
    pub system_drive_total_gb: f64,
    pub temp_size_bytes: u64,
    pub temp_file_count: u64,
    pub temp_orphaned_sids: usize,
    pub last_welcome_seconds: Option<f64>,
    pub boot_error_count: usize,
    pub runtime_error_count: usize,
    pub high_idle_heat_warning: bool,
    pub min_cpu_percent: u32,
    pub power_plan_name: String,
    pub disk_health: DiskHealth,
}

/// Không đọc được không phải là đang tắt: chỉ báo, không trừ điểm.
fn unchecked_alert(id: &str, title: &str) -> OverviewAlert {
    OverviewAlert {
        id: id.to_string(),
        severity: "info".to_string(),
        title: title.to_string(),
        detail: tr!(
            "Windows không trả lời nên điểm sức khỏe chưa tính phần này. Xem lại trong Windows Security.",
            "Windows did not answer, so this part is not counted in the health score. Check it in Windows Security."
        ),
        target_page: "security".to_string(),
        ..Default::default()
    }
}

pub fn compute_alerts(inp: &HealthInputs) -> Vec<OverviewAlert> {
    let mut alerts = Vec::new();

    match inp.antivirus {
        CheckState::On => {}
        CheckState::Off => {
            alerts.push(OverviewAlert {
                points: 25,
                id: "antivirus-off".to_string(),
                severity: "danger".to_string(),
                title: tr!("Không có phần mềm diệt virus nào đang bật", "No antivirus is turned on"),
                detail: tr!(
                    "Defender không bảo vệ theo thời gian thực và không thấy phần mềm hãng khác thay thế. Kiểm tra trong mục Bảo mật.",
                    "Defender real-time protection is off and no other antivirus was found. Check the Security & Drives page."
                ),
                target_page: "security".to_string(),
                ..Default::default()
            });
        }
        CheckState::Unknown => alerts.push(unchecked_alert(
            "antivirus-unknown",
            trs!("Không kiểm được trạng thái diệt virus", "Antivirus status could not be checked"),
        )),
    }

    match inp.firewall {
        CheckState::On => {}
        CheckState::Off => {
            alerts.push(OverviewAlert {
                points: 15,
                id: "firewall-off".to_string(),
                severity: "danger".to_string(),
                title: tr!("Tường lửa Windows chưa bật đủ 3 cấu hình", "Windows Firewall is not on for all 3 profiles"),
                detail: tr!(
                    "Ít nhất một cấu hình Firewall (Domain/Private/Public) đang bị tắt.",
                    "At least one firewall profile (Domain/Private/Public) is turned off."
                ),
                target_page: "security".to_string(),
                ..Default::default()
            });
        }
        CheckState::Unknown => alerts.push(unchecked_alert(
            "firewall-unknown",
            trs!("Không kiểm được trạng thái tường lửa", "Firewall status could not be checked"),
        )),
    }

    if inp.system_drive_total_gb > 0.0 {
        let free_pct = (inp.system_drive_free_gb / inp.system_drive_total_gb) * 100.0;
        if free_pct < 10.0 || inp.system_drive_free_gb < 15.0 {
            alerts.push(OverviewAlert {
                points: 15,
                id: "disk-c-critical".to_string(),
                severity: "danger".to_string(),
                title: tr!(
                    "Ổ đĩa hệ thống sắp đầy (còn {} GB)",
                    "The system drive is almost full ({} GB left)",
                    decimal(inp.system_drive_free_gb, 1)
                ),
                detail: tr!(
                    "Ổ C: dưới ngưỡng an toàn có thể làm Windows và bộ nhớ ảo bị chậm rõ rệt.",
                    "Free space on drive C: is below the safe level. Windows and virtual memory can become much slower."
                ),
                target_page: "disk".to_string(),
                ..Default::default()
            });
        } else if free_pct < 20.0 || inp.system_drive_free_gb < 30.0 {
            alerts.push(OverviewAlert {
                points: 7,
                id: "disk-c-low".to_string(),
                severity: "warn".to_string(),
                title: tr!(
                    "Dung lượng trống ổ C hơi thấp ({} GB)",
                    "Free space on drive C: is a bit low ({} GB)",
                    decimal(inp.system_drive_free_gb, 1)
                ),
                detail: tr!(
                    "Nên quét phân tích ổ đĩa để giải phóng các tệp lớn hoặc thư mục rác.",
                    "Scan with Disk Analyzer to find large files or junk folders you can remove."
                ),
                target_page: "disk".to_string(),
                ..Default::default()
            });
        }
    }

    let temp_gb = inp.temp_size_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    if inp.temp_size_bytes >= 2 * 1024 * 1024 * 1024 || inp.temp_file_count >= 10_000 {
        alerts.push(OverviewAlert {
            points: 8,
            id: "temp-heavy".to_string(),
            severity: "warn".to_string(),
            title: tr!(
                "Thư mục %TEMP% tích tụ lớn ({} GB / {} tệp)",
                "The %TEMP% folder has grown large ({} GB / {} files)",
                decimal(temp_gb, 2), inp.temp_file_count
            ),
            detail: tr!(
                "Tính tệp cũ hơn 24 giờ. Bật lịch tự dọn ở trang Dọn rác nhanh thì không phải nhắc lại.",
                "Counts files older than 24 hours. Turn on automatic cleanup on the Quick Clean page to stop this coming back."
            ),
            target_page: "clean".to_string(),
            ..Default::default()
        });
    } else if inp.temp_size_bytes >= 500 * 1024 * 1024 || inp.temp_file_count >= 3_000 {
        alerts.push(OverviewAlert {
            points: 4,
            id: "temp-moderate".to_string(),
            severity: "info".to_string(),
            title: tr!(
                "Thư mục %TEMP% có {} tệp ({:.0} MB)",
                "The %TEMP% folder has {} files ({:.0} MB)",
                inp.temp_file_count,
                inp.temp_size_bytes as f64 / (1024.0 * 1024.0)
            ),
            detail: tr!("Có thể dọn sạch nhanh trong mục Dọn rác nhanh.", "You can clear it on the Quick Clean page."),
            target_page: "clean".to_string(),
            ..Default::default()
        });
    }

    if inp.temp_orphaned_sids > 0 {
        alerts.push(OverviewAlert {
            points: 6,
            id: "temp-orphaned-sids".to_string(),
            severity: "warn".to_string(),
            title: tr!(
                "Thư mục tạm còn {} quyền của tài khoản đã xóa",
                "Temp folder permissions left by deleted accounts: {}",
                inp.temp_orphaned_sids
            ),
            detail: tr!(
                "Có thể làm Windows mở thư mục tạm và đăng nhập chậm hơn.",
                "They can slow down sign-in and access to temp files."
            ),
            target_page: "optimize".to_string(),
            ..Default::default()
        });
    }

    if let Some(sec) = inp.last_welcome_seconds {
        if sec > 30.0 {
            alerts.push(OverviewAlert {
                points: 12,
                id: "welcome-slow".to_string(),
                severity: "danger".to_string(),
                title: tr!(
                    "Màn hình Welcome đăng nhập chậm ({} giây)",
                    "The Welcome screen is slow at sign-in ({} seconds)",
                    decimal(sec, 1)
                ),
                detail: tr!(
                    "Thư mục tạm quá nhiều tệp hoặc còn quyền sót có thể gây chậm: xử lý hai mục đó trước. Số này đo lại ở lần bật máy sau.",
                    "Too many temp files or leftover permissions can cause this, so fix those first. It is measured again at the next startup."
                ),
                target_page: "optimize".to_string(),
                ..Default::default()
            });
        } else if sec > 12.0 {
            alerts.push(OverviewAlert {
                points: 6,
                id: "welcome-warn".to_string(),
                severity: "warn".to_string(),
                title: tr!(
                    "Thời gian đăng nhập Welcome hơi cao ({} giây)",
                    "The Welcome screen takes a little long at sign-in ({} seconds)",
                    decimal(sec, 1)
                ),
                detail: tr!(
                    "Tắt bớt mục khởi động không cần thiết sẽ rút ngắn thời gian vào màn hình chính.",
                    "Turning off startup apps you do not need gets you to the desktop sooner."
                ),
                target_page: "optimize".to_string(),
                ..Default::default()
            });
        }
    }

    if inp.boot_error_count >= 5 {
        alerts.push(OverviewAlert {
            points: 10,
            id: "boot-errors-high".to_string(),
            severity: "warn".to_string(),
            title: tr!(
                "Ghi nhận {} lỗi trong 10 phút đầu sau khi bật máy",
                "{} errors in the first 10 minutes after startup",
                inp.boot_error_count
            ),
            detail: tr!(
                "Xem chi tiết Event Viewer tại mục Tối ưu khởi động để tắt dịch vụ gây lỗi.",
                "See the Event Viewer details under Windows Optimizer › Boot, then turn off the service that causes them."
            ),
            target_page: "optimize".to_string(),
            ..Default::default()
        });
    } else if inp.boot_error_count > 0 {
        alerts.push(OverviewAlert {
            points: 4,
            id: "boot-errors-some".to_string(),
            severity: "info".to_string(),
            title: tr!(
                "Có {} lỗi trong 10 phút đầu sau khi bật máy",
                "Errors in the first 10 minutes after startup: {}",
                inp.boot_error_count
            ),
            detail: tr!(
                "Bạn có thể kiểm tra nhật ký khởi động trong mục Tối ưu Windows.",
                "You can check the startup log on the Windows Optimizer page."
            ),
            target_page: "optimize".to_string(),
            ..Default::default()
        });
    }

    // Ứng dụng sập không phải lỗi của Windows nên chỉ nhắc, không trừ điểm.
    if inp.runtime_error_count >= 5 {
        alerts.push(OverviewAlert {
            points: 0,
            id: "runtime-errors".to_string(),
            severity: "info".to_string(),
            title: tr!(
                "{} lần ứng dụng sập hoặc dịch vụ lỗi từ khi bật máy",
                "{} app crashes or service failures since the PC started",
                inp.runtime_error_count
            ),
            detail: tr!(
                "Xem ứng dụng nào hay sập trong mục Tối ưu Windows.",
                "See which apps crash often on the Windows Optimizer page."
            ),
            target_page: "optimize".to_string(),
            ..Default::default()
        });
    }

    if inp.high_idle_heat_warning {
        alerts.push(OverviewAlert {
            points: 6,
            id: "power-high-idle".to_string(),
            severity: "warn".to_string(),
            title: tr!(
                "Power Plan '{}' đang giữ xung CPU tối thiểu {}%",
                "Power plan '{}' keeps the CPU at {}% minimum speed",
                inp.power_plan_name, inp.min_cpu_percent
            ),
            detail: tr!(
                "CPU nhiều nhân có thể nóng và tốn điện hơn khi rảnh — nên cân nhắc Balanced.",
                "A multi-core CPU can run hotter and use more power when idle. Consider switching to Balanced."
            ),
            target_page: "optimize".to_string(),
            ..Default::default()
        });
    }

    match inp.disk_health {
        DiskHealth::Fine => {}
        DiskHealth::Failing(ref name) => alerts.insert(
            0,
            OverviewAlert {
                points: 40,
                id: DISK_FAILING.to_string(),
                severity: "danger".to_string(),
                title: tr!("Ổ cứng {name} báo sắp hỏng", "Drive {name} reports that it is about to fail"),
                detail: tr!(
                    "Sao lưu dữ liệu quan trọng sang ổ khác ngay hôm nay, rồi thay ổ.",
                    "Back up your important data to another drive today, then replace this one."
                ),
                target_page: "security".to_string(),
                ..Default::default()
            },
        ),
        DiskHealth::Warning(ref name) => alerts.push(OverviewAlert {
            points: 15,
            id: "disk-warning".to_string(),
            severity: "warn".to_string(),
            title: tr!("Ổ cứng {name} có dấu hiệu bất thường", "Drive {name} shows signs of trouble"),
            detail: tr!(
                "Nên sao lưu dữ liệu quan trọng và theo dõi ổ này.",
                "Back up your important data and keep an eye on this drive."
            ),
            target_page: "security".to_string(),
            ..Default::default()
        }),
        DiskHealth::Unreadable => {
            alerts.push(unchecked_alert("disk-unknown", trs!(
                "Không đọc được tình trạng ổ cứng",
                "Drive health could not be read"
            )))
        }
    }

    for alert in &mut alerts {
        alert.target_tab = match alert.id.as_str() {
            "power-high-idle" => Some("power".to_string()),
            _ if alert.target_page == "optimize" => Some("boot".to_string()),
            _ => None,
        };
        alert.can_ignore = alert.id != DISK_FAILING;
    }
    alerts
}

pub fn health_score(alerts: &[OverviewAlert]) -> u32 {
    100u32.saturating_sub(alerts.iter().map(|a| a.points).sum())
}

fn read_memory_gb() -> (f64, f64, f64) {
    unsafe {
        let mut status: MEMORYSTATUSEX = std::mem::zeroed();
        status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut status) != 0 {
            let gb = 1024.0 * 1024.0 * 1024.0;
            let total = (status.ullTotalPhys as f64 / gb * 100.0).round() / 100.0;
            let free = (status.ullAvailPhys as f64 / gb * 100.0).round() / 100.0;
            let used = ((total - free).max(0.0) * 100.0).round() / 100.0;
            return (total, used, free);
        }
    }
    (0.0, 0.0, 0.0)
}

/// Số đo cho biểu đồ chạy trực tiếp.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveLoad {
    pub cpu_percent: f64,
    pub ram_total_gb: f64,
    pub ram_used_gb: f64,
}

pub fn live_load() -> Result<LiveLoad, String> {
    let (ram_total_gb, ram_used_gb, _) = read_memory_gb();
    let cpu_percent = crate::optimizer::cpu::percent_since_last()
        .ok_or(trs!("Windows không trả thời gian CPU", "Windows did not return CPU times"))?;
    Ok(LiveLoad { cpu_percent, ram_total_gb, ram_used_gb })
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PsOverviewInfo {
    #[serde(default)]
    os_name: String,
    #[serde(default)]
    cpu_name: String,
    #[serde(default)]
    cpu_cores: u32,
    #[serde(default)]
    cpu_threads: u32,
    #[serde(default)]
    last_welcome_seconds: Option<f64>,
    #[serde(default)]
    temp_orphaned_sids: usize,
    #[serde(default)]
    last_boot_time: String,
    #[serde(default, deserialize_with = "crate::util::deserialize_vec_or_single")]
    events: Vec<BootErrorEntry>,
    #[serde(default)]
    events_readable: bool,
    #[serde(default)]
    protection: ProtectionProbe,
}

fn query_ps_overview() -> PsOverviewInfo {
    let script = r#"
$dispVer = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion' -Name DisplayVersion -ErrorAction SilentlyContinue).DisplayVersion
$ubr = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion' -Name UBR -ErrorAction SilentlyContinue).UBR
$osCaption = if ($os) { $os.Caption.Trim() } else { 'Windows' }
$osBuild = if ($os) { $os.BuildNumber } else { '' }
$fullBuild = if ($null -ne $ubr -and $osBuild) { "$osBuild.$ubr" } else { $osBuild }
$osName = if ($dispVer) { "$osCaption $dispVer ($fullBuild)".Trim() } elseif ($fullBuild) { "$osCaption ($fullBuild)".Trim() } else { $osCaption }

$cpu = Get-CimInstance Win32_Processor -Property Name, NumberOfCores, NumberOfLogicalProcessors -ErrorAction SilentlyContinue | Select-Object -First 1
$cpuName = if ($cpu) { $cpu.Name.Trim() } else { 'Unknown CPU' }
$cpuCores = if ($cpu) { [uint32]$cpu.NumberOfCores } else { [uint32][Environment]::ProcessorCount }
$cpuThreads = if ($cpu) { [uint32]$cpu.NumberOfLogicalProcessors } else { [uint32][Environment]::ProcessorCount }

# Latest Welcome logon duration
$lastWelcome = $null
try {
    $profEvents = Get-WinEvent -FilterHashtable @{
        LogName = 'Microsoft-Windows-User Profile Service/Operational'
        Id = @(1, 2)
    } -MaxEvents 40 -ErrorAction SilentlyContinue | Sort-Object TimeCreated
    $pending = $null
    foreach ($ev in $profEvents) {
        if ($ev.Id -eq 1) { $pending = $ev.TimeCreated }
        elseif ($ev.Id -eq 2 -and $null -ne $pending) {
            $dur = ($ev.TimeCreated - $pending).TotalSeconds
            if ($dur -ge 0 -and $dur -le 600) {
                $lastWelcome = [math]::Round($dur, 2)
            }
            $pending = $null
        }
    }
} catch {}

# Temp orphaned SIDs
$orphans = 0
$tempPath = Join-Path $env:LOCALAPPDATA 'Temp'
if (Test-Path -LiteralPath $tempPath) {
    try {
        $sids = (Get-Acl -LiteralPath $tempPath).Access |
            Where-Object { -not $_.IsInherited -and $_.IdentityReference.Value -match '^S-1-5-21-' } |
            Select-Object -ExpandProperty IdentityReference -Unique
        $orphans = @($sids).Count
    } catch {}
}

[PSCustomObject]@{
    osName = $osName
    cpuName = $cpuName
    cpuCores = $cpuCores
    cpuThreads = $cpuThreads
    lastWelcomeSeconds = $lastWelcome
    tempOrphanedSids = $orphans
    lastBootTime = $lastBoot.ToString('o')
    events = @($rawEvents)
    eventsReadable = $eventsReadable
    protection = $protection
} | ConvertTo-Json -Depth 5 -Compress
"#;

    run_powershell(&format!("{BOOT_EVENTS_PS}{PROTECTION_PS}{script}"))
        .ok()
        .and_then(|s| serde_json::from_str::<PsOverviewInfo>(&s).ok())
        .unwrap_or_default()
}

static IGNORED_LOCK: Mutex<()> = Mutex::new(());

fn ignored_store() -> Result<PathBuf, String> {
    Ok(app_data_dir()?.join("ignored-alerts.json"))
}

/// Danh sách hỏng thì coi như chưa bỏ qua gì: hiện thừa cảnh báo vẫn hơn giấu mất.
fn ignored_ids() -> Vec<String> {
    ignored_store()
        .and_then(|p| load_store(&p))
        .ok()
        .flatten()
        .unwrap_or_default()
}

pub fn set_alert_ignored(id: String, ignored: bool) -> Result<(), String> {
    if ignored && id == DISK_FAILING {
        return Err(tr!("Không bỏ qua được cảnh báo ổ cứng sắp hỏng", "The alert about a failing drive cannot be ignored"));
    }
    let _guard = IGNORED_LOCK.lock().map_err(|_| tr!("Lỗi đồng bộ danh sách cảnh báo", "Could not access the alert list"))?;
    let mut ids = ignored_ids();
    ids.retain(|i| *i != id);
    if ignored {
        ids.push(id);
    }
    save_store(&ignored_store()?, &ids)
}

/// Số lượt đang cộng thư mục Temp. Việc này dùng mọi luồng CPU nên đo CPU cùng lúc sẽ ra số của
/// chính SysSweep.
/// Bằng tuổi tệp mặc định của Dọn rác nhanh.
const TEMP_MIN_AGE_HOURS: u32 = 24;
static TEMP_SCANS: AtomicUsize = AtomicUsize::new(0);

pub fn wait_for_temp_scan() {
    let started = Instant::now();
    while TEMP_SCANS.load(Ordering::Relaxed) > 0 && started.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub fn get_system_overview() -> Result<SystemOverview, String> {
    let admin = is_admin();
    let computer_name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows-PC".to_string());
    let (ram_total_gb, ram_used_gb, ram_free_gb) = read_memory_gb();

    let sys_drive_letter = std::env::var("SystemDrive")
        .unwrap_or_else(|_| "C:".to_string())
        .to_uppercase();

    let drives = list_drives().unwrap_or_default();
    let (system_drive_free_gb, system_drive_total_gb) = drives
        .iter()
        .find(|d| d.letter.eq_ignore_ascii_case(&sys_drive_letter))
        .map(|d| {
            let gb = 1024.0 * 1024.0 * 1024.0;
            (
                (d.free_bytes as f64 / gb * 100.0).round() / 100.0,
                (d.total_bytes as f64 / gb * 100.0).round() / 100.0,
            )
        })
        .unwrap_or((0.0, 0.0));

    let temp_dir = env_path("LOCALAPPDATA")
        .map(|p| p.join("Temp"))
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows\Temp"));

    let cpu_load = total_percent(Duration::from_millis(400));

    // Run Temp scan, Power plan check, and PS system snapshot concurrently
    let ((temp_stats, power_report), (ps_info, disks)) = rayon::join(
        || {
            rayon::join(
                || {
                    TEMP_SCANS.fetch_add(1, Ordering::Relaxed);
                    // Chỉ tính phần Dọn rác nhanh dọn được, để bấm dọn xong thì cảnh báo hết
                    let stats = measure_contents(&temp_dir, cutoff_for(TEMP_MIN_AGE_HOURS));
                    TEMP_SCANS.fetch_sub(1, Ordering::Relaxed);
                    stats
                },
                list_power_plans,
            )
        },
        || rayon::join(query_ps_overview, read_physical_disks),
    );

    let (temp_size_bytes, temp_file_count) = (temp_stats.bytes, temp_stats.files);
    let (boot_errors, runtime_errors) = split_boot_events(ps_info.events, &ps_info.last_boot_time);
    let antivirus_state = ps_info.protection.antivirus_state();
    let firewall_state = ps_info.protection.firewall_state();

    let (power_plan_name, power_plan_guid, min_cpu_percent, high_idle_heat_warning) =
        match power_report {
            Ok(pr) => {
                let name = pr
                    .plans
                    .iter()
                    .find(|p| p.active)
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| "Balanced".to_string());
                (
                    name,
                    pr.active_guid,
                    pr.min_processor_state_ac,
                    pr.high_idle_heat_warning,
                )
            }
            Err(_) => (tr!("Không xác định", "Unknown"), String::new(), 5, false),
        };

    let found = compute_alerts(&HealthInputs {
        antivirus: antivirus_state,
        firewall: firewall_state,
        system_drive_free_gb,
        system_drive_total_gb,
        temp_size_bytes,
        temp_file_count,
        temp_orphaned_sids: ps_info.temp_orphaned_sids,
        last_welcome_seconds: ps_info.last_welcome_seconds,
        // Đăng nhập chậm (6006) đã có cảnh báo và điểm trừ riêng
        boot_error_count: boot_errors.iter().filter(|e| e.event_id != 6006).count(),
        runtime_error_count: runtime_errors.len(),
        high_idle_heat_warning,
        min_cpu_percent,
        power_plan_name: power_plan_name.clone(),
        disk_health: DiskHealth::of(&disks),
    });
    let ignored = ignored_ids();
    let (ignored_alerts, alerts): (Vec<_>, Vec<_>) =
        found.into_iter().partition(|a| a.can_ignore && ignored.contains(&a.id));

    Ok(SystemOverview {
        is_admin: admin,
        os_name: if ps_info.os_name.is_empty() {
            "Windows".to_string()
        } else {
            ps_info.os_name
        },
        computer_name,
        cpu_name: if ps_info.cpu_name.is_empty() {
            "CPU".to_string()
        } else {
            ps_info.cpu_name
        },
        cpu_cores: ps_info.cpu_cores,
        cpu_threads: ps_info.cpu_threads,
        cpu_load_percent: cpu_load.unwrap_or(0.0),
        ram_total_gb,
        ram_used_gb,
        ram_free_gb,
        system_drive_free_gb,
        system_drive_total_gb,
        power_plan_name,
        power_plan_guid,
        min_cpu_percent,
        last_welcome_seconds: ps_info.last_welcome_seconds,
        temp_file_count,
        temp_size_bytes,
        temp_orphaned_sids: ps_info.temp_orphaned_sids,
        boot_error_count: boot_errors.len(),
        runtime_error_count: runtime_errors.len(),
        boot_events_readable: ps_info.events_readable,
        antivirus_state,
        other_antivirus: ps_info.protection.other_antivirus(),
        firewall_state,
        health_score: health_score(&alerts),
        alerts,
        ignored_alerts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_health_score_perfect_system() {
        let alerts = compute_alerts(&HealthInputs {
            antivirus: CheckState::On,
            firewall: CheckState::On,
            system_drive_free_gb: 200.0,
            system_drive_total_gb: 500.0,
            temp_size_bytes: 50 * 1024 * 1024,
            temp_file_count: 100,
            temp_orphaned_sids: 0,
            last_welcome_seconds: Some(4.2),
            boot_error_count: 0,
            runtime_error_count: 0,
            high_idle_heat_warning: false,
            min_cpu_percent: 5,
            power_plan_name: "Balanced".to_string(),
            disk_health: DiskHealth::Fine,
        });
        let score = health_score(&alerts);
        assert_eq!(score, 100);
        assert!(alerts.is_empty());
    }

    #[test]
    fn test_health_score_clamps_and_flags_all_issues() {
        let alerts = compute_alerts(&HealthInputs {
            antivirus: CheckState::Off,
            firewall: CheckState::Off,
            system_drive_free_gb: 5.0,
            system_drive_total_gb: 256.0,
            temp_size_bytes: 5 * 1024 * 1024 * 1024,
            temp_file_count: 25_000,
            temp_orphaned_sids: 29,
            last_welcome_seconds: Some(45.0),
            boot_error_count: 10,
            runtime_error_count: 0,
            high_idle_heat_warning: true,
            min_cpu_percent: 100,
            power_plan_name: "High performance".to_string(),
            disk_health: DiskHealth::Fine,
        });
        let score = health_score(&alerts);
        assert!(score <= 5, "Expected very low score, got {score}");
        assert!(score <= 100);
        assert_eq!(alerts.len(), 8);
        assert!(alerts.iter().any(|a| a.id == "antivirus-off" && a.severity == "danger"));
        assert!(alerts.iter().any(|a| a.id == "temp-orphaned-sids" && a.target_page == "optimize"));
        assert!(alerts.iter().any(|a| a.id == "power-high-idle"));
    }

    #[test]
    fn test_health_score_zero_total_drive_does_not_nan() {
        let alerts = compute_alerts(&HealthInputs {
            antivirus: CheckState::On,
            firewall: CheckState::On,
            system_drive_free_gb: 0.0,
            system_drive_total_gb: 0.0,
            temp_size_bytes: 0,
            temp_file_count: 0,
            temp_orphaned_sids: 0,
            last_welcome_seconds: None,
            boot_error_count: 0,
            runtime_error_count: 0,
            high_idle_heat_warning: false,
            min_cpu_percent: 5,
            power_plan_name: "Balanced".to_string(),
            disk_health: DiskHealth::Fine,
        });
        let score = health_score(&alerts);
        assert_eq!(score, 100);
    }

    #[test]
    fn unchecked_protection_and_app_crashes_cost_no_points() {
        let alerts = compute_alerts(&HealthInputs {
            antivirus: CheckState::Unknown,
            firewall: CheckState::Unknown,
            system_drive_free_gb: 200.0,
            system_drive_total_gb: 500.0,
            temp_size_bytes: 0,
            temp_file_count: 0,
            temp_orphaned_sids: 0,
            last_welcome_seconds: None,
            boot_error_count: 0,
            runtime_error_count: 40,
            high_idle_heat_warning: false,
            min_cpu_percent: 5,
            power_plan_name: "Balanced".to_string(),
            disk_health: DiskHealth::Fine,
        });
        let score = health_score(&alerts);
        assert_eq!(score, 100);
        let ids: Vec<&str> = alerts.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["antivirus-unknown", "firewall-unknown", "runtime-errors"]);
        assert!(alerts.iter().all(|a| a.severity == "info"));
    }

    #[test]
    fn a_failing_disk_comes_first_and_cannot_be_ignored() {
        let disk = |name: &str, status: &str| PhysicalDiskInfo {
            friendly_name: name.to_string(),
            health_status: status.to_string(),
            ..Default::default()
        };
        let health = |disks| DiskHealth::of(&Ok(disks));
        assert!(matches!(health(vec![disk("A", "Healthy"), disk("USB", "Unknown")]), DiskHealth::Fine));
        assert!(matches!(DiskHealth::of(&Err(String::new())), DiskHealth::Unreadable));
        let alerts = compute_alerts(&HealthInputs {
            antivirus: CheckState::Off,
            firewall: CheckState::On,
            system_drive_free_gb: 200.0,
            system_drive_total_gb: 500.0,
            temp_size_bytes: 0,
            temp_file_count: 0,
            temp_orphaned_sids: 0,
            last_welcome_seconds: None,
            boot_error_count: 0,
            runtime_error_count: 0,
            high_idle_heat_warning: true,
            min_cpu_percent: 100,
            power_plan_name: "High performance".to_string(),
            disk_health: health(vec![disk("A", "Warning"), disk("B", "Unhealthy")]),
        });
        assert_eq!(alerts[0].id, DISK_FAILING);
        assert!(alerts[0].title.contains('B') && !alerts[0].can_ignore);
        assert_eq!(health_score(&alerts), 100 - 40 - 25 - 6);
        let power = alerts.iter().find(|a| a.id == "power-high-idle").unwrap();
        assert_eq!(power.target_tab.as_deref(), Some("power"));
        assert!(set_alert_ignored(DISK_FAILING.to_string(), true).is_err());
    }

    /// Chỉ đọc: bắt lỗi cú pháp PowerShell và lệch kiểu dữ liệu trên máy thật.
    #[test]
    fn overview_script_runs_and_parses_on_this_machine() {
        let info = query_ps_overview();
        assert!(!info.os_name.is_empty() && !info.last_boot_time.is_empty());
    }
}

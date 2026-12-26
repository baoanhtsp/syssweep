mod origin;
pub mod privacy;
pub mod protection;

use crate::disk::{list_drives, DriveInfo};
use crate::optimizer::cpu::running_processes;
use crate::optimizer::process::{
    classify_core_process, is_windows_owned_path, process_identity, CoreProcess,
};
use crate::{tr, trs};
use crate::util::{
    app_data_dir, now_iso, ps_quote, reg_read_dword_path, reg_read_string_path, run_powershell,
    run_powershell_timeout, windows_dir,
};
use chrono::{DateTime, Duration, Local};
use origin::{writable_without_admin, InstalledApps, Origin};
use protection::{CheckState, FirewallStatus, ProtectionProbe, PROTECTION_PS};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use windows_sys::Win32::System::Registry::HKEY_CURRENT_USER;

static TRUSTED_PROCESSES_LOCK: Mutex<()> = Mutex::new(());

/// Cảnh báo cũ hơn mốc này mà đã xử lý xong thì không ảnh hưởng kết luận.
const THREAT_FRESH_DAYS: i64 = 30;
const AUDIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(180);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecurityReport {
    pub audited_at: String,
    pub defender: DefenderStatus,
    /// Có phần mềm diệt virus nào đang bảo vệ máy hay không, kể cả hãng khác.
    pub antivirus_state: CheckState,
    pub other_antivirus: Vec<String>,
    pub firewall_state: CheckState,
    pub firewall: Vec<FirewallStatus>,
    pub processes_checked: usize,
    /// Đang chạy nhưng Windows không cho đọc đường dẫn hoặc chữ ký.
    pub processes_skipped: usize,
    pub unsigned_processes: Vec<ProcessSecurityEntry>,
    pub unusual_path_processes: Vec<ProcessSecurityEntry>,
    pub outbound_connections: Vec<OutboundGroup>,
    pub proxy_enabled: bool,
    pub proxy_server: String,
    pub hosts_custom_entries: Vec<HostsEntry>,
    pub recent_threats: Vec<ThreatEntry>,
    /// Phần không kiểm được: antivirus, firewall, processes, connections, hosts, threats.
    pub unchecked: Vec<String>,
    /// "clean" | "attention" | "risk" | "unknown"
    pub verdict: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DefenderStatus {
    /// `false`: Windows không trả lời, các trường bên dưới không có nghĩa là đang tắt.
    pub readable: bool,
    pub antivirus_enabled: bool,
    pub real_time_protection: bool,
    pub behavior_monitor: bool,
    pub ioav_protection: bool,
    pub nis_enabled: bool,
    pub signature_version: String,
    pub signature_updated: String,
    pub last_quick_scan: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessSecurityEntry {
    pub pid: u32,
    pub name: String,
    pub path: String,
    pub status: String,
    pub is_trusted: bool,
    /// Mang tên tiến trình Windows nhưng tệp nằm sai chỗ.
    pub is_impostor: bool,
    /// Tên phần mềm đã cài mà tệp thuộc về; rỗng khi không rõ.
    #[serde(default)]
    pub app_name: String,
    #[serde(default)]
    pub origin: Origin,
    /// `false`: tệp của phần mềm đã cài, chỉ thiếu chữ ký, không cần người dùng xem lại.
    pub needs_review: bool,
}

impl ProcessSecurityEntry {
    fn is_open(&self) -> bool {
        self.needs_review && !self.is_trusted
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboundGroup {
    pub process_name: String,
    pub connection_count: usize,
    #[serde(default)]
    pub path: String,
    #[serde(default, deserialize_with = "crate::util::deserialize_vec_or_single")]
    pub sample_remotes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostsEntry {
    pub ip: String,
    pub host: String,
    pub comment: String,
    pub is_local_safe: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreatEntry {
    pub name: String,
    pub is_active: bool,
    pub did_execute: bool,
    pub severity: u32,
    pub last_seen: Option<String>,
    /// Đã xử lý xong từ hơn 30 ngày trước.
    #[serde(default)]
    pub is_old: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveHealthReport {
    pub physical_disks: Vec<PhysicalDiskInfo>,
    /// Lý do không đọc được ổ vật lý; khi có thì danh sách rỗng không nói lên điều gì.
    pub physical_disks_error: Option<String>,
    pub volumes: Vec<DriveInfo>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhysicalDiskInfo {
    pub friendly_name: String,
    pub media_type: String,
    pub health_status: String,
    pub operational_status: String,
    pub size_bytes: u64,
    pub bus_type: String,
    pub temperature_c: Option<i32>,
}

/// Địa chỉ không dẫn ra ngoài Internet: chính máy này, mạng riêng, Tailscale, hoặc địa chỉ
/// rỗng mà danh sách chặn quảng cáo hay dùng.
pub fn is_local_safe_ip(ip: &str) -> bool {
    match ip.trim().parse::<IpAddr>().map(|ip| ip.to_canonical()) {
        Ok(IpAddr::V4(v4)) => {
            let [a, b, _, _] = v4.octets();
            v4.is_unspecified()
                || v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || (a == 100 && (64..=127).contains(&b))
        }
        Ok(IpAddr::V6(v6)) => {
            v6.is_unspecified()
                || v6.is_loopback()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
        }
        Err(_) => false,
    }
}

/// Tệp được tin cậy: tin nội dung đã xem chứ không tin đường dẫn, vì tệp có thể bị thay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct TrustedFile {
    path: String,
    /// `None` với bản ghi trước 1.2.0; được chốt ở lần kiểm tra đầu tiên.
    sha256: Option<String>,
}

fn parse_trusted_files(json: &str) -> Result<Vec<TrustedFile>, serde_json::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stored {
        PathOnly(String),
        File { path: String, sha256: Option<String> },
    }
    let stored: Vec<Stored> = serde_json::from_str(json)?;
    Ok(stored
        .into_iter()
        .map(|s| match s {
            Stored::PathOnly(path) => TrustedFile { path, sha256: None },
            Stored::File { path, sha256 } => TrustedFile { path, sha256 },
        })
        .collect())
}

fn sha256_of(path: &str) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher).ok()?;
    Some(format!("{:x}", hasher.finalize()))
}

/// Tệp ở `path` có đúng là tệp đã được tin cậy không. Chốt mã băm cho bản ghi cũ và báo qua
/// `pinned` để nơi gọi lưu lại.
fn is_trusted_file(
    list: &mut [TrustedFile],
    path: &str,
    hash: impl FnOnce(&str) -> Option<String>,
    pinned: &mut bool,
) -> bool {
    let Some(entry) = list.iter_mut().find(|t| t.path.eq_ignore_ascii_case(path)) else {
        return false;
    };
    let Some(current) = hash(path) else {
        return false;
    };
    if entry.sha256.is_none() {
        entry.sha256 = Some(current);
        *pinned = true;
        return true;
    }
    entry.sha256 == Some(current)
}

fn trusted_processes_store_path() -> Result<PathBuf, String> {
    Ok(app_data_dir()?.join("trusted-processes.json"))
}

fn lock_trusted() -> Result<std::sync::MutexGuard<'static, ()>, String> {
    TRUSTED_PROCESSES_LOCK
        .lock()
        .map_err(|_| tr!("Lỗi đồng bộ danh sách tiến trình tin cậy", "Could not access the trusted process list"))
}

fn load_trusted_files_locked() -> Result<Vec<TrustedFile>, String> {
    match fs::read_to_string(trusted_processes_store_path()?) {
        Ok(json) => parse_trusted_files(&json)
            .map_err(|e| tr!("Danh sách tiến trình tin cậy bị hỏng: {e}", "The trusted process list is damaged: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(tr!("Không đọc được danh sách tiến trình tin cậy: {e}", "Could not read the trusted process list: {e}")),
    }
}

fn save_trusted_files_locked(list: &[TrustedFile]) -> Result<(), String> {
    let path = trusted_processes_store_path()?;
    let json = serde_json::to_string_pretty(list)
        .map_err(|e| tr!("Không tuần tự hóa được trusted-processes.json: {e}", "Could not create trusted-processes.json: {e}"))?;
    fs::write(path, json).map_err(|e| tr!(
        "Không ghi được trusted-processes.json: {e}",
        "Could not write trusted-processes.json: {e}"
    ))
}

fn trusted_paths(list: Vec<TrustedFile>) -> Vec<String> {
    list.into_iter().map(|t| t.path).collect()
}

pub fn get_trusted_processes() -> Result<Vec<String>, String> {
    let _guard = lock_trusted()?;
    load_trusted_files_locked().map(trusted_paths)
}

pub fn toggle_trusted_process(path: String, trusted: bool) -> Result<Vec<String>, String> {
    let path = path.trim().to_string();
    if path.is_empty() {
        return Err(tr!("Đường dẫn tiến trình không được trống", "The process path cannot be empty"));
    }

    let _guard = lock_trusted()?;
    let mut list = load_trusted_files_locked()?;
    list.retain(|t| !t.path.eq_ignore_ascii_case(&path));
    if trusted {
        let sha256 = sha256_of(&path)
            .ok_or_else(|| tr!(
                "Không đọc được tệp nên chưa đánh dấu tin cậy: {path}",
                "Not marked as trusted because the file could not be read: {path}"
            ))?;
        list.push(TrustedFile { path, sha256: Some(sha256) });
        list.sort_by_key(|t| t.path.to_lowercase());
    }
    save_trusted_files_locked(&list)?;
    Ok(trusted_paths(list))
}

fn mark_trusted(entries: &mut [&mut ProcessSecurityEntry]) -> Result<(), String> {
    let _guard = lock_trusted()?;
    let mut list = load_trusted_files_locked()?;
    let mut pinned = false;
    for entry in entries {
        entry.is_trusted = is_trusted_file(&mut list, &entry.path, sha256_of, &mut pinned);
    }
    if pinned {
        save_trusted_files_locked(&list)?;
    }
    Ok(())
}

fn parse_hosts_content(content: &str) -> Vec<HostsEntry> {
    let mut entries = Vec::new();
    for raw_line in content.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let (code_part, comment) = match trimmed.split_once('#') {
            Some((left, right)) => (left.trim(), right.trim().to_string()),
            None => (trimmed, String::new()),
        };
        let mut parts = code_part.split_whitespace();
        let Some(ip) = parts.next() else {
            continue;
        };
        let local_safe = is_local_safe_ip(ip);
        for host in parts {
            let host_lower = host.to_lowercase();
            // Skip standard default localhost mappings
            if (ip == "127.0.0.1" || ip == "::1")
                && (host_lower == "localhost" || host_lower == "localhost.localdomain")
            {
                continue;
            }
            entries.push(HostsEntry {
                ip: ip.to_string(),
                host: host.to_string(),
                comment: comment.clone(),
                is_local_safe: local_safe,
            });
        }
    }
    entries
}

/// `None`: có tệp hosts nhưng không đọc được. Không có tệp thì đơn giản là không có mục nào.
fn read_custom_hosts_entries() -> Option<Vec<HostsEntry>> {
    // Tệp hosts cũ hay lưu bằng bảng mã ANSI; đọc theo UTF-8 nghiêm ngặt sẽ hỏng vì một chú thích.
    match fs::read(windows_dir().join(r"System32\drivers\etc\hosts")) {
        Ok(bytes) => Some(parse_hosts_content(&String::from_utf8_lossy(&bytes))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Vec::new()),
        Err(_) => None,
    }
}

fn read_proxy_settings() -> (bool, String) {
    let subkey = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
    let enabled = reg_read_dword_path(HKEY_CURRENT_USER, subkey, "ProxyEnable").unwrap_or(0) != 0;
    let server =
        reg_read_string_path(HKEY_CURRENT_USER, subkey, "ProxyServer").unwrap_or_default();
    (enabled, server)
}

fn compute_verdict(r: &SecurityReport) -> &'static str {
    let untrusted = |list: &[ProcessSecurityEntry]| list.iter().any(ProcessSecurityEntry::is_open);
    let unsigned_in_unusual = r.unusual_path_processes.iter().any(|u| {
        !u.is_trusted
            && r.unsigned_processes
                .iter()
                .any(|s| s.path.eq_ignore_ascii_case(&u.path))
    });
    let impostor = r
        .unusual_path_processes
        .iter()
        .any(|p| p.is_impostor && !p.is_trusted);

    if r.antivirus_state == CheckState::Off
        || r.recent_threats.iter().any(|t| t.is_active)
        || unsigned_in_unusual
        || impostor
    {
        return "risk";
    }
    if r.firewall_state == CheckState::Off
        || r.proxy_enabled
        || r.hosts_custom_entries.iter().any(|h| !h.is_local_safe)
        || untrusted(&r.unsigned_processes)
        || untrusted(&r.unusual_path_processes)
        || r.recent_threats.iter().any(|t| t.did_execute && !t.is_old)
    {
        return "attention";
    }
    if r.unchecked.is_empty() {
        "clean"
    } else {
        "unknown"
    }
}

/// Đã xử lý xong và lần cuối ghi nhận cách đây hơn 30 ngày. Không rõ ngày thì không coi là cũ.
fn is_old_threat(threat: &ThreatEntry, now: DateTime<Local>) -> bool {
    !threat.is_active
        && threat
            .last_seen
            .as_deref()
            .and_then(|t| DateTime::parse_from_rfc3339(t).ok())
            .is_some_and(|t| now.signed_duration_since(t) > Duration::days(THREAT_FRESH_DAYS))
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RunningProcess {
    pid: u32,
    name: String,
    /// Rỗng khi Windows không cho đọc.
    path: String,
    /// Rỗng: không kiểm chữ ký (tệp của Windows) hoặc không đọc được.
    #[serde(default)]
    signature: String,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct ProcessFindings {
    checked: usize,
    skipped: usize,
    unsigned: Vec<ProcessSecurityEntry>,
    unusual: Vec<ProcessSecurityEntry>,
}

fn is_unusual_path(path: &str, win_dir: &Path) -> bool {
    let low = path.to_lowercase();
    let in_windows = low.starts_with(&format!("{}\\", win_dir.to_string_lossy().to_lowercase()));
    [r"\appdata\local\temp\", r"\users\public\", r"\downloads\"]
        .iter()
        .any(|d| low.contains(d))
        || low.starts_with(r"c:\temp\")
        || (in_windows && !is_windows_owned_path(path, win_dir))
}

/// Mỗi tệp chỉ báo một lần dù có nhiều tiến trình; bỏ qua chính SysSweep.
fn review_processes(
    processes: Vec<RunningProcess>,
    own_exe: Option<&Path>,
    win_dir: &Path,
    origin_of: impl Fn(&str) -> (String, Origin),
) -> ProcessFindings {
    let own = own_exe.map(|p| p.to_string_lossy().to_lowercase());
    let mut found = ProcessFindings::default();
    let mut seen = HashSet::new();
    for p in processes {
        let trusted_place = is_windows_owned_path(&p.path, win_dir);
        if p.path.is_empty() || (!trusted_place && p.signature.is_empty()) {
            found.skipped += 1;
        } else {
            found.checked += 1;
        }
        let key = p.path.to_lowercase();
        if p.path.is_empty() || own.as_deref() == Some(&key) || !seen.insert(key) {
            continue;
        }

        let is_impostor =
            classify_core_process(&p.name, &p.path, win_dir) == CoreProcess::Impostor;
        let entry = |status: &str| {
            let (app_name, origin) = origin_of(&p.path);
            ProcessSecurityEntry {
                pid: p.pid,
                name: p.name.clone(),
                path: p.path.clone(),
                status: status.to_string(),
                is_trusted: false,
                is_impostor,
                app_name,
                origin,
                needs_review: true,
            }
        };
        let mut unusual_place = true;
        if is_impostor {
            found.unusual.push(entry(trs!(
                "Tên giống tiến trình Windows nhưng tệp nằm sai chỗ",
                "Named like a Windows process, but the file is in the wrong place"
            )));
        } else if is_unusual_path(&p.path, win_dir) {
            found.unusual.push(entry(trs!("Đường dẫn bất thường", "Unusual path")));
        } else {
            unusual_place = false;
        }
        if !trusted_place && !p.signature.is_empty() && p.signature != "Valid" {
            let mut unsigned = entry(&p.signature);
            // Tệp bị sửa sau khi ký hoặc chữ ký bị từ chối thì phải xem dù phần mềm có quen.
            let only_missing = matches!(p.signature.as_str(), "NotSigned" | "UnknownError");
            unsigned.needs_review =
                unusual_place || !only_missing || unsigned.origin != Origin::Installed;
            found.unsigned.push(unsigned);
        }
    }
    // Cái cần xem lên đầu, để không bị cắt mất khi danh sách dài.
    found.unsigned.sort_by_key(|p| !p.needs_review);
    found.unsigned.truncate(40);
    // Tiến trình giả danh phải còn trong danh sách sau khi cắt bớt.
    found.unusual.sort_by_key(|p| !p.is_impostor);
    found.unusual.truncate(30);
    found
}

/// Trạng thái Defender, kết nối ra ngoài đang mở gom theo tên tiến trình, và lịch sử của Defender
/// (thời điểm nằm ở Get-MpThreatDetection).
const AUDIT_PS: &str = r#"
$defObj = $null
if ($mp) {
    $defObj = [PSCustomObject]@{
        readable = $true
        antivirusEnabled = [bool]$mp.AntivirusEnabled
        realTimeProtection = [bool]$mp.RealTimeProtectionEnabled
        behaviorMonitor = [bool]$mp.BehaviorMonitorEnabled
        ioavProtection = [bool]$mp.IoavProtectionEnabled
        nisEnabled = [bool]$mp.NISEnabled
        signatureVersion = [string]$mp.AntivirusSignatureVersion
        signatureUpdated = if ($mp.AntivirusSignatureLastUpdated) { $mp.AntivirusSignatureLastUpdated.ToString('o') } else { '' }
        lastQuickScan = if ($mp.QuickScanEndTime -and $mp.QuickScanEndTime.Year -gt 2000) { $mp.QuickScanEndTime.ToString('o') } else { $null }
    }
}

$outbound = $null
try {
    $procMap = @{}
    $pathMap = @{}
    Get-Process -ErrorAction SilentlyContinue | ForEach-Object {
        $procMap[[int]$_.Id] = $_.ProcessName
        if ($_.Path) { $pathMap[$_.ProcessName] = [string]$_.Path }
    }
    $conns = @()
    try { $conns = @(Get-NetTCPConnection -State Established -ErrorAction Stop) }
    catch { if ($_.CategoryInfo.Category -ne 'ObjectNotFound') { throw } }
    $groups = $conns | Where-Object {
        $_.RemoteAddress -and $_.RemoteAddress -notin @('127.0.0.1', '::1', '0.0.0.0', '::')
    } | Group-Object {
        if ($procMap.ContainsKey([int]$_.OwningProcess)) { $procMap[[int]$_.OwningProcess] } else { "PID-$($_.OwningProcess)" }
    }
    $outbound = @($groups | Where-Object { $_ } | Sort-Object Count -Descending | Select-Object -First 25 | ForEach-Object {
        [PSCustomObject]@{
            processName = [string]$_.Name
            connectionCount = [int]$_.Count
            path = [string]$pathMap[[string]$_.Name]
            sampleRemotes = @($_.Group | ForEach-Object { "$($_.RemoteAddress):$($_.RemotePort)" } | Select-Object -Unique -First 5)
        }
    })
} catch {}

$threats = $null
try {
    $rawThreats = @(Get-MpThreat -ErrorAction Stop | Where-Object { $_ })
    $seen = @{}
    if ($rawThreats.Count) {
        Get-MpThreatDetection -ErrorAction SilentlyContinue | ForEach-Object {
            $at = @($_.InitialDetectionTime, $_.LastThreatStatusChangeTime) | Where-Object { $_ } | Sort-Object | Select-Object -Last 1
            $key = [string]$_.ThreatID
            if ($at -and (-not $seen.ContainsKey($key) -or $at -gt $seen[$key])) { $seen[$key] = $at }
        }
    }
    $threats = @($rawThreats | Sort-Object { -not $_.IsActive }, { -not $_.DidThreatExecute } | Select-Object -First 20 | ForEach-Object {
        $at = $seen[[string]$_.ThreatID]
        [PSCustomObject]@{
            name = [string]$_.ThreatName
            isActive = [bool]$_.IsActive
            didExecute = [bool]$_.DidThreatExecute
            severity = [int]$_.SeverityID
            lastSeen = if ($at) { $at.ToString('o') } else { $null }
        }
    })
} catch {}

[PSCustomObject]@{
    defender = $defObj
    protection = $protection
    outboundConnections = $outbound
    recentThreats = $threats
} | ConvertTo-Json -Depth 5 -Compress
"#;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawAudit {
    defender: Option<DefenderStatus>,
    protection: ProtectionProbe,
    #[serde(default)]
    processes: Option<Vec<RunningProcess>>,
    outbound_connections: Option<Vec<OutboundGroup>>,
    recent_threats: Option<Vec<ThreatEntry>>,
}

fn build_report(
    raw: RawAudit,
    hosts: Option<Vec<HostsEntry>>,
    (proxy_enabled, proxy_server): (bool, String),
    own_exe: Option<&Path>,
) -> SecurityReport {
    let antivirus_state = raw.protection.antivirus_state();
    let other_antivirus = raw.protection.other_antivirus();
    let firewall_state = raw.protection.firewall_state();
    // Defender nhường chỗ cho phần mềm khác thì không có lịch sử để đọc, đó không phải thiếu sót.
    let threats_missing = raw.recent_threats.is_none() && other_antivirus.is_empty();
    let unchecked = [
        ("antivirus", antivirus_state == CheckState::Unknown),
        ("firewall", firewall_state == CheckState::Unknown),
        ("processes", raw.processes.as_ref().is_none_or(Vec::is_empty)),
        ("connections", raw.outbound_connections.is_none()),
        ("hosts", hosts.is_none()),
        ("threats", threats_missing),
    ]
    .into_iter()
    .filter_map(|(part, missing)| missing.then(|| part.to_string()))
    .collect();

    let apps = InstalledApps::read();
    let found = review_processes(
        raw.processes.unwrap_or_default(),
        own_exe,
        &windows_dir(),
        |path| apps.origin_of(path, writable_without_admin),
    );
    let mut recent_threats = raw.recent_threats.unwrap_or_default();
    for threat in &mut recent_threats {
        threat.is_old = is_old_threat(threat, Local::now());
    }

    SecurityReport {
        audited_at: now_iso(),
        defender: raw.defender.unwrap_or_default(),
        antivirus_state,
        other_antivirus,
        firewall_state,
        firewall: raw.protection.firewall.unwrap_or_default(),
        processes_checked: found.checked,
        processes_skipped: found.skipped,
        unsigned_processes: found.unsigned,
        unusual_path_processes: found.unusual,
        outbound_connections: raw.outbound_connections.unwrap_or_default(),
        proxy_enabled,
        proxy_server,
        hosts_custom_entries: hosts.unwrap_or_default(),
        recent_threats,
        unchecked,
        verdict: String::new(),
    }
}

fn read_raw_audit() -> Result<RawAudit, String> {
    let script = format!("{PROTECTION_PS}{AUDIT_PS}");
    serde_json::from_str(&run_powershell_timeout(&script, AUDIT_TIMEOUT)?)
        .map_err(|e| tr!("Không phân tích được báo cáo kiểm tra bảo mật: {e}", "Could not read the security audit result: {e}"))
}

/// Chia tệp vào các nhóm, tệp lớn trước, để mỗi nhóm có khối lượng gần bằng nhau: Windows
/// phải băm cả tệp mới kiểm được chữ ký.
fn balance_by_size(mut files: Vec<(String, u64)>, groups: usize) -> Vec<Vec<String>> {
    files.sort_by_key(|(_, size)| std::cmp::Reverse(*size));
    let mut buckets = vec![(0u64, Vec::new()); groups];
    for (path, size) in files {
        let bucket = buckets
            .iter_mut()
            .min_by_key(|(total, list)| (*total, list.len()))
            .expect("at least one bucket");
        bucket.0 += size;
        bucket.1.push(path);
    }
    buckets.into_iter().map(|(_, list)| list).filter(|l| !l.is_empty()).collect()
}

fn read_signatures(paths: &[String]) -> Result<Vec<String>, String> {
    let quoted: Vec<String> = paths.iter().map(|p| ps_quote(p)).collect();
    let script = format!(
        r#"$result = foreach ($p in @({})) {{
    try {{ (Get-AuthenticodeSignature -LiteralPath $p -ErrorAction Stop).Status.ToString() }} catch {{ '' }}
}}
ConvertTo-Json -InputObject @($result) -Compress"#,
        quoted.join(", ")
    );
    let found: Vec<String> = serde_json::from_str(&run_powershell(&script)?)
        .map_err(|e| tr!("Không đọc được chữ ký tệp: {e}", "Could not read the file signatures: {e}"))?;
    if found.len() == paths.len() {
        Ok(found)
    } else {
        Err(tr!("Thiếu kết quả chữ ký tệp", "Some file signature results are missing"))
    }
}

/// Kiểm chữ ký các tệp ngoài phần được bảo vệ của `C:\Windows`. Nhóm nào hỏng hay quá giờ thì
/// chữ ký để trống và các tiến trình đó được đếm vào phần chưa kiểm.
fn fill_signatures(processes: &mut [RunningProcess], own_exe: Option<&Path>, win_dir: &Path) {
    let own = own_exe.map(|p| p.to_string_lossy().to_lowercase());
    let mut seen = HashSet::new();
    let files: Vec<(String, u64)> = processes
        .iter()
        .filter(|p| !p.path.is_empty() && !is_windows_owned_path(&p.path, win_dir))
        .filter(|p| own.as_deref() != Some(&p.path.to_lowercase()))
        .filter(|p| seen.insert(p.path.to_lowercase()))
        .map(|p| (p.path.clone(), fs::metadata(&p.path).map_or(0, |m| m.len())))
        .collect();
    // Tối đa khoảng 25 tệp một lượt để dòng lệnh không vượt giới hạn của Windows.
    let at_once = std::thread::available_parallelism().map_or(4, |n| (n.get() / 2).clamp(2, 8));
    let groups = balance_by_size(files.clone(), at_once.max(files.len().div_ceil(25)));
    let signatures: HashMap<String, String> = groups
        .par_iter()
        .filter_map(|paths| Some(paths.iter().cloned().zip(read_signatures(paths).ok()?)))
        .flatten_iter()
        .map(|(path, status)| (path.to_lowercase(), status))
        .collect();
    for p in processes {
        if let Some(status) = signatures.get(&p.path.to_lowercase()) {
            p.signature = status.clone();
        }
    }
}

fn read_running_processes(own_exe: Option<&Path>) -> Option<Vec<RunningProcess>> {
    let mut processes: Vec<RunningProcess> = running_processes()
        .ok()?
        .into_par_iter()
        .map(|(pid, name)| RunningProcess {
            pid,
            name,
            path: process_identity(pid).map(|i| i.path).unwrap_or_default(),
            signature: String::new(),
        })
        .collect();
    processes.sort_by_key(|p| p.pid);
    fill_signatures(&mut processes, own_exe, &windows_dir());
    Some(processes)
}

pub fn run_security_audit() -> Result<SecurityReport, String> {
    let own_exe = std::env::current_exe().ok();
    let (raw, processes) =
        rayon::join(read_raw_audit, || read_running_processes(own_exe.as_deref()));
    let raw = RawAudit { processes, ..raw? };
    let mut report = build_report(
        raw,
        read_custom_hosts_entries(),
        read_proxy_settings(),
        own_exe.as_deref(),
    );

    let mut entries: Vec<&mut ProcessSecurityEntry> = report
        .unsigned_processes
        .iter_mut()
        .chain(&mut report.unusual_path_processes)
        .collect();
    // Không đọc được danh sách tin cậy thì coi như chưa tin tệp nào: chỉ báo thừa, không báo thiếu.
    let _ = mark_trusted(&mut entries);
    report.verdict = compute_verdict(&report).to_string();
    Ok(report)
}

pub fn read_physical_disks() -> Result<Vec<PhysicalDiskInfo>, String> {
    let script = r#"
$disks = @()
try {
    $rawDisks = Get-PhysicalDisk -ErrorAction Stop
    foreach ($d in $rawDisks) {
        $temp = $null
        try {
            $rel = $d | Get-StorageReliabilityCounter -ErrorAction SilentlyContinue
            if ($rel -and $null -ne $rel.Temperature -and $rel.Temperature -gt 0) {
                $temp = [int]$rel.Temperature
            }
        } catch {}
        $op = if ($d.OperationalStatus -is [array]) { ($d.OperationalStatus -join ', ') } else { [string]$d.OperationalStatus }
        $disks += [PSCustomObject]@{
            friendlyName = if ($d.FriendlyName) { [string]$d.FriendlyName } else { 'Physical Disk' }
            mediaType = if ($d.MediaType) { [string]$d.MediaType } else { 'Unknown' }
            healthStatus = if ($d.HealthStatus) { [string]$d.HealthStatus } else { 'Unknown' }
            operationalStatus = $op
            sizeBytes = [uint64]$d.Size
            busType = if ($d.BusType) { [string]$d.BusType } else { 'Unknown' }
            temperatureC = $temp
        }
    }
} catch {
    # Fallback to Win32_DiskDrive if Storage module is unavailable
    try {
        $disks = @(Get-CimInstance Win32_DiskDrive -ErrorAction Stop | ForEach-Object {
            [PSCustomObject]@{
                friendlyName = [string]$_.Model
                mediaType = if ($_.MediaType) { [string]$_.MediaType } else { 'Fixed' }
                healthStatus = if ($_.Status -eq 'OK') { 'Healthy' } else { [string]$_.Status }
                operationalStatus = [string]$_.Status
                sizeBytes = [uint64]$_.Size
                busType = if ($_.InterfaceType) { [string]$_.InterfaceType } else { 'Unknown' }
                temperatureC = $null
            }
        })
    } catch {}
}
ConvertTo-Json -InputObject @($disks) -Depth 3 -Compress
"#;

    #[derive(Deserialize)]
    struct Disks(
        #[serde(deserialize_with = "crate::util::deserialize_vec_or_single")] Vec<PhysicalDiskInfo>,
    );

    let mut disks = serde_json::from_str::<Disks>(&run_powershell(script)?)
        .map_err(|e| tr!("Không phân tích được thông tin ổ vật lý: {e}", "Could not read the physical disk information: {e}"))?
        .0;
    // Màn hình LCD, đầu đọc thẻ USB cũng tự nhận là "ổ đĩa" vài KB. Ổ hỏng báo 0 thì vẫn giữ.
    disks.retain(|d| d.size_bytes == 0 || d.size_bytes >= 1024 * 1024);
    if disks.is_empty() {
        return Err(tr!("Windows không trả về ổ đĩa vật lý nào", "Windows did not return any physical disk"));
    }
    Ok(disks)
}

pub fn get_drive_health() -> Result<DriveHealthReport, String> {
    let volumes = list_drives()?;
    let (physical_disks, physical_disks_error) = match read_physical_disks() {
        Ok(disks) => (disks, None),
        Err(e) => (Vec::new(), Some(e)),
    };

    Ok(DriveHealthReport {
        physical_disks,
        physical_disks_error,
        volumes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_hosts_content_filters_defaults_and_comments() {
        let sample = r#"
# Copyright comment
127.0.0.1 localhost
::1 localhost
127.0.0.1 dev.local api.local # local dev
0.0.0.0 ads.example.com
"#;
        let entries = parse_hosts_content(sample);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].ip, "127.0.0.1");
        assert_eq!(entries[0].host, "dev.local");
        assert_eq!(entries[0].comment, "local dev");
        assert!(entries[0].is_local_safe);
        assert_eq!(entries[1].host, "api.local");
        assert!(entries[1].is_local_safe);
        assert_eq!(entries[2].ip, "0.0.0.0");
        assert_eq!(entries[2].host, "ads.example.com");
        // Chặn quảng cáo bằng 0.0.0.0 không dẫn đi đâu cả nên không phải dấu hiệu nguy hiểm.
        assert!(entries[2].is_local_safe);
    }

    #[test]
    fn test_hosts_is_local_safe_tailscale_and_external() {
        let sample = "\
127.0.0.1 myapp.test
::1 ipv6.local
100.100.1.2 tram.tailscale
100.64.0.1 edge-low.ts
100.127.255.254 edge-high.ts
100.63.0.1 outside-low.example
100.128.0.1 outside-high.example
185.199.108.1 github-spoof.example
";
        let entries = parse_hosts_content(sample);
        assert_eq!(entries.len(), 8);
        assert!(entries[0].is_local_safe); // 127.0.0.1
        assert!(entries[1].is_local_safe); // ::1
        assert!(entries[2].is_local_safe); // 100.100.1.2 Tailscale
        assert!(entries[3].is_local_safe); // 100.64.0.1
        assert!(entries[4].is_local_safe); // 100.127.255.254
        assert!(!entries[5].is_local_safe); // 100.63.0.1
        assert!(!entries[6].is_local_safe); // 100.128.0.1
        assert!(!entries[7].is_local_safe); // 185.199.108.1 external
    }

    #[test]
    fn only_addresses_that_stay_local_are_neutral() {
        for ip in ["0.0.0.0", "127.8.0.1", "::", "10.0.0.5", "192.168.1.9", "172.16.0.1", "fd00::1"] {
            assert!(is_local_safe_ip(ip), "{ip}");
        }
        for ip in ["8.8.8.8", "172.32.0.1", "2606:4700::1", "không-phải-ip"] {
            assert!(!is_local_safe_ip(ip), "{ip}");
        }
    }

    fn threat(is_active: bool, did_execute: bool, last_seen: Option<&str>) -> ThreatEntry {
        ThreatEntry {
            name: "Trojan:Win32/Test".to_string(),
            is_active,
            did_execute,
            severity: 5,
            last_seen: last_seen.map(str::to_string),
            is_old: false,
        }
    }

    fn running(name: &str, path: &str, signature: &str) -> RunningProcess {
        RunningProcess {
            pid: 1,
            name: name.to_string(),
            path: path.to_string(),
            signature: signature.to_string(),
        }
    }

    fn healthy() -> RawAudit {
        serde_json::from_str(
            r#"{"defender":null,
                "protection":{"defenderOn":true,"products":null,
                              "firewall":[{"name":"Public","enabled":true}]},
                "processes":[{"pid":9,"name":"a.exe","path":"C:\\App\\a.exe","signature":"Valid"}],
                "outboundConnections":[],"recentThreats":[]}"#,
        )
        .unwrap()
    }

    fn report(raw: RawAudit) -> SecurityReport {
        build_report(raw, Some(Vec::new()), (false, String::new()), None)
    }

    #[test]
    fn verdict_is_clean_only_when_everything_was_checked() {
        assert_eq!(compute_verdict(&report(healthy())), "clean");

        type Break = fn(&mut RawAudit);
        let breaks: [(&str, Break); 5] = [
            ("antivirus", |r| r.protection.defender_on = None),
            ("firewall", |r| r.protection.firewall = None),
            ("processes", |r| r.processes = None),
            ("connections", |r| r.outbound_connections = None),
            ("threats", |r| r.recent_threats = None),
        ];
        for (part, break_it) in breaks {
            let mut raw = healthy();
            break_it(&mut raw);
            let r = report(raw);
            assert_eq!(r.unchecked, [part]);
            assert_eq!(compute_verdict(&r), "unknown", "{part}");
        }
        let no_hosts = build_report(healthy(), None, (false, String::new()), None);
        assert_eq!(compute_verdict(&no_hosts), "unknown");
    }

    #[test]
    fn verdict_follows_what_was_found() {
        let verdict = |edit: fn(&mut SecurityReport)| {
            let mut r = report(healthy());
            edit(&mut r);
            compute_verdict(&r)
        };
        let entry = |is_trusted, is_impostor| ProcessSecurityEntry {
            pid: 1,
            name: "x.exe".to_string(),
            path: r"C:\Tools\x.exe".to_string(),
            status: "NotSigned".to_string(),
            is_trusted,
            is_impostor,
            app_name: String::new(),
            origin: Origin::Unknown,
            needs_review: true,
        };
        let with = |unsigned: &[ProcessSecurityEntry], unusual: &[ProcessSecurityEntry]| {
            let mut r = report(healthy());
            r.unsigned_processes = unsigned.to_vec();
            r.unusual_path_processes = unusual.to_vec();
            compute_verdict(&r)
        };

        assert_eq!(verdict(|r| r.antivirus_state = CheckState::Off), "risk");
        assert_eq!(verdict(|r| r.firewall_state = CheckState::Off), "attention");
        assert_eq!(verdict(|r| r.recent_threats = vec![threat(true, false, None)]), "risk");
        assert_eq!(verdict(|r| r.recent_threats = vec![threat(false, true, None)]), "attention");
        assert_eq!(verdict(|r| r.recent_threats = vec![threat(false, false, None)]), "clean");
        assert_eq!(with(&[entry(false, false)], &[]), "attention");
        assert_eq!(with(&[], &[entry(false, false)]), "attention");
        let known = ProcessSecurityEntry { needs_review: false, ..entry(false, false) };
        assert_eq!(with(&[known], &[]), "clean");
        assert_eq!(with(&[entry(false, false)], &[entry(false, false)]), "risk");
        assert_eq!(with(&[], &[entry(false, true)]), "risk");
        assert_eq!(with(&[entry(true, false)], &[entry(true, true)]), "clean");
        // Đã thấy vấn đề thì phần không kiểm được không được che nó đi.
        assert_eq!(
            verdict(|r| {
                r.unchecked = vec!["hosts".to_string()];
                r.firewall_state = CheckState::Off;
            }),
            "attention"
        );
    }

    #[test]
    fn handled_threat_stops_counting_after_thirty_days() {
        let now = DateTime::parse_from_rfc3339("2026-12-26T12:00:00+07:00")
            .unwrap()
            .with_timezone(&Local);
        let old = |t: ThreatEntry| is_old_threat(&t, now);
        assert!(old(threat(false, true, Some("2026-11-20T12:00:00.0000000+07:00"))));
        assert!(!old(threat(false, true, Some("2026-12-20T12:00:00.0000000+07:00"))));
        assert!(!old(threat(true, true, Some("2026-01-01T12:00:00.0000000+07:00"))));
        assert!(!old(threat(false, true, None)));
    }

    #[test]
    fn processes_are_reviewed_by_where_the_file_really_is() {
        let win = Path::new(r"C:\Windows");
        let own = Path::new(r"C:\Users\An\AppData\Local\SysSweep\SysSweep.exe");
        let found = review_processes(
            vec![
                running("svchost.exe", "", ""),
                running("svchost.exe", r"C:\Windows\System32\svchost.exe", ""),
                running("svchost.exe", r"C:\Windows\Temp\svchost.exe", "NotSigned"),
                running("tool.exe", r"C:\Windows\Temp\tool.exe", "Valid"),
                running("SysSweep.exe", r"c:\users\an\appdata\local\syssweep\SYSSWEEP.exe", "NotSigned"),
                running("node.exe", r"D:\node\node.exe", "NotSigned"),
                running("node.exe", r"D:\Node\node.exe", "NotSigned"),
                running("khoa.exe", r"D:\khoa\khoa.exe", ""),
            ],
            Some(own),
            win,
            |_| (String::new(), Origin::Unknown),
        );
        let paths = |v: &[ProcessSecurityEntry]| v.iter().map(|p| p.path.clone()).collect::<Vec<_>>();
        assert_eq!((found.checked, found.skipped), (6, 2));
        assert_eq!(
            paths(&found.unsigned),
            [r"C:\Windows\Temp\svchost.exe", r"D:\node\node.exe"]
        );
        assert_eq!(
            paths(&found.unusual),
            [r"C:\Windows\Temp\svchost.exe", r"C:\Windows\Temp\tool.exe"]
        );
        assert!(found.unusual[0].is_impostor && !found.unusual[1].is_impostor);
    }

    #[test]
    fn unsigned_files_of_installed_apps_need_no_review() {
        let found = review_processes(
            vec![
                running("bash.exe", r"C:\Program Files\Git\bash.exe", "UnknownError"),
                running("grep.exe", r"C:\Program Files\Git\grep.exe", "NotSigned"),
                running("sua.exe", r"C:\Program Files\Git\sua.exe", "HashMismatch"),
                running("mysqld.exe", r"C:\laragon\mysqld.exe", "NotSigned"),
                running("la.exe", r"D:\la.exe", "NotSigned"),
                running("svchost.exe", r"C:\Program Files\Git\svchost.exe", "NotSigned"),
            ],
            None,
            Path::new(r"C:\Windows"),
            |path| match path {
                p if p.contains("Git") => ("Git".to_string(), Origin::Installed),
                p if p.contains("laragon") => ("Laragon".to_string(), Origin::Loose),
                _ => (String::new(), Origin::Unknown),
            },
        );
        let list: Vec<_> = found
            .unsigned
            .iter()
            .map(|p| (p.name.as_str(), p.app_name.as_str(), p.needs_review))
            .collect();
        assert_eq!(
            list,
            [
                ("sua.exe", "Git", true),
                ("mysqld.exe", "Laragon", true),
                ("la.exe", "", true),
                ("svchost.exe", "Git", true),
                ("bash.exe", "Git", false),
                ("grep.exe", "Git", false),
            ]
        );
    }

    #[test]
    fn trust_is_lost_when_the_file_content_changes() {
        let old_format = r#"["C:\\Tools\\UniKeyNT.exe"]"#;
        let mut list = parse_trusted_files(old_format).unwrap();
        assert_eq!(list[0].sha256, None);

        let hash = |h: &'static str| move |_: &str| Some(h.to_string());
        let path = r"c:\tools\unikeynt.exe";
        let mut pinned = false;
        assert!(is_trusted_file(&mut list, path, hash("aa"), &mut pinned));
        assert!(pinned, "bản ghi cũ phải được chốt mã băm");

        let saved = serde_json::to_string(&list).unwrap();
        let mut list = parse_trusted_files(&saved).unwrap();
        pinned = false;
        assert!(is_trusted_file(&mut list, path, hash("aa"), &mut pinned));
        assert!(!is_trusted_file(&mut list, path, hash("bb"), &mut pinned));
        assert!(!is_trusted_file(&mut list, path, |_| None, &mut pinned));
        assert!(!is_trusted_file(&mut list, r"C:\khac.exe", hash("aa"), &mut pinned));
        assert!(!pinned);
    }

    #[test]
    fn large_files_are_spread_across_groups() {
        let files = [("a", 9), ("b", 8), ("c", 2), ("d", 1)]
            .map(|(p, size)| (p.to_string(), size))
            .to_vec();
        assert_eq!(balance_by_size(files.clone(), 2), [["a", "d"], ["b", "c"]]);
        assert_eq!(balance_by_size(files[..1].to_vec(), 4), [["a"]]);
    }

    /// Chỉ đọc: chạy kịch bản trên máy thật để bắt lỗi cú pháp và lệch kiểu dữ liệu.
    #[test]
    fn audit_scripts_run_and_parse_on_this_machine() {
        read_raw_audit().expect("kịch bản kiểm tra phải chạy được");
        assert!(running_processes().unwrap().iter().any(|(pid, _)| *pid == std::process::id()));

        let missing = r"C:\Không có 'tệp’ này.exe".to_string();
        assert_eq!(read_signatures(&[missing]).unwrap(), [""]);
    }
}

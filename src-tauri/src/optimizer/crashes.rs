//! Vì sao máy sập, treo, tắt đột ngột: đọc nhật ký của Windows trong 60 ngày rồi gom theo nguyên nhân.
//! Chỉ đọc. Nhật ký chỉ cho biết loại lỗi, nên câu chữ nói "thường do", không khẳng định linh kiện nào hỏng.

use crate::util::work::is_work_app;
use crate::util::{deserialize_vec_or_single, run_powershell_timeout, windows_dir};
use crate::{tr, trs};
use chrono::{DateTime, FixedOffset};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::time::Duration;

pub const DAYS: u32 = 60;
/// Một lần hỏng hay ghi nhiều dòng liền nhau; trong khoảng này coi là một lần.
const SAME_INCIDENT_SECS: i64 = 300;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrashReport {
    pub days: u32,
    /// `false`: Windows không cho đọc một phần nhật ký, danh sách trống chưa chắc là máy tốt.
    pub readable: bool,
    pub findings: Vec<CrashFinding>,
    pub apps: Vec<CrashApp>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrashFinding {
    pub id: String,
    /// danger | warn | info
    pub severity: String,
    pub title: String,
    pub explanation: String,
    pub advice: Vec<String>,
    /// Điều nhật ký ghi lại, kèm số lần.
    pub evidence: Vec<String>,
    pub count: usize,
    pub last: String,
    /// Mã việc trong Sửa lỗi thường gặp nên chạy.
    pub repairs: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrashApp {
    pub name: String,
    pub path: String,
    /// Tệp gây lỗi, để trống khi chính phần mềm hoặc thư viện chung của Windows.
    pub module: String,
    pub crashes: usize,
    pub hangs: usize,
    pub last: String,
    pub part_of_windows: bool,
    pub work_related: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct RawEvent {
    /// off | stop | live | whea | disk | display | crash | hang | ram
    kind: String,
    at: String,
    #[serde(default)]
    code: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    module: String,
    #[serde(default)]
    path: String,
}

#[derive(Deserialize)]
struct RawLog {
    readable: bool,
    #[serde(default, deserialize_with = "deserialize_vec_or_single")]
    events: Vec<RawEvent>,
}

const READ_LOG: &str = r#"
$since = (Get-Date).AddDays(-__DAYS__)
$readable = $true
$out = New-Object System.Collections.ArrayList
function Read-Events([hashtable]$query, [scriptblock]$turn) {
    $query.StartTime = $since
    try {
        foreach ($e in (Get-WinEvent -FilterHashtable $query -MaxEvents 400 -ErrorAction Stop)) {
            $row = & $turn $e
            if ($row) { $row.at = $e.TimeCreated.ToString('o'); [void]$out.Add([PSCustomObject]$row) }
        }
    } catch { if ($_.FullyQualifiedErrorId -notlike 'NoMatching*' -and $_.Exception.Message -notlike '*provider*') { $script:readable = $false } }
}
function Get-Text($e, [int]$i) { if ($e.Properties.Count -gt $i) { [string]$e.Properties[$i].Value } else { '' } }
function Get-Hex([string]$s) { $n = [uint64]0; [void][uint64]::TryParse(($s -replace '^0x', ''), 'HexNumber', $null, [ref]$n); $n }

Read-Events @{ LogName = 'System'; ProviderName = 'Microsoft-Windows-Kernel-Power'; Id = 41 } {
    param($e) $d = @{}
    foreach ($x in ([xml]$e.ToXml()).Event.EventData.Data) { $d[$x.Name] = $x.'#text' }
    $button = $d.PowerButtonTimestamp -and $d.PowerButtonTimestamp -ne '0'
    @{ kind = 'off'; code = [uint64]$d.BugcheckCode; name = $(if ($button) { 'button' } else { '' }) }
}
Read-Events @{ LogName = 'System'; ProviderName = 'Microsoft-Windows-WER-SystemErrorReporting'; Id = 1001 } {
    param($e) @{ kind = 'stop'; code = Get-Hex ((Get-Text $e 0) -split ' ')[0] }
}
Read-Events @{ LogName = 'System'; ProviderName = 'Microsoft-Windows-WHEA-Logger'; Level = 1, 2, 3 } {
    param($e) @{ kind = 'whea'; code = [uint64]$e.Level }
}
foreach ($source in 'disk', 'Ntfs', 'Microsoft-Windows-Ntfs') {
    Read-Events @{ LogName = 'System'; ProviderName = $source; Id = 7, 11, 51, 55, 153, 154 } {
        param($e) @{ kind = 'disk'; code = [uint64]$e.Id }
    }
}
Read-Events @{ LogName = 'System'; ProviderName = 'Display'; Id = 4101 } { param($e) @{ kind = 'display' } }
Read-Events @{ LogName = 'Application'; ProviderName = 'Windows Error Reporting'; Id = 1001 } {
    param($e)
    switch (Get-Text $e 2) {
        'LiveKernelEvent' { @{ kind = 'live'; code = Get-Hex (Get-Text $e 5) } }
        'RADAR_PRE_LEAK_64' { @{ kind = 'ram'; name = Get-Text $e 5 } }
    }
}
Read-Events @{ LogName = 'Application'; ProviderName = 'Application Error'; Id = 1000 } {
    param($e) @{ kind = 'crash'; name = Get-Text $e 0; module = Get-Text $e 3; path = Get-Text $e 10 }
}
Read-Events @{ LogName = 'Application'; ProviderName = 'Application Hang'; Id = 1002 } {
    param($e) @{ kind = 'hang'; name = Get-Text $e 0; path = Get-Text $e 5 }
}
[PSCustomObject]@{ readable = $readable; events = @($out) } | ConvertTo-Json -Depth 4 -Compress
"#;

// ==================== Nguyên nhân ====================

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Cause {
    Hardware,
    Storage,
    Memory,
    Graphics,
    Driver,
    System,
    Usb,
    ForcedOff,
    PowerLost,
    LowMemory,
}

/// Theo bảng "Bug check code reference" của Microsoft; mã lạ thì coi là do driver, loại hay gặp nhất.
fn cause_of_stop(code: u64) -> Cause {
    match code & 0x0FFF_FFFF {
        0x9C | 0x101 | 0x124 => Cause::Hardware,
        0x23 | 0x24 | 0x77 | 0x7A | 0x7B | 0xED | 0x154 => Cause::Storage,
        0x12 | 0x19 | 0x1A | 0x2E | 0x4E | 0x50 | 0x7F | 0xC2 | 0x109 | 0x12B => Cause::Memory,
        0x10E | 0x113 | 0x116 | 0x117 | 0x119 | 0x141 | 0xEA | 0x1A8 | 0x1B8 => Cause::Graphics,
        0x144 => Cause::Usb,
        0xEF | 0xF4 | 0x21A => Cause::System,
        _ => Cause::Driver,
    }
}

struct Texts {
    id: &'static str,
    severity: &'static str,
    title: &'static str,
    explanation: &'static str,
    advice: Vec<&'static str>,
    repairs: &'static [&'static str],
}

fn texts(cause: Cause) -> Texts {
    match cause {
        Cause::Hardware => Texts {
            id: "hardware",
            severity: "danger",
            title: trs!("Phần cứng báo lỗi", "The hardware reported errors"),
            explanation: trs!(
                "CPU, RAM hoặc bo mạch chủ tự báo có lỗi. Thường do máy quá nóng, ép xung, nguồn điện yếu hoặc linh kiện sắp hỏng.",
                "The processor, memory or motherboard reported an error. Usually caused by heat, overclocking, a weak power supply or a failing part."
            ),
            advice: vec![
                trs!("Tắt ép xung CPU, RAM trong BIOS nếu đang bật.", "Turn off any CPU or memory overclock in the BIOS."),
                trs!("Vệ sinh quạt, xem nhiệt độ khi máy chạy nặng.", "Clean the fans and check temperatures under load."),
                trs!("Còn lỗi thì mang máy đi kiểm tra.", "If it keeps happening, have the PC checked."),
            ],
            repairs: &[],
        },
        Cause::Storage => Texts {
            id: "storage",
            severity: "danger",
            title: trs!("Ổ đĩa đọc ghi bị lỗi", "The drive had read or write errors"),
            explanation: trs!(
                "Windows không đọc hoặc ghi được một phần ổ đĩa. Thường do ổ sắp hỏng, dây cáp lỏng hoặc mất điện đột ngột.",
                "Windows could not read or write part of a drive. Usually a failing drive, a loose cable or a sudden power cut."
            ),
            advice: vec![
                trs!("Sao lưu dữ liệu quan trọng ngay.", "Back up important data now."),
                trs!("Xem tình trạng ổ ở trang Bảo mật và ổ đĩa.", "Check the drive's health on the Security & Drives page."),
            ],
            repairs: &["disk_check"],
        },
        Cause::Memory => Texts {
            id: "memory",
            severity: "danger",
            title: trs!("Lỗi bộ nhớ RAM hoặc driver", "Memory or driver error"),
            explanation: trs!(
                "Windows đọc phải dữ liệu sai trong RAM. Thường do thanh RAM lỗi, hoặc driver ghi nhầm chỗ.",
                "Windows read bad data from memory. Usually a faulty memory stick or a driver writing to the wrong place."
            ),
            advice: vec![
                trs!("Bấm Windows + R, gõ mdsched rồi Enter để Windows kiểm RAM.", "Press Windows + R, type mdsched and press Enter to test the memory."),
                trs!("Cập nhật driver qua Windows Update.", "Update drivers through Windows Update."),
            ],
            repairs: &["sfc"],
        },
        Cause::Graphics => Texts {
            id: "graphics",
            severity: "warn",
            title: trs!("Card đồ họa hoặc màn hình bị treo", "The graphics card or display stopped responding"),
            explanation: trs!(
                "Màn hình đen, nháy hoặc đứng hình vì card đồ họa không trả lời kịp. Thường do driver, card quá nóng hoặc dây màn hình.",
                "The screen went black, flickered or froze because the graphics card did not answer in time. Usually the driver, heat or the display cable."
            ),
            advice: vec![
                trs!("Cài driver mới từ trang của NVIDIA, AMD hoặc Intel. Lỗi mới có sau khi cập nhật thì cài lại bản cũ.", "Install the latest driver from NVIDIA, AMD or Intel. If it started after an update, go back to the older one."),
                trs!("Cắm lại dây màn hình, thử cổng hoặc dây khác.", "Reconnect the display cable, or try another port or cable."),
                trs!("Màn hình đen thì bấm Windows + Ctrl + Shift + B trước khi tắt máy.", "If the screen goes black, press Windows + Ctrl + Shift + B before turning the PC off."),
            ],
            repairs: &[],
        },
        Cause::Driver => Texts {
            id: "driver",
            severity: "warn",
            title: trs!("Driver làm Windows dừng lại", "A driver stopped Windows"),
            explanation: trs!(
                "Phần mềm điều khiển của một thiết bị chạy sai nên Windows phải dừng để bảo vệ dữ liệu.",
                "The software that runs one of your devices misbehaved, so Windows stopped to protect your data."
            ),
            advice: vec![
                trs!("Nhớ lại thiết bị hoặc phần mềm mới cài trước khi lỗi bắt đầu, gỡ thử.", "Think of any device or app added before the errors began, and remove it to test."),
                trs!("Cập nhật Windows và driver qua Windows Update.", "Update Windows and drivers through Windows Update."),
            ],
            repairs: &["dism", "sfc"],
        },
        Cause::System => Texts {
            id: "system",
            severity: "danger",
            title: trs!("Tiến trình quan trọng của Windows bị dừng", "An essential Windows process stopped"),
            explanation: trs!(
                "Một phần bắt buộc của Windows bị tắt giữa chừng. Thường do tệp Windows hỏng hoặc ổ đĩa lỗi.",
                "A required part of Windows was cut off. Usually damaged Windows files or a failing drive."
            ),
            advice: vec![trs!("Chạy các mục sửa bên dưới theo thứ tự.", "Run the repairs below in order.")],
            repairs: &["dism", "sfc", "disk_check"],
        },
        Cause::Usb => Texts {
            id: "usb",
            severity: "info",
            title: trs!("Thiết bị USB báo lỗi", "A USB device had errors"),
            explanation: trs!(
                "Cổng hoặc thiết bị USB có lúc ngừng trả lời. Thường do dây lỏng, bộ chia USB yếu điện hoặc thiết bị hỏng.",
                "A USB port or device stopped answering at times. Usually a loose cable, a weak USB hub or a faulty device."
            ),
            advice: vec![trs!(
                "Cắm thẳng thiết bị vào máy, đổi cổng, bỏ bớt bộ chia.",
                "Plug devices straight into the PC, try another port, use fewer hubs."
            )],
            repairs: &[],
        },
        Cause::ForcedOff => Texts {
            id: "forced_off",
            severity: "warn",
            title: trs!("Máy bị treo, phải giữ nút nguồn để tắt", "The PC froze and was turned off with the power button"),
            explanation: trs!(
                "Windows chưa kịp tắt thì nút nguồn được giữ. Windows không ghi lại được lý do treo.",
                "The power button was held before Windows could shut down. Windows could not record why it froze."
            ),
            advice: vec![
                trs!("Xem các mục khác ở đây có lỗi nào gần giờ đó không.", "Check whether another item here happened around the same time."),
                trs!("Trước khi giữ nút nguồn, thử bấm Windows + Ctrl + Shift + B, chờ 10 giây.", "Before holding the power button, try Windows + Ctrl + Shift + B and wait 10 seconds."),
            ],
            repairs: &["disk_check"],
        },
        Cause::PowerLost => Texts {
            id: "power_lost",
            severity: "warn",
            title: trs!("Máy tắt đột ngột", "The PC turned off suddenly"),
            explanation: trs!(
                "Máy mất điện hoặc tự khởi động lại mà không có màn hình xanh. Thường do cúp điện, ổ cắm lỏng, nguồn máy yếu hoặc quá nóng.",
                "The PC lost power or restarted without a blue screen. Usually a power cut, a loose plug, a weak power supply or heat."
            ),
            advice: vec![trs!(
                "Không phải do cúp điện mà vẫn lặp lại thì kiểm tra nguồn máy và nhiệt độ.",
                "If it repeats without a power cut, check the power supply and temperatures."
            )],
            repairs: &["disk_check"],
        },
        Cause::LowMemory => Texts {
            id: "low_memory",
            severity: "info",
            title: trs!("Có phần mềm dùng RAM tăng bất thường", "Some apps kept using more and more memory"),
            explanation: trs!(
                "Windows thấy các phần mềm này chiếm RAM tăng dần. RAM đầy thì máy chậm và phần mềm dễ bị tắt.",
                "Windows saw these apps take more and more memory. When memory fills up, the PC slows down and apps may close."
            ),
            advice: vec![trs!(
                "Đóng rồi mở lại phần mềm đó khi máy chậm, cập nhật lên bản mới.",
                "Close and reopen the app when the PC slows down, and keep it updated."
            )],
            repairs: &[],
        },
    }
}

fn evidence(e: &RawEvent) -> (Cause, String) {
    let stop = |code: u64| tr!("Màn hình xanh, mã 0x{code:X}", "Blue screen, code 0x{code:X}");
    match e.kind.as_str() {
        "stop" => (cause_of_stop(e.code), stop(e.code)),
        "off" if e.code != 0 => (cause_of_stop(e.code), stop(e.code)),
        "off" if e.name == "button" => (Cause::ForcedOff, tr!("Tắt bằng nút nguồn", "Turned off with the power button")),
        "off" => (Cause::PowerLost, tr!("Tắt không báo trước", "Turned off without warning")),
        "live" => (
            cause_of_stop(e.code),
            match e.code {
                0x1A8 | 0x1B8 => tr!("Màn hình đen", "Black screen"),
                0x117 | 0x141 => tr!("Card đồ họa không trả lời", "Graphics card did not respond"),
                0x144 => tr!("Lỗi cổng USB", "USB port error"),
                code => tr!("Lỗi thiết bị, Windows tự phục hồi (mã 0x{code:X})", "Device error, Windows recovered (code 0x{code:X})"),
            },
        ),
        "whea" if e.code == 3 => (Cause::Hardware, tr!("Lỗi phần cứng đã tự sửa", "Hardware error, corrected by itself")),
        "whea" => (Cause::Hardware, tr!("Lỗi phần cứng nặng", "Serious hardware error")),
        "disk" => (
            Cause::Storage,
            match e.code {
                55 => tr!("Hệ thống tệp bị hỏng", "Damaged file system"),
                153 => tr!("Ổ đĩa phải đọc ghi lại", "The drive had to retry"),
                _ => tr!("Không đọc ghi được ổ đĩa", "Could not read or write the drive"),
            },
        ),
        "display" => (Cause::Graphics, tr!("Driver màn hình dừng rồi chạy lại", "Display driver stopped and recovered")),
        "crash" => (Cause::Graphics, tr!("Trình vẽ cửa sổ của Windows bị sập", "The Windows display manager crashed")),
        _ => (Cause::LowMemory, e.name.clone()),
    }
}

/// Trình vẽ cửa sổ của Windows chạy trên card đồ họa; nó sập là dấu hiệu của card, không phải của phần mềm.
fn is_graphics_crash(e: &RawEvent) -> bool {
    e.kind == "crash" && e.name.eq_ignore_ascii_case("dwm.exe")
}

fn time_of(e: &RawEvent) -> Option<DateTime<FixedOffset>> {
    DateTime::parse_from_rfc3339(&e.at).ok()
}

/// Số lần thật sau khi gộp các dòng ghi sát nhau.
fn incidents(mut times: Vec<DateTime<FixedOffset>>) -> usize {
    times.sort();
    times.dedup_by(|later, first| (*later - *first).num_seconds() < SAME_INCIDENT_SECS);
    times.len()
}

fn find_causes(events: &[RawEvent]) -> Vec<CrashFinding> {
    // Sau màn hình xanh Windows ghi cả sự kiện 41 lẫn 1001 lúc bật lại máy: chỉ đếm một
    let stops: Vec<_> = events.iter().filter(|e| e.kind == "off" && e.code != 0).filter_map(time_of).collect();
    let repeated = |e: &RawEvent| {
        e.kind == "stop"
            && time_of(e).is_some_and(|at| stops.iter().any(|s| (at - *s).num_seconds().abs() < 2 * SAME_INCIDENT_SECS))
    };
    let mut causes: BTreeMap<Cause, Vec<(String, DateTime<FixedOffset>)>> = BTreeMap::new();
    let mut only_corrected = true;
    for e in events.iter().filter(|e| (is_graphics_crash(e) || !matches!(e.kind.as_str(), "crash" | "hang")) && !repeated(e)) {
        let Some(at) = time_of(e) else { continue };
        let (cause, what) = evidence(e);
        only_corrected &= cause != Cause::Hardware || (e.kind == "whea" && e.code == 3);
        causes.entry(cause).or_default().push((what, at));
    }
    let mut findings: Vec<CrashFinding> = causes
        .into_iter()
        .filter_map(|(cause, seen)| {
            let last = seen.iter().map(|(_, at)| *at).max()?;
            let mut kinds: HashMap<&str, Vec<DateTime<FixedOffset>>> = HashMap::new();
            for (what, at) in &seen {
                kinds.entry(what).or_default().push(*at);
            }
            let mut kinds: Vec<(&str, usize)> = kinds.into_iter().map(|(what, at)| (what, incidents(at))).collect();
            kinds.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
            let t = texts(cause);
            Some(CrashFinding {
                id: t.id.to_string(),
                severity: if cause == Cause::Hardware && only_corrected { "warn" } else { t.severity }.to_string(),
                title: t.title.to_string(),
                explanation: t.explanation.to_string(),
                advice: t.advice.into_iter().map(str::to_string).collect(),
                evidence: kinds.iter().take(6).map(|(what, n)| format!("{what} ({n})")).collect(),
                count: incidents(seen.iter().map(|(_, at)| *at).collect()),
                last: last.to_rfc3339(),
                repairs: t.repairs.iter().map(|r| r.to_string()).collect(),
            })
        })
        .collect();
    let rank = |s: &str| ["danger", "warn", "info"].iter().position(|x| *x == s);
    findings.sort_by(|a, b| rank(&a.severity).cmp(&rank(&b.severity)).then(b.last.cmp(&a.last)));
    findings
}

/// Thư viện chung có mặt trong mọi phần mềm nên không nói lên thủ phạm.
fn is_shared_module(module: &str) -> bool {
    let m = module.to_lowercase();
    ["ntdll.dll", "kernelbase.dll", "kernel32.dll", "ucrtbase.dll", "msvcrt.dll", "unknown", "combase.dll", "user32.dll"]
        .contains(&m.as_str())
        || m.starts_with("msvcp")
        || m.starts_with("vcruntime")
}

fn find_apps(events: &[RawEvent], windows: &Path) -> Vec<CrashApp> {
    let windows = format!("{}\\", windows.to_string_lossy().to_lowercase());
    let mut apps: BTreeMap<String, CrashApp> = BTreeMap::new();
    let mut modules: HashMap<String, HashMap<String, usize>> = HashMap::new();
    for e in events.iter().filter(|e| matches!(e.kind.as_str(), "crash" | "hang") && !e.name.is_empty() && !is_graphics_crash(e)) {
        let key = e.name.to_lowercase();
        let app = apps.entry(key.clone()).or_insert_with(|| CrashApp {
            name: e.name.clone(),
            path: e.path.clone(),
            module: String::new(),
            crashes: 0,
            hangs: 0,
            last: String::new(),
            part_of_windows: e.path.to_lowercase().starts_with(&windows),
            work_related: is_work_app(e.name.trim_end_matches(".exe"), &e.path),
        });
        if e.kind == "crash" {
            app.crashes += 1;
            if !is_shared_module(&e.module) && !e.module.eq_ignore_ascii_case(&e.name) {
                *modules.entry(key).or_default().entry(e.module.clone()).or_default() += 1;
            }
        } else {
            app.hangs += 1;
        }
        if e.at > app.last {
            app.last = e.at.clone();
        }
    }
    for (key, seen) in modules {
        if let (Some(app), Some((module, n))) = (apps.get_mut(&key), seen.into_iter().max_by_key(|(_, n)| *n)) {
            // Chỉ nêu tên khi nó đứng sau ít nhất nửa số lần sập
            if n * 2 >= app.crashes {
                app.module = module;
            }
        }
    }
    let mut apps: Vec<CrashApp> = apps.into_values().collect();
    apps.sort_by(|a, b| (b.crashes + b.hangs).cmp(&(a.crashes + a.hangs)).then(b.last.cmp(&a.last)));
    apps.truncate(40);
    apps
}

pub fn read_crashes() -> Result<CrashReport, String> {
    let out = run_powershell_timeout(&READ_LOG.replace("__DAYS__", &DAYS.to_string()), Duration::from_secs(120))?;
    let log: RawLog = serde_json::from_str(&out).map_err(|e| {
        tr!("Không đọc được nhật ký của Windows: {e}", "Could not read the Windows log: {e}")
    })?;
    Ok(CrashReport {
        days: DAYS,
        readable: log.readable,
        findings: find_causes(&log.events),
        apps: find_apps(&log.events, &windows_dir()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(kind: &str, at: &str, code: u64, name: &str) -> RawEvent {
        RawEvent {
            kind: kind.into(),
            at: format!("2026-12-{at}+07:00"),
            code,
            name: name.into(),
            module: String::new(),
            path: String::new(),
        }
    }

    #[test]
    fn a_blue_screen_logged_twice_counts_once() {
        let found = find_causes(&[
            event("off", "10T08:00:00", 0x9F, ""),
            event("stop", "10T08:01:30", 0x9F, ""),
            event("stop", "12T08:00:00", 0x9F, ""),
        ]);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].id.as_str(), found[0].count), ("driver", 2));
        assert!(found[0].last.starts_with("2026-12-12"));
    }

    #[test]
    fn power_button_power_cut_and_blue_screen_are_told_apart() {
        let found = find_causes(&[
            event("off", "10T08:00:00", 0, "button"),
            event("off", "11T08:00:00", 0, ""),
            event("off", "12T08:00:00", 0x124, "button"),
        ]);
        let ids: Vec<_> = found.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(ids, ["hardware", "power_lost", "forced_off"], "nặng trước, rồi tới mới nhất");
    }

    #[test]
    fn burst_of_black_screen_reports_is_one_incident() {
        let found = find_causes(&[
            event("live", "10T12:47:03", 0x1A8, ""),
            event("live", "10T12:47:03", 0x1B8, ""),
            event("live", "10T12:47:34", 0x1A8, ""),
            event("live", "10T13:30:00", 0x141, ""),
        ]);
        assert_eq!((found[0].id.as_str(), found[0].count, found[0].evidence.len()), ("graphics", 2, 2));
    }

    #[test]
    fn corrected_hardware_errors_are_not_alarming() {
        assert_eq!(find_causes(&[event("whea", "10T08:00:00", 3, "")])[0].severity, "warn");
        let both = [event("whea", "10T08:00:00", 3, ""), event("whea", "10T09:00:00", 2, "")];
        assert_eq!(find_causes(&both)[0].severity, "danger");
    }

    #[test]
    fn apps_are_grouped_and_the_culprit_file_is_named_only_when_it_repeats() {
        let app = |kind: &str, at: &str, module: &str| RawEvent {
            module: module.into(),
            path: r"C:\Apps\Ve\ve.exe".into(),
            ..event(kind, at, 0, "ve.exe")
        };
        let mut events = vec![
            app("crash", "10T08:00:00", "xau.dll"),
            app("crash", "11T08:00:00", "XAU.dll".to_lowercase().as_str()),
            app("crash", "12T08:00:00", "ntdll.dll"),
            app("hang", "13T08:00:00", ""),
        ];
        events.push(RawEvent { path: r"C:\Windows\System32\la.exe".into(), ..event("crash", "09T08:00:00", 0, "la.exe") });
        let apps = find_apps(&events, Path::new(r"C:\Windows"));
        assert_eq!((apps[0].crashes, apps[0].hangs, apps[0].module.as_str()), (3, 1, "xau.dll"));
        assert!(apps[0].last.starts_with("2026-12-13") && !apps[0].part_of_windows);
        assert!(apps[1].part_of_windows && apps[1].module.is_empty());
    }

    #[test]
    fn every_repair_named_here_exists() {
        let known: Vec<String> = super::super::repair::list_repairs().unwrap().into_iter().map(|r| r.id).collect();
        for cause in [
            Cause::Hardware, Cause::Storage, Cause::Memory, Cause::Graphics, Cause::Driver, Cause::System, Cause::Usb,
            Cause::ForcedOff, Cause::PowerLost, Cause::LowMemory,
        ] {
            assert!(texts(cause).repairs.iter().all(|r| known.iter().any(|k| k == r)), "{cause:?}");
        }
    }

    /// Chỉ đọc nhật ký của máy đang chạy bài kiểm.
    #[test]
    #[ignore]
    fn reads_the_real_log() {
        let report = read_crashes().unwrap();
        println!("đọc được: {}", report.readable);
        for f in &report.findings {
            println!("{} {} x{} {} {:?}", f.severity, f.title, f.count, f.last, f.evidence);
        }
        for a in report.apps.iter().take(10) {
            println!("{} sập {} treo {} [{}] win={} ai={}", a.name, a.crashes, a.hangs, a.module, a.part_of_windows, a.work_related);
        }
    }
}

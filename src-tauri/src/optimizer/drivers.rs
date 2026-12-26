//! Driver: thiết bị đang báo lỗi, và bản driver mới có trên Windows Update. Chỉ dùng kho của Microsoft vì
//! driver ở đó đã được hãng gửi lên và ký; không có kho nào khác. Cài thì tạo điểm khôi phục trước.

use crate::tr;
use crate::util::{deserialize_vec_or_single, is_admin, needs_admin, ps_quote, run_powershell_timeout};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::time::Duration;

const SEARCH_TIMEOUT: Duration = Duration::from_secs(300);
const INSTALL_TIMEOUT: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceProblem {
    pub name: String,
    pub code: u32,
    #[serde(default)]
    pub meaning: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriverUpdate {
    pub id: String,
    pub device: String,
    pub provider: String,
    /// `yyyy-mm-dd`
    pub date: String,
    pub size_bytes: u64,
    /// Driver đang dùng; trống khi Windows không khớp được thiết bị đang cắm.
    pub installed_version: String,
    pub installed_date: String,
    /// Bản trên Windows Update cũ hơn bản đang dùng: hãng gửi lên chậm hơn trang của họ.
    #[serde(default)]
    pub older: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriverReport {
    #[serde(default, deserialize_with = "deserialize_vec_or_single")]
    pub problems: Vec<DeviceProblem>,
    #[serde(default, deserialize_with = "deserialize_vec_or_single")]
    pub updates: Vec<DriverUpdate>,
    /// Lý do không hỏi được Windows Update; danh sách trống khi đó không có nghĩa là driver đã mới.
    #[serde(default)]
    pub error: String,
}

static LAST_LIST: Mutex<Vec<DriverUpdate>> = Mutex::new(Vec::new());

const LIST: &str = r#"
$problems = @(Get-CimInstance Win32_PnPEntity -Filter 'ConfigManagerErrorCode <> 0 AND ConfigManagerErrorCode <> 22 AND ConfigManagerErrorCode <> 45' -ErrorAction SilentlyContinue |
    ForEach-Object { [PSCustomObject]@{ name = [string]$(if ($_.Name) { $_.Name } else { $_.DeviceID }); code = [int]$_.ConfigManagerErrorCode } })
$updates = @(); $failed = ''
try {
    $searcher = (New-Object -ComObject Microsoft.Update.Session).CreateUpdateSearcher()
    $found = @($searcher.Search("IsInstalled=0 and IsHidden=0 and Type='Driver'").Updates)
    $current = @(if ($found.Count) { Get-CimInstance Win32_PnPSignedDriver -ErrorAction SilentlyContinue | Where-Object HardWareID })
    $updates = @(foreach ($u in $found) {
        $hw = [string]$u.DriverHardwareID
        $old = $current | Where-Object { $_.HardWareID -eq $hw } | Select-Object -First 1
        [PSCustomObject]@{
            id = "$($u.Identity.UpdateID)/$($u.Identity.RevisionNumber)"
            device = [string]$(if ($u.DriverModel) { $u.DriverModel } else { $u.Title })
            provider = [string]$u.DriverProvider
            date = $(if ($u.DriverVerDate) { ([datetime]$u.DriverVerDate).ToString('yyyy-MM-dd') } else { '' })
            sizeBytes = [uint64]$u.MaxDownloadSize
            installedVersion = [string]$old.DriverVersion
            installedDate = $(if ($old.DriverDate) { ([datetime]$old.DriverDate).ToString('yyyy-MM-dd') } else { '' })
        }
    })
} catch { $failed = '0x{0:X8}' -f $_.Exception.HResult }
[PSCustomObject]@{ problems = $problems; updates = $updates; error = $failed } | ConvertTo-Json -Depth 4 -Compress
"#;

/// Mã lỗi thiết bị theo tài liệu "Device Manager error messages" của Microsoft.
fn problem_meaning(code: u32) -> String {
    match code {
        1 | 18 | 28 => tr!("Thiếu driver. Cài driver từ trang của hãng.", "The driver is missing. Install it from the maker's website."),
        10 | 31 | 43 => tr!(
            "Thiết bị không chạy được. Rút ra cắm lại, hoặc cài lại driver.",
            "The device cannot start. Reconnect it or reinstall its driver."
        ),
        12 => tr!("Hai thiết bị tranh nhau tài nguyên. Tắt bớt một cái.", "Two devices want the same resources. Turn one off."),
        14 => tr!("Khởi động lại máy để thiết bị chạy.", "Restart the PC for the device to work."),
        19 | 32 | 37 | 39 | 48 | 52 => tr!(
            "Driver bị hỏng, bị chặn hoặc chưa được ký. Cài bản mới từ trang của hãng.",
            "The driver is damaged, blocked or unsigned. Install a newer one from the maker's website."
        ),
        24 | 47 => tr!("Thiết bị đã rút hoặc hỏng.", "The device was removed or is faulty."),
        _ => tr!("Windows báo lỗi mã {code}.", "Windows reports error {code}."),
    }
}

fn mark_older(update: &mut DriverUpdate) {
    update.older = !update.installed_date.is_empty() && !update.date.is_empty() && update.date < update.installed_date;
}

pub fn list_driver_updates() -> Result<DriverReport, String> {
    let out = run_powershell_timeout(LIST, SEARCH_TIMEOUT)?;
    let mut report: DriverReport = serde_json::from_str(&out)
        .map_err(|e| tr!("Không đọc được danh sách driver: {e}", "Could not read the driver list: {e}"))?;
    report.problems.iter_mut().for_each(|p| p.meaning = problem_meaning(p.code));
    report.updates.iter_mut().for_each(mark_older);
    if !report.error.is_empty() {
        report.error = tr!(
            "Không hỏi được Windows Update (mã {}). Hãy kiểm tra mạng rồi thử lại.",
            "Could not reach Windows Update (code {}). Check your connection and try again.",
            report.error
        );
    }
    *LAST_LIST.lock().unwrap_or_else(|e| e.into_inner()) = report.updates.clone();
    Ok(report)
}

/// In một dòng: `POINT` nếu không tạo được điểm khôi phục, `NONE` nếu bản cập nhật không còn, hoặc
/// `DONE <mã kết quả> <cần khởi động lại> <mã lỗi>`.
fn install_script(id: &str, without_point: bool) -> String {
    let (update, revision) = id.split_once('/').unwrap_or((id, "0"));
    let point = if without_point {
        String::new()
    } else {
        // Windows chỉ cho một điểm mỗi 24 giờ và im lặng bỏ qua lần sau, nên phải nhìn lại danh sách
        r#"
try {
    Checkpoint-Computer -Description 'SysSweep driver' -RestorePointType DEVICE_DRIVER_INSTALL -WarningAction SilentlyContinue
} catch { }
$newest = Get-ComputerRestorePoint -ErrorAction SilentlyContinue | Select-Object -Last 1
$made = $(if ($newest) { [Management.ManagementDateTimeConverter]::ToDateTime($newest.CreationTime) } else { [datetime]::MinValue })
if (((Get-Date) - $made).TotalHours -gt 25) { 'POINT'; return }
"#
        .to_string()
    };
    format!(
        r#"$ErrorActionPreference = 'Stop'
{point}
$session = New-Object -ComObject Microsoft.Update.Session
$found = @($session.CreateUpdateSearcher().Search("IsInstalled=0 and Type='Driver'").Updates |
    Where-Object {{ $_.Identity.UpdateID -eq {update} -and $_.Identity.RevisionNumber -eq {revision} }})
if (-not $found.Count) {{ 'NONE'; return }}
$batch = New-Object -ComObject Microsoft.Update.UpdateColl
if (-not $found[0].EulaAccepted) {{ $found[0].AcceptEula() }}
[void]$batch.Add($found[0])
$loader = $session.CreateUpdateDownloader(); $loader.Updates = $batch
$got = $loader.Download()
if ($got.ResultCode -ne 2) {{ 'DONE 4 False 0x{{0:X8}}' -f $got.HResult; return }}
$setup = $session.CreateUpdateInstaller(); $setup.Updates = $batch
$end = $setup.Install()
'DONE {{0}} {{1}} 0x{{2:X8}}' -f [int]$end.ResultCode, $end.RebootRequired, $end.GetUpdateResult(0).HResult"#,
        update = ps_quote(update),
        revision = revision.parse::<u32>().unwrap_or(0),
    )
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DriverResult {
    pub ok: bool,
    pub message: String,
    /// Chưa cài gì vì không tạo được điểm khôi phục; giao diện hỏi có cài tiếp không.
    pub needs_point: bool,
}

fn read_result(out: &str) -> DriverResult {
    let answer = |ok, message| DriverResult { ok, message, needs_point: false };
    let line = out.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or_default();
    match line.split_whitespace().collect::<Vec<_>>()[..] {
        ["POINT"] => DriverResult {
            ok: false,
            needs_point: true,
            message: tr!(
                "Windows chưa tạo được điểm khôi phục nên chưa cài gì. Thường do tính năng Bảo vệ hệ thống đang tắt.",
                "Windows could not create a restore point, so nothing was installed. System Protection is probably off."
            ),
        },
        ["NONE"] => answer(false, tr!("Bản driver này không còn trên Windows Update. Hãy bấm Làm mới.", "This driver is no longer on Windows Update. Click Refresh.")),
        ["DONE", "2", "True", _] => answer(true, tr!("Đã cài. Khởi động lại máy để dùng driver mới.", "Installed. Restart the PC to use the new driver.")),
        ["DONE", "2", ..] => answer(true, tr!("Đã cài driver mới.", "The new driver is installed.")),
        ["DONE", _, _, code] => answer(false, tr!("Windows chưa cài được driver (mã {code}). Driver cũ vẫn dùng bình thường.", "Windows could not install the driver (code {code}). The old one still works.")),
        _ => answer(false, tr!("Windows không trả lời rõ. Hãy bấm Làm mới để xem lại.", "Windows gave no clear answer. Click Refresh to check.")),
    }
}

pub fn install_driver_update(id: String, without_point: bool) -> Result<DriverResult, String> {
    if !LAST_LIST.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|u| u.id == id) {
        return Err(tr!("Driver này không còn trong danh sách. Hãy bấm Làm mới.", "This driver is no longer in the list. Click Refresh."));
    }
    if !is_admin() {
        return Err(needs_admin(tr!("Cài driver cần quyền Admin.", "Installing drivers needs Admin rights.")));
    }
    Ok(read_result(&run_powershell_timeout(&install_script(&id, without_point), INSTALL_TIMEOUT)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_read_from_the_last_line() {
        assert!(read_result("rác\nDONE 2 True 0x00000000\n").ok);
        assert!(read_result("DONE 2 False 0x00000000").ok);
        let failed = read_result("DONE 4 False 0x80240022");
        assert!(!failed.ok && failed.message.contains("0x80240022"));
        assert!(read_result("POINT").needs_point);
        assert!(!read_result("").ok);
    }

    #[test]
    fn install_script_keeps_the_id_as_data() {
        let script = install_script("a'; Remove-Item x; '/2; calc", false);
        assert!(script.contains("-eq 'a''; Remove-Item x; '''"));
        assert!(script.contains("RevisionNumber -eq 0 "), "số bản lạ thì thành 0");
        assert!(script.contains("Checkpoint-Computer") && !install_script("a/1", true).contains("Checkpoint-Computer"));
    }

    #[test]
    fn a_store_driver_older_than_the_installed_one_is_marked() {
        let mut u = DriverUpdate {
            id: "a/1".into(),
            device: "Card".into(),
            provider: String::new(),
            date: "2025-01-01".into(),
            size_bytes: 1,
            installed_version: "2".into(),
            installed_date: "2026-01-01".into(),
            older: false,
        };
        mark_older(&mut u);
        assert!(u.older);
        u.installed_date.clear();
        mark_older(&mut u);
        assert!(!u.older);
    }

    /// Chỉ hỏi Windows Update, không cài.
    #[test]
    #[ignore]
    fn asks_windows_update() {
        println!("{:#?}", list_driver_updates().unwrap());
    }
}

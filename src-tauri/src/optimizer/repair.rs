//! Sửa lỗi Windows thường gặp. Danh mục cố định, giao diện chỉ gửi mã. Việc nào dừng dịch vụ hay
//! Explorer thì luôn bật lại, kể cả khi bước ở giữa hỏng (`with_services_stopped`, `with_explorer_closed`).

use crate::util::safe_delete::delete_path;
use crate::util::{
    ensure_same_account, env_path, is_admin, needs_admin, ps_quote, reg_read_string_path, run_powershell_timeout,
    run_tool, system_dir, windows_dir, ToolOutput,
};
use crate::{tr, trs};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;
use windows_sys::Win32::UI::WindowsAndMessaging::GetShellWindow;

const SHORT: Duration = Duration::from_secs(120);
const SERVICES: Duration = Duration::from_secs(300);
const LONG: Duration = Duration::from_secs(3 * 3600);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepairItem {
    pub id: String,
    /// display | sound_print | network | windows
    pub group: String,
    pub name: String,
    /// Lỗi mà việc này chữa.
    pub description: String,
    /// Điều sẽ xảy ra khi bấm.
    pub effect: String,
    pub requires_admin: bool,
    pub needs_restart: bool,
    pub slow: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepairResult {
    pub ok: bool,
    pub message: String,
}

fn done(message: String) -> Result<RepairResult, String> {
    Ok(RepairResult { ok: true, message })
}

/// Chạy hết nhưng chưa sửa được, hoặc tìm thấy lỗi.
fn unsolved(message: String) -> Result<RepairResult, String> {
    Ok(RepairResult { ok: false, message })
}

struct Spec {
    id: &'static str,
    group: &'static str,
    admin: bool,
    restart: bool,
    slow: bool,
    /// Chỉ có tác dụng với tài khoản đang chạy SysSweep.
    per_user: bool,
}

const fn spec(id: &'static str, group: &'static str) -> Spec {
    Spec { id, group, admin: true, restart: false, slow: false, per_user: false }
}

const CATALOG: [Spec; 15] = [
    Spec { admin: false, per_user: true, ..spec("restart_explorer", "display") },
    Spec { admin: false, per_user: true, ..spec("icon_cache", "display") },
    spec("search_index", "display"),
    spec("audio", "sound_print"),
    spec("print_queue", "sound_print"),
    Spec { admin: false, ..spec("flush_dns", "network") },
    Spec { restart: true, ..spec("network_reset", "network") },
    spec("windows_update", "windows"),
    Spec { admin: false, per_user: true, ..spec("store_cache", "windows") },
    spec("clock", "windows"),
    spec("perf_counters", "windows"),
    Spec { slow: true, ..spec("dism", "windows") },
    Spec { slow: true, ..spec("sfc", "windows") },
    Spec { slow: true, ..spec("disk_check", "windows") },
    Spec { slow: true, ..spec("optimize_drives", "windows") },
];

/// (tên, lỗi nó chữa, điều sẽ xảy ra)
fn texts(id: &str) -> (&'static str, &'static str, &'static str) {
    match id {
        "restart_explorer" => (
            trs!("Khởi động lại thanh tác vụ và màn hình nền", "Restart the taskbar and desktop"),
            trs!("Thanh tác vụ, menu Start hoặc màn hình nền bị đơ, bấm không ăn.", "The taskbar, Start menu or desktop is frozen or does not respond."),
            trs!("Các cửa sổ thư mục đang mở sẽ đóng. Màn hình nháy vài giây rồi trở lại. Phần mềm khác không bị ảnh hưởng.", "Open folder windows will close. The screen blinks for a few seconds, then comes back. Other apps are not affected."),
        ),
        "icon_cache" => (
            trs!("Dựng lại biểu tượng và ảnh thu nhỏ", "Rebuild icons and thumbnails"),
            trs!("Biểu tượng hiện sai, trắng trơn, hoặc ảnh thu nhỏ không khớp tệp.", "Icons are wrong or blank, or thumbnails do not match their files."),
            trs!("Các cửa sổ thư mục đang mở sẽ đóng. Windows vẽ lại hình khi bạn mở thư mục, nên lần đầu hơi chậm.", "Open folder windows will close. Windows draws the pictures again as you open folders, so the first time is a little slower."),
        ),
        "search_index" => (
            trs!("Dựng lại chỉ mục tìm kiếm", "Rebuild the search index"),
            trs!("Tìm trong Windows không ra tệp đang có, hoặc ra tệp đã xóa.", "Windows Search misses files you have or shows files you deleted."),
            trs!("Windows đọc lại tệp từ đầu, có thể mất vài giờ khi máy rảnh. Trong lúc đó kết quả tìm còn thiếu.", "Windows reads your files again from scratch. It can take a few hours while the PC is idle, and results stay incomplete until then."),
        ),
        "audio" => (
            trs!("Khởi động lại âm thanh", "Restart sound"),
            trs!("Máy mất tiếng, hoặc biểu tượng loa báo lỗi.", "There is no sound, or the speaker icon shows an error."),
            trs!("Âm thanh tắt vài giây. Cuộc gọi, nhạc và phần mềm quay phim đang mở có thể phải mở lại.", "Sound stops for a few seconds. You may need to reopen calls, music and recording apps."),
        ),
        "print_queue" => (
            trs!("Xóa lệnh in bị kẹt", "Clear stuck print jobs"),
            trs!("Lệnh in nằm mãi trong hàng, bấm hủy không được.", "A print job stays in the queue and cannot be cancelled."),
            trs!("Mọi lệnh in đang chờ của mọi máy in bị bỏ, bạn phải in lại. Tài liệu gốc giữ nguyên.", "All waiting print jobs on every printer are removed, so you need to print them again. Your documents are not touched."),
        ),
        "flush_dns" => (
            trs!("Xóa bộ nhớ địa chỉ trang web", "Clear saved website addresses"),
            trs!("Có mạng nhưng vài trang web không mở được.", "You are online, but some websites do not open."),
            trs!("Windows hỏi lại địa chỉ của các trang web. Không mất gì.", "Windows looks up website addresses again. Nothing is lost."),
        ),
        "network_reset" => (
            trs!("Đặt lại kết nối mạng", "Reset network settings"),
            trs!("Báo đã kết nối nhưng không vào được mạng, thử cách khác không hết.", "Windows says it is connected but nothing loads, and other fixes did not help."),
            trs!("Cài đặt mạng về mặc định. Địa chỉ IP tự đặt sẽ mất, hãy ghi lại trước. Phần mềm VPN có thể phải cài lại. Có hiệu lực sau khi khởi động lại máy.", "Network settings go back to default. A manually set IP address is lost, so write it down first. VPN apps may need to be reinstalled. It takes effect after you restart the PC."),
        ),
        "windows_update" => (
            trs!("Sửa Windows Update bị kẹt", "Fix a stuck Windows Update"),
            trs!("Bản cập nhật Windows tải mãi không xong hoặc báo lỗi liên tục.", "Windows updates never finish downloading or keep failing."),
            trs!("Bản cập nhật đang tải dở được để riêng ra, Windows sẽ tải lại từ đầu. Bản đã cài giữ nguyên.", "Partly downloaded updates are set aside and Windows downloads them again. Installed updates are not touched."),
        ),
        "store_cache" => (
            trs!("Đặt lại bộ nhớ đệm Microsoft Store", "Reset the Microsoft Store cache"),
            trs!("Microsoft Store không mở, hoặc không tải được ứng dụng.", "Microsoft Store does not open or cannot download apps."),
            trs!("Microsoft Store sẽ tự mở ra khi xong. Ứng dụng đã cài và tài khoản giữ nguyên.", "Microsoft Store opens by itself when done. Installed apps and your account are kept."),
        ),
        "clock" => (
            trs!("Chỉnh lại giờ của máy", "Correct the clock"),
            trs!("Đồng hồ chạy sai, trang web báo kết nối không an toàn.", "The clock is wrong, or websites say the connection is not secure."),
            trs!("Windows lấy lại giờ đúng qua mạng.", "Windows gets the correct time over the internet."),
        ),
        "perf_counters" => (
            trs!("Dựng lại bộ đếm hiệu năng", "Rebuild performance counters"),
            trs!("Phần mềm theo dõi máy không hiện số CPU, ổ đĩa.", "Monitoring apps show no CPU or disk numbers."),
            trs!("Windows đăng ký lại các bộ đếm. Phần mềm theo dõi cần mở lại để thấy số.", "Windows registers its counters again. Reopen monitoring apps to see the numbers."),
        ),
        "dism" => (
            trs!("Sửa kho tệp gốc của Windows", "Repair the Windows source files"),
            trs!("Windows hay lỗi vặt, cập nhật không cài được. Nên chạy trước mục dưới.", "Windows is unstable or updates fail to install. Run this before the next one."),
            trs!("Windows kiểm kho tệp gốc và tải phần hỏng về từ Microsoft. Cần có mạng. Máy vẫn dùng được, có thể hơi chậm.", "Windows checks its source files and downloads damaged ones from Microsoft. You need to be online. You can keep using the PC, but it may be slower."),
        ),
        "sfc" => (
            trs!("Tìm và sửa tệp Windows bị hỏng", "Find and fix damaged Windows files"),
            trs!("Windows báo thiếu tệp, chức năng có sẵn không mở được.", "Windows reports missing files, or built-in features do not open."),
            trs!("Windows kiểm từng tệp hệ thống và thay tệp hỏng bằng bản gốc. Tệp của bạn không bị đụng tới.", "Windows checks every system file and replaces damaged ones with the original. Your own files are not touched."),
        ),
        "disk_check" => (
            trs!("Kiểm tra lỗi ổ đĩa Windows", "Check the Windows drive for errors"),
            trs!("Tệp mở bị lỗi, máy treo khi đọc ghi, hoặc vừa mất điện đột ngột.", "Files fail to open, the PC hangs while reading, or the power went out."),
            trs!("Chỉ kiểm, không sửa gì. Bạn vẫn dùng máy được, ổ đĩa có thể chậm hơn.", "This only checks and does not fix anything. You can keep using the PC, but the drive may be slower."),
        ),
        "optimize_drives" => (
            trs!("Tối ưu ổ đĩa", "Optimize drives"),
            trs!("Ổ cứng quay (HDD) đọc ghi chậm dần, hoặc lâu rồi chưa tối ưu.", "A hard disk (HDD) gets slower over time, or it has not been optimized for long."),
            trs!("Windows tự chọn cách hợp với từng ổ: ổ HDD thì chống phân mảnh, ổ SSD chỉ báo các ô trống (TRIM), không làm mòn ổ.", "Windows picks what suits each drive: hard disks are defragmented, SSDs only get TRIM, which does not wear them."),
        ),
        _ => ("", "", ""),
    }
}

// ==================== Việc chạm vào máy ====================

/// Mọi thứ chạm vào máy đi qua đây, để bài kiểm chạy được cả luồng mà không đụng máy thật.
trait Machine {
    fn powershell(&self, script: &str, timeout: Duration) -> Result<String, String>;
    /// `program` là tên trong System32 hoặc đường dẫn đầy đủ.
    fn tool(&self, program: &str, args: &[&str], timeout: Duration) -> Result<ToolOutput, String>;
    /// Xóa các tệp trong `dir` có tên mà `pick` nhận. Trả (số đã xóa, số còn lại).
    fn clear_files(&self, dir: &Path, pick: fn(&str) -> bool) -> (usize, usize);
    fn set_update_cache_aside(&self) -> Result<bool, String>;
    fn desktop_is_up(&self) -> bool;
    /// Các dòng của Trình kiểm tệp hệ thống trong nhật ký của Windows, từ mốc giờ `since`.
    fn file_checker_log(&self, since: &str) -> Vec<String>;
}

struct ThisPc;

const UPDATE_FOLDER: &str = "SoftwareDistribution";
const SET_ASIDE: &str = "Download.syssweep";

impl Machine for ThisPc {
    fn powershell(&self, script: &str, timeout: Duration) -> Result<String, String> {
        run_powershell_timeout(script, timeout)
    }

    fn tool(&self, program: &str, args: &[&str], timeout: Duration) -> Result<ToolOutput, String> {
        run_tool(Path::new(program), args, timeout)
    }

    fn clear_files(&self, dir: &Path, pick: fn(&str) -> bool) -> (usize, usize) {
        let matching = || -> Vec<PathBuf> {
            fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| pick(&e.file_name().to_string_lossy().to_lowercase()))
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .map(|e| e.path())
                .collect()
        };
        let deleted = matching().iter().map(|p| delete_path(p, true).files as usize).sum();
        (deleted, matching().len())
    }

    fn set_update_cache_aside(&self) -> Result<bool, String> {
        let root = windows_dir().join(UPDATE_FOLDER);
        let (current, aside) = (root.join("Download"), root.join(SET_ASIDE));
        if !current.is_dir() {
            return Ok(false);
        }
        for entry in fs::read_dir(&aside).into_iter().flatten().flatten() {
            delete_path(&entry.path(), true);
        }
        // Lệnh này chỉ bỏ được thư mục đã rỗng
        let _ = fs::remove_dir(&aside);
        fs::rename(&current, &aside).map(|()| true).map_err(|e| tr!(
            "Không để riêng được bản cập nhật đang tải: {e}",
            "Could not set the downloaded updates aside: {e}"
        ))
    }

    fn desktop_is_up(&self) -> bool {
        (0..60).any(|_| {
            let up = unsafe { !GetShellWindow().is_null() };
            if !up {
                std::thread::sleep(Duration::from_millis(250));
            }
            up
        })
    }

    fn file_checker_log(&self, since: &str) -> Vec<String> {
        let Ok(file) = fs::File::open(windows_dir().join(r"Logs\CBS\CBS.log")) else {
            return Vec::new();
        };
        BufReader::new(file)
            .split(b'\n')
            .map_while(Result::ok)
            .map(|line| String::from_utf8_lossy(&line).into_owned())
            .filter(|line| line.contains("[SR]") && line.get(..since.len()).is_some_and(|at| at >= since))
            .collect()
    }
}

// ==================== Dừng rồi bật lại ====================

fn ps_list<S: AsRef<str>>(names: &[S]) -> String {
    names.iter().map(|n| ps_quote(n.as_ref())).collect::<Vec<_>>().join(", ")
}

/// Dừng dịch vụ cùng các dịch vụ phụ thuộc đang chạy. In tên trước khi dừng để lúc nào cũng biết
/// cần bật lại cái nào.
fn stop_script(services: &[&str]) -> String {
    let list = ps_list(services);
    format!(
        r#"$ErrorActionPreference = 'Stop'
function Halt([string]$name) {{
    $s = Get-Service -Name $name
    foreach ($d in $s.DependentServices) {{ if ($d.Status -ne 'Stopped') {{ Halt $d.Name }} }}
    $s.Refresh()
    if ($s.Status -eq 'Stopped') {{ return }}
    "STOPPED $name"
    Stop-Service -InputObject $s -Force -NoWait
    $s.WaitForStatus('Stopped', [TimeSpan]::FromSeconds(40))
}}
try {{ foreach ($n in @({list})) {{ Halt $n }} }} catch {{ "ERROR $($_.Exception.Message)" }}"#
    )
}

fn start_script(services: &[String]) -> String {
    let list = ps_list(services);
    format!(
        r#"$ErrorActionPreference = 'Stop'
foreach ($n in @({list})) {{
    try {{
        $s = Get-Service -Name $n
        if ($s.StartType -eq 'Disabled') {{ "DISABLED $n"; continue }}
        if ($s.Status -ne 'Running') {{ Start-Service -InputObject $s }}
        $s.WaitForStatus('Running', [TimeSpan]::FromSeconds(40))
    }} catch {{ "NOTSTARTED $n" }}
}}"#
    )
}

fn marked<'a>(output: &'a str, mark: &'a str) -> impl Iterator<Item = String> + 'a {
    output.lines().filter_map(move |l| l.trim().strip_prefix(mark)).map(|rest| rest.trim().to_string())
}

/// Dừng `services`, làm `work`, rồi luôn bật lại. `services` ghi theo thứ tự bật.
fn with_services_stopped<T>(
    pc: &dyn Machine,
    services: &[&str],
    work: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let stopped = pc.powershell(&stop_script(services), SERVICES);
    let result = match &stopped {
        Ok(out) => match marked(out, "ERROR ").next() {
            None => work(),
            Some(why) => Err(tr!("Không dừng được dịch vụ nên chưa sửa gì: {why}", "A service could not be stopped, so nothing was changed: {why}")),
        },
        Err(why) => Err(why.clone()),
    };

    let mut to_start: Vec<String> = services.iter().map(|s| s.to_string()).collect();
    let dependents: Vec<String> = stopped.iter().flat_map(|out| marked(out, "STOPPED ")).collect();
    to_start.extend(dependents.into_iter().rev().filter(|n| !services.contains(&n.as_str())));
    let script = start_script(&to_start);
    let started = pc.powershell(&script, SERVICES).or_else(|_| pc.powershell(&script, SERVICES));

    let names = |mark| started.iter().flat_map(|out| marked(out, mark)).collect::<Vec<_>>().join(", ");
    let trouble = match &started {
        Err(_) => Some(to_start.join(", ")),
        Ok(_) => Some(names("NOTSTARTED ")).filter(|n| !n.is_empty()),
    }
    .map(|n| tr!(
        "Chưa bật lại được dịch vụ {n}. Hãy khởi động lại máy.",
        "Could not start this service again: {n}. Restart the PC."
    ));
    let disabled = names("DISABLED ");
    match (result, trouble) {
        (Err(why), Some(trouble)) => Err(format!("{why} {trouble}")),
        (Err(why), None) => Err(why),
        (Ok(_), Some(trouble)) => Err(trouble),
        (Ok(_), None) if !disabled.is_empty() => Err(tr!(
            "Dịch vụ {disabled} đang bị tắt trong Windows nên không chạy được. Hãy mở services.msc và bật lại.",
            "This service is turned off in Windows, so it cannot run: {disabled}. Turn it on in services.msc."
        )),
        (Ok(value), None) => Ok(value),
    }
}

/// Đóng Explorer của đúng phiên đăng nhập này. `taskkill` cho mã thoát 1 nên Windows không tự mở lại
/// ngay, đủ lúc để xóa tệp nó đang giữ.
const CLOSE_EXPLORER: &str = r#"$ErrorActionPreference = 'Stop'
$session = (Get-Process -Id $PID).SessionId
$taskkill = Join-Path ([Environment]::SystemDirectory) 'taskkill.exe'
$open = @(Get-Process -Name explorer -ErrorAction SilentlyContinue | Where-Object { $_.SessionId -eq $session })
foreach ($p in $open) { & $taskkill /F /PID $p.Id | Out-Null }
foreach ($p in $open) { if (-not $p.WaitForExit(10000)) { throw 'explorer.exe' } }"#;

/// Chờ một nhịp vì Windows có thể tự mở lại: gọi thêm lúc nó đang chạy thì chỉ mở ra một thư mục.
const OPEN_EXPLORER: &str = r#"$ErrorActionPreference = 'Stop'
$session = (Get-Process -Id $PID).SessionId
$running = { @(Get-Process -Name explorer -ErrorAction SilentlyContinue | Where-Object { $_.SessionId -eq $session }).Count -gt 0 }
for ($i = 0; $i -lt 15 -and -not (& $running); $i++) { Start-Sleep -Milliseconds 200 }
if (-not (& $running)) {
    Start-Process -FilePath (Join-Path (Split-Path ([Environment]::SystemDirectory)) 'explorer.exe')
}"#;

fn with_explorer_closed<T>(pc: &dyn Machine, work: impl FnOnce() -> T) -> Result<T, String> {
    let result = pc.powershell(CLOSE_EXPLORER, SHORT).map(|_| work());
    let mut up = false;
    for _ in 0..2 {
        let opened = pc.powershell(OPEN_EXPLORER, SHORT).is_ok();
        up = pc.desktop_is_up();
        if opened && up {
            break;
        }
    }
    if !up {
        return Err(tr!(
            "Màn hình nền chưa mở lại. Hãy bấm Ctrl + Shift + Esc, chọn Chạy tác vụ mới, gõ explorer rồi Enter.",
            "The desktop did not come back. Press Ctrl + Shift + Esc, choose Run new task, type explorer and press Enter."
        ));
    }
    result.map_err(|e| tr!("Chưa đóng được Explorer nên chưa sửa gì. {e}", "Explorer could not be closed, so nothing was changed. {e}"))
}

// ==================== Từng việc ====================

fn is_picture_cache(name: &str) -> bool {
    (name.starts_with("iconcache_") || name.starts_with("thumbcache_")) && name.ends_with(".db")
}

fn is_old_icon_cache(name: &str) -> bool {
    name == "iconcache.db"
}

fn is_print_job(name: &str) -> bool {
    name.ends_with(".spl") || name.ends_with(".shd")
}

fn icon_cache(pc: &dyn Machine) -> Result<RepairResult, String> {
    let local = env_path("LOCALAPPDATA").ok_or_else(|| tr!(
        "Không xác định được biến môi trường LOCALAPPDATA",
        "The LOCALAPPDATA environment variable is not set"
    ))?;
    let (files, left) = with_explorer_closed(pc, || {
        let new = pc.clear_files(&local.join(r"Microsoft\Windows\Explorer"), is_picture_cache);
        let old = pc.clear_files(&local, is_old_icon_cache);
        (new.0 + old.0, new.1 + old.1)
    })?;
    match (files, left) {
        (0, 0) => done(tr!("Không có hình cũ nào để bỏ.", "There were no old pictures to clear.")),
        (0, _) => unsolved(tr!(
            "Phần mềm khác đang giữ các tệp hình nên chưa xóa được. Hãy khởi động lại máy rồi thử lại.",
            "Other apps are using the picture files, so they could not be cleared. Restart the PC and try again."
        )),
        (_, 0) => done(tr!("Đã bỏ hình cũ. Windows sẽ vẽ lại khi bạn mở thư mục.", "Old pictures were cleared. Windows draws them again as you open folders.")),
        _ => done(tr!(
            "Đã bỏ phần lớn hình cũ, còn {left} tệp đang được dùng. Nếu hình vẫn sai, hãy khởi động lại máy rồi làm lại.",
            "Most old pictures were cleared, {left} files are still in use. If pictures are still wrong, restart the PC and run this again."
        )),
    }
}

const RESET_SEARCH: &str = r"$ErrorActionPreference = 'Stop'
Set-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows Search' -Name SetupCompletedSuccessfully -Value 0 -Type DWord";

fn search_index(pc: &dyn Machine) -> Result<RepairResult, String> {
    with_services_stopped(pc, &["WSearch"], || pc.powershell(RESET_SEARCH, SHORT))?;
    done(tr!(
        "Windows đang dựng lại chỉ mục. Việc này chạy ngầm và có thể mất vài giờ.",
        "Windows is rebuilding the index. It runs in the background and can take a few hours."
    ))
}

fn print_queue(pc: &dyn Machine) -> Result<RepairResult, String> {
    let usual = system_dir().join(r"spool\PRINTERS");
    let set = reg_read_string_path(
        HKEY_LOCAL_MACHINE,
        r"SYSTEM\CurrentControlSet\Control\Print\Printers",
        "DefaultSpoolDirectory",
    );
    if set.is_some_and(|d| !d.trim().is_empty() && !d.trim_end_matches('\\').eq_ignore_ascii_case(&usual.to_string_lossy())) {
        return unsolved(tr!(
            "Máy này để hàng đợi in ở thư mục khác nên SysSweep không xóa. Hãy hủy lệnh in trong Cài đặt máy in.",
            "This PC keeps its print queue in another folder, so SysSweep did not clear it. Cancel the jobs in printer settings."
        ));
    }
    let (files, left) = with_services_stopped(pc, &["Spooler"], || Ok(pc.clear_files(&usual, is_print_job)))?;
    match (files, left) {
        (0, 0) => done(tr!("Không có lệnh in nào bị kẹt. Đã khởi động lại dịch vụ in.", "No print jobs were stuck. The print service was restarted.")),
        (_, 0) => done(tr!("Đã xóa các lệnh in đang chờ. Hãy in lại.", "Waiting print jobs were removed. Print again.")),
        _ => unsolved(tr!(
            "Còn {left} tệp lệnh in chưa xóa được. Hãy khởi động lại máy rồi thử lại.",
            "{left} print job files could not be removed. Restart the PC and try again."
        )),
    }
}

/// Đang cài bản cập nhật thì không được dừng dịch vụ.
const UPDATE_IS_BUSY: &str =
    "try { if ((New-Object -ComObject Microsoft.Update.Installer).IsBusy) { 'BUSY' } } catch { }";

fn windows_update(pc: &dyn Machine) -> Result<RepairResult, String> {
    if pc.powershell(UPDATE_IS_BUSY, SHORT)?.contains("BUSY") {
        return unsolved(tr!(
            "Windows đang cài bản cập nhật nên chưa sửa. Chờ cài xong rồi thử lại.",
            "Windows is installing an update, so nothing was changed. Wait for it to finish, then try again."
        ));
    }
    let moved = with_services_stopped(pc, &["bits", "wuauserv"], || pc.set_update_cache_aside())?;
    if moved {
        let place = windows_dir().join(UPDATE_FOLDER).join(SET_ASIDE);
        let place = place.display();
        done(tr!(
            "Đã khởi động lại Windows Update. Mở Cài đặt, bấm Kiểm tra bản cập nhật để tải lại. Bản tải cũ nằm ở {place}, lần sửa sau sẽ bỏ.",
            "Windows Update was restarted. Open Settings and check for updates to download again. The old download is in {place} and is removed the next time you run this."
        ))
    } else {
        done(tr!(
            "Đã khởi động lại Windows Update. Không có bản tải dở nào.",
            "Windows Update was restarted. There were no partly downloaded updates."
        ))
    }
}

fn flush_dns(pc: &dyn Machine) -> Result<RepairResult, String> {
    let out = pc.tool("ipconfig.exe", &["/flushdns"], SHORT)?;
    if out.code == 0 {
        return done(tr!("Đã xóa. Hãy mở lại trang web.", "Cleared. Open the website again."));
    }
    if is_admin() {
        return unsolved(tr!(
            "Windows chưa xóa được (mã {}). Hãy khởi động lại máy.",
            "Windows could not clear it (code {}). Restart the PC.",
            out.code
        ));
    }
    Err(needs_admin(tr!(
        "Windows chưa cho xóa (mã {}). Hãy mở lại SysSweep bằng quyền Admin rồi thử lại.",
        "Windows did not allow this (code {}). Reopen SysSweep as Admin and try again.",
        out.code
    )))
}

fn network_reset(pc: &dyn Machine) -> Result<RepairResult, String> {
    let winsock = pc.tool("netsh.exe", &["winsock", "reset"], SHORT)?;
    if winsock.code != 0 {
        return unsolved(tr!(
            "Windows chưa đặt lại được mạng (mã {}). Chưa thay đổi gì.",
            "Windows could not reset the network (code {}). Nothing was changed.",
            winsock.code
        ));
    }
    // Lệnh này hay trả mã lỗi khi chỉ một khóa bị Windows giữ, nên báo là chưa trọn chứ không báo hỏng
    let ip = pc.tool("netsh.exe", &["int", "ip", "reset"], SHORT);
    if ip.is_ok_and(|out| out.code == 0) {
        done(tr!("Đã đặt lại mạng. Hãy khởi động lại máy để có hiệu lực.", "The network was reset. Restart the PC for it to take effect."))
    } else {
        unsolved(tr!(
            "Đã đặt lại phần lớn cài đặt mạng, còn vài mục Windows không cho đổi. Hãy khởi động lại máy rồi thử mạng.",
            "Most network settings were reset, but Windows kept a few. Restart the PC, then try the network."
        ))
    }
}

const RESET_STORE: &str = r#"$ErrorActionPreference = 'Stop'
$p = Start-Process -FilePath (Join-Path ([Environment]::SystemDirectory) 'WSReset.exe') -WindowStyle Hidden -PassThru
if ($p.WaitForExit(90000)) { 'FINISHED' }"#;

fn store_cache(pc: &dyn Machine) -> Result<RepairResult, String> {
    if pc.powershell(RESET_STORE, SHORT)?.contains("FINISHED") {
        done(tr!("Đã đặt lại. Microsoft Store sẽ tự mở.", "Reset. Microsoft Store will open by itself."))
    } else {
        unsolved(tr!(
            "Công cụ của Windows chưa chạy xong sau 90 giây. Chờ Microsoft Store tự mở; nếu không thấy, hãy khởi động lại máy rồi thử lại.",
            "The Windows tool has not finished after 90 seconds. Wait for Microsoft Store to open. If it does not, restart the PC and try again."
        ))
    }
}

/// Dịch vụ vừa bật chưa có giờ ngay nên thử vài lần. Để nó chạy tiếp vì Windows chỉnh giờ dần dần.
const SYNC_CLOCK: &str = r#"$ErrorActionPreference = 'Stop'
$s = Get-Service -Name w32time
if ($s.StartType -eq 'Disabled') { 'DISABLED'; return }
if ($s.Status -ne 'Running') { Start-Service -InputObject $s; $s.WaitForStatus('Running', [TimeSpan]::FromSeconds(30)) }
$w32tm = Join-Path ([Environment]::SystemDirectory) 'w32tm.exe'
for ($i = 0; $i -lt 4; $i++) {
    & $w32tm /resync /rediscover | Out-Null
    if ($LASTEXITCODE -eq 0) { 'SYNCED'; return }
    Start-Sleep -Seconds 3
}"#;

fn clock(pc: &dyn Machine) -> Result<RepairResult, String> {
    let out = pc.powershell(SYNC_CLOCK, SHORT)?;
    if out.contains("SYNCED") {
        done(tr!("Giờ của máy đã khớp với giờ trên mạng.", "The clock now matches internet time."))
    } else if out.contains("DISABLED") {
        unsolved(tr!(
            "Tính năng tự chỉnh giờ đang bị tắt trong Windows. Hãy bật Đặt giờ tự động trong Cài đặt.",
            "Automatic time is turned off in Windows. Turn on Set time automatically in Settings."
        ))
    } else {
        unsolved(tr!(
            "Chưa lấy được giờ qua mạng. Hãy kiểm tra mạng và mục Đặt giờ tự động trong Cài đặt.",
            "Could not get the time over the internet. Check your connection and Set time automatically in Settings."
        ))
    }
}

fn perf_counters(pc: &dyn Machine) -> Result<RepairResult, String> {
    let wow64 = windows_dir().join(r"SysWOW64\lodctr.exe").to_string_lossy().to_string();
    for program in ["lodctr.exe", wow64.as_str()] {
        // Lần đầu hay báo lỗi dù lần hai chạy được
        let mut code = pc.tool(program, &["/R"], SHORT)?.code;
        if code != 0 {
            code = pc.tool(program, &["/R"], SHORT)?.code;
        }
        if code != 0 {
            return unsolved(tr!(
                "Windows chưa dựng lại được bộ đếm (mã {code}). Hãy khởi động lại máy rồi thử lại.",
                "Windows could not rebuild the counters (code {code}). Restart the PC and try again."
            ));
        }
    }
    let synced = pc.tool(r"wbem\WinMgmt.exe", &["/resyncperf"], SHORT);
    if synced.is_ok_and(|out| out.code == 0) {
        done(tr!("Đã dựng lại bộ đếm. Hãy mở lại phần mềm theo dõi.", "Counters were rebuilt. Reopen your monitoring app."))
    } else {
        unsolved(tr!(
            "Đã dựng lại bộ đếm nhưng Windows chưa cập nhật cho mọi phần mềm. Hãy khởi động lại máy.",
            "Counters were rebuilt, but Windows has not passed them to every app yet. Restart the PC."
        ))
    }
}

/// Dòng cuối công cụ in ra, chỉ khi đọc được trọn vẹn.
fn last_line(text: &str) -> String {
    text.lines()
        .map(|l| l.rsplit('\r').next().unwrap_or_default().trim())
        .rfind(|l| !l.is_empty())
        .filter(|l| !l.contains('\u{FFFD}'))
        .unwrap_or_default()
        .to_string()
}

/// Câu trả lời của SFC theo ngôn ngữ của Windows. Bản tiếng Anh thì đọc thẳng; bản khác thì dựa vào
/// nhật ký, luôn viết bằng tiếng Anh.
fn sfc_verdict(out: &ToolOutput, log: &[String]) -> RepairResult {
    let text = out.text.to_lowercase();
    let in_log = |words: &[&str]| log.iter().any(|l| words.iter().any(|w| l.contains(w)));
    let broken: Vec<String> = {
        let mut names: Vec<String> = log
            .iter()
            .filter(|l| l.contains("Cannot repair member file"))
            .filter_map(|l| l.split('"').nth(1).or_else(|| l.split('\'').nth(1)))
            .map(str::to_string)
            .collect();
        names.sort();
        names.dedup();
        names
    };

    let says = |phrase: &str| text.contains(phrase);
    let english = says("windows resource protection");
    let unrepaired = says("unable to fix") || (!english && !broken.is_empty());
    let repaired = says("successfully repaired") || (!english && in_log(&["Repairing", "Repaired"]));
    let clean = says("did not find any integrity violations")
        || (!english && out.code == 0 && in_log(&["Verify complete"]));

    if unrepaired {
        let shown = broken.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
        let names = if shown.is_empty() { String::new() } else { format!(" ({shown})") };
        return RepairResult {
            ok: false,
            message: tr!(
                "Có tệp Windows bị hỏng mà chưa sửa được{names}. Hãy chạy Sửa kho tệp gốc của Windows, rồi chạy lại mục này.",
                "Some damaged Windows files could not be fixed{names}. Run Repair the Windows source files, then run this again."
            ),
        };
    }
    if repaired {
        return RepairResult {
            ok: true,
            message: tr!(
                "Đã tìm thấy tệp hỏng và sửa xong. Hãy khởi động lại máy.",
                "Damaged files were found and fixed. Restart the PC."
            ),
        };
    }
    if clean {
        return RepairResult { ok: true, message: tr!("Không có tệp Windows nào bị hỏng.", "No damaged Windows files were found.") };
    }
    let (code, said) = (out.code, last_line(&out.text));
    RepairResult {
        ok: false,
        message: tr!(
            "Windows chưa kiểm tra xong (mã {code}). Hãy khởi động lại máy rồi thử lại. {said}",
            "Windows did not finish the check (code {code}). Restart the PC and try again. {said}"
        )
        .trim_end()
        .to_string(),
    }
}

fn dism_verdict(code: i32) -> RepairResult {
    match code as u32 {
        0 => RepairResult {
            ok: true,
            message: tr!(
                "Kho tệp gốc của Windows đang tốt. Nếu còn lỗi, chạy tiếp Tìm và sửa tệp Windows bị hỏng.",
                "The Windows source files are in good shape. If problems remain, run Find and fix damaged Windows files next."
            ),
        },
        3010 => RepairResult {
            ok: true,
            message: tr!("Đã sửa xong. Hãy khởi động lại máy để hoàn tất.", "Repaired. Restart the PC to finish."),
        },
        0x800F_081F | 0x800F_0906 | 0x800F_0907 | 0x800F_0950 => RepairResult {
            ok: false,
            message: tr!(
                "Kho tệp gốc bị hỏng nhưng không tải được bản thay. Hãy kiểm tra mạng và Windows Update rồi thử lại.",
                "The source files are damaged, but replacements could not be downloaded. Check your connection and Windows Update, then try again."
            ),
        },
        code => RepairResult {
            ok: false,
            message: tr!(
                "Windows chưa sửa được kho tệp gốc (mã 0x{code:08X}). Hãy khởi động lại máy rồi thử lại.",
                "Windows could not repair the source files (code 0x{code:08X}). Restart the PC and try again."
            ),
        },
    }
}

/// Mã thoát theo tài liệu chkdsk: 0 không lỗi, 2 chỉ còn việc dọn phụ, còn lại là có lỗi hoặc không kiểm được.
fn disk_verdict(code: i32, drive: &str) -> RepairResult {
    match code {
        0 | 2 => RepairResult { ok: true, message: tr!("Ổ {drive} không có lỗi.", "No errors were found on drive {drive}.") },
        _ => RepairResult {
            ok: false,
            message: tr!(
                "Ổ {drive} có lỗi, hoặc Windows chưa kiểm hết (mã {code}). Hãy sao lưu dữ liệu quan trọng, rồi mở Thuộc tính của ổ {drive}, thẻ Công cụ, bấm Kiểm tra để sửa.",
                "Drive {drive} has errors, or Windows could not check all of it (code {code}). Back up important data, then open Properties of drive {drive}, go to Tools and click Check to fix it."
            ),
        },
    }
}

fn system_drive() -> String {
    windows_dir().to_string_lossy().chars().take(2).collect()
}

fn run(id: &str, pc: &dyn Machine) -> Result<RepairResult, String> {
    match id {
        "restart_explorer" => {
            with_explorer_closed(pc, || ())?;
            done(tr!("Thanh tác vụ và màn hình nền đã chạy lại.", "The taskbar and desktop are running again."))
        }
        "icon_cache" => icon_cache(pc),
        "search_index" => search_index(pc),
        "audio" => {
            with_services_stopped(pc, &["AudioEndpointBuilder", "Audiosrv"], || Ok(()))?;
            done(tr!("Âm thanh đã chạy lại. Hãy thử phát một bài nhạc.", "Sound is running again. Try playing some music."))
        }
        "print_queue" => print_queue(pc),
        "flush_dns" => flush_dns(pc),
        "network_reset" => network_reset(pc),
        "windows_update" => windows_update(pc),
        "store_cache" => store_cache(pc),
        "clock" => clock(pc),
        "perf_counters" => perf_counters(pc),
        "dism" => {
            let out = pc.tool("DISM.exe", &["/Online", "/English", "/Cleanup-Image", "/RestoreHealth"], LONG)?;
            Ok(dism_verdict(out.code))
        }
        "sfc" => {
            let since = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
            let out = pc.tool("sfc.exe", &["/scannow"], LONG)?;
            Ok(sfc_verdict(&out, &pc.file_checker_log(&since)))
        }
        "disk_check" => {
            // `/forceofflinefix`: thấy lỗi cũng không sửa ngay, chỉ ghi lại
            let drive = system_drive();
            let out = pc.tool("chkdsk.exe", &[&drive, "/scan", "/forceofflinefix"], LONG)?;
            Ok(disk_verdict(out.code, &drive))
        }
        "optimize_drives" => optimize_drives(pc),
        _ => Err(unknown()),
    }
}

/// Ổ gắn trong máy có hệ thống tệp của Windows; bỏ qua USB, ổ mạng và ổ ảo của Google Drive.
const LOCAL_DRIVES: &str = "Get-Volume | Where-Object { $_.DriveType -eq 'Fixed' -and $_.DriveLetter -and $_.FileSystem -in 'NTFS', 'ReFS' } | ForEach-Object { \"$($_.DriveLetter):\" }";

fn optimize_drives(pc: &dyn Machine) -> Result<RepairResult, String> {
    let listed = pc.powershell(LOCAL_DRIVES, SHORT)?;
    let mut failed = Vec::new();
    let mut finished = Vec::new();
    for drive in listed.lines().map(str::trim).filter(|d| d.len() == 2 && d.ends_with(':')) {
        let ok = pc.tool("defrag.exe", &[drive, "/O"], LONG).is_ok_and(|out| out.code == 0);
        if ok { finished.push(drive) } else { failed.push(drive) }
    }
    let list = |drives: &[&str]| drives.join(", ");
    match (finished.is_empty(), failed.is_empty()) {
        (false, true) => done(tr!("Đã tối ưu ổ {}.", "Optimized: {}.", list(&finished))),
        (_, false) => unsolved(tr!("Windows chưa tối ưu được ổ {}. Hãy kiểm tra lỗi ổ đĩa trước.", "Windows could not optimize {}. Check the drive for errors first.", list(&failed))),
        (true, true) => unsolved(tr!("Không tìm thấy ổ đĩa nào tối ưu được.", "No drive that can be optimized was found.")),
    }
}

fn unknown() -> String {
    tr!("Không có việc sửa này.", "There is no such repair.")
}

// ==================== Lệnh ====================

pub fn list_repairs() -> Result<Vec<RepairItem>, String> {
    Ok(CATALOG
        .iter()
        .map(|s| {
            let (name, description, effect) = texts(s.id);
            RepairItem {
                id: s.id.to_string(),
                group: s.group.to_string(),
                name: name.to_string(),
                description: description.to_string(),
                effect: effect.to_string(),
                requires_admin: s.admin,
                needs_restart: s.restart,
                slow: s.slow,
            }
        })
        .collect())
}

static RUNNING: AtomicBool = AtomicBool::new(false);

struct Turn;

impl Turn {
    fn take() -> Result<Self, String> {
        if RUNNING.swap(true, Ordering::SeqCst) {
            return Err(tr!(
                "Đang sửa một lỗi khác. Chờ xong rồi thử lại.",
                "Another repair is running. Wait for it to finish, then try again."
            ));
        }
        Ok(Self)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        RUNNING.store(false, Ordering::SeqCst);
    }
}

pub fn run_repair(id: String) -> Result<RepairResult, String> {
    let spec = CATALOG.iter().find(|s| s.id == id).ok_or_else(unknown)?;
    if spec.admin && !is_admin() {
        return Err(needs_admin(tr!("Việc này cần quyền Admin.", "This needs Admin rights.")));
    }
    if spec.per_user {
        ensure_same_account()?;
    }
    let _turn = Turn::take()?;
    run(spec.id, &ThisPc)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::safe_delete::is_blocked;
    use std::cell::RefCell;

    /// Máy giả: ghi lại mọi lệnh, không chạy gì. `answer` nhận từng lệnh và trả lời.
    struct Fake<F: Fn(&str) -> Result<String, String>> {
        calls: RefCell<Vec<String>>,
        answer: F,
        code: i32,
        desktop: bool,
    }

    impl<F: Fn(&str) -> Result<String, String>> Fake<F> {
        fn new(answer: F) -> Self {
            Self { calls: RefCell::default(), answer, code: 0, desktop: true }
        }

        fn log(&self) -> String {
            self.calls.borrow().join("\n---\n")
        }
    }

    impl<F: Fn(&str) -> Result<String, String>> Machine for Fake<F> {
        fn powershell(&self, script: &str, _: Duration) -> Result<String, String> {
            self.calls.borrow_mut().push(script.to_string());
            (self.answer)(script)
        }
        fn tool(&self, program: &str, args: &[&str], _: Duration) -> Result<ToolOutput, String> {
            self.calls.borrow_mut().push(format!("{program} {}", args.join(" ")));
            Ok(ToolOutput { code: self.code, text: String::new() })
        }
        fn clear_files(&self, dir: &Path, _: fn(&str) -> bool) -> (usize, usize) {
            self.calls.borrow_mut().push(format!("CLEAR {}", dir.display()));
            (2, 0)
        }
        fn set_update_cache_aside(&self) -> Result<bool, String> {
            self.calls.borrow_mut().push("ASIDE".into());
            Err("đĩa bận".into())
        }
        fn desktop_is_up(&self) -> bool {
            self.desktop
        }
        fn file_checker_log(&self, _: &str) -> Vec<String> {
            vec!["2026-12-26 10:00:00, Info CSI 1 [SR] Verify complete".into()]
        }
    }

    const IS_START: &str = "Start-Service";

    #[test]
    fn every_repair_is_described_and_can_run() {
        let items = list_repairs().unwrap();
        assert_eq!(items.len(), CATALOG.len());
        for item in &items {
            assert!(!item.name.is_empty() && !item.description.is_empty() && !item.effect.is_empty(), "{}", item.id);
            assert!(["display", "sound_print", "network", "windows"].contains(&item.group.as_str()));
            // Việc nào trong danh mục cũng phải có mã chạy
            let result = run(&item.id, &Fake::new(|_| Ok("FINISHED SYNCED".into())));
            assert_ne!(result, Err(unknown()), "{}", item.id);
        }
        let ids: std::collections::HashSet<_> = items.iter().map(|i| &i.id).collect();
        assert_eq!(ids.len(), items.len());
    }

    #[test]
    fn unknown_ids_are_refused() {
        for id in ["", "sfc ", "SFC", "sfc; calc", "../sfc", "powershell"] {
            assert!(run_repair(id.into()).is_err(), "{id}");
            assert_eq!(run(id, &Fake::new(|_| Ok(String::new()))), Err(unknown()));
        }
    }

    #[test]
    fn services_start_again_with_their_dependents() {
        let pc = Fake::new(|s| {
            Ok(if s.contains("function Halt") { "STOPPED AarSvc_1\nSTOPPED Audiosrv\nSTOPPED AudioEndpointBuilder" } else { "" }.into())
        });
        assert!(run("audio", &pc).unwrap().ok);
        let calls = pc.calls.borrow();
        assert_eq!(calls.len(), 2);
        assert!(calls[1].contains("@('AudioEndpointBuilder', 'Audiosrv', 'AarSvc_1')"), "{}", calls[1]);
    }

    #[test]
    fn services_start_again_when_a_step_fails_halfway() {
        // Bước giữa hỏng
        let pc = Fake::new(|s| Ok(if s.contains("function Halt") { "STOPPED wuauserv" } else { "" }.into()));
        let err = run("windows_update", &pc).unwrap_err();
        assert!(err.contains("đĩa bận"), "{err}");
        assert!(pc.calls.borrow().last().unwrap().contains(IS_START));

        // Dừng dịch vụ giữa chừng thì hỏng: không làm bước giữa
        let pc = Fake::new(|s| Ok(if s.contains("function Halt") { "STOPPED Spooler\nERROR treo" } else { "" }.into()));
        assert!(run("print_queue", &pc).unwrap_err().contains("treo"));
        assert!(!pc.log().contains("CLEAR"));
        assert!(pc.calls.borrow().last().unwrap().contains(IS_START));

        // Kịch bản dừng bị cắt vì quá giờ
        let pc = Fake::new(|s| if s.contains("function Halt") { Err("quá giờ".into()) } else { Ok(String::new()) });
        assert!(run("search_index", &pc).unwrap_err().contains("quá giờ"));
        assert!(!pc.log().contains("SetupCompletedSuccessfully"));
        assert!(pc.calls.borrow().last().unwrap().contains("@('WSearch')"));
    }

    #[test]
    fn a_service_that_stays_off_is_reported() {
        let pc = Fake::new(|s| Ok(if s.contains("function Halt") { "" } else { "NOTSTARTED Spooler" }.into()));
        assert!(run("print_queue", &pc).unwrap_err().contains("Chưa bật lại được dịch vụ Spooler"));
        let pc = Fake::new(|s| Ok(if s.contains("function Halt") { "" } else { "DISABLED WSearch" }.into()));
        assert!(run("search_index", &pc).unwrap_err().contains("đang bị tắt trong Windows"));
    }

    #[test]
    fn explorer_is_always_opened_again() {
        let pc = Fake::new(|_| Ok(String::new()));
        assert!(run("icon_cache", &pc).unwrap().ok);
        let order: Vec<_> = pc.calls.borrow().iter().map(|c| c.lines().last().unwrap_or_default().to_string()).collect();
        assert_eq!(order.len(), 4, "{order:?}");
        assert_eq!(pc.calls.borrow()[0], CLOSE_EXPLORER);
        assert_eq!(pc.calls.borrow()[3], OPEN_EXPLORER);

        let pc = Fake::new(|s| if s == CLOSE_EXPLORER { Err("quá giờ".into()) } else { Ok(String::new()) });
        assert!(run("icon_cache", &pc).unwrap_err().contains("chưa sửa gì"));
        assert!(!pc.log().contains("CLEAR"));
        assert_eq!(pc.calls.borrow().last().unwrap(), OPEN_EXPLORER);

        let pc = Fake { desktop: false, ..Fake::new(|_| Ok(String::new())) };
        assert!(run("restart_explorer", &pc).unwrap_err().contains("Ctrl + Shift + Esc"));
        assert_eq!(pc.calls.borrow().iter().filter(|c| *c == OPEN_EXPLORER).count(), 2);
    }

    #[test]
    fn an_update_being_installed_is_left_alone() {
        let pc = Fake::new(|_| Ok("BUSY".into()));
        assert!(!run("windows_update", &pc).unwrap().ok);
        assert_eq!(pc.calls.borrow().len(), 1);
    }

    #[test]
    fn tools_run_with_fixed_arguments() {
        for (id, expected) in [
            ("flush_dns", "ipconfig.exe /flushdns"),
            ("network_reset", "netsh.exe winsock reset\n---\nnetsh.exe int ip reset"),
            ("dism", "DISM.exe /Online /English /Cleanup-Image /RestoreHealth"),
            ("sfc", "sfc.exe /scannow"),
        ] {
            let pc = Fake::new(|_| Ok(String::new()));
            assert!(run(id, &pc).unwrap().ok, "{id}");
            assert_eq!(pc.log(), expected);
        }
        let pc = Fake::new(|_| Ok(String::new()));
        assert!(run("disk_check", &pc).unwrap().ok);
        let command = pc.log();
        assert!(command.ends_with(": /scan /forceofflinefix"), "{command}");
        for fixing in ["/f ", "/r", "/x", "/spotfix"] {
            assert!(!format!("{command} ").contains(&format!(" {fixing}")), "{command}");
        }
    }

    #[test]
    fn failures_are_not_reported_as_success() {
        for id in ["network_reset", "perf_counters", "dism", "sfc", "disk_check"] {
            let pc = Fake { code: 1, ..Fake::new(|_| Ok(String::new())) };
            assert!(!run(id, &pc).unwrap().ok, "{id}");
        }
        let pc = Fake { code: 1, ..Fake::new(|_| Ok(String::new())) };
        assert!(!run("flush_dns", &pc).is_ok_and(|r| r.ok));
        for id in ["clock", "store_cache"] {
            assert!(!run(id, &Fake::new(|_| Ok(String::new()))).unwrap().ok, "{id}");
        }
        assert!(!dism_verdict(0x800F_081Fu32 as i32).ok);
        assert!(dism_verdict(3010).message.contains("khởi động lại"));
        assert!(!disk_verdict(3, "C:").ok);
    }

    #[test]
    fn file_checker_answer_is_read_from_its_text_or_the_log() {
        let said = |text: &str, code| ToolOutput { code, text: text.into() };
        let log = |lines: &[&str]| lines.iter().map(|l| l.to_string()).collect::<Vec<_>>();
        let ok = |r: RepairResult, part: &str| {
            assert!(r.message.contains(part), "{}", r.message);
            r.ok
        };

        assert!(ok(sfc_verdict(&said("Windows Resource Protection did not find any integrity violations.", 0), &[]), "Không có tệp"));
        assert!(ok(sfc_verdict(&said("Windows Resource Protection found corrupt files and successfully repaired them.", 0), &[]), "sửa xong"));
        assert!(!ok(
            sfc_verdict(
                &said("Windows Resource Protection found corrupt files but was unable to fix some of them.", 0),
                &log(&[r#"[SR] Cannot repair member file [l:12]"settings.ini" of X, hash mismatch"#]),
            ),
            "settings.ini"
        ));
        assert!(!ok(sfc_verdict(&said("Windows Resource Protection could not perform the requested operation.", 1), &log(&["[SR] Verify complete"])), "chưa kiểm tra xong"));

        // Windows tiếng khác: chỉ còn nhật ký
        assert!(ok(sfc_verdict(&said("Không thấy gì", 0), &log(&["[SR] Verify complete"])), "Không có tệp"));
        assert!(ok(sfc_verdict(&said("x", 0), &log(&["[SR] Repairing corrupted file a.dll", "[SR] Verify complete"])), "sửa xong"));
        assert!(!ok(sfc_verdict(&said("x", 0), &log(&["[SR] Cannot repair member file [l:5]'a.dll' of Y", "[SR] Verify complete"])), "a.dll"));
        assert!(!ok(sfc_verdict(&said("Không rõ", 0), &[]), "chưa kiểm tra xong"));
    }

    #[test]
    fn only_cache_and_print_job_files_are_picked_and_may_be_deleted() {
        for name in ["iconcache_48.db", "thumbcache_idx.db"] {
            assert!(is_picture_cache(name));
        }
        for name in ["explorerstartuplog.etl", "iconcache_48.db.bak", "notifyicon", "thumbs.db"] {
            assert!(!is_picture_cache(name), "{name}");
        }
        assert!(is_print_job("00002.spl") && is_print_job("00002.shd") && !is_print_job("driver.dll"));

        let local = env_path("LOCALAPPDATA").unwrap();
        for file in [
            local.join(r"Microsoft\Windows\Explorer\iconcache_48.db"),
            local.join("IconCache.db"),
            system_dir().join(r"spool\PRINTERS\00002.SPL"),
            windows_dir().join(UPDATE_FOLDER).join(SET_ASIDE).join("a.cab"),
        ] {
            assert!(!is_blocked(&file), "{}", file.display());
        }
        assert!(is_blocked(&system_dir().join(r"spool\drivers\a.dll")));
    }

    #[test]
    fn scripts_are_valid_powershell() {
        let all = [
            stop_script(&["AudioEndpointBuilder", "Audiosrv"]),
            start_script(&["Dịch vụ 'lạ'".to_string()]),
            CLOSE_EXPLORER.to_string(),
            OPEN_EXPLORER.to_string(),
            RESET_SEARCH.to_string(),
            RESET_STORE.to_string(),
            SYNC_CLOCK.to_string(),
            UPDATE_IS_BUSY.to_string(),
        ];
        // Chỉ phân tích cú pháp, không chạy
        let check: String = all
            .iter()
            .map(|s| format!("[void][ScriptBlock]::Create({})\n", ps_quote(s)))
            .collect();
        run_powershell_timeout(&format!("$ErrorActionPreference = 'Stop'\n{check}"), SHORT).unwrap();
    }

    #[test]
    fn only_one_repair_at_a_time() {
        let first = Turn::take().unwrap();
        assert!(Turn::take().is_err());
        drop(first);
        assert!(Turn::take().is_ok());
    }
}

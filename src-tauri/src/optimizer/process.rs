//! Nhận diện và dừng tiến trình. Mọi quyết định dựa vào tệp thật đang chạy, không dựa vào tên.

use crate::tr;
use crate::util::{from_wide_slice, needs_admin, windows_dir};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, BOOL, ERROR_ACCESS_DENIED, FILETIME, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM,
    WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
};
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, IsProcessCritical, OpenProcess, QueryFullProcessImageNameW, TerminateProcess,
    WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};

/// Thư mục trong `C:\Windows` mà tài khoản thường vẫn ghi được, nên không được coi là
/// "tệp của Windows". Viết thường, tính từ thư mục Windows.
pub const USER_WRITABLE_WINDOWS_DIRS: &[&str] = &[
    r"temp",
    r"tasks",
    r"tracing",
    r"debug\wia",
    r"registration\crmlog",
    r"system32\tasks",
    r"system32\com\dmp",
    r"system32\fxstmp",
    r"system32\spool\drivers\color",
    r"system32\spool\printers",
    r"system32\spool\servers",
    r"system32\microsoft\crypto\rsa\machinekeys",
    r"syswow64\tasks",
    r"syswow64\com\dmp",
    r"syswow64\fxstmp",
];

pub struct HandleGuard(pub HANDLE);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe { CloseHandle(self.0) };
        }
    }
}

fn strip_exe(name: &str) -> &str {
    match name.len().checked_sub(4).and_then(|i| name.split_at_checked(i)) {
        Some((base, ext)) if ext.eq_ignore_ascii_case(".exe") => base,
        _ => name,
    }
}

fn lower(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\").to_lowercase()
}

/// Tệp nằm trong thư mục Windows, ở chỗ chỉ quản trị viên ghi được.
pub fn is_windows_owned_path(path: &str, win_dir: &Path) -> bool {
    let path = lower(Path::new(path));
    let Some(rest) = path.strip_prefix(&format!("{}\\", lower(win_dir))) else {
        return false;
    };
    !USER_WRITABLE_WINDOWS_DIRS
        .iter()
        .any(|d| rest.strip_prefix(d).is_some_and(|r| r.starts_with('\\')))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoreProcess {
    /// Tên không phải của Windows.
    No,
    /// Đúng tên và đúng chỗ, hoặc không đọc được chỗ nên coi là thật và không cho dừng.
    Genuine,
    /// Mang tên tiến trình Windows nhưng tệp nằm chỗ khác.
    Impostor,
}

/// So cả tên lẫn đường dẫn. `path` rỗng nghĩa là Windows không cho đọc.
pub fn classify_core_process(name: &str, path: &str, win_dir: &Path) -> CoreProcess {
    let name = name.trim().to_lowercase();
    let base = name.strip_suffix(".exe").unwrap_or(&name);

    // Phần của nhân hệ điều hành: không có tệp chạy, có đường dẫn tức là giả.
    if matches!(
        base,
        "system"
            | "idle"
            | "system idle process"
            | "registry"
            | "memory compression"
            | "secure system"
    ) {
        return if path.is_empty() {
            CoreProcess::Genuine
        } else {
            CoreProcess::Impostor
        };
    }

    let in_dir: fn(&str) -> bool = match base {
        "smss" | "csrss" | "wininit" | "services" | "lsass" | "lsaiso" | "svchost" | "winlogon"
        | "dwm" | "fontdrvhost" | "sihost" | "msiexec" => {
            |d| d == r"win:system32" || d == r"win:syswow64"
        }
        "explorer" => |d| d == "win:" || d == r"win:syswow64",
        "trustedinstaller" => |d| d == r"win:servicing",
        "tiworker" => |d| d.starts_with(r"win:winsxs\"),
        "securityhealthservice" => {
            |d| d == r"win:system32" || d.starts_with(r"win:system32\securityhealth\")
        }
        "msmpeng" | "nissrv" | "mpdefendercoreservice" => |d| {
            d.get(1..).is_some_and(|d| {
                d.starts_with(r":\programdata\microsoft\windows defender\platform\")
                    || d == r":\program files\windows defender"
            })
        },
        _ => return CoreProcess::No,
    };
    if path.is_empty() {
        return CoreProcess::Genuine;
    }

    let dir = Path::new(path).parent().map(lower).unwrap_or_default();
    let win = lower(win_dir);
    let dir = match dir.strip_prefix(&win) {
        Some("") => "win:".to_string(),
        Some(rest) if rest.starts_with('\\') => format!("win:{}", &rest[1..]),
        _ => dir,
    };
    if in_dir(&dir) {
        CoreProcess::Genuine
    } else {
        CoreProcess::Impostor
    }
}

/// Danh tính của một tiến trình đang chạy. Windows cấp lại số PID, nên PID phải đi kèm
/// giờ bắt đầu mới chỉ đúng một tiến trình.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessIdentity {
    pub path: String,
    /// FILETIME dạng chữ: số này vượt quá phần nguyên chính xác của JavaScript.
    pub started_at: String,
}

impl ProcessIdentity {
    pub fn name(&self) -> String {
        let file = self.path.rsplit('\\').next().unwrap_or_default();
        strip_exe(file).to_string()
    }
}

fn read_identity(handle: HANDLE) -> Option<ProcessIdentity> {
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    let mut buf = vec![0u16; 32_768];
    let mut len = buf.len() as u32;
    unsafe {
        if GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) == 0
            || QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) == 0
        {
            return None;
        }
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    // Tiến trình của nhân trả về tên trơn, không phải đường dẫn.
    if !path.contains('\\') {
        return None;
    }
    let ticks = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    Some(ProcessIdentity {
        path,
        started_at: ticks.to_string(),
    })
}

pub fn process_identity(pid: u32) -> Option<ProcessIdentity> {
    let handle = HandleGuard(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) });
    if handle.0.is_null() {
        return None;
    }
    read_identity(handle.0)
}

pub(crate) struct ProcessNode {
    pub pid: u32,
    pub parent: u32,
    pub name: String,
}

pub(crate) fn process_tree() -> Vec<ProcessNode> {
    let mut nodes = Vec::new();
    unsafe {
        let snap = HandleGuard(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0));
        if snap.0 == INVALID_HANDLE_VALUE {
            return nodes;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap.0, &mut entry);
        while ok != 0 {
            nodes.push(ProcessNode {
                pid: entry.th32ProcessID,
                parent: entry.th32ParentProcessID,
                name: from_wide_slice(&entry.szExeFile),
            });
            ok = Process32NextW(snap.0, &mut entry);
        }
    }
    nodes
}

/// Các tiến trình WebView2 vẽ giao diện của chính SysSweep; dừng chúng là tắt cửa sổ này.
fn webview_descendants(nodes: &[ProcessNode], own_pid: u32) -> HashSet<u32> {
    let mut found = HashSet::new();
    loop {
        let before = found.len();
        for n in nodes {
            if (n.parent == own_pid || found.contains(&n.parent))
                && n.name.eq_ignore_ascii_case("msedgewebview2.exe")
            {
                found.insert(n.pid);
            }
        }
        if found.len() == before {
            return found;
        }
    }
}

pub fn own_webview_pids() -> HashSet<u32> {
    webview_descendants(&process_tree(), std::process::id())
}

/// So tiến trình đang giữ handle với tiến trình người dùng đã xác nhận.
fn check_same_process(
    expected_name: &str,
    expected: &ProcessIdentity,
    actual: &ProcessIdentity,
) -> Result<(), String> {
    let same = expected.started_at == actual.started_at
        && expected.path.eq_ignore_ascii_case(&actual.path)
        && strip_exe(expected_name).eq_ignore_ascii_case(&actual.name());
    if same {
        Ok(())
    } else {
        Err(tr!(
            "Tiến trình '{expected_name}' đã thoát, số PID này giờ thuộc '{}'. Chưa dừng gì cả; hãy bấm Làm mới.",
            "'{expected_name}' has already exited and its PID now belongs to '{}'. Nothing was stopped. Click Refresh.",
            actual.name()
        ))
    }
}

/// Dừng đúng tiến trình đã xác nhận: so danh tính và dừng trên cùng một handle, nên giữa
/// hai bước Windows không thể cấp lại PID cho chương trình khác.
/// Nhờ các chương trình này tự đóng, giống bấm nút X; phần mềm vẫn hỏi lưu như thường. Không bao giờ
/// ép dừng. Trả `true` khi không còn chương trình nào chạy sau tối đa `wait`.
pub fn ask_to_close(exe_names: &[&str], wait: Duration) -> bool {
    let running = || -> Vec<u32> {
        let all = super::cpu::running_processes().unwrap_or_default();
        all.into_iter().filter(|(_, name)| exe_names.contains(&name.to_lowercase().as_str())).map(|(pid, _)| pid).collect()
    };
    unsafe extern "system" fn close_if_listed(window: HWND, pids: LPARAM) -> BOOL {
        let pids = &*(pids as *const Vec<u32>);
        let mut pid = 0;
        GetWindowThreadProcessId(window, &mut pid);
        if pids.contains(&pid) && IsWindowVisible(window) != 0 {
            PostMessageW(window, WM_CLOSE, 0, 0);
        }
        1
    }
    let pids = running();
    unsafe { EnumWindows(Some(close_if_listed), &pids as *const Vec<u32> as LPARAM) };
    let until = Instant::now() + wait;
    loop {
        if running().is_empty() {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

pub fn terminate_process(
    pid: u32,
    name: &str,
    expected: &ProcessIdentity,
) -> Result<String, String> {
    if pid == 0 || pid == 4 {
        return Err(tr!(
            "Từ chối kết thúc tiến trình lõi hệ điều hành (PID {pid})",
            "Core Windows processes cannot be stopped (PID {pid})"
        ));
    }
    if pid == std::process::id() || own_webview_pids().contains(&pid) {
        return Err(tr!("Không thể tự kết thúc SysSweep đang chạy", "SysSweep cannot stop itself"));
    }

    let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE;
    let handle = HandleGuard(unsafe { OpenProcess(access, 0, pid) });
    if handle.0.is_null() {
        return Err(match unsafe { GetLastError() } {
            ERROR_ACCESS_DENIED => needs_admin(tr!(
                "Windows không cho dừng '{name}'. Hãy mở lại SysSweep bằng quyền Admin.",
                "Windows did not allow stopping '{name}'. Reopen SysSweep as Admin."
            )),
            _ => tr!("Tiến trình '{name}' (PID {pid}) không còn chạy", "'{name}' (PID {pid}) is no longer running"),
        });
    }

    let actual = read_identity(handle.0)
        .ok_or_else(|| tr!(
            "Không kiểm được '{name}' là tiến trình nào nên chưa dừng",
            "'{name}' was not stopped because SysSweep could not check which process it is"
        ))?;
    check_same_process(name, expected, &actual)?;
    if classify_core_process(&actual.name(), &actual.path, &windows_dir()) == CoreProcess::Genuine {
        return Err(tr!(
            "Từ chối kết thúc tiến trình hệ thống được bảo vệ: {name} (PID {pid})",
            "Protected system process cannot be stopped: {name} (PID {pid})"
        ));
    }

    unsafe {
        let mut critical = 0;
        if IsProcessCritical(handle.0, &mut critical) == 0 || critical != 0 {
            return Err(tr!(
                "Windows đánh dấu '{name}' là tiến trình sống còn; dừng nó sẽ làm máy khởi động lại",
                "Windows marks '{name}' as a critical process. Stopping it would restart the PC"
            ));
        }
        if TerminateProcess(handle.0, 1) == 0 {
            return Err(tr!("Không dừng được '{name}' (mã lỗi {})", "Could not stop '{name}' (error code {})", GetLastError()));
        }
        if WaitForSingleObject(handle.0, 5_000) != WAIT_OBJECT_0 {
            return Err(tr!(
                "Đã gửi lệnh dừng nhưng '{name}' chưa thoát sau 5 giây",
                "The stop request was sent, but '{name}' had not exited after 5 seconds"
            ));
        }
    }
    Ok(tr!("Đã kết thúc tiến trình {name} (PID {pid})", "Stopped {name} (PID {pid})"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win() -> &'static Path {
        Path::new(r"C:\Windows")
    }

    fn identity(path: &str, started_at: &str) -> ProcessIdentity {
        ProcessIdentity {
            path: path.to_string(),
            started_at: started_at.to_string(),
        }
    }

    #[test]
    fn core_name_counts_only_in_its_real_folder() {
        use CoreProcess::*;
        let cases = [
            ("svchost.exe", r"C:\Windows\System32\svchost.exe", Genuine),
            ("svchost", r"c:\windows\syswow64\svchost.exe", Genuine),
            ("svchost", "", Genuine),
            ("svchost.exe", r"C:\Users\An\AppData\Roaming\svchost.exe", Impostor),
            ("svchost.exe", r"C:\Windows\Temp\svchost.exe", Impostor),
            ("svchost.exe", r"C:\Windows\System32\spool\drivers\color\svchost.exe", Impostor),
            ("svchost.exe", r"C:\WindowsX\System32\svchost.exe", Impostor),
            ("explorer.exe", r"C:\Windows\explorer.exe", Genuine),
            ("explorer.exe", r"C:\Windows\Temp\explorer.exe", Impostor),
            ("TrustedInstaller.exe", r"C:\Windows\servicing\TrustedInstaller.exe", Genuine),
            ("TiWorker.exe", r"C:\Windows\WinSxS\amd64_x\TiWorker.exe", Genuine),
            ("msiexec.exe", r"C:\Windows\System32\msiexec.exe", Genuine),
            (
                "MsMpEng.exe",
                r"C:\ProgramData\Microsoft\Windows Defender\Platform\4.18.1\MsMpEng.exe",
                Genuine,
            ),
            ("MsMpEng.exe", r"C:\ProgramData\Evil\MsMpEng.exe", Impostor),
            ("System", "", Genuine),
            ("Secure System", "", Genuine),
            ("System", r"C:\Users\An\System.exe", Impostor),
            ("chrome.exe", r"C:\Program Files\Google\Chrome\chrome.exe", No),
            ("node", "", No),
        ];
        for (name, path, want) in cases {
            assert_eq!(classify_core_process(name, path, win()), want, "{name} {path}");
        }
    }

    #[test]
    fn windows_subfolders_users_can_write_are_not_trusted() {
        assert!(is_windows_owned_path(r"C:\Windows\System32\notepad.exe", win()));
        assert!(is_windows_owned_path(r"C:\Windows\TemperedTool\a.exe", win()));
        assert!(!is_windows_owned_path(r"C:\Windows\Temp\a.exe", win()));
        assert!(!is_windows_owned_path(r"C:\WINDOWS\system32\Tasks\a.exe", win()));
        assert!(!is_windows_owned_path(r"C:\Windows2\a.exe", win()));
    }

    #[test]
    fn reused_pid_is_refused() {
        let seen = identity(r"C:\App\vlc.exe", "133");
        assert!(check_same_process("vlc", &seen, &identity(r"c:\app\VLC.exe", "133")).is_ok());
        for other in [
            identity(r"C:\App\vlc.exe", "134"),
            identity(r"C:\App\word.exe", "133"),
        ] {
            assert!(check_same_process("vlc", &seen, &other).is_err());
        }
        assert!(check_same_process("word", &seen, &seen).is_err());
    }

    #[test]
    #[ignore = "mở một cửa sổ thật trong chốc lát"]
    fn a_program_closes_itself_when_asked() {
        let dir = std::env::temp_dir().join(format!("SysSweepThu-dong-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("syssweepthu.exe");
        std::fs::copy(windows_dir().join(r"System32\charmap.exe"), &exe).unwrap();
        let mut child = std::process::Command::new(&exe).spawn().unwrap();
        std::thread::sleep(Duration::from_secs(2));
        let closed = ask_to_close(&["syssweepthu.exe"], Duration::from_secs(8));
        let _ = child.kill();
        let _ = child.wait();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(closed);
    }

    #[test]
    fn own_process_and_kernel_are_never_terminated() {
        let me = process_identity(std::process::id()).expect("đọc được chính mình");
        assert!(me.path.to_lowercase().ends_with(".exe"));
        assert!(terminate_process(std::process::id(), &me.name(), &me).is_err());
        assert!(terminate_process(0, "Idle", &me).is_err());
        assert!(terminate_process(4, "System", &me).is_err());
    }

    #[test]
    fn webview_children_of_syssweep_are_found_through_the_tree() {
        let node = |pid, parent, name: &str| ProcessNode {
            pid,
            parent,
            name: name.to_string(),
        };
        let nodes = [
            node(12, 11, "msedgewebview2.exe"),
            node(11, 10, "msedgewebview2.exe"),
            node(13, 10, "powershell.exe"),
            node(21, 20, "msedgewebview2.exe"),
        ];
        assert_eq!(webview_descendants(&nodes, 10), HashSet::from([11, 12]));
    }
}

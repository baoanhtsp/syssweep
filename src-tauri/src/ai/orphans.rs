//! Tiến trình do công cụ AI mở rồi bỏ lại khi phiên đã đóng.
//!
//! Mất cha chưa đủ để coi là bỏ quên: lệnh chạy nền của một phiên còn mở cũng mất cha. Chỉ cho dừng
//! khi có dấu hiệu do AI mở **và** loại trừ được mọi phiên AI đang chạy từ trước nó.

use super::{claude_dir, home, inside, norm};
use crate::optimizer::cpu::ram_by_pid;
use crate::optimizer::process::{
    process_identity, process_tree, terminate_process, HandleGuard, ProcessIdentity,
};
use crate::util::{from_wide_slice, system_time_to_iso};
use crate::{tr, trs};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::time::{Duration, SystemTime};
use windows_sys::Wdk::System::Threading::NtQueryInformationProcess;
use windows_sys::Win32::Foundation::UNICODE_STRING;
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_BASIC_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};

const MIN_AGE: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiOrphan {
    pub pid: u32,
    pub identity: ProcessIdentity,
    pub started: String,
    /// Tên chương trình kèm tên tệp lệnh, không có tham số vì tham số có thể chứa khóa.
    pub label: String,
    pub tool: Option<String>,
    pub folder: Option<String>,
    pub ports: Vec<u16>,
    pub ram_bytes: u64,
    pub children: Vec<String>,
    pub locked_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiOrphanReport {
    pub items: Vec<AiOrphan>,
    pub live_sessions: usize,
}

// ==================== Đọc tiến trình ====================

#[derive(Debug, Clone)]
struct Proc {
    pid: u32,
    parent: u32,
    name: String,
    identity: ProcessIdentity,
    started: u64,
    command: String,
    folder: Option<String>,
}

fn command_line(pid: u32) -> Option<String> {
    const COMMAND_LINE_INFORMATION: i32 = 60;
    let handle = HandleGuard(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) });
    if handle.0.is_null() {
        return None;
    }
    let mut buf = vec![0u64; 9_000];
    let mut len = 0u32;
    // SAFETY: Windows ghi một UNICODE_STRING trỏ vào chính bộ đệm này.
    unsafe {
        let status = NtQueryInformationProcess(
            handle.0,
            COMMAND_LINE_INFORMATION,
            buf.as_mut_ptr().cast(),
            std::mem::size_of_val(buf.as_slice()) as u32,
            &mut len,
        );
        if status < 0 {
            return None;
        }
        let text = &*buf.as_ptr().cast::<UNICODE_STRING>();
        if text.Buffer.is_null() {
            return None;
        }
        Some(String::from_utf16_lossy(std::slice::from_raw_parts(text.Buffer, usize::from(text.Length) / 2)))
    }
}

/// Thư mục đang làm việc. Chỉ đọc đúng trường này trong bộ nhớ tiến trình, không đọc biến môi trường.
fn working_folder(pid: u32) -> Option<String> {
    const PARAMETERS_IN_PEB: usize = 0x20;
    const FOLDER_IN_PARAMETERS: usize = 0x38;
    let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ;
    let handle = HandleGuard(unsafe { OpenProcess(access, 0, pid) });
    if handle.0.is_null() {
        return None;
    }
    // SAFETY: mỗi lần đọc đều có độ dài đúng bằng biến nhận; địa chỉ sai thì hàm trả lỗi.
    unsafe {
        let read = |from: usize, to: *mut c_void, len: usize| {
            let mut got = 0usize;
            ReadProcessMemory(handle.0, from as *const c_void, to, len, &mut got) != 0 && got == len
        };
        let mut info: PROCESS_BASIC_INFORMATION = std::mem::zeroed();
        let size = std::mem::size_of_val(&info) as u32;
        let mut len = 0u32;
        if NtQueryInformationProcess(handle.0, 0, (&raw mut info).cast(), size, &mut len) < 0 {
            return None;
        }
        let mut parameters = 0usize;
        if !read(info.PebBaseAddress as usize + PARAMETERS_IN_PEB, (&raw mut parameters).cast(), 8) {
            return None;
        }
        let mut text: UNICODE_STRING = std::mem::zeroed();
        let size = std::mem::size_of_val(&text);
        if !read(parameters + FOLDER_IN_PARAMETERS, (&raw mut text).cast(), size) {
            return None;
        }
        let mut wide = vec![0u16; usize::from(text.Length) / 2];
        let bytes = wide.len() * 2;
        (bytes > 0 && read(text.Buffer as usize, wide.as_mut_ptr().cast(), bytes))
            .then(|| from_wide_slice(&wide).trim_end_matches('\\').to_string())
    }
}

fn listening_ports() -> HashMap<u32, Vec<u16>> {
    fn rows<T: Copy>(family: u16) -> Vec<T> {
        let mut size = 0u32;
        let table = TCP_TABLE_OWNER_PID_LISTENER;
        unsafe {
            GetExtendedTcpTable(std::ptr::null_mut(), &mut size, 0, u32::from(family), table, 0);
            let mut buf = vec![0u32; size as usize / 4 + 1024];
            size = (buf.len() * 4) as u32;
            let status =
                GetExtendedTcpTable(buf.as_mut_ptr().cast(), &mut size, 0, u32::from(family), table, 0);
            if status != 0 {
                return Vec::new();
            }
            // SAFETY: bảng gồm số hàng (4 byte) rồi tới các hàng liền nhau, mọi trường đều là u32.
            std::slice::from_raw_parts(buf.as_ptr().add(1).cast::<T>(), buf[0] as usize).to_vec()
        }
    }
    let port = |raw: u32| u16::from_be(raw as u16);
    let v4 = rows::<MIB_TCPROW_OWNER_PID>(AF_INET).into_iter().map(|r| (r.dwOwningPid, port(r.dwLocalPort)));
    let v6 = rows::<MIB_TCP6ROW_OWNER_PID>(AF_INET6).into_iter().map(|r| (r.dwOwningPid, port(r.dwLocalPort)));
    let mut ports: HashMap<u32, Vec<u16>> = HashMap::new();
    for (pid, port) in v4.chain(v6) {
        let list = ports.entry(pid).or_default();
        if !list.contains(&port) {
            list.push(port);
        }
    }
    ports
}

fn snapshot() -> Vec<Proc> {
    process_tree()
        .into_iter()
        .filter_map(|n| {
            let identity = process_identity(n.pid)?;
            Some(Proc {
                pid: n.pid,
                parent: n.parent,
                name: n.name.to_lowercase().trim_end_matches(".exe").to_string(),
                started: identity.started_at.parse().ok()?,
                identity,
                command: String::new(),
                folder: None,
            })
        })
        .collect()
}

// ==================== Phiên AI đang mở ====================

#[derive(Debug, Clone, PartialEq, Eq)]
struct LiveSession {
    tool: &'static str,
    started: u64,
    /// `None`: không biết phiên làm ở đâu, nên coi như có thể là chủ của mọi thứ cùng công cụ.
    folder: Option<String>,
}

/// Chương trình chính của từng công cụ. Ứng dụng Claude trên máy tính không tự mở lệnh, chỉ Claude
/// Code bên trong nó mới mở.
fn tool_of_program(p: &Proc) -> Option<&'static str> {
    match p.name.as_str() {
        "claude" if norm(&p.identity.path).contains(r"\anthropicclaude\") => None,
        "claude" => Some("Claude"),
        "codex" => Some("Codex"),
        "cursor" => Some("Cursor"),
        "windsurf" => Some("Windsurf"),
        "gemini" => Some("Gemini"),
        n if n.starts_with("antigravity") || n.starts_with("language_server") => Some("Gemini"),
        _ => None,
    }
}

/// Claude Code ghi mỗi phiên đang mở vào `sessions\<pid>.json`.
fn claude_session_folders() -> HashMap<u32, String> {
    let Ok(dir) = claude_dir().map(|d| d.join("sessions")) else {
        return HashMap::new();
    };
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| {
            let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(e.path()).ok()?).ok()?;
            Some((u32::try_from(json.get("pid")?.as_u64()?).ok()?, json.get("cwd")?.as_str()?.to_string()))
        })
        .collect()
}

fn live_sessions(procs: &[Proc], folders: &HashMap<u32, String>) -> Vec<LiveSession> {
    procs
        .iter()
        .filter_map(|p| {
            let known = folders.get(&p.pid).filter(|_| matches!(p.name.as_str(), "claude" | "node" | "bun"));
            let tool = if known.is_some() { "Claude" } else { tool_of_program(p)? };
            Some(LiveSession { tool, started: p.started, folder: known.map(|f| norm(f)) })
        })
        .collect()
}

// ==================== Xét ====================

/// Công cụ AI đã mở lệnh này, theo dòng lệnh và thư mục làm việc.
fn opened_by(p: &Proc) -> Option<&'static str> {
    let text = format!("{}\n{}", norm(&p.command), p.folder.as_deref().map(norm).unwrap_or_default());
    [
        (r"\.claude\shell-snapshots\", "Claude"),
        (r"\temp\claude\", "Claude"),
        (r"\.codex\", "Codex"),
        (r"\.cursor\", "Cursor"),
        ("cursor-agent", "Cursor"),
        (r"\.gemini\", "Gemini"),
        ("antigravity", "Gemini"),
    ]
    .into_iter()
    .find(|(mark, _)| text.contains(mark))
    .map(|(_, tool)| tool)
}

const RUNTIMES: &[&str] = &[
    "bash", "sh", "cmd", "powershell", "pwsh", "node", "bun", "deno", "python", "pythonw", "php", "ruby",
    "java", "go", "cargo", "uv", "esbuild", "ffmpeg", "chrome-headless-shell", "chrome", "chromium", "tail",
    "sleep", "npm", "npx", "adb",
];

/// Dừng những thứ này là mất dữ liệu hay đứt kết nối của việc khác.
const SERVICES: &[&str] = &[
    "mysqld", "mariadbd", "postgres", "mongod", "redis-server", "docker", "com.docker.backend", "wsl",
    "wslhost", "cloudflared", "tailscale", "tailscaled", "ssh", "sshd", "ngrok", "rclone", "restic", "hub",
];

fn is_service(p: &Proc) -> bool {
    SERVICES.contains(&p.name.as_str()) || norm(&p.command).contains(r"\.hub\")
}

/// `bash dot2.sh`, `node server.js`; không có tham số nào khác.
fn label(p: &Proc) -> String {
    const SCRIPTS: &[&str] = &[".js", ".mjs", ".cjs", ".ts", ".tsx", ".py", ".sh", ".ps1", ".php", ".rb", ".jar", ".bat", ".cmd"];
    let script = p.command.split(['"', '\'', ' ', '\t']).skip(1).find_map(|word| {
        let file = word.rsplit(['/', '\\']).next()?;
        let stem = SCRIPTS.iter().find_map(|end| file.to_lowercase().ends_with(end).then(|| file.len() - end.len()))?;
        (stem > 0 && !file.contains('=')).then(|| file.to_string())
    });
    match script {
        Some(script) => format!("{} {script}", p.name),
        None => p.name.clone(),
    }
}

fn related(a: &str, b: &str) -> bool {
    inside(a, b) || inside(b, a)
}

/// Phiên đang mở nào có thể là chủ: cùng công cụ, mở trước, và không chắc là làm ở nơi khác.
fn possible_owner<'a>(root: &Proc, tool: &str, live: &'a [LiveSession]) -> Option<&'a LiveSession> {
    let folder = root.folder.as_deref().map(norm).filter(|f| !f.contains(r"\temp\"));
    live.iter().filter(|s| s.tool == tool && s.started <= root.started).find(|s| {
        match (&s.folder, &folder) {
            (Some(session), Some(folder)) => related(session, folder),
            _ => true,
        }
    })
}

fn children_of<'a>(root: &Proc, procs: &'a [Proc]) -> Vec<&'a Proc> {
    let mut found: Vec<&Proc> = Vec::new();
    let mut parents = vec![(root.pid, root.started)];
    let mut seen = HashSet::from([root.pid]);
    while let Some((pid, started)) = parents.pop() {
        for p in procs.iter().filter(|p| p.parent == pid && p.started >= started) {
            if seen.insert(p.pid) {
                parents.push((p.pid, p.started));
                found.push(p);
            }
        }
    }
    found
}

fn is_parentless(p: &Proc, by_pid: &HashMap<u32, &Proc>, unreadable: &HashSet<u32>) -> bool {
    // Cha không đọc được danh tính vẫn là đang sống
    !unreadable.contains(&p.parent) && by_pid.get(&p.parent).is_none_or(|parent| parent.started > p.started)
}

fn filetime_age(ticks: u64) -> Option<(SystemTime, Duration)> {
    const TO_UNIX: u64 = 116_444_736_000_000_000;
    let since = Duration::from_nanos(ticks.checked_sub(TO_UNIX)?.checked_mul(100)?);
    let at = SystemTime::UNIX_EPOCH + since;
    Some((at, at.elapsed().unwrap_or_default()))
}

fn lock_reason(
    root: &Proc,
    tree: &[&Proc],
    tool: Option<&str>,
    age: Duration,
    live: &[LiveSession],
) -> Option<String> {
    if let Some(service) = std::iter::once(&root).chain(tree).find(|p| is_service(p)) {
        return Some(tr!(
            "Có {} là dịch vụ hoặc kết nối đang dùng",
            "Includes {}, a service or connection in use",
            service.name
        ));
    }
    let Some(tool) = tool else {
        return Some(tr!("Không có dấu hiệu do công cụ AI mở", "No sign that an AI tool started it"));
    };
    if let Some(owner) = possible_owner(root, tool, live) {
        return Some(match &owner.folder {
            Some(folder) => tr!(
                "Phiên {tool} ở {folder} còn mở và có thể đang chờ nó",
                "The {tool} session in {folder} is still open and may be waiting for it"
            ),
            None => tr!("{tool} còn đang mở và có thể đang chờ nó", "{tool} is still open and may be waiting for it"),
        });
    }
    (age < MIN_AGE).then(|| trs!("Mới chạy chưa tới 1 giờ", "Started less than an hour ago").to_string())
}

fn find_orphans() -> (Vec<(AiOrphan, Vec<Proc>)>, usize) {
    let mut procs = snapshot();
    let known: HashSet<u32> = procs.iter().map(|p| p.pid).collect();
    let unreadable: HashSet<u32> =
        process_tree().iter().map(|n| n.pid).filter(|pid| *pid > 4 && !known.contains(pid)).collect();
    let live = live_sessions(&procs, &claude_session_folders());

    let roots: Vec<u32> = {
        let by_pid: HashMap<u32, &Proc> = procs.iter().map(|p| (p.pid, p)).collect();
        procs
            .iter()
            .filter(|p| RUNTIMES.contains(&p.name.as_str()) || SERVICES.contains(&p.name.as_str()))
            .filter(|p| is_parentless(p, &by_pid, &unreadable))
            .map(|p| p.pid)
            .collect()
    };
    let wanted: HashSet<u32> = procs
        .iter()
        .filter(|p| roots.contains(&p.pid))
        .flat_map(|r| children_of(r, &procs).into_iter().map(|c| c.pid).chain([r.pid]).collect::<Vec<_>>())
        .collect();
    for p in procs.iter_mut().filter(|p| wanted.contains(&p.pid)) {
        p.command = command_line(p.pid).unwrap_or_default();
        p.folder = working_folder(p.pid);
    }

    let ports = listening_ports();
    let ram = ram_by_pid();
    let home = home().map(|h| norm(&h.to_string_lossy())).unwrap_or_default();
    let found = roots
        .iter()
        .filter_map(|pid| {
            let root = procs.iter().find(|p| p.pid == *pid)?;
            let tree = children_of(root, &procs);
            let all = || std::iter::once(root).chain(tree.iter().copied());
            let tool = all().find_map(opened_by);
            let mut open: Vec<u16> = all().filter_map(|p| ports.get(&p.pid)).flatten().copied().collect();
            open.sort_unstable();
            open.dedup();
            // Không rõ ai mở thì chỉ đáng nói khi đang chiếm một cổng mạng
            if tool.is_none() && (open.is_empty() || SERVICES.contains(&root.name.as_str())) {
                return None;
            }
            let (started, age) = filetime_age(root.started)?;
            let item = AiOrphan {
                pid: root.pid,
                identity: root.identity.clone(),
                started: system_time_to_iso(started),
                label: label(root),
                tool: tool.map(str::to_string),
                folder: root.folder.clone().filter(|f| norm(f) != home),
                ports: open,
                ram_bytes: all().filter_map(|p| ram.get(&p.pid)).sum(),
                children: tree.iter().filter(|p| p.name != "conhost").map(|p| label(p)).collect(),
                locked_reason: lock_reason(root, &tree, tool, age, &live),
            };
            Some((item, tree.into_iter().cloned().collect()))
        })
        .collect();
    (found, live.len())
}

pub fn scan_ai_orphans() -> Result<AiOrphanReport, String> {
    let (found, live_sessions) = find_orphans();
    let mut items: Vec<AiOrphan> = found.into_iter().map(|(item, _)| item).collect();
    items.sort_by_key(|i| (i.locked_reason.is_some(), std::cmp::Reverse(i.ram_bytes)));
    Ok(AiOrphanReport { items, live_sessions })
}

pub fn stop_ai_orphan(pid: u32, expected: ProcessIdentity) -> Result<String, String> {
    let (found, _) = find_orphans();
    let (item, children) = found
        .into_iter()
        .find(|(i, _)| i.pid == pid && i.identity == expected)
        .ok_or_else(|| tr!("Tiến trình này đã thoát hoặc đã đổi, hãy quét lại", "This process has exited or changed; scan again"))?;
    if let Some(reason) = item.locked_reason {
        return Err(reason);
    }
    // Dừng gốc trước, vì vòng lặp ở gốc có thể mở lại con vừa dừng
    terminate_process(pid, &item.identity.name(), &item.identity)?;
    let left: Vec<String> = children
        .iter()
        .filter(|c| process_identity(c.pid).is_some_and(|now| now == c.identity))
        .filter_map(|c| terminate_process(c.pid, &c.identity.name(), &c.identity).err())
        .collect();
    let name = item.label;
    if left.is_empty() {
        Ok(tr!("Đã dừng {name} và {} tiến trình con", "Stopped {name} and {} child processes", children.len()))
    } else {
        Err(tr!("Đã dừng {name} nhưng còn tiến trình con: {}", "Stopped {name}, but some child processes remain: {}", left.join("; ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(pid: u32, parent: u32, name: &str, started: u64, command: &str, folder: Option<&str>) -> Proc {
        Proc {
            pid,
            parent,
            name: name.to_string(),
            identity: ProcessIdentity { path: format!(r"C:\bin\{name}.exe"), started_at: started.to_string() },
            started,
            command: command.to_string(),
            folder: folder.map(str::to_string),
        }
    }

    fn session(started: u64, folder: Option<&str>) -> LiveSession {
        LiveSession { tool: "Claude", started, folder: folder.map(norm) }
    }

    const SCRIPT: &str = "bash C:/Users/An/AppData/Local/Temp/claude/s/1/scratchpad/chay.sh";
    const OLD: Duration = Duration::from_secs(9 * 3600);

    #[test]
    fn orphan_is_free_only_when_no_open_session_can_own_it() {
        let p = proc(9, 1, "bash", 50, SCRIPT, Some(r"D:\du-an\web"));
        let reason = |live: &[LiveSession]| lock_reason(&p, &[], opened_by(&p), OLD, live);
        assert_eq!(reason(&[]), None);
        assert_eq!(reason(&[session(60, Some(r"D:\du-an\web"))]), None, "phiên mở sau không phải chủ");
        assert_eq!(reason(&[session(10, Some(r"D:\du-an\khac"))]), None, "phiên ở dự án khác");
        assert!(reason(&[session(10, Some(r"D:\du-an"))]).is_some(), "phiên ở thư mục cha");
        assert!(reason(&[session(10, None)]).is_some(), "không biết phiên ở đâu");
        // Lệnh đứng trong thư mục tạm thì không biết của dự án nào
        let temp = proc(9, 1, "bash", 50, SCRIPT, Some(r"C:\Users\An\AppData\Local\Temp\claude\s\1"));
        assert!(lock_reason(&temp, &[], opened_by(&temp), OLD, &[session(10, Some(r"D:\x"))]).is_some());
    }

    #[test]
    fn services_young_and_unknown_processes_are_locked() {
        let p = proc(9, 1, "bash", 50, SCRIPT, None);
        let db = proc(10, 9, "mysqld", 51, "", None);
        let hub = proc(11, 1, "node", 50, r#""node.exe" "D:\x\.hub\tram\cli.ts" node"#, None);
        assert!(lock_reason(&p, &[&db], Some("Claude"), OLD, &[]).unwrap().contains("mysqld"));
        assert!(lock_reason(&hub, &[], Some("Claude"), OLD, &[]).is_some());
        assert!(lock_reason(&p, &[], Some("Claude"), Duration::from_secs(60), &[]).is_some());
        let other = proc(12, 1, "node", 50, "node server.js", Some(r"D:\web"));
        assert_eq!(opened_by(&other), None);
        assert!(lock_reason(&other, &[], None, OLD, &[]).is_some());
    }

    #[test]
    fn label_never_shows_arguments() {
        let p = proc(1, 0, "node", 1, r#""C:\Program Files\nodejs\node.exe" D:/web/server.js --token=abc.js SECRET"#, None);
        assert_eq!(label(&p), "node server.js");
        assert_eq!(label(&proc(1, 0, "curl", 1, "curl -H Authorization:abc", None)), "curl");
    }

    #[test]
    fn a_reused_parent_pid_is_not_a_parent() {
        let (young, old) = (proc(5, 1, "explorer", 90, "", None), proc(9, 5, "bash", 50, SCRIPT, None));
        let by_pid = HashMap::from([(5, &young), (9, &old)]);
        assert!(is_parentless(&old, &by_pid, &HashSet::new()));
        assert!(!is_parentless(&proc(8, 7, "bash", 1, "", None), &by_pid, &HashSet::from([7])));
        let list = [young.clone(), old.clone()];
        assert!(children_of(&young, &list).is_empty());
    }

    #[test]
    fn reads_command_line_and_folder_of_a_real_process() {
        let me = std::process::id();
        assert!(command_line(me).unwrap().to_lowercase().contains("syssweep"));
        let here = std::env::current_dir().unwrap();
        assert_eq!(norm(&working_folder(me).unwrap()), norm(&here.to_string_lossy()));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(listening_ports()[&me].contains(&port));
    }

    #[test]
    #[ignore = "chỉ đọc, xem thử trên máy thật"]
    fn show_real_orphans() {
        let r = scan_ai_orphans().unwrap();
        println!("{} phiên AI đang mở", r.live_sessions);
        for i in &r.items {
            println!("{} {} {:?} cổng {:?} con {:?} — {}", i.pid, i.label, i.tool, i.ports, i.children,
                i.locked_reason.as_deref().unwrap_or("dừng được"));
        }
    }
}

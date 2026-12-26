//! Chạy PowerShell và lệnh hệ thống: đường dẫn đầy đủ, có thời hạn, lỗi đọc được.

use super::{encode_utf16le_base64, from_wide_slice, needs_admin, CREATE_NO_WINDOW};
use crate::tr;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use windows_sys::Win32::System::SystemInformation::{GetSystemDirectoryW, GetSystemWindowsDirectoryW};

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);

fn known_dir(read: unsafe extern "system" fn(*mut u16, u32) -> u32, fallback: &str) -> PathBuf {
    let mut buf = [0u16; 512];
    let len = unsafe { read(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        PathBuf::from(fallback)
    } else {
        PathBuf::from(from_wide_slice(&buf))
    }
}

/// Thư mục System32 hỏi thẳng Windows, không qua PATH hay biến môi trường
/// (cả hai đều do người dùng thường sửa được).
pub fn system_dir() -> PathBuf {
    known_dir(GetSystemDirectoryW, r"C:\Windows\System32")
}

pub fn windows_dir() -> PathBuf {
    known_dir(GetSystemWindowsDirectoryW, r"C:\Windows")
}

struct Finished {
    status: ExitStatus,
    stdout: String,
    stderr: String,
}

fn read_in_background(mut pipe: impl Read + Send + 'static) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = pipe.read_to_end(&mut buf);
        let _ = tx.send(buf);
    });
    rx
}

/// Chữ công cụ in ra. `sfc.exe` in UTF-16 khi đầu ra không phải cửa sổ dòng lệnh.
fn decode_output(raw: &[u8]) -> String {
    let zeros = raw.iter().skip(1).step_by(2).filter(|b| **b == 0).count();
    if zeros * 4 > raw.len() / 2 {
        let units: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&units).trim_start_matches('\u{feff}').to_string();
    }
    String::from_utf8_lossy(raw).into_owned()
}

fn run_with_timeout(mut cmd: Command, label: &str, timeout: Duration) -> Result<Finished, String> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| tr!("Không chạy được {label}: {e}", "Could not run {label}: {e}"))?;
    let stdout = child.stdout.take().map(read_in_background);
    let stderr = child.stderr.take().map(read_in_background);

    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() >= timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(tr!(
                    "{label} không trả lời sau {} giây nên đã bị dừng. Hãy thử lại; nếu vẫn vậy, khởi động lại máy.",
                    "{label} did not respond within {} seconds, so it was stopped. Try again; if it still fails, restart the PC.",
                    timeout.as_secs()
                ));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(15)),
            Err(e) => return Err(tr!("Không theo dõi được {label}: {e}", "Could not monitor {label}: {e}")),
        }
    };

    // Tiến trình cháu có thể còn giữ ống ra, nên không chờ vô hạn.
    let collect = |rx: Option<mpsc::Receiver<Vec<u8>>>| {
        rx.and_then(|rx| rx.recv_timeout(Duration::from_secs(5)).ok())
            .map(|b| decode_output(&b).trim().to_string())
            .unwrap_or_default()
    };
    Ok(Finished {
        status,
        stdout: collect(stdout),
        stderr: collect(stderr),
    })
}

/// Tệp chạy (chữ thường, đường dẫn đầy đủ) trong dòng lệnh của dịch vụ, mục khởi động, lịch chạy hay lối tắt.
pub fn command_exe(line: &str) -> Option<String> {
    let line = super::icons::expand(line.trim()).trim_start_matches('"').to_lowercase();
    let end = line.find(".exe")? + 4;
    let exe = &line[..end];
    (exe.as_bytes().get(1..3) == Some(b":\\") && !exe.contains('"')).then(|| exe.to_string())
}

/// Dòng lệnh trỏ tới tệp chạy đã mất, thường là phần mềm gỡ rồi mà còn sót mục khởi động hay lịch chạy.
/// Ổ đang không cắm, hoặc tệp nằm trong thư mục Windows (có thể bị chuyển hướng 32 bit) thì không kết luận.
pub fn command_target_missing(line: &str) -> bool {
    command_exe(line).is_some_and(|exe| {
        let windows = super::windows_dir().to_string_lossy().to_lowercase();
        !exe.starts_with(&windows)
            && std::path::Path::new(&exe[..3]).exists()
            && std::fs::metadata(&exe).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    })
}

pub fn run_powershell(script: &str) -> Result<String, String> {
    run_powershell_timeout(script, DEFAULT_TIMEOUT)
}

/// Dùng cho việc vốn lâu (gỡ ứng dụng Store, quét ACL...), cần thời hạn dài hơn mặc định.
pub fn run_powershell_timeout(script: &str, timeout: Duration) -> Result<String, String> {
    // Chỉ nạp mô-đun của Windows: thư mục mô-đun trong Documents do người dùng thường ghi được,
    // mô-đun giả đặt ở đó sẽ chạy bằng quyền quản trị của SysSweep.
    let wrapped = format!(
        "$env:PSModulePath = \"$PSHOME\\Modules\"\n\
         $ProgressPreference = 'SilentlyContinue'\n\
         [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)\n\
         $OutputEncoding = [System.Text.UTF8Encoding]::new($false)\n\
         {script}"
    );
    let home = system_dir().join(r"WindowsPowerShell\v1.0");
    let mut cmd = Command::new(home.join("powershell.exe"));
    cmd.env("PSModulePath", home.join("Modules")).args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-EncodedCommand",
        &encode_utf16le_base64(&wrapped),
    ]);

    let done = run_with_timeout(cmd, "PowerShell", timeout)?;
    if done.status.success() {
        return Ok(done.stdout);
    }
    let detail = if done.stderr.is_empty() {
        done.stdout
    } else {
        done.stderr
    };
    Err(readable_ps_error(&detail, done.status.code()))
}

/// Chạy một công cụ của Windows trong System32 (powercfg.exe, DISM.exe...).
pub fn run_command_hidden(program: &str, args: &[&str]) -> Result<String, String> {
    run_command_hidden_timeout(program, args, DEFAULT_TIMEOUT)
}

pub fn run_command_hidden_timeout(
    program: &str,
    args: &[&str],
    timeout: Duration,
) -> Result<String, String> {
    let mut cmd = Command::new(system_dir().join(program));
    cmd.args(args);
    let done = run_with_timeout(cmd, program, timeout)?;
    if done.status.success() {
        return Ok(done.stdout);
    }
    let detail = if done.stderr.is_empty() {
        done.stdout
    } else {
        done.stderr
    };
    Err(tr!("Lệnh {program} thất bại: {detail}", "{program} failed: {detail}"))
}

/// Chạy một chương trình của người dùng theo đường dẫn đầy đủ. Không dùng khi đang có quyền Admin.
pub fn run_program(exe: &Path, args: &[&str], timeout: Duration) -> Result<String, String> {
    let mut cmd = Command::new(exe);
    cmd.args(args);
    let name = exe.file_name().unwrap_or_default().to_string_lossy().to_string();
    let done = run_with_timeout(cmd, &name, timeout)?;
    if done.status.success() {
        Ok(done.stdout)
    } else {
        Err(done.stderr.lines().last().unwrap_or_default().to_string())
    }
}

pub struct ToolOutput {
    pub code: i32,
    pub text: String,
}

/// Như trên nhưng trả cả mã thoát, cho công cụ mà mã khác 0 vẫn là câu trả lời.
/// `program` là đường dẫn đầy đủ, hoặc tên trong System32.
pub fn run_tool(program: &Path, args: &[&str], timeout: Duration) -> Result<ToolOutput, String> {
    let mut cmd = Command::new(system_dir().join(program));
    cmd.args(args);
    let name = program.file_name().unwrap_or_default().to_string_lossy().to_string();
    let done = run_with_timeout(cmd, &name, timeout)?;
    Ok(ToolOutput {
        code: done.status.code().unwrap_or(-1),
        text: if done.stdout.is_empty() { done.stderr } else { done.stdout },
    })
}

/// PowerShell chạy bằng `-EncodedCommand` in lỗi thành XML; lấy lại phần chữ.
fn clixml_error_text(raw: &str) -> String {
    let Some(xml) = raw.strip_prefix("#< CLIXML") else {
        return raw.to_string();
    };
    xml.split("<S S=\"Error\">")
        .skip(1)
        .filter_map(|part| part.split("</S>").next())
        .collect::<String>()
        .replace("_x000D_", "")
        .replace("_x000A_", "\n")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn readable_ps_error(raw: &str, code: Option<i32>) -> String {
    let text = clixml_error_text(raw.trim());
    let lower = text.to_lowercase();
    if [
        "access is denied",
        "access denied",
        "permissiondenied",
        "unauthorizedaccess",
        "0x80070005",
        "requires elevation",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        return needs_admin(tr!(
            "Thiếu quyền để làm việc này. Hãy mở lại SysSweep bằng quyền quản trị rồi thử lại.",
            "This needs Administrator rights. Reopen SysSweep as Admin and try again."
        ));
    }

    // Phần sau dòng "At line:…" / "+ …" là vị trí trong mã, người dùng không cần.
    let message = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take_while(|l| !l.starts_with('+') && !l.starts_with("At line:"))
        .collect::<Vec<_>>()
        .join(" ");
    if message.is_empty() {
        match code {
            Some(c) => tr!("PowerShell dừng với mã lỗi {c}", "PowerShell stopped with error code {c}"),
            None => tr!("PowerShell dừng đột ngột", "PowerShell stopped unexpectedly"),
        }
    } else {
        tr!("Windows báo lỗi: {message}", "Windows reported an error: {message}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_lines_point_to_their_program() {
        assert_eq!(
            command_exe(r#""C:\Users\A\AppData\Local\VortxEngine\Launcher.exe" --silent"#).as_deref(),
            Some(r"c:\users\a\appdata\local\vortxengine\launcher.exe")
        );
        assert_eq!(command_exe(r"C:\ProgramData\My App\svc.exe -k run").as_deref(), Some(r"c:\programdata\my app\svc.exe"));
        assert_eq!(command_exe("sc.exe start wuauserv"), None);
        assert_eq!(command_exe(r"C:\tools\notes.txt"), None);

        let here = std::env::current_exe().unwrap().to_string_lossy().to_string();
        assert!(!command_target_missing(&format!("\"{here}\" -x")));
        assert!(command_target_missing(&format!("\"{}\" -x", here.replace(".exe", "-da-go.exe"))));
        assert!(!command_target_missing(r"%windir%\system32\khong-co.exe"));
        assert!(!command_target_missing(r"AppleInc.AppleDevices_nzyj5cx40ttqa\Launcher"));
    }

    #[test]
    fn output_is_read_in_either_encoding() {
        let wide: Vec<u8> = "\u{feff}Đã xong 100%".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(decode_output(&wide), "Đã xong 100%");
        assert_eq!(decode_output("Đã xong 100%".as_bytes()), "Đã xong 100%");
        assert_eq!(decode_output(b""), "");
    }

    #[test]
    fn exit_code_of_a_tool_is_kept() {
        let done = run_tool(Path::new("cmd.exe"), &["/c", "echo xin chao& exit 7"], Duration::from_secs(20)).unwrap();
        assert_eq!((done.code, done.text.as_str()), (7, "xin chao"));
    }

    #[test]
    fn test_powershell_error_is_plain_text() {
        let err = run_powershell("throw 'Lỗi có <dấu> & ngoặc'").unwrap_err();
        assert_eq!(err, "Windows báo lỗi: Lỗi có <dấu> & ngoặc");
        let err = run_powershell("throw 'Access is denied.'").unwrap_err();
        assert!(err.starts_with("Thiếu quyền"), "{err}");
    }

    #[test]
    fn test_powershell_only_loads_system_modules() {
        let out = run_powershell("$env:PSModulePath; (Get-Command Get-ScheduledTask).Module.Path").unwrap();
        let system = system_dir().to_string_lossy().to_lowercase();
        for line in out.lines() {
            assert!(line.to_lowercase().starts_with(&system), "{line}");
        }
    }

    #[test]
    fn test_hung_command_is_stopped() {
        let started = Instant::now();
        let err = run_powershell_timeout("Start-Sleep 30", Duration::from_secs(2)).unwrap_err();
        assert!(err.contains("không trả lời sau 2 giây"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}

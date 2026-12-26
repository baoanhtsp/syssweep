//! Chạy trình gỡ cài đặt. Lệnh luôn đọc lại từ registry theo mã mục, không nhận từ giao diện.

use super::{read_uninstall_string, split_uninstall_cmd, UNINSTALL_HIVES};
use crate::optimizer::process::HandleGuard;
use crate::{tr, trs};
use crate::util::{
    ensure_same_account, is_admin, reg_open_key, system_dir, to_wide_null,
};
use std::path::Path;

use windows_sys::Win32::Foundation::{GetLastError, ERROR_ELEVATION_REQUIRED, HANDLE};
use windows_sys::Win32::Security::{
    DuplicateTokenEx, GetTokenInformation, SecurityImpersonation, TokenElevation, TokenPrimary,
    TOKEN_ADJUST_DEFAULT, TOKEN_ADJUST_SESSIONID, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE,
    TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows_sys::Win32::System::Threading::{
    CreateProcessWithTokenW, OpenProcess, OpenProcessToken, PROCESS_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, STARTUPINFOW,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetShellWindow, GetWindowThreadProcessId, SW_SHOWNORMAL,
};

fn read_uninstall_command(id: &str) -> Result<String, String> {
    let missing = || tr!(
        "Không còn thấy ứng dụng này trong registry: {id}. Hãy bấm Làm mới.",
        "This app is no longer in the registry: {id}. Click Refresh."
    );
    let (scope, key_name) = id.split_once("::").ok_or_else(missing)?;
    let (_, root, subkey, access) = UNINSTALL_HIVES
        .iter()
        .find(|(label, ..)| *label == scope)
        .ok_or_else(missing)?;
    if key_name.is_empty() || key_name.contains('\\') {
        return Err(missing());
    }
    reg_open_key(*root, &format!("{subkey}\\{key_name}"), *access)
        .and_then(|key| read_uninstall_string(key.0))
        .ok_or_else(missing)
}

/// Tên trơn như `MsiExec.exe` thì trỏ thẳng vào System32: để Windows tự tìm thì khóa App Paths
/// của người dùng thường có thể đổi nó sang tệp khác.
fn resolve_system_tool(exe: String, system32: &Path) -> String {
    if exe.contains(['\\', '/', ':']) {
        return exe;
    }
    let mut file = system32.join(&exe);
    if file.extension().is_none() {
        file.set_extension("exe");
    }
    if file.is_file() {
        file.to_string_lossy().to_string()
    } else {
        exe
    }
}

fn shell_open(exe: &str, args: &str) -> Result<(), String> {
    let (verb, file, params) = (to_wide_null("open"), to_wide_null(exe), to_wide_null(args));
    let code = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            if args.is_empty() { std::ptr::null() } else { params.as_ptr() },
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    if code > 32 {
        Ok(())
    } else {
        Err(tr!(
            "Không khởi chạy được trình gỡ cài đặt '{exe}' (mã lỗi {code})",
            "Could not start the uninstaller '{exe}' (error code {code})"
        ))
    }
}

/// Mã quyền của Explorer, tức quyền thường của người đang ngồi máy.
fn shell_user_token() -> Option<HandleGuard> {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(GetShellWindow(), &mut pid);
        if pid == 0 {
            return None;
        }
        let process = HandleGuard(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid));
        let mut raw: HANDLE = std::ptr::null_mut();
        if process.0.is_null()
            || OpenProcessToken(process.0, TOKEN_DUPLICATE | TOKEN_QUERY, &mut raw) == 0
        {
            return None;
        }
        let token = HandleGuard(raw);

        // Máy tắt UAC thì Explorer cũng có quyền cao; lúc đó không có "quyền thường" để mượn.
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 1 };
        let mut len = 0;
        let read = GetTokenInformation(
            token.0,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        );
        if read == 0 || elevation.TokenIsElevated != 0 {
            return None;
        }

        let access = TOKEN_QUERY
            | TOKEN_DUPLICATE
            | TOKEN_ASSIGN_PRIMARY
            | TOKEN_ADJUST_DEFAULT
            | TOKEN_ADJUST_SESSIONID;
        let mut primary: HANDLE = std::ptr::null_mut();
        let copied = DuplicateTokenEx(
            token.0,
            access,
            std::ptr::null(),
            SecurityImpersonation,
            TokenPrimary,
            &mut primary,
        );
        (copied != 0).then_some(HandleGuard(primary))
    }
}

fn run_as_shell_user(exe: &str, args: &str) -> Result<(), String> {
    let open_normally = trs!(
        "Hãy đóng SysSweep, mở lại bằng cách bấm đúp như thường (không dùng quyền Admin) rồi gỡ lại.",
        "Close SysSweep, open it normally by double-clicking (not as Admin), then uninstall again."
    );
    let refuse = |why: &str| Err(format!("{why} {open_normally}"));
    let is_exe = Path::new(exe)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    if !is_exe || !Path::new(exe).is_absolute() {
        return refuse(trs!(
            "Trình gỡ này không chạy được bằng quyền thường từ cửa sổ Admin.",
            "This uninstaller cannot be run with standard rights from an Admin window."
        ));
    }
    let Some(token) = shell_user_token() else {
        return refuse(trs!(
            "Không lấy được quyền thường để chạy trình gỡ này.",
            "Could not get standard rights to run this uninstaller."
        ));
    };

    let file = to_wide_null(exe);
    let mut command = to_wide_null(format!("\"{exe}\" {args}").trim_end());
    unsafe {
        let mut startup: STARTUPINFOW = std::mem::zeroed();
        startup.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        let mut info: PROCESS_INFORMATION = std::mem::zeroed();
        let started = CreateProcessWithTokenW(
            token.0,
            0,
            file.as_ptr(),
            command.as_mut_ptr(),
            0,
            std::ptr::null(),
            std::ptr::null(),
            &startup,
            &mut info,
        );
        if started == 0 {
            return match GetLastError() {
                ERROR_ELEVATION_REQUIRED => refuse(trs!(
                    "Trình gỡ này tự xin quyền Admin.",
                    "This uninstaller asks for Admin rights itself."
                )),
                code => refuse(&tr!(
                    "Không chạy được trình gỡ (mã lỗi {code}).",
                    "Could not run the uninstaller (error code {code})."
                )),
            };
        }
        drop(HandleGuard(info.hProcess));
        drop(HandleGuard(info.hThread));
    }
    Ok(())
}

/// `confirmed_command` là lệnh người dùng đã thấy trong hộp xác nhận; chỉ dùng để so, không chạy.
pub fn uninstall_win32_app(id: String, confirmed_command: String) -> Result<String, String> {
    let per_user = id.starts_with("HKCU::");
    if per_user {
        ensure_same_account()?;
    }
    let command = read_uninstall_command(&id)?;
    if command != confirmed_command.trim() {
        return Err(
            tr!(
                "Lệnh gỡ của ứng dụng này vừa thay đổi so với lúc bạn xác nhận nên chưa chạy. Hãy bấm Làm mới rồi xem lại lệnh.",
                "This app's uninstall command changed after you confirmed it, so it was not run. Click Refresh and check the command again."
            ),
        );
    }
    let (exe, args) = split_uninstall_cmd(&command)
        .ok_or_else(|| tr!("Lệnh gỡ cài đặt trong registry không hợp lệ", "The uninstall command in the registry is not valid"))?;
    let exe = resolve_system_tool(exe, &system_dir());

    // Mục trong HKCU do phần mềm quyền thường ghi được: chạy bằng quyền Admin là trao luôn
    // quyền Admin cho bất cứ lệnh nào nằm ở đó.
    if per_user && is_admin() {
        run_as_shell_user(&exe, &args)?;
    } else {
        shell_open(&exe, &args)?;
    }
    Ok(tr!("Đã mở trình gỡ cài đặt: {exe}", "Opened the uninstaller: {exe}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ids_from_the_list_are_accepted() {
        for id in [
            "",
            "HKCU",
            "HKCU::",
            "HKXX::App",
            r"HKCU::..\Run",
            "HKLM64::SysSweep-khong-ton-tai-0000",
            r#""C:\Windows\System32\cmd.exe" /c calc"#,
        ] {
            assert!(read_uninstall_command(id).is_err(), "{id}");
        }
    }

    #[test]
    fn bare_tool_names_point_into_system32() {
        let system32 = system_dir();
        let msi = system32.join("MsiExec.exe").to_string_lossy().to_string();
        assert_eq!(resolve_system_tool("MsiExec.exe".into(), &system32), msi);
        assert_eq!(resolve_system_tool("MsiExec".into(), &system32), msi);
        for kept in [r"C:\App\unins000.exe", "khong-co-trong-system32.exe"] {
            assert_eq!(resolve_system_tool(kept.into(), &system32), kept);
        }
    }

    #[test]
    fn unsupported_commands_are_refused_with_guidance_when_dropping_rights() {
        for exe in [r"C:\App\go.bat", r"C:\App\go.msi", "unins000.exe"] {
            let err = run_as_shell_user(exe, "").unwrap_err();
            assert!(err.contains("đóng SysSweep"), "{err}");
        }
    }
}

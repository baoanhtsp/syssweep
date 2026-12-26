#![windows_subsystem = "windows"]

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs, io, ptr};

const VERSION: &str = env!("SYSSWEEP_VERSION");
const APP_EXE: &[u8] = include_bytes!(concat!(env!("SYSSWEEP_RELEASE_DIR"), "\\syssweep.exe"));
const WV2_DLL: &[u8] = include_bytes!(concat!(env!("SYSSWEEP_RELEASE_DIR"), "\\WebView2Loader.dll"));

const WEBVIEW2_PAGE: &str = "https://developer.microsoft.com/microsoft-edge/webview2/";
const WEBVIEW2_CLIENT: &str = r"Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";

// Chỉ dùng std: tệp này được biên dịch thẳng bằng rustc, không qua Cargo.
mod win {
    use super::c_void;

    #[repr(C)]
    pub struct Guid(pub u32, pub u16, pub u16, pub [u8; 8]);

    pub const PROGRAM_FILES: Guid =
        Guid(0x905e63b6, 0xc1bf, 0x494e, [0xb2, 0x9c, 0x65, 0xb7, 0x32, 0xd3, 0xd2, 0x1a]);
    pub const LOCAL_APP_DATA: Guid =
        Guid(0xf1b32785, 0x6fba, 0x4fcf, [0x9d, 0x55, 0x7b, 0x8e, 0x7f, 0x15, 0x70, 0x91]);

    pub const TOKEN_QUERY: u32 = 0x0008;
    pub const TOKEN_ELEVATION: i32 = 20;
    pub const HKEY_CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
    pub const HKEY_LOCAL_MACHINE: isize = 0x8000_0002_u32 as i32 as isize;
    pub const RRF_RT_REG_SZ: u32 = 0x0002;
    pub const MB_YESNO: u32 = 0x04;
    pub const MB_ICONERROR: u32 = 0x10;
    pub const MB_ICONWARNING: u32 = 0x30;
    pub const IDYES: i32 = 6;
    pub const SW_SHOWNORMAL: i32 = 1;

    #[link(name = "kernel32")]
    extern "system" {
        pub fn GetCurrentProcess() -> *mut c_void;
        pub fn CloseHandle(handle: *mut c_void) -> i32;
    }
    #[link(name = "advapi32")]
    extern "system" {
        pub fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
        pub fn GetTokenInformation(
            token: *mut c_void,
            class: i32,
            info: *mut c_void,
            len: u32,
            needed: *mut u32,
        ) -> i32;
        pub fn RegGetValueW(
            key: isize,
            subkey: *const u16,
            value: *const u16,
            flags: u32,
            kind: *mut u32,
            data: *mut c_void,
            len: *mut u32,
        ) -> i32;
    }
    #[link(name = "user32")]
    extern "system" {
        pub fn MessageBoxW(window: *mut c_void, text: *const u16, title: *const u16, kind: u32) -> i32;
    }
    #[link(name = "shell32")]
    extern "system" {
        pub fn SHGetKnownFolderPath(
            id: *const Guid,
            flags: u32,
            token: *mut c_void,
            path: *mut *mut u16,
        ) -> i32;
        pub fn ShellExecuteW(
            window: *mut c_void,
            verb: *const u16,
            file: *const u16,
            args: *const u16,
            dir: *const u16,
            show: i32,
        ) -> isize;
    }
    #[link(name = "ole32")]
    extern "system" {
        pub fn CoTaskMemFree(memory: *mut c_void);
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn message(text: &str, kind: u32) -> i32 {
    let title = wide(&format!("SysSweep {VERSION} Portable"));
    unsafe { win::MessageBoxW(ptr::null_mut(), wide(text).as_ptr(), title.as_ptr(), kind) }
}

fn is_elevated() -> bool {
    unsafe {
        let mut token = ptr::null_mut();
        if win::OpenProcessToken(win::GetCurrentProcess(), win::TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let (mut elevated, mut needed) = (0u32, 0u32);
        let ok = win::GetTokenInformation(
            token,
            win::TOKEN_ELEVATION,
            (&mut elevated as *mut u32).cast(),
            4,
            &mut needed,
        );
        win::CloseHandle(token);
        ok != 0 && elevated != 0
    }
}

/// Hỏi thẳng Windows thay vì đọc biến môi trường, vì biến môi trường ai cũng đặt lại được.
fn known_folder(id: &win::Guid) -> Option<PathBuf> {
    unsafe {
        let mut raw: *mut u16 = ptr::null_mut();
        let status = win::SHGetKnownFolderPath(id, 0, ptr::null_mut(), &mut raw);
        let path = (status == 0 && !raw.is_null()).then(|| {
            let len = (0..).take_while(|&i| *raw.add(i) != 0).count();
            PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(raw, len)))
        });
        win::CoTaskMemFree(raw.cast());
        path
    }
}

/// Có quyền quản trị thì giải nén vào Program Files: chỗ người dùng thường ghi được là chỗ
/// phần mềm khác thay được tệp rồi chờ chạy bằng quyền cao.
fn unpack_dir() -> Option<PathBuf> {
    if is_elevated() {
        Some(known_folder(&win::PROGRAM_FILES)?.join("SysSweep Portable").join(VERSION))
    } else {
        Some(known_folder(&win::LOCAL_APP_DATA)?.join("SysSweep").join(format!("portable-{VERSION}")))
    }
}

/// Để nguyên khi nội dung đã đúng từng byte; khác thì ghi tệp tạm rồi đổi tên, nên không bao
/// giờ có tệp ghi dở dưới tên thật.
fn place_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if fs::read(path).is_ok_and(|current| current == bytes) {
        return Ok(());
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&tmp, bytes)
        .and_then(|_| fs::rename(&tmp, path))
        .inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })
}

/// Bỏ các bản đã giải nén trước đây nằm cạnh `current`. Chỉ xóa đúng hai tệp do chương trình này ghi ra rồi gỡ thư mục
/// rỗng, nên thư mục có thêm thứ khác vẫn còn. Bản đang mở thì Windows không cho xóa, để lần sau.
fn remove_old_versions(current: &Path) {
    let version_of = |name: &str| {
        let version = name.strip_prefix("portable-").unwrap_or(name).to_string();
        (version.contains('.') && version.chars().all(|c| c.is_ascii_digit() || c == '.')).then_some(version)
    };
    let Some(entries) = current.parent().and_then(|dir| fs::read_dir(dir).ok()) else {
        return;
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        let is_plain_dir = entry.file_type().is_ok_and(|t| t.is_dir());
        if dir == current || !is_plain_dir || version_of(&entry.file_name().to_string_lossy()).is_none() {
            continue;
        }
        if fs::remove_file(dir.join("syssweep.exe")).is_ok() {
            let _ = fs::remove_file(dir.join("WebView2Loader.dll"));
            let _ = fs::remove_dir(&dir);
        }
    }
}

fn has_webview2() -> bool {
    [
        (win::HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\"),
        (win::HKEY_LOCAL_MACHINE, r"SOFTWARE\"),
        (win::HKEY_CURRENT_USER, r"Software\"),
    ]
    .into_iter()
    .any(|(root, prefix)| {
        let mut buf = [0u16; 64];
        let mut len = std::mem::size_of_val(&buf) as u32;
        let status = unsafe {
            win::RegGetValueW(
                root,
                wide(&format!("{prefix}{WEBVIEW2_CLIENT}")).as_ptr(),
                wide("pv").as_ptr(),
                win::RRF_RT_REG_SZ,
                ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut len,
            )
        };
        let version = String::from_utf16_lossy(&buf);
        let version = version.trim_end_matches('\0');
        status == 0 && !version.is_empty() && version != "0.0.0.0"
    })
}

/// Trả `false` khi người dùng chọn đi tải WebView2.
fn continue_without_webview2() -> bool {
    let answer = message(
        &format!(
            "Không thấy Microsoft Edge WebView2 trên máy này. SysSweep cần nó để hiện giao diện.\n\n\
             Yes: mở trang tải của Microsoft ({WEBVIEW2_PAGE}).\n\
             No: vẫn thử mở SysSweep."
        ),
        win::MB_YESNO | win::MB_ICONWARNING,
    );
    if answer != win::IDYES {
        return true;
    }
    unsafe {
        win::ShellExecuteW(
            ptr::null_mut(),
            wide("open").as_ptr(),
            wide(WEBVIEW2_PAGE).as_ptr(),
            ptr::null(),
            ptr::null(),
            win::SW_SHOWNORMAL,
        );
    }
    false
}

fn launch() -> Result<(), String> {
    let dir = unpack_dir().ok_or("Windows không cho biết thư mục để giải nén SysSweep.")?;
    fs::create_dir_all(&dir).map_err(|e| {
        format!("Không tạo được thư mục giải nén:\n{}\n\n{e}", dir.display())
    })?;

    let exe = dir.join("syssweep.exe");
    for (path, bytes) in [(dir.join("WebView2Loader.dll"), WV2_DLL), (exe.clone(), APP_EXE)] {
        place_file(&path, bytes).map_err(|e| {
            format!(
                "Không ghi được tệp:\n{}\n\n{e}\n\n\
                 Nếu SysSweep đang mở, hãy đóng lại rồi thử lần nữa. Nếu không, kiểm tra ổ đĩa còn chỗ trống \
                 và phần mềm diệt virus có chặn tệp này không.",
                path.display()
            )
        })?;
    }

    let mut command = Command::new(&exe);
    command.args(env::args_os().skip(1)).current_dir(&dir);
    // Để nút "Mở lại quyền Admin" chạy lại tệp Portable này thay vì bản đã giải nén.
    if let Ok(portable) = env::current_exe() {
        command.env("SYSSWEEP_PORTABLE", portable);
    }
    remove_old_versions(&dir);
    command.spawn().map(|_| ()).map_err(|e| {
        format!(
            "Không mở được SysSweep:\n{}\n\n{e}\n\nPhần mềm diệt virus có thể đã chặn tệp này.",
            exe.display()
        )
    })
}

fn main() {
    if !has_webview2() && !continue_without_webview2() {
        return;
    }
    if let Err(text) = launch() {
        message(&text, win::MB_ICONERROR);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_size_but_different_content_is_replaced() {
        let dir = env::temp_dir().join(format!("syssweep-portable-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("syssweep.exe");
        for bytes in [b"aaaa", b"bbbb", b"bbbb"] {
            place_file(&file, bytes).unwrap();
            assert_eq!(fs::read(&file).unwrap(), bytes);
        }
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "không để lại tệp tạm");
        assert!(place_file(&dir.join("khong-co").join("a.exe"), b"a").is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_old_versions_are_removed() {
        let root = env::temp_dir().join(format!("syssweep-ban-cu-{}", std::process::id()));
        for name in ["portable-1.8.0", "portable-1.9.0", "1.7.0", "hop-den", "portable-khac", "portable-1.6.0"] {
            fs::create_dir_all(root.join(name)).unwrap();
            fs::write(root.join(name).join("syssweep.exe"), b"a").unwrap();
            fs::write(root.join(name).join("WebView2Loader.dll"), b"b").unwrap();
        }
        fs::write(root.join("portable-1.6.0").join("cua-toi.txt"), b"c").unwrap();
        remove_old_versions(&root.join("portable-1.9.0"));
        let left = |name: &str| root.join(name).exists();
        assert!(!left("portable-1.8.0") && !left("1.7.0"));
        assert!(left("portable-1.9.0") && left("hop-den") && left("portable-khac"));
        assert!(root.join("portable-1.6.0").join("cua-toi.txt").exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn folders_come_from_windows() {
        assert!(known_folder(&win::PROGRAM_FILES).unwrap().is_dir());
        assert!(known_folder(&win::LOCAL_APP_DATA).unwrap().is_dir());
        let unpack = unpack_dir().unwrap();
        assert_eq!(unpack.starts_with(known_folder(&win::PROGRAM_FILES).unwrap()), is_elevated());
    }

    #[test]
    fn webview2_probe_runs() {
        println!("webview2: {} elevated: {}", has_webview2(), is_elevated());
    }
}

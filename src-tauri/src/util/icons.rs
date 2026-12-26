//! Hình thật của phần mềm, đọc từ tệp chạy, tệp `.ico` hoặc logo của ứng dụng Windows Store.

use crate::apps::split_uninstall_cmd;
use crate::util::{reg_read_string_path, to_wide_null};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use rayon::prelude::*;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, HBITMAP,
};
use windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetIconInfo, PrivateExtractIconsW, HICON, ICONINFO,
};

/// Hiện ở ô 32 điểm, nên 64 đủ nét trên màn hình phóng to 200%.
const SIZE: i32 = 64;
const MAX_LOGO_BYTES: u64 = 512 * 1024;
const MAX_REQUEST: usize = 600;

pub fn expand(text: &str) -> String {
    if !text.contains('%') {
        return text.to_string();
    }
    let source = to_wide_null(text);
    let mut buf = vec![0u16; 4096];
    let len = unsafe { ExpandEnvironmentStringsW(source.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len > buf.len() {
        return text.to_string();
    }
    String::from_utf16_lossy(&buf[..len - 1])
}

/// Chỗ Windows ghi phần mềm mở được bằng tên, ví dụ `chrome.exe`.
fn registered_app(exe: &str) -> Option<String> {
    let plain = exe.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    let key = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{exe}");
    plain
        .then(|| [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER].iter().find_map(|root| reg_read_string_path(*root, &key, "")))
        .flatten()
}

/// Nguồn hình là đường dẫn, `app:<tên tệp chạy>`, dòng lệnh hoặc giá trị `DisplayIcon` ("tệp,số"). Chỉ nhận tệp trên
/// ổ của máy: đường dẫn mạng sẽ làm Windows tự gửi thông tin đăng nhập ra ngoài.
fn parse_source(source: &str) -> Option<(PathBuf, i32)> {
    let source = match source.strip_prefix("app:") {
        Some(exe) => registered_app(exe)?,
        None => source.to_string(),
    };
    let text = expand(source.trim());
    let whole = text.trim().trim_matches('"');
    // Kiểm trước khi hỏi tới tệp: chỉ hỏi "có tệp này không" với đường dẫn mạng là đã gửi đi rồi.
    let bytes = whole.as_bytes();
    let on_drive =
        bytes.len() > 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'\\' | b'/');
    if !on_drive {
        return None;
    }
    if Path::new(whole).is_file() {
        return Some((PathBuf::from(whole), 0));
    }
    let numbered = whole.rsplit_once(',').and_then(|(file, index)| {
        let file = PathBuf::from(file.trim().trim_matches('"'));
        Some((file, index.trim().parse::<i32>().ok()?)).filter(|(file, _)| file.is_file())
    });
    numbered.or_else(|| Some((PathBuf::from(split_uninstall_cmd(&text)?.0), 0)))
}

struct Icon(HICON);

impl Drop for Icon {
    fn drop(&mut self) {
        unsafe { DestroyIcon(self.0) };
    }
}

struct Bitmap(HBITMAP);

impl Drop for Bitmap {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { DeleteObject(self.0) };
        }
    }
}

fn load_icon(file: &Path, index: i32) -> Option<Icon> {
    let wide = to_wide_null(&file.to_string_lossy());
    // Hàm nhận bộ đệm đúng 260 ký tự.
    if wide.len() > 260 {
        return None;
    }
    let mut name = [0u16; 260];
    name[..wide.len()].copy_from_slice(&wide);
    let mut icon: HICON = std::ptr::null_mut();
    let found = unsafe {
        PrivateExtractIconsW(name.as_ptr(), index, SIZE, SIZE, &mut icon, std::ptr::null_mut(), 1, 0)
    };
    (found == 1 && !icon.is_null()).then(|| Icon(icon))
}

/// Điểm ảnh BGRA, hàng trên cùng đứng đầu.
fn read_pixels(bitmap: &Bitmap) -> Option<(u32, u32, Vec<u8>)> {
    if bitmap.0.is_null() {
        return None;
    }
    let mut info: BITMAP = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<BITMAP>() as i32;
    if unsafe { GetObjectW(bitmap.0, size, (&mut info as *mut BITMAP).cast()) } == 0 {
        return None;
    }
    let (width, height) = (info.bmWidth, info.bmHeight);
    if !(1..=512).contains(&width) || !(1..=1024).contains(&height) {
        return None;
    }
    let mut header: BITMAPINFO = unsafe { std::mem::zeroed() };
    header.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width,
        biHeight: -height,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        ..header.bmiHeader
    };
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    let lines = unsafe {
        let screen = GetDC(0 as HWND);
        let lines = GetDIBits(
            screen,
            bitmap.0,
            0,
            height as u32,
            pixels.as_mut_ptr().cast(),
            &mut header,
            DIB_RGB_COLORS,
        );
        ReleaseDC(0 as HWND, screen);
        lines
    };
    (lines == height).then_some((width as u32, height as u32, pixels))
}

fn icon_png(icon: &Icon) -> Option<Vec<u8>> {
    let mut info: ICONINFO = unsafe { std::mem::zeroed() };
    if unsafe { GetIconInfo(icon.0, &mut info) } == 0 {
        return None;
    }
    let (color, mask) = (Bitmap(info.hbmColor), Bitmap(info.hbmMask));
    let (width, height, mut pixels) = read_pixels(&color)?;
    // Hình kiểu cũ không có độ trong suốt, phần trong suốt nằm ở mặt nạ riêng.
    if pixels.chunks_exact(4).all(|p| p[3] == 0) {
        let (_, _, mask) = read_pixels(&mask)?;
        for (p, m) in pixels.chunks_exact_mut(4).zip(mask.chunks_exact(4)) {
            p[3] = if m[0] == 0 { 255 } else { 0 };
        }
    }
    if pixels.chunks_exact(4).all(|p| p[3] == 0) {
        return None;
    }
    for p in pixels.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    let mut png_bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut png_bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&pixels).ok()?;
    writer.finish().ok()?;
    Some(png_bytes)
}

fn read_icon(source: &str) -> Option<String> {
    let (file, index) = parse_source(source)?;
    let extension = file.extension()?.to_string_lossy().to_lowercase();
    let bytes = match extension.as_str() {
        "png" => {
            let bytes = (fs::metadata(&file).ok()?.len() <= MAX_LOGO_BYTES).then(|| fs::read(&file).ok())??;
            bytes.starts_with(b"\x89PNG\r\n\x1a\n").then_some(bytes)?
        }
        "exe" | "ico" | "dll" | "scr" | "cpl" => icon_png(&load_icon(&file, index)?)?,
        _ => return None,
    };
    Some(format!("data:image/png;base64,{}", STANDARD.encode(bytes)))
}

/// Trả hình cho những nguồn đọc được; nguồn không có hình thì vắng mặt trong kết quả.
pub fn app_icons(sources: Vec<String>) -> HashMap<String, String> {
    sources
        .into_par_iter()
        .take_any(MAX_REQUEST)
        .filter_map(|source| read_icon(&source).map(|icon| (source, icon)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_sources_are_read_the_way_windows_writes_them() {
        let win = std::env::var("SystemRoot").unwrap();
        let exe = format!(r"{win}\explorer.exe");
        let is = |source: &str, index| {
            let (file, found) = parse_source(source).unwrap_or_else(|| panic!("{source}"));
            assert!(file.to_string_lossy().eq_ignore_ascii_case(&exe), "{source}");
            assert_eq!(found, index, "{source}");
        };
        is(&exe, 0);
        is(&format!("\"{exe}\""), 0);
        is(&format!("{exe},3"), 3);
        is(&format!("\"{exe}\",-101"), -101);
        is(&format!("\"{exe}\" /tray --x=1,2"), 0);
        is(r"%SystemRoot%\explorer.exe /n", 0);
        for bad in ["", r"\\may-la\chung\a.exe", r"\\?\UNC\may-la\a.exe", "a.exe", "http://x/a.exe", r"app:..\a.exe", "app:khong-co-that.exe"] {
            assert!(parse_source(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_real_icon_becomes_a_png_and_other_files_are_refused() {
        let win = std::env::var("SystemRoot").unwrap();
        let exe = format!(r"{win}\explorer.exe");
        let secret = std::env::temp_dir().join(format!("syssweep-icon-{}.png", std::process::id()));
        fs::write(&secret, b"khong phai hinh").unwrap();
        let text = format!(r"{win}\win.ini");
        let missing = r"C:\khong-co\a.exe".to_string();
        let found = app_icons(vec![exe.clone(), text, missing, secret.to_string_lossy().into_owned()]);
        fs::remove_file(&secret).unwrap();

        assert_eq!(found.len(), 1);
        let png = STANDARD.decode(found[&exe].strip_prefix("data:image/png;base64,").unwrap()).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        assert_eq!((info.width, info.height), (SIZE as u32, SIZE as u32));
        let visible = pixels.chunks_exact(4).filter(|p| p[3] > 0).count();
        assert!(visible > 200, "hình phải có nội dung, chỉ thấy {visible} điểm");
    }
}

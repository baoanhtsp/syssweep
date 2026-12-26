//! Chỗ lấy hình của phần mềm đã cài và logo của ứng dụng Windows Store.

use crate::apps::split_uninstall_cmd;
use crate::util::reg_read_string_path;
use std::fs;
use std::path::{Path, PathBuf};
use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;

const HELPERS: [&str; 9] =
    ["unins", "setup", "update", "crash", "helper", "report", "redist", "install", "service"];

fn letters(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Tệp chạy chính trong thư mục cài: tên giống tên phần mềm, không thì tệp lớn nhất.
fn main_exe(folder: &Path, app_name: &str) -> Option<PathBuf> {
    let wanted = letters(app_name);
    let first_word = letters(app_name.split_whitespace().next().unwrap_or_default());
    fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter_map(|e| Some((e.path(), e.metadata().ok()?.len())))
        .filter(|(p, _)| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")))
        .filter_map(|(p, size)| Some((letters(&p.file_stem()?.to_string_lossy()), p, size)))
        .filter(|(stem, ..)| !HELPERS.iter().any(|h| stem.contains(h)))
        .max_by_key(|(stem, _, size)| {
            let alike = (stem.len() > 1 && wanted.contains(stem.as_str()))
                || (first_word.len() > 2 && stem.contains(&first_word));
            (alike, *size)
        })
        .map(|(_, path, _)| path)
}

/// Mã sản phẩm như Windows Installer ghi trong registry: ba nhóm đầu viết ngược, còn lại đổi chỗ từng cặp.
fn packed_product_code(uninstall: &str) -> Option<String> {
    let start = uninstall.to_lowercase().contains("msiexec").then(|| uninstall.find('{'))??;
    let code: Vec<char> = uninstall.get(start + 1..start + 37)?.chars().filter(|c| *c != '-').collect();
    if code.len() != 32 || !code.iter().all(char::is_ascii_hexdigit) {
        return None;
    }
    let groups = [8, 4, 4].into_iter().chain([2; 8]);
    let mut at = 0;
    Some(groups.flat_map(|n| { at += n; code[at - n..at].iter().rev().collect::<Vec<_>>() }).collect())
}

/// Phần mềm cài bằng gói MSI thường không ghi `DisplayIcon`; Windows giữ hình của gói ở đây.
fn msi_icon(uninstall: &str) -> Option<String> {
    let key = format!(r"SOFTWARE\Classes\Installer\Products\{}", packed_product_code(uninstall)?);
    reg_read_string_path(HKEY_LOCAL_MACHINE, &key, "ProductIcon")
}

/// Rỗng khi phần mềm không để lại chỗ nào có hình.
pub fn icon_source(name: &str, display_icon: &str, location: &str, uninstall: &str) -> String {
    let icon = display_icon.trim();
    let icon_file = icon.rsplit_once(',').map_or(icon, |(file, _)| file).trim().trim_matches('"');
    if !icon_file.to_lowercase().contains("unins") && Path::new(icon_file).is_file() {
        return icon.to_string();
    }
    let uninstaller = split_uninstall_cmd(uninstall).map(|(exe, _)| PathBuf::from(exe));
    let folder = Path::new(location.trim().trim_matches('"'));
    [folder.is_absolute().then(|| folder.to_path_buf()), uninstaller.and_then(|p| p.parent().map(Path::to_path_buf))]
        .into_iter()
        .flatten()
        // Trình gỡ của MSI nằm trong thư mục Windows, không phải thư mục phần mềm.
        .filter(|dir| !dir.starts_with(crate::util::windows_dir()))
        .find_map(|dir| main_exe(&dir, name))
        .map(|p| p.to_string_lossy().into_owned())
        .or_else(|| msi_icon(uninstall))
        .unwrap_or_default()
}

fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let from = text.find(start)? + start.len();
    let len = text[from..].find(end)?;
    Some(text[from..from + len].trim())
}

/// Tệp logo ghi trong bản kê thường không có thật: Windows chỉ đóng kèm các cỡ
/// `Logo.scale-200.png`, `Logo.targetsize-48.png`...
fn logo_file(folder: &Path, relative: &str) -> Option<PathBuf> {
    let wanted = folder.join(relative.replace('/', "\\"));
    let stem = wanted.file_stem()?.to_string_lossy().to_lowercase();
    let rank = |name: &str| {
        ["targetsize-64", "scale-200", "targetsize-48", "scale-150", "scale-125", "scale-100"]
            .iter()
            .position(|size| name.contains(size))
            .unwrap_or(9)
    };
    fs::read_dir(wanted.parent()?)
        .ok()?
        .flatten()
        .map(|e| (e.file_name().to_string_lossy().to_lowercase(), e.path()))
        .filter(|(name, _)| name.ends_with(".png") && !name.contains("contrast"))
        .filter(|(name, _)| {
            name.strip_prefix(&stem).is_some_and(|rest| rest == ".png" || rest.starts_with(".scale") || rest.starts_with(".targetsize"))
        })
        .min_by_key(|(name, _)| (rank(name), name.len()))
        .map(|(_, path)| path)
}

/// (tệp logo, màu nền) của ứng dụng Store; màu nền rỗng khi ứng dụng để Windows tự chọn.
pub fn store_logo(install_location: &str) -> Option<(String, String)> {
    let folder = Path::new(install_location);
    if !folder.is_absolute() {
        return None;
    }
    let manifest = fs::read_to_string(folder.join("AppxManifest.xml")).ok()?;
    let logo = between(&manifest, "Square44x44Logo=\"", "\"")
        .and_then(|rel| logo_file(folder, rel))
        .or_else(|| between(&manifest, "<Logo>", "</Logo>").and_then(|rel| logo_file(folder, rel)))?;
    let color = between(&manifest, "BackgroundColor=\"", "\"")
        .filter(|c| c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit()))
        .unwrap_or_default();
    Some((logo.to_string_lossy().into_owned(), color.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str, files: &[(&str, &str)]) -> Self {
            let dir = std::env::temp_dir().join(format!("syssweep-{name}-{}", std::process::id()));
            for (file, text) in files {
                let path = dir.join(file);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, text).unwrap();
            }
            Self(dir)
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn icon_comes_from_what_the_app_registered_then_from_its_main_program() {
        let dir = Folder::new(
            "nguon-hinh",
            &[("UniKeyNT.exe", "aa"), ("unins000.exe", "aaaaaaaa"), ("Khac.exe", "aaaa"), ("a.ico", "")],
        );
        let at = |file: &str| dir.0.join(file).to_string_lossy().into_owned();
        let location = dir.0.to_string_lossy().into_owned();
        assert_eq!(icon_source("UniKey", &format!("{},0", at("a.ico")), "", ""), format!("{},0", at("a.ico")));
        assert_eq!(icon_source("UniKey version 4.2", "", &location, ""), at("UniKeyNT.exe"));
        assert_eq!(icon_source("UniKeyNT", &at("unins000.exe"), "", &format!("\"{}\"", at("unins000.exe"))), at("UniKeyNT.exe"));
        assert_eq!(icon_source("Tên Lạ", "", &location, ""), at("Khac.exe"));
        assert_eq!(icon_source("X", "", "", "MsiExec.exe /X{1}"), "");
    }

    #[test]
    fn product_code_is_packed_the_way_windows_installer_does() {
        let code = |text: &str| packed_product_code(text);
        assert_eq!(
            code("MsiExec.exe /X{C200D652-1B49-3B60-B2FD-0A1613050793}").as_deref(),
            Some("256D002C94B106B32BDFA06131507039")
        );
        assert_eq!(code("MsiExec.exe /X{C200D652}"), None);
        assert_eq!(code(r"C:\a\{C200D652-1B49-3B60-B2FD-0A1613050793}\unins.exe"), None);
    }

    #[test]
    fn store_logo_uses_the_size_that_is_really_there() {
        let manifest = r##"<Properties><Logo>Assets\StoreLogo.png</Logo></Properties>
            <VisualElements BackgroundColor="#123ABC" Square44x44Logo="Assets/Small.png">"##;
        let dir = Folder::new(
            "logo",
            &[
                ("AppxManifest.xml", manifest),
                ("Assets/Small.scale-100.png", ""),
                ("Assets/Small.scale-200.png", ""),
                ("Assets/Small.contrast-black_scale-200.png", ""),
                ("Assets/SmallKhac.scale-200.png", ""),
            ],
        );
        let (logo, color) = store_logo(&dir.0.to_string_lossy()).unwrap();
        assert!(logo.ends_with("Small.scale-200.png"), "{logo}");
        assert_eq!(color, "#123ABC");
        assert!(store_logo("").is_none());
    }
}

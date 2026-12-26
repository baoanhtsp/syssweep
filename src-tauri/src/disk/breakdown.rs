//! Ổ hệ thống đang chứa gì, gom thành vài nhóm lớn cho biểu đồ ở trang Tổng quan.

use crate::disk::list_drives;
use crate::util::{is_reparse_point, now_iso, windows_dir};
use crate::{tr, trs};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::fs;
use std::ops::Add;
use std::path::Path;
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
};

const THREADS: usize = 4;
const MEDIA: [&str; 24] = [
    "jpg", "jpeg", "png", "gif", "webp", "heic", "bmp", "tif", "tiff", "raw", "cr2", "nef", "psd",
    "mp4", "mov", "mkv", "avi", "wmv", "webm", "m4v", "mp3", "wav", "flac", "m4a",
];

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveBreakdown {
    pub letter: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub windows_bytes: u64,
    pub apps_bytes: u64,
    pub media_bytes: u64,
    pub temp_bytes: u64,
    pub other_bytes: u64,
    pub measured_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Group {
    Windows,
    Apps,
    Temp,
    /// Tệp của người dùng: chia tiếp theo loại tệp.
    Personal,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Sizes {
    windows: u64,
    apps: u64,
    media: u64,
    temp: u64,
    other: u64,
}

impl Add for Sizes {
    type Output = Self;
    fn add(self, b: Self) -> Self {
        Self {
            windows: self.windows + b.windows,
            apps: self.apps + b.apps,
            media: self.media + b.media,
            temp: self.temp + b.temp,
            other: self.other + b.other,
        }
    }
}

/// `depth`: số cấp tính từ gốc ổ. Thư mục con thuộc nhóm của cha, trừ vài tên quen.
fn group_of(name: &str, depth: usize, parent: Group) -> Group {
    match (depth, name) {
        (1, "windows" | "windows.old" | "recovery" | "system volume information" | "$windows.~bt" | "$winreagent") => Group::Windows,
        (1, "program files" | "program files (x86)" | "programdata") => Group::Apps,
        (1, "$recycle.bin") => Group::Temp,
        (_, "temp") if parent != Group::Personal || depth <= 2 => Group::Temp,
        // C:\Users\<tên>\AppData
        (3, "appdata") => Group::Apps,
        // .cargo, .vscode, .ollama...: dữ liệu công cụ, không phải tài liệu của người dùng
        (3, name) if name.starts_with('.') => Group::Apps,
        _ => parent,
    }
}

fn walk(dir: &Path, depth: usize, group: Group) -> Sizes {
    let Ok(entries) = fs::read_dir(dir) else {
        return Sizes::default();
    };
    let mut here = Sizes::default();
    let mut folders = Vec::new();
    for entry in entries.flatten() {
        let Ok(md) = entry.metadata() else { continue };
        if is_reparse_point(&md) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if md.is_dir() {
            folders.push((entry.path(), group_of(&name, depth + 1, group)));
            continue;
        }
        let size = md.len();
        match group {
            Group::Windows => here.windows += size,
            Group::Apps => here.apps += size,
            Group::Temp => here.temp += size,
            // pagefile.sys, hiberfil.sys, swapfile.sys nằm ngay gốc ổ
            Group::Personal if depth == 0 && name.ends_with(".sys") => here.windows += size,
            Group::Personal => {
                let media = name.rsplit_once('.').is_some_and(|(_, ext)| MEDIA.contains(&ext));
                *(if media { &mut here.media } else { &mut here.other }) += size;
            }
        }
    }
    folders
        .into_par_iter()
        .map(|(path, group)| walk(&path, depth + 1, group))
        .reduce(Sizes::default, Add::add)
        + here
}

/// Số Windows báo mới là số thật: tệp nén và tệp dùng chung (WinSxS) làm tổng đếm được lớn hơn,
/// chỗ không được đọc làm nhỏ hơn. Phần thừa bớt ở Windows trước, phần thiếu tính vào nhóm khác.
fn fit(mut s: Sizes, used: u64) -> Sizes {
    let counted = s.windows + s.apps + s.media + s.temp + s.other;
    if counted <= used {
        s.other += used - counted;
        return s;
    }
    let mut over = counted - used;
    for part in [&mut s.windows, &mut s.apps, &mut s.other, &mut s.temp, &mut s.media] {
        let cut = over.min(*part / 2);
        *part -= cut;
        over -= cut;
    }
    s.apps = s.apps.saturating_sub(over);
    s
}

pub fn system_drive_breakdown() -> Result<DriveBreakdown, String> {
    let letter = windows_dir().to_string_lossy().chars().take(2).collect::<String>();
    let drive = list_drives()?
        .into_iter()
        .find(|d| d.letter.eq_ignore_ascii_case(&letter))
        .ok_or_else(|| tr!("Không đọc được ổ {letter}", "Could not read drive {letter}"))?;
    // Nhóm luồng riêng, ưu tiên thấp, để máy vẫn mượt trong lúc đếm.
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(THREADS)
        .start_handler(|_| unsafe {
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        })
        .build()
        .map_err(|_| trs!("Không mở được luồng để đếm ổ đĩa", "Could not start the drive count"))?;
    let root = format!("{letter}\\");
    let sizes = fit(pool.install(|| walk(Path::new(&root), 0, Group::Personal)), drive.used_bytes);
    Ok(DriveBreakdown {
        letter,
        total_bytes: drive.total_bytes,
        free_bytes: drive.free_bytes,
        windows_bytes: sizes.windows,
        apps_bytes: sizes.apps,
        media_bytes: sizes.media,
        temp_bytes: sizes.temp,
        other_bytes: sizes.other,
        measured_at: now_iso(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_counted_in_the_group_people_expect() {
        let root = std::env::temp_dir().join(format!("syssweep-nhom-o-{}", std::process::id()));
        let put = |path: &str, size: usize| {
            let file = root.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, vec![0u8; size]).unwrap();
        };
        put("pagefile.sys", 1);
        put("Windows/System32/a.png", 2);
        put("Windows/Temp/b.log", 4);
        put("Program Files/App/logo.jpg", 8);
        put("Users/An/AppData/Local/App/c.db", 16);
        put("Users/An/.cargo/bin/x.exe", 1024);
        put("Users/An/AppData/Local/Temp/d.tmp", 32);
        put("Users/An/Pictures/e.JPG", 64);
        put("Users/An/Documents/f.docx", 128);
        put("Users/An/Documents/Temp/g.txt", 256);
        put("$Recycle.Bin/h.mp4", 512);
        let sizes = walk(&root, 0, Group::Personal);
        fs::remove_dir_all(&root).unwrap();
        // "AppData" ở cấp 3 tính từ gốc: Users(1)\An(2)\AppData(3)
        assert_eq!(
            sizes,
            Sizes { windows: 1 + 2, apps: 8 + 16 + 1024, media: 64, temp: 4 + 32 + 512, other: 128 + 256 }
        );
    }

    #[test]
    fn parts_always_add_up_to_what_windows_reports() {
        let sizes = Sizes { windows: 50, apps: 30, media: 10, temp: 5, other: 5 };
        let sum = |s: Sizes| s.windows + s.apps + s.media + s.temp + s.other;
        assert_eq!(sum(fit(sizes, 120)), 120);
        assert_eq!(fit(sizes, 120).other, 25);
        assert_eq!(sum(fit(sizes, 80)), 80);
        assert_eq!(fit(sizes, 80).media, 10);
    }

    /// Chỉ đọc, chạy tay: đếm ổ hệ thống thật của máy.
    #[test]
    #[ignore]
    fn real_drive() {
        let started = std::time::Instant::now();
        println!("{:#?} {:?}", system_drive_breakdown().unwrap(), started.elapsed());
    }
}

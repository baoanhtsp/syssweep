//! Xóa tệp mà không bị lừa sang chỗ khác.
//!
//! Kiểm "có phải junction không" theo tên rồi mới xóa theo tên thì để lại khe: phần mềm quyền
//! thường tráo thư mục thành junction đúng lúc đó, SysSweep chạy quyền quản trị sẽ xóa hộ ở nơi
//! khác. Ở đây mỗi thư mục được giữ bằng một handle không cho đổi tên hay xóa trong lúc dọn, và
//! mỗi mục được kiểm rồi xóa trên cùng một handle.

use super::work::{is_project_listing, project_containing};
use super::{is_excluded_or_protected, is_excluded_path, is_reparse_point, to_wide_null};
use crate::{tr, trs};
use rayon::prelude::*;
use std::fs::{self, File, Metadata, OpenOptions};
use std::iter::Sum;
use std::ops::Add;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use windows_sys::Win32::Storage::FileSystem::{
    FileDispositionInfo, FileDispositionInfoEx, GetFileInformationByHandle,
    GetFinalPathNameByHandleW, GetLongPathNameW, SetFileInformationByHandle,
    BY_HANDLE_FILE_INFORMATION, DELETE, FILE_DISPOSITION_FLAG_DELETE,
    FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
    FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_INFO, FILE_DISPOSITION_INFO_EX,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY,
    FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
};

const SHARE_ALL: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;

/// Kết quả xóa hoặc đo: `bytes` là dung lượng của các tệp đã xử lý được.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    pub bytes: u64,
    pub files: u64,
    pub dirs: u64,
    pub skipped: u64,
}

impl Tally {
    pub fn is_empty(&self) -> bool {
        self.bytes == 0 && self.files == 0 && self.dirs == 0
    }

    fn skip() -> Self {
        Self {
            skipped: 1,
            ..Self::default()
        }
    }
}

impl Add for Tally {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        Self {
            bytes: self.bytes.saturating_add(o.bytes),
            files: self.files + o.files,
            dirs: self.dirs + o.dirs,
            skipped: self.skipped + o.skipped,
        }
    }
}

impl Sum for Tally {
    fn sum<I: Iterator<Item = Self>>(iter: I) -> Self {
        iter.fold(Self::default(), Add::add)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DeleteOptions {
    pub permanent: bool,
    /// Chỉ đụng tệp đã cũ hơn mốc này; `None` là mọi tệp.
    pub older_than: Option<SystemTime>,
    /// Chỉ `delete_ai_temp` bật: khóa chung của công cụ AI được thay bằng các phép kiểm riêng ở
    /// `disk::ai_temp`. Vùng bảo vệ của người dùng và dự án đã đăng ký vẫn được giữ.
    ai_temp: bool,
    /// Người dùng chọn đúng mục này để xóa: xóa cả tệp chỉ đọc, và gỡ các liên kết nằm bên trong
    /// (chỉ gỡ liên kết, không đụng nơi nó trỏ tới). Không có thì thư mục đã chọn không bao giờ hết.
    whole: bool,
}

impl DeleteOptions {
    fn keeps(&self, shown: &Path) -> bool {
        if self.ai_temp { is_excluded_path(shown) } else { is_excluded_or_protected(shown) }
    }

    pub fn new(permanent: bool, min_age_hours: u32) -> Self {
        Self {
            permanent,
            older_than: cutoff_for(min_age_hours),
            ai_temp: false,
            whole: false,
        }
    }
}

pub fn cutoff_for(min_age_hours: u32) -> Option<SystemTime> {
    (min_age_hours > 0)
        .then(|| SystemTime::now() - Duration::from_secs(u64::from(min_age_hours) * 3600))
}

/// Xét cả ngày tạo: tệp vừa giải nén vẫn mang ngày sửa cũ. Không đọc được ngày thì coi là mới.
pub fn is_old(md: &Metadata, older_than: Option<SystemTime>) -> bool {
    let Some(cutoff) = older_than else {
        return true;
    };
    let Ok(modified) = md.modified() else {
        return false;
    };
    modified.max(md.created().unwrap_or(modified)) < cutoff
}

fn open(path: &Path, access: u32, share: u32, flags: u32) -> std::io::Result<File> {
    OpenOptions::new()
        .access_mode(access)
        .share_mode(share)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | flags)
        .open(path)
}

/// Đường dẫn thật của handle, dạng `\\?\C:\...`.
fn final_path(file: &File) -> Option<PathBuf> {
    let mut buf = vec![0u16; 1024];
    loop {
        let len = unsafe {
            GetFinalPathNameByHandleW(file.as_raw_handle().cast(), buf.as_mut_ptr(), buf.len() as u32, 0)
        } as usize;
        if len == 0 {
            return None;
        }
        if len < buf.len() {
            return Some(PathBuf::from(String::from_utf16(&buf[..len]).ok()?));
        }
        buf.resize(len + 1, 0);
    }
}

/// `\\?\C:\x` → `C:\x`, `\\?\UNC\may\x` → `\\may\x`.
fn plain(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// Đường dẫn thật sau khi đi hết junction, tên ngắn 8.3, `subst`. Không theo liên kết ở mục cuối.
pub fn real_path(path: &Path) -> Option<PathBuf> {
    let file = open(path, FILE_READ_ATTRIBUTES, SHARE_ALL, FILE_FLAG_OPEN_REPARSE_POINT).ok()?;
    final_path(&file).map(|p| plain(&p))
}

/// Có junction hay `subst` ở đâu đó trên đường đi (chỉ khác tên ngắn 8.3 thì không tính).
pub fn goes_through_link(path: &Path) -> bool {
    let wide = to_wide_null(&path.to_string_lossy());
    let mut buf = vec![0u16; 32_768];
    let len = unsafe { GetLongPathNameW(wide.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
    let long = if len == 0 || len >= buf.len() {
        path.to_path_buf()
    } else {
        PathBuf::from(String::from_utf16_lossy(&buf[..len]))
    };
    real_path(path).map_or(true, |real| !same_path(&real, &long))
}

/// Đường dẫn người dùng đưa vào có trỏ (kể cả đi vòng) tới chỗ được bảo vệ không.
pub fn is_blocked(path: &Path) -> bool {
    let kept = |p: &Path| is_excluded_or_protected(p) || project_containing(p).is_some();
    kept(path)
        || real_path(path).is_some_and(|real| {
            // Ổ mạng cho đường dẫn thật dạng \\máy\..., không có luật bảo vệ nào áp được lên đó.
            !real.to_string_lossy().starts_with(r"\\") && kept(&real)
        })
}

/// Một thư mục đang được giữ: chừng nào còn giá trị này thì không ai đổi tên, xóa hay tráo được
/// nó và các thư mục cha của nó.
struct PinnedDir {
    /// Dạng `\\?\`, đã là đường dẫn thật.
    real: PathBuf,
    /// Đường dẫn như người dùng thấy, để so Vùng Bảo Vệ.
    shown: PathBuf,
    _handle: File,
}

impl PinnedDir {
    /// Đi theo liên kết ở các thư mục cha; dùng cho gốc của việc dọn.
    fn open_root(path: &Path) -> Option<Self> {
        let handle = open(
            path,
            FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            FILE_FLAG_OPEN_REPARSE_POINT,
        )
        .ok()?;
        let md = handle.metadata().ok()?;
        if !md.is_dir() || is_reparse_point(&md) {
            return None;
        }
        Some(Self {
            real: final_path(&handle)?,
            shown: path.to_path_buf(),
            _handle: handle,
        })
    }

    fn open_child(real: &Path, shown: &Path) -> Option<Self> {
        let mut dir = Self::open_root(real)?;
        dir.shown = shown.to_path_buf();
        same_path(&dir.real, real).then_some(dir)
    }

    fn entries(&self) -> Option<Vec<std::ffi::OsString>> {
        Some(fs::read_dir(&self.real).ok()?.flatten().map(|e| e.file_name()).collect())
    }
}

fn delete_by_handle(file: &File, even_read_only: bool) -> bool {
    let handle = file.as_raw_handle().cast();
    let read_only = if even_read_only { FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE } else { 0 };
    let posix = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS | read_only,
    };
    let basic = FILE_DISPOSITION_INFO { DeleteFile: 1 };
    unsafe {
        SetFileInformationByHandle(
            handle,
            FileDispositionInfoEx,
            (&posix as *const FILE_DISPOSITION_INFO_EX).cast(),
            std::mem::size_of::<FILE_DISPOSITION_INFO_EX>() as u32,
        ) != 0
            // Ổ FAT/exFAT không hiểu kiểu mới
            || SetFileInformationByHandle(
                handle,
                FileDispositionInfo,
                (&basic as *const FILE_DISPOSITION_INFO).cast(),
                std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
            ) != 0
    }
}

/// Tệp còn tên khác ở nơi khác (kho gói của pnpm...): xóa tên này không trống thêm ổ đĩa.
fn has_other_names(file: &File) -> bool {
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle().cast(), &mut info) };
    ok != 0 && info.nNumberOfLinks > 1
}

/// Gỡ chính cái liên kết (junction, symlink), không đụng tới nơi nó trỏ tới.
fn remove_link(real: &Path) -> bool {
    open(real, DELETE | FILE_READ_ATTRIBUTES, SHARE_ALL, FILE_FLAG_OPEN_REPARSE_POINT).is_ok_and(|file| {
        file.metadata().is_ok_and(|md| md.file_type().is_symlink())
            && final_path(&file).is_some_and(|p| same_path(&p, real))
            && delete_by_handle(&file, true)
    })
}

/// Mở đúng mục `real` để xóa và trả về kèm thông tin đọc trên chính handle đó.
fn open_for_delete(real: &Path) -> Option<(File, Metadata)> {
    let file = open(
        real,
        DELETE | FILE_READ_ATTRIBUTES,
        SHARE_ALL,
        FILE_FLAG_OPEN_REPARSE_POINT,
    )
    .ok()?;
    let md = file.metadata().ok()?;
    (!is_reparse_point(&md) && same_path(&final_path(&file)?, real)).then_some((file, md))
}

fn holds_project(dir: &Path, entries: &[fs::DirEntry]) -> bool {
    let names: Vec<_> = entries.iter().map(fs::DirEntry::file_name).collect();
    is_project_listing(dir, names.iter().map(|n| n.as_os_str()))
}

/// Đo cả cây nếu mọi thứ bên trong đều được phép xóa; gặp liên kết, chỗ bảo vệ, tệp còn mới hay
/// thư mục không đọc được thì trả `None`.
fn whole_tree(real: &Path, shown: &Path, older_than: Option<SystemTime>) -> Option<Tally> {
    let entries = fs::read_dir(real).ok()?.collect::<Result<Vec<_>, _>>().ok()?;
    if holds_project(shown, &entries) {
        return None;
    }
    let mut total = Tally::default();
    for entry in entries {
        let md = entry.metadata().ok()?;
        let shown = shown.join(entry.file_name());
        if is_reparse_point(&md) || !is_old(&md, older_than) || is_excluded_or_protected(&shown) {
            return None;
        }
        total = total
            + if md.is_dir() {
                let inner = whole_tree(&entry.path(), &shown, older_than)?;
                Tally { dirs: inner.dirs + 1, ..inner }
            } else {
                Tally { bytes: md.len(), files: 1, ..Tally::default() }
            };
    }
    Some(total)
}

fn remove_entry(parent: &PinnedDir, name: &std::ffi::OsStr, opts: DeleteOptions) -> Tally {
    let real = parent.real.join(name);
    let shown = parent.shown.join(name);
    if opts.keeps(&shown) {
        return Tally::skip();
    }
    let md = match fs::symlink_metadata(&real) {
        Ok(md) if opts.whole && md.file_type().is_symlink() => {
            return if remove_link(&real) { Tally::default() } else { Tally::skip() };
        }
        Ok(md) if is_reparse_point(&md) => return Tally::skip(),
        Ok(md) => md,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Tally::default(),
        Err(_) => return Tally::skip(),
    };

    if md.is_dir() {
        return remove_dir(&real, &shown, &md, opts);
    }
    if !is_old(&md, opts.older_than) {
        return Tally::default();
    }
    if !opts.permanent {
        // Thư mục cha đang bị giữ nên tên này không trỏ sang nơi khác được; nếu chính mục này bị
        // tráo thành liên kết thì Thùng rác chỉ nhận cái liên kết.
        return if trash::delete(plain(&real)).is_ok() {
            Tally { bytes: md.len(), files: 1, ..Tally::default() }
        } else {
            Tally::skip()
        };
    }
    match open_for_delete(&real) {
        Some((file, md))
            if md.is_file() && is_old(&md, opts.older_than) =>
        {
            let bytes = if opts.ai_temp && has_other_names(&file) { 0 } else { md.len() };
            if delete_by_handle(&file, opts.whole) {
                Tally { bytes, files: 1, ..Tally::default() }
            } else {
                Tally::skip()
            }
        }
        _ => Tally::skip(),
    }
}

fn remove_dir(real: &Path, shown: &Path, md: &Metadata, opts: DeleteOptions) -> Tally {
    // Nhớ tuổi trước khi dọn, vì xóa tệp bên trong làm ngày sửa của thư mục thành hôm nay.
    let dir_is_old = is_old(md, opts.older_than);
    if !opts.permanent && dir_is_old {
        if let Some(inner) = whole_tree(real, shown, opts.older_than) {
            if trash::delete(plain(real)).is_ok() {
                return Tally { dirs: inner.dirs + 1, ..inner };
            }
        }
    }

    let mut total = match PinnedDir::open_child(real, shown) {
        Some(dir) => remove_entries(&dir, opts),
        None => return Tally::skip(),
    };
    // Lệnh xóa thư mục tự thất bại khi bên trong còn tệp.
    if dir_is_old && open_for_delete(real).is_some_and(|(f, md)| md.is_dir() && delete_by_handle(&f, opts.whole)) {
        total.dirs += 1;
    }
    total
}

fn remove_entries(dir: &PinnedDir, opts: DeleteOptions) -> Tally {
    match dir.entries() {
        // Dự án lạc vào chỗ đang dọn (bản sao trong Temp, worktree của AI...) thì giữ nguyên.
        Some(names)
            if !opts.ai_temp
                && is_project_listing(&dir.shown, names.iter().map(|n| n.as_os_str())) =>
        {
            Tally::skip()
        }
        Some(names) => names.par_iter().map(|n| remove_entry(dir, n, opts)).sum(),
        None => Tally::skip(),
    }
}

/// Xóa một tệp hoặc thư mục do người dùng chọn. Không theo junction, không đụng chỗ được bảo vệ.
pub fn delete_path(path: &Path, permanent: bool) -> Tally {
    if is_blocked(path) {
        return Tally::skip();
    }
    // Tên thật của chính mục này (đổi tên ngắn 8.3 thành tên đầy đủ).
    let Some(real) = real_path(path) else {
        return Tally::skip();
    };
    let (Some(parent), Some(name)) = (real.parent(), real.file_name()) else {
        return Tally::skip();
    };
    match PinnedDir::open_root(parent) {
        Some(mut dir) => {
            if real.to_string_lossy().starts_with(r"\\") {
                // Ổ mạng: luật bảo vệ chỉ hiểu dạng Z:\..., nên giữ cách viết của người dùng.
                dir.shown = path.parent().unwrap_or(parent).to_path_buf();
            }
            remove_entry(&dir, name, DeleteOptions { whole: true, ..DeleteOptions::new(permanent, 0) })
        }
        None => Tally::skip(),
    }
}

/// Xóa một mục trong thư mục tạm của AI. Nơi gọi (`disk::ai_temp`) đã xét mục này không còn ai dùng.
///
/// Đổi tên trước khi xóa: Windows từ chối đổi tên thư mục khi còn chương trình mở bất cứ thứ gì bên
/// trong, nên hoặc xóa được cả mục, hoặc không đụng tới tệp nào. Luôn xóa hẳn: các mục này nặng hàng
/// chục GB, đưa vào Thùng rác thì Windows đẩy tệp cũ của người dùng ra mà ổ đĩa vẫn không trống thêm.
pub fn delete_ai_temp(path: &Path) -> Result<Tally, String> {
    if is_excluded_path(path) {
        return Err(tr!(
            "Nằm trong Vùng bảo vệ hoặc dự án của bạn nên giữ nguyên",
            "Kept because it is in Protected Folders or one of your projects"
        ));
    }
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(tr!("Đường dẫn không hợp lệ", "The path is not valid"));
    };
    let dir = PinnedDir::open_root(parent)
        .filter(|d| same_path(&plain(&d.real), parent))
        .ok_or(trs!("Thư mục cha đã đổi, hãy quét lại", "The parent folder has changed. Scan again"))?;
    let original = dir.real.join(name);
    let mut aside_name = name.to_os_string();
    aside_name.push(".syssweep-xoa");
    let aside = dir.real.join(&aside_name);
    if fs::symlink_metadata(&aside).is_ok() {
        return Err(tr!("Đã có {}, hãy xóa mục đó trước", "{} already exists. Delete it first", aside_name.to_string_lossy()));
    }
    fs::rename(&original, &aside)
        .map_err(|_| tr!(
            "Có chương trình đang mở tệp bên trong nên giữ nguyên, chưa xóa gì",
            "Kept because a program has a file inside open. Nothing was deleted"
        ))?;

    let opts = DeleteOptions { permanent: true, older_than: None, ai_temp: true, whole: true };
    let tally = remove_entry(&dir, &aside_name, opts);
    if fs::symlink_metadata(&aside).is_ok() {
        let _ = fs::rename(&aside, &original);
    }
    Ok(tally)
}

/// Đưa cả thư mục cài của một phần mềm đã hỏng trình gỡ vào Thùng rác. Program Files vốn bị khóa; nơi gọi
/// (`apps::force_remove`) đã xét thư mục này là của riêng phần mềm đó và không ai dùng. Hoặc cả thư mục
/// đi, hoặc giữ nguyên.
pub fn recycle_program_folder(path: &Path) -> Result<(), String> {
    let refuse = |why: &str| Err(format!("{}: {why}", path.display()));
    if is_excluded_path(path) || project_containing(path).is_some() {
        return refuse(trs!("nằm trong Vùng bảo vệ hoặc một dự án nên giữ nguyên", "kept because it is in Protected Folders or a project"));
    }
    if goes_through_link(path) {
        return refuse(trs!("là liên kết tới nơi khác nên giữ nguyên", "kept because it is a link to another place"));
    }
    let Some(_parent) = path.parent().and_then(PinnedDir::open_root) else {
        return refuse(trs!("không mở được thư mục cha", "the parent folder could not be opened"));
    };
    match trash::delete(path) {
        Ok(()) => Ok(()),
        Err(_) => refuse(trs!(
            "có chương trình đang mở tệp bên trong, chưa xóa gì khỏi danh sách",
            "a program has a file inside open, so nothing was removed from the list"
        )),
    }
}

/// Tệp chỉ chứa lịch sử xem trang. Mật khẩu, cookie, dấu trang nằm ở tệp khác cùng thư mục.
const HISTORY_FILES: &[&str] = &[
    // Chrome và các trình duyệt cùng nhân
    "history",
    "top sites",
    "shortcuts",
    "visited links",
    "favicons",
    "network action predictor",
    // Firefox. Không có `places.sqlite` vì tệp đó còn giữ dấu trang.
    "favicons.sqlite",
];

/// Xóa hẳn một tệp lịch sử của trình duyệt (và tệp phụ của nó). Hồ sơ trình duyệt bị khóa với mọi
/// đường xóa khác; ở đây chỉ mở đúng các tên trên, còn vùng người dùng tự khóa vẫn được giữ.
pub fn delete_browser_history(path: &Path) -> Tally {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return Tally::skip();
    };
    let lower = name.to_string_lossy().to_lowercase();
    let base = ["-journal", "-wal", "-shm"].iter().find_map(|tail| lower.strip_suffix(tail)).unwrap_or(&lower);
    if !HISTORY_FILES.contains(&base) || is_excluded_path(path) {
        return Tally::skip();
    }
    // Đi qua liên kết thì bỏ: tệp cùng tên ở nơi khác có thể là của người khác.
    let Some(dir) = PinnedDir::open_root(parent).filter(|d| same_path(&plain(&d.real), parent)) else {
        return Tally::skip();
    };
    match open_for_delete(&dir.real.join(name)) {
        Some((file, md)) if md.is_file() && delete_by_handle(&file, false) => {
            Tally { bytes: md.len(), files: 1, ..Tally::default() }
        }
        _ => Tally::skip(),
    }
}

/// Dọn bên trong `dir`, giữ lại chính `dir`.
pub fn clean_contents(dir: &Path, opts: DeleteOptions) -> Tally {
    if !dir.exists() {
        return Tally::default();
    }
    match PinnedDir::open_root(dir) {
        Some(mut root) => {
            let real = plain(&root.real);
            if !same_path(&real, dir) && is_blocked(&real.join("x")) {
                return Tally::skip();
            }
            root.shown = real;
            remove_entries(&root, opts)
        }
        None => Tally::skip(),
    }
}

/// Đo phần mà `clean_contents` sẽ dọn được.
pub fn measure_contents(dir: &Path, older_than: Option<SystemTime>) -> Tally {
    let Ok(rd) = fs::read_dir(dir) else {
        return Tally::default();
    };
    let entries: Vec<_> = rd.flatten().collect();
    if holds_project(dir, &entries) {
        return Tally::default();
    }
    entries
        .par_iter()
        .map(|entry| {
            let path = entry.path();
            let Ok(md) = entry.metadata() else {
                return Tally::default();
            };
            if is_reparse_point(&md) || is_excluded_or_protected(&path) {
                return Tally::default();
            }
            if md.is_dir() {
                let inner = measure_contents(&path, older_than);
                Tally { dirs: inner.dirs + u64::from(is_old(&md, older_than)), ..inner }
            } else if is_old(&md, older_than) {
                Tally { bytes: md.len(), files: 1, ..Tally::default() }
            } else {
                Tally::default()
            }
        })
        .sum()
}

#[cfg(test)]
pub mod test_tree {
    use super::*;

    /// Cây thư mục tạm cho bài kiểm, tự xóa khi xong.
    pub struct TempTree(pub PathBuf);

    impl TempTree {
        pub fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let root = std::env::temp_dir().join(format!("syssweep_xoa_{tag}_{nanos}"));
            fs::create_dir_all(&root).unwrap();
            Self(real_path(&root).unwrap())
        }

        pub fn file(&self, rel: &str, age_hours: u64) -> PathBuf {
            let p = self.0.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, b"noi dung").unwrap();
            self.age(rel, age_hours);
            p
        }

        pub fn age(&self, rel: &str, hours: u64) {
            let t = SystemTime::now() - Duration::from_secs(hours * 3600);
            let times = {
                use std::os::windows::fs::FileTimesExt;
                fs::FileTimes::new().set_modified(t).set_created(t)
            };
            OpenOptions::new()
                .access_mode(0x0100) // FILE_WRITE_ATTRIBUTES
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
                .open(self.0.join(rel))
                .unwrap()
                .set_times(times)
                .unwrap();
        }

        pub fn junction(&self, rel: &str, target: &Path) -> PathBuf {
            let link = self.0.join(rel);
            let ok = std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .arg(&link)
                .arg(target)
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "tạo junction");
            link
        }
    }

    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use super::test_tree::TempTree;

    #[test]
    fn test_recent_file_deep_inside_old_folder_survives() {
        let t = TempTree::new("tuoi");
        let old = t.file(r"viec\sau\cu.log", 72);
        let fresh = t.file(r"viec\sau\moi.log", 1);
        let done = t.file(r"xong\a.log", 72);
        for d in [r"viec\sau", "viec", "xong"] {
            t.age(d, 72);
        }
        let opts = DeleteOptions::new(true, 24);
        let measured = measure_contents(&t.0, opts.older_than);
        let r = clean_contents(&t.0, opts);
        assert_eq!((measured.files, measured.bytes), (r.files, r.bytes));
        assert_eq!((r.files, r.skipped), (2, 0));
        assert!(!old.exists() && fresh.exists());
        assert!(!done.parent().unwrap().exists(), "thư mục cũ đã trống thì xóa luôn");
        assert!(t.0.exists());
    }

    #[test]
    fn test_just_extracted_file_with_old_modified_date_is_recent() {
        let t = TempTree::new("giainen");
        let p = t.file("bo-cai.dll", 0);
        let old = SystemTime::now() - Duration::from_secs(72 * 3600);
        File::options().write(true).open(&p).unwrap().set_modified(old).unwrap();
        clean_contents(&t.0, DeleteOptions::new(true, 24));
        assert!(p.exists());
    }

    #[test]
    fn test_env_file_survives_and_keeps_its_folder() {
        let t = TempTree::new("env");
        let env = t.file(r"du-an\.env", 72);
        t.file(r"du-an\rac.tmp", 72);
        t.age("du-an", 72);
        let r = clean_contents(&t.0, DeleteOptions::new(true, 24));
        assert_eq!((r.files, r.dirs, r.skipped), (1, 0, 1));
        assert!(env.exists());
    }

    #[test]
    fn test_never_deletes_through_junction() {
        let t = TempTree::new("lienket");
        let precious = t.file(r"quy\giu.txt", 72);
        fs::create_dir_all(t.0.join("tam")).unwrap();
        t.junction(r"tam\bay", &t.0.join("quy"));
        let r = clean_contents(&t.0.join("tam"), DeleteOptions::new(true, 0));
        assert_eq!((r.files, r.skipped), (0, 1));
        assert!(precious.exists());

        // Mục đang dọn bị tráo thành junction sau khi đã liệt kê: đường dẫn thật không còn khớp.
        assert!(open_for_delete(&t.0.join(r"tam\bay\giu.txt")).is_none());
        assert!(PinnedDir::open_child(&t.0.join(r"tam\bay"), &t.0).is_none());
        assert!(goes_through_link(&t.0.join(r"tam\bay\giu.txt")));
        assert!(!goes_through_link(&precious));
    }

    #[test]
    fn chosen_folder_goes_completely_with_its_links_and_read_only_files() {
        for permanent in [true, false] {
            let t = TempTree::new("nguyen_thu_muc");
            let precious = t.file(r"quy\giu.txt", 72);
            let read_only = t.file(r"chon\chi-doc.txt", 72);
            let mut mode = fs::metadata(&read_only).unwrap().permissions();
            mode.set_readonly(true);
            fs::set_permissions(&read_only, mode).unwrap();
            t.junction(r"chon\loi-noi", &t.0.join("quy"));
            let r = delete_path(&t.0.join("chon"), permanent);
            assert_eq!((r.files, r.skipped), (1, 0), "permanent={permanent}");
            assert!(!t.0.join("chon").exists());
            assert!(precious.exists());
        }
    }

    #[test]
    fn test_pinned_folder_and_parents_cannot_be_swapped() {
        let t = TempTree::new("giu");
        t.file(r"a\b\c.txt", 1);
        let pin = PinnedDir::open_root(&t.0.join(r"a\b")).unwrap();
        assert!(fs::rename(t.0.join(r"a\b"), t.0.join(r"a\x")).is_err());
        assert!(fs::rename(t.0.join("a"), t.0.join("y")).is_err());
        drop(pin);
        fs::rename(t.0.join("a"), t.0.join("y")).unwrap();
    }

    #[test]
    fn test_detours_to_protected_places_are_blocked() {
        let t = TempTree::new("vong");
        let windows = super::super::windows_dir();
        t.junction("lienket", &windows);
        assert!(is_blocked(&t.0.join(r"lienket\Fonts")));
        assert_eq!(delete_path(&t.0.join(r"lienket\Fonts"), true), Tally::skip());
        let windows = windows.to_string_lossy().replace(r":\", r":\.\");
        assert!(is_blocked(&Path::new(&windows).join("Fonts")));
        assert!(!is_blocked(&t.file("thuong.txt", 1)));
    }

    #[test]
    fn test_locked_file_is_counted_as_skipped() {
        let t = TempTree::new("khoa");
        let p = t.file("dang-dung.log", 72);
        let _lock = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&p).unwrap();
        let r = delete_path(&p, true);
        assert_eq!((r.files, r.skipped), (0, 1));
        assert!(p.exists());
    }

    #[test]
    fn projects_inside_a_cleaned_folder_are_left_untouched() {
        for permanent in [true, false] {
            let t = TempTree::new("giu_du_an");
            let kept = [
                t.file(r"don\kho\.git\HEAD", 96),
                t.file(r"don\kho\node_modules\a\b.js", 96),
                t.file(r"don\sau\hon\ai\AGENTS.md", 96),
                t.file(r"don\sau\hon\ai\ghi-chu.txt", 96),
            ];
            let gone = t.file(r"don\sau\rac.log", 96);
            for dir in [r"don\sau\hon\ai", r"don\sau\hon", r"don\sau", r"don\kho"] {
                t.age(dir, 96);
            }
            let dir = t.0.join("don");
            let opts = DeleteOptions::new(permanent, 24);
            let expected = measure_contents(&dir, opts.older_than);
            let tally = clean_contents(&dir, opts);
            assert!(kept.iter().all(|p| p.exists()), "permanent={permanent}");
            assert!(!gone.exists());
            assert_eq!((tally.files, tally.bytes), (expected.files, expected.bytes));

            // Người dùng chỉ thẳng vào thư mục dự án cũng không xóa được
            assert_eq!(delete_path(&dir.join("kho"), permanent).files, 0);
            assert_eq!(delete_path(&kept[1], permanent).files, 0);
            assert!(kept.iter().all(|p| p.exists()));
        }
    }
}

//! Đọc và sửa tệp SQLite bằng `winsqlite3.dll` có sẵn trong Windows 10 và 11, khỏi kèm thư viện.
//! Nạp lúc cần: máy thiếu tệp này thì chỉ mất chức năng dùng tới nó, ứng dụng vẫn mở được.

use super::to_wide_null;
use std::ffi::{c_char, c_int, c_void, CString};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

const OPEN_READ: c_int = 0x1;
const OPEN_WRITE: c_int = 0x2;
const OPEN_URI: c_int = 0x40;
const OK: c_int = 0;
const ROW: c_int = 100;

struct Api {
    open: unsafe extern "system" fn(*const c_char, *mut *mut c_void, c_int, *const c_char) -> c_int,
    close: unsafe extern "system" fn(*mut c_void) -> c_int,
    exec: unsafe extern "system" fn(*mut c_void, *const c_char, *const c_void, *mut c_void, *mut *mut c_char) -> c_int,
    prepare: unsafe extern "system" fn(*mut c_void, *const c_char, c_int, *mut *mut c_void, *mut *const c_char) -> c_int,
    step: unsafe extern "system" fn(*mut c_void) -> c_int,
    column: unsafe extern "system" fn(*mut c_void, c_int) -> i64,
    finalize: unsafe extern "system" fn(*mut c_void) -> c_int,
}

fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let dll = LoadLibraryExW(to_wide_null("winsqlite3.dll").as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if dll.is_null() {
            return None;
        }
        // SAFETY: chữ ký các hàm theo `winsqlite3.h` trong Windows SDK.
        macro_rules! get {
            ($name:literal) => {
                std::mem::transmute(GetProcAddress(dll, $name.as_ptr().cast())?)
            };
        }
        Some(Api {
            open: get!(c"sqlite3_open_v2"),
            close: get!(c"sqlite3_close"),
            exec: get!(c"sqlite3_exec"),
            prepare: get!(c"sqlite3_prepare_v2"),
            step: get!(c"sqlite3_step"),
            column: get!(c"sqlite3_column_int64"),
            finalize: get!(c"sqlite3_finalize"),
        })
    })
    .as_ref()
}

pub struct Db {
    api: &'static Api,
    handle: *mut c_void,
}

impl Drop for Db {
    /// Giao dịch chưa xong thì SQLite tự bỏ khi đóng.
    fn drop(&mut self) {
        unsafe { (self.api.close)(self.handle) };
    }
}

impl Db {
    /// Chỉ đọc, không khóa và không tạo tệp phụ, nên xem được cả khi trình duyệt đang mở.
    pub fn peek(path: &Path) -> Option<Self> {
        let path = path.to_str()?.replace('\\', "/").replace('%', "%25").replace('?', "%3f").replace('#', "%23");
        Self::open(&format!("file:///{path}?immutable=1"), OPEN_READ | OPEN_URI)
    }

    /// Mở tệp đã có để sửa, không tạo tệp mới.
    pub fn edit(path: &Path) -> Option<Self> {
        Self::open(path.to_str()?, OPEN_WRITE)
    }

    fn open(name: &str, flags: c_int) -> Option<Self> {
        let api = api()?;
        let name = CString::new(name).ok()?;
        let mut db = Self { api, handle: null_mut() };
        let code = unsafe { (api.open)(name.as_ptr(), &mut db.handle, flags, null()) };
        (code == OK).then_some(db)
    }

    /// Số ở cột đầu, hàng đầu của câu hỏi.
    pub fn number(&self, sql: &str) -> Option<i64> {
        let sql = CString::new(sql).ok()?;
        let mut query = null_mut();
        unsafe {
            if (self.api.prepare)(self.handle, sql.as_ptr(), -1, &mut query, null_mut()) != OK {
                return None;
            }
            let found = ((self.api.step)(query) == ROW).then(|| (self.api.column)(query, 0));
            (self.api.finalize)(query);
            found
        }
    }

    pub fn has_table(&self, name: &str) -> bool {
        self.number(&format!("SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = '{name}'")) == Some(1)
    }

    /// Dừng ở câu hỏng đầu tiên và trả mã lỗi của SQLite.
    pub fn run(&self, sql: &str) -> Result<(), i32> {
        let sql = CString::new(sql).map_err(|_| -1)?;
        match unsafe { (self.api.exec)(self.handle, sql.as_ptr(), null(), null_mut(), null_mut()) } {
            OK => Ok(()),
            code => Err(code),
        }
    }

    #[cfg(test)]
    pub fn create(path: &Path) -> Self {
        Self::open(path.to_str().unwrap(), OPEN_WRITE | 0x4).unwrap()
    }
}

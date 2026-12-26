//! Đo CPU và RAM của mọi tiến trình bằng một lệnh của Windows, cùng nguồn với Task Manager, nên
//! đọc được cả tiến trình mà tài khoản thường không mở được.

use crate::{tr, trs};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;
use windows_sys::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessInformation};
use windows_sys::Win32::Foundation::{FILETIME, STATUS_INFO_LENGTH_MISMATCH};
use windows_sys::Win32::System::Threading::GetSystemTimes;

pub struct ProcessUsage {
    pub pid: u32,
    pub name: String,
    pub cpu_percent: f64,
    pub ram_mb: f64,
    /// Số byte đọc và ghi trong khoảng đo, gồm cả ổ đĩa lẫn mạng: Windows chỉ cho số gộp.
    pub io_bytes: u64,
    /// FILETIME, cùng dạng với `ProcessIdentity::started_at`.
    pub started_at: u64,
}

pub struct Sample {
    pub total_percent: f64,
    /// Tốn CPU nhất đứng đầu, rồi tới RAM.
    pub processes: Vec<ProcessUsage>,
}

/// Phần đầu của SYSTEM_PROCESS_INFORMATION trên Windows 64-bit; windows-sys giấu các trường giờ
/// trong `Reserved`.
#[repr(C)]
struct RawProcess {
    next_entry_offset: u32,
    thread_count: u32,
    _private: [u64; 3],
    create_time: i64,
    user_time: i64,
    kernel_time: i64,
    name_bytes: u16,
    _name_capacity: u16,
    name: *const u16,
    _base_priority: i32,
    pid: usize,
    _parent: usize,
    _handles_session: [u32; 2],
    _key: usize,
    _virtual: [usize; 2],
    _page_faults: u32,
    _peak_working_set: usize,
    working_set: usize,
    _quota: [usize; 4],
    _pagefile: [usize; 3],
    _operations: [i64; 3],
    read_bytes: i64,
    write_bytes: i64,
}

struct Reading {
    name: String,
    created: u64,
    /// Thời gian CPU đã dùng, đơn vị 100 nano giây.
    cpu: u64,
    working_set: u64,
    io: u64,
}

/// Số cộng dồn tại một thời điểm; so hai lần đọc mới ra mức dùng.
pub struct Snapshot {
    times: (u64, u64),
    processes: HashMap<u32, Reading>,
}

fn read_processes() -> Result<HashMap<u32, Reading>, String> {
    let mut buf: Vec<u64> = vec![0; 128 * 1024];
    for _ in 0..8 {
        let mut needed = 0u32;
        let status = unsafe {
            NtQuerySystemInformation(
                SystemProcessInformation,
                buf.as_mut_ptr().cast(),
                (buf.len() * 8) as u32,
                &mut needed,
            )
        };
        if status == STATUS_INFO_LENGTH_MISMATCH {
            // Danh sách còn dài thêm giữa hai lần gọi, nên chừa dư.
            buf.resize((needed as usize / 8) * 5 / 4 + 1024, 0);
            continue;
        }
        if status < 0 {
            return Err(tr!(
                "Windows không trả danh sách tiến trình (0x{status:08X})",
                "Windows did not return the process list (0x{status:08X})"
            ));
        }
        return Ok(parse(&buf));
    }
    Err(tr!("Danh sách tiến trình thay đổi liên tục, hãy thử lại", "The process list keeps changing. Try again"))
}

fn parse(buf: &[u64]) -> HashMap<u32, Reading> {
    let size = std::mem::size_of_val(buf);
    let base = buf.as_ptr().cast::<u8>();
    let mut found = HashMap::new();
    let mut offset = 0usize;
    while offset + std::mem::size_of::<RawProcess>() <= size {
        // SAFETY: Windows xếp mỗi mục theo bội 8 byte và `offset` luôn nằm trong bộ đệm.
        let raw = unsafe { &*base.add(offset).cast::<RawProcess>() };
        let name = if raw.name.is_null() {
            String::new()
        } else {
            let units = usize::from(raw.name_bytes) / 2;
            // SAFETY: con trỏ tên trỏ vào chính bộ đệm này, dài `name_bytes`.
            String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(raw.name, units) })
        };
        found.insert(
            raw.pid as u32,
            Reading {
                name,
                created: raw.create_time.max(0) as u64,
                cpu: (raw.user_time.max(0) as u64) + (raw.kernel_time.max(0) as u64),
                working_set: raw.working_set as u64,
                io: (raw.read_bytes.max(0) as u64) + (raw.write_bytes.max(0) as u64),
            },
        );
        if raw.next_entry_offset == 0 {
            break;
        }
        offset += raw.next_entry_offset as usize;
    }
    found
}

/// (rảnh, tổng) của cả máy, đơn vị 100 nano giây cộng dồn mọi luồng.
fn system_times() -> Option<(u64, u64)> {
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut idle, mut kernel, mut user) = (zero, zero, zero);
    let ok = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    // Giờ nhân hệ điều hành đã gồm giờ rảnh.
    (ok != 0).then(|| (ticks(idle), ticks(kernel) + ticks(user)))
}

pub(super) fn percent(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        return 0.0;
    }
    (part as f64 / whole as f64 * 1000.0).round().min(1000.0) / 10.0
}

/// (PID, tên có đuôi `.exe`) của mọi tiến trình, trừ tiến trình rảnh của Windows.
pub fn running_processes() -> Result<Vec<(u32, String)>, String> {
    Ok(read_processes()?.into_iter().filter(|(pid, _)| *pid != 0).map(|(pid, p)| (pid, p.name)).collect())
}

/// RAM của từng tiến trình, tính bằng byte.
pub(crate) fn ram_by_pid() -> HashMap<u32, u64> {
    read_processes().map(|all| all.into_iter().map(|(pid, p)| (pid, p.working_set)).collect()).unwrap_or_default()
}

/// Phần trăm CPU cả máy đang dùng, đo trong khoảng `over`.
pub fn total_percent(over: Duration) -> Option<f64> {
    let before = system_times()?;
    std::thread::sleep(over);
    let after = system_times()?;
    let whole = after.1.saturating_sub(before.1);
    Some(percent(whole.saturating_sub(after.0.saturating_sub(before.0)), whole))
}

/// Phần trăm CPU từ lần gọi trước tới giờ; dành cho biểu đồ hỏi đều đặn nên không phải chờ.
pub fn percent_since_last() -> Option<f64> {
    static LAST: Mutex<Option<(u64, u64)>> = Mutex::new(None);
    let mut last = LAST.lock().ok()?;
    let now = system_times()?;
    let before = last.replace(now);
    drop(last);
    let whole = now.1.saturating_sub(before.map_or(now.1, |b| b.1));
    // Lần đầu, hoặc hai lần hỏi sát nhau quá thì tỉ lệ không có nghĩa.
    if whole < 1_000_000 {
        return total_percent(Duration::from_millis(200));
    }
    let idle = now.0.saturating_sub(before?.0);
    Some(percent(whole.saturating_sub(idle), whole))
}

pub fn snapshot() -> Result<Snapshot, String> {
    let times = system_times().ok_or(trs!("Windows không trả thời gian CPU", "Windows did not return CPU times"))?;
    Ok(Snapshot { times, processes: read_processes()? })
}

pub fn sample(over: Duration) -> Result<Sample, String> {
    let before = snapshot()?;
    std::thread::sleep(over);
    Ok(compare(&before, &snapshot()?))
}

/// Mức dùng của từng tiến trình giữa hai lần đọc.
pub fn compare(before: &Snapshot, after: &Snapshot) -> Sample {
    // Lấy chính tổng thời gian của mọi luồng làm mẫu số, nên không lệch dù máy đang bận.
    let whole = after.times.1.saturating_sub(before.times.1);
    let idle = after.times.0.saturating_sub(before.times.0);
    let mut processes: Vec<ProcessUsage> = after
        .processes
        .iter()
        .filter(|(pid, _)| **pid != 0)
        .map(|(&pid, now)| {
            let (used, io_bytes) = before
                .processes
                .get(&pid)
                .filter(|b| b.created == now.created)
                .map_or((0, 0), |b| (now.cpu.saturating_sub(b.cpu), now.io.saturating_sub(b.io)));
            let name = now.name.strip_suffix(".exe").unwrap_or(&now.name).to_string();
            ProcessUsage {
                pid,
                name,
                cpu_percent: percent(used, whole),
                ram_mb: (now.working_set as f64 / 104_857.6).round() / 10.0,
                io_bytes,
                started_at: now.created,
            }
        })
        .collect();
    processes.sort_by(|a, b| {
        b.cpu_percent.total_cmp(&a.cpu_percent).then_with(|| b.ram_mb.total_cmp(&a.ram_mb))
    });

    Sample { total_percent: percent(whole.saturating_sub(idle), whole), processes }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_busy_thread_shows_up_as_one_core() {
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = stop.clone();
        let worker = std::thread::spawn(move || {
            let mut n = 0u64;
            while !flag.load(std::sync::atomic::Ordering::Relaxed) {
                n = std::hint::black_box(n.wrapping_add(1));
            }
        });
        let s = sample(Duration::from_millis(500)).unwrap();
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        worker.join().unwrap();

        let me = s.processes.iter().find(|p| p.pid == std::process::id()).expect("thấy chính mình");
        let threads = me.cpu_percent / 100.0 * f64::from(crate::optimizer::logical_processor_count());
        assert!(threads > 0.3, "luồng bận chỉ đo được {threads}");
        assert!(me.ram_mb > 1.0 && me.name.starts_with("syssweep_lib"));
        let id = crate::optimizer::process::process_identity(me.pid).unwrap();
        assert_eq!(id.started_at, me.started_at.to_string());
        assert!(s.processes.iter().any(|p| p.name == "csrss" && p.ram_mb > 0.0), "đọc được cả tiến trình hệ thống");
        assert!((0.0..=100.0).contains(&s.total_percent));
        assert!((0.0..=100.0).contains(&total_percent(Duration::from_millis(50)).unwrap()));
        for _ in 0..2 {
            assert!((0.0..=100.0).contains(&percent_since_last().unwrap()));
        }
    }
}

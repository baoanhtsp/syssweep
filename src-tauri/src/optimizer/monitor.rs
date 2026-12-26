//! Đo trực tiếp cho trang Theo dõi máy. Giao diện hỏi mỗi giây một lần và chỉ khi trang đang ở trước
//! mắt; mỗi lần hỏi trả mức dùng từ lần trước tới giờ nên không phải chờ.
//!
//! Nhiệt độ chỉ có khi chính Windows cho đọc. Nhiệt độ CPU thường cần driver riêng nên đa số máy không có.

use super::cpu::{self, percent, running_processes, Snapshot};
use super::process::{
    classify_core_process, is_windows_owned_path, own_webview_pids, process_identity, CoreProcess, HandleGuard,
};
use super::read_ram_usage_gb;
use crate::util::work::is_work_related;
use crate::util::{ensure_exclusions_ready, from_wide_slice, is_excluded_path, to_wide_null, windows_dir};
use crate::{tr, trs};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows_sys::Wdk::Graphics::Direct3D::{
    D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo, D3DKMT_ADAPTERREGISTRYINFO, D3DKMT_ADAPTERTYPE,
    D3DKMT_ADAPTER_PERFDATA, D3DKMT_CLOSEADAPTER, D3DKMT_OPENADAPTERFROMLUID, D3DKMT_QUERYADAPTERINFO,
    D3DKMT_SEGMENTSIZEINFO, KMTQAITYPE_ADAPTERPERFDATA, KMTQAITYPE_ADAPTERREGISTRYINFO, KMTQAITYPE_ADAPTERTYPE,
    KMTQAITYPE_GETSEGMENTSIZE, KMTQUERYADAPTERINFOTYPE,
};
use windows_sys::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessorPerformanceInformation};
use windows_sys::Win32::Foundation::{INVALID_HANDLE_VALUE, LUID};
use windows_sys::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2};
use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows_sys::Win32::System::Ioctl::{
    PropertyStandardQuery, StorageDeviceTemperatureProperty, IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_PROPERTY_QUERY,
    STORAGE_TEMPERATURE_DATA_DESCRIPTOR,
};
use windows_sys::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW, PDH_FMT_COUNTERVALUE_ITEM_W,
    PDH_FMT_DOUBLE,
};
use windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA};
use windows_sys::Win32::System::WindowsProgramming::SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION;
use windows_sys::Win32::System::IO::DeviceIoControl;

/// Rời trang lâu hơn mốc này thì bỏ số cũ và đo lại từ đầu, kẻo ra mức trung bình của cả quãng vắng.
const STALE: Duration = Duration::from_secs(5);
const FIRST_WAIT: Duration = Duration::from_millis(300);
/// Hỏi nhiệt độ ổ đĩa là đánh thức ổ, nên hỏi thưa.
const DRIVE_TEMPERATURE_EVERY: Duration = Duration::from_secs(10);
/// Số phần mềm đứng đầu theo từng cách xếp.
const TOP: usize = 10;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorReading {
    pub cpu_percent: f64,
    pub cores: Vec<f64>,
    pub ram_used_gb: f64,
    pub ram_total_gb: f64,
    /// `None` khi Windows không cho đo ổ đĩa.
    pub disks: Option<Vec<Flow>>,
    pub networks: Vec<Flow>,
    pub gpus: Vec<Gpu>,
    pub temperatures: Vec<Temperature>,
    pub processes: Vec<AppLoad>,
}

/// Tốc độ hai chiều, byte mỗi giây. Ổ đĩa: đọc và ghi. Mạng: tải về và gửi đi.
#[derive(Debug, Clone, Serialize)]
pub struct Flow {
    pub name: String,
    pub incoming: f64,
    pub outgoing: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gpu {
    pub name: String,
    pub percent: f64,
    pub memory_used: f64,
    /// `None` với card dùng chung RAM của máy.
    pub memory_total: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Temperature {
    pub name: String,
    pub celsius: f64,
}

/// Mọi tiến trình cùng tên gộp thành một dòng.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppLoad {
    pub name: String,
    pub count: u32,
    pub cpu_percent: f64,
    pub ram_mb: f64,
    pub io_bytes: f64,
}

struct Counters {
    query: isize,
    disk_read: Option<isize>,
    disk_write: Option<isize>,
    gpu_engine: Option<isize>,
    gpu_dedicated: Option<isize>,
    gpu_shared: Option<isize>,
    thermal: Option<isize>,
}

struct Baseline {
    at: Instant,
    processes: Snapshot,
    /// (rảnh, tổng) của từng nhân.
    cores: Vec<(u64, u64)>,
    /// Mã card mạng → (đã nhận, đã gửi).
    networks: HashMap<u64, (u64, u64)>,
}

#[derive(Default)]
struct State {
    counters: Option<Counters>,
    before: Option<Baseline>,
    /// Card đồ họa đã nhận ra; `None` là card giả lập bằng phần mềm.
    gpus: HashMap<(i32, u32), Option<GpuInfo>>,
    drives: Option<(Instant, Vec<Temperature>)>,
    /// Số đầu tiên của từng cảm biến bo mạch. Nhiều máy trả mãi một số cố định, nên chỉ hiện khi số đã đổi.
    first_thermal: HashMap<String, f64>,
}

#[derive(Clone)]
struct GpuInfo {
    name: String,
    dedicated: f64,
}

// ==================== Bộ đếm của Windows ====================

impl Counters {
    fn open() -> Option<Self> {
        let mut query = 0isize;
        if unsafe { PdhOpenQueryW(null(), 0, &mut query) } != 0 {
            return None;
        }
        let add = |path: &str| {
            let mut counter = 0isize;
            let code = unsafe { PdhAddEnglishCounterW(query, to_wide_null(path).as_ptr(), 0, &mut counter) };
            (code == 0).then_some(counter)
        };
        Some(Self {
            query,
            disk_read: add(r"\PhysicalDisk(*)\Disk Read Bytes/sec"),
            disk_write: add(r"\PhysicalDisk(*)\Disk Write Bytes/sec"),
            gpu_engine: add(r"\GPU Engine(*)\Utilization Percentage"),
            gpu_dedicated: add(r"\GPU Adapter Memory(*)\Dedicated Usage"),
            gpu_shared: add(r"\GPU Adapter Memory(*)\Shared Usage"),
            thermal: add(r"\Thermal Zone Information(*)\Temperature"),
        })
    }

    fn collect(&self) {
        unsafe { PdhCollectQueryData(self.query) };
    }
}

/// (tên, giá trị) của mọi phần thuộc một bộ đếm.
fn values(counter: Option<isize>) -> Vec<(String, f64)> {
    let Some(counter) = counter else { return Vec::new() };
    let (mut bytes, mut count) = (0u32, 0u32);
    // Lần đầu chỉ để hỏi cỡ
    unsafe { PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, null_mut()) };
    if bytes == 0 {
        return Vec::new();
    }
    let mut buf = vec![0u64; bytes as usize / 8 + 1];
    let items: *mut PDH_FMT_COUNTERVALUE_ITEM_W = buf.as_mut_ptr().cast();
    if unsafe { PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, items) } != 0 {
        return Vec::new();
    }
    // SAFETY: Windows vừa ghi `count` mục vào `buf`, tên nằm ngay sau các mục trong cùng bộ đệm.
    unsafe { std::slice::from_raw_parts(items, count as usize) }
        .iter()
        // 0 và 1 là số hợp lệ; mã khác là phần vừa mới xuất hiện, chưa đủ hai lần đo
        .filter(|item| item.FmtValue.CStatus <= 1)
        .map(|item| unsafe {
            let len = (0..).take_while(|&i| *item.szName.add(i) != 0).count();
            (String::from_utf16_lossy(std::slice::from_raw_parts(item.szName, len)), item.FmtValue.Anonymous.doubleValue)
        })
        .collect()
}

/// `luid_0x00000000_0x0000D3A1_phys_0_eng_3...` → mã card.
fn luid_of(instance: &str) -> Option<(i32, u32)> {
    let mut parts = instance.split_once("luid_")?.1.split('_');
    let mut hex = || u32::from_str_radix(parts.next()?.strip_prefix("0x")?, 16).ok();
    Some((hex()? as i32, hex()?))
}

/// Mức bận của từng card: bộ phận nào bận nhất thì lấy số đó, như Task Manager.
fn gpu_load(engines: &[(String, f64)]) -> HashMap<(i32, u32), f64> {
    let mut by_engine: HashMap<(&str, (i32, u32)), f64> = HashMap::new();
    for (instance, value) in engines {
        // Bỏ phần `pid_..._` để cộng mọi tiến trình dùng chung một bộ phận
        let Some((luid, at)) = luid_of(instance).zip(instance.find("luid_")) else { continue };
        *by_engine.entry((&instance[at..], luid)).or_default() += value;
    }
    let mut load: HashMap<(i32, u32), f64> = HashMap::new();
    for ((_, luid), value) in by_engine {
        let top = load.entry(luid).or_default();
        *top = top.max(value.min(100.0));
    }
    load
}

fn by_gpu(memory: Vec<(String, f64)>) -> HashMap<(i32, u32), f64> {
    let mut found = HashMap::new();
    for (instance, value) in memory {
        if let Some(luid) = luid_of(&instance) {
            *found.entry(luid).or_default() += value;
        }
    }
    found
}

/// Mở card theo mã để hỏi driver, tự đóng khi xong.
struct Adapter(u32);

impl Drop for Adapter {
    fn drop(&mut self) {
        unsafe { D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: self.0 }) };
    }
}

impl Adapter {
    fn open(luid: (i32, u32)) -> Option<Self> {
        let mut request = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: LUID { LowPart: luid.1, HighPart: luid.0 }, hAdapter: 0 };
        (unsafe { D3DKMTOpenAdapterFromLuid(&mut request) } >= 0).then_some(Self(request.hAdapter))
    }

    /// # Safety
    /// `T` phải đúng là cấu trúc Windows quy định cho `kind`.
    unsafe fn ask<T>(&self, kind: KMTQUERYADAPTERINFOTYPE) -> Option<T> {
        let mut data: T = zeroed();
        let mut request = D3DKMT_QUERYADAPTERINFO {
            hAdapter: self.0,
            Type: kind,
            pPrivateDriverData: (&mut data as *mut T).cast::<c_void>(),
            PrivateDriverDataSize: size_of::<T>() as u32,
        };
        (D3DKMTQueryAdapterInfo(&mut request) >= 0).then_some(data)
    }

    fn info(&self) -> Option<GpuInfo> {
        const SOFTWARE: u32 = 1 << 2;
        unsafe {
            let kind: D3DKMT_ADAPTERTYPE = self.ask(KMTQAITYPE_ADAPTERTYPE)?;
            if kind.Anonymous.Value & SOFTWARE != 0 {
                return None;
            }
            let names: D3DKMT_ADAPTERREGISTRYINFO = self.ask(KMTQAITYPE_ADAPTERREGISTRYINFO)?;
            let memory: D3DKMT_SEGMENTSIZEINFO = self.ask(KMTQAITYPE_GETSEGMENTSIZE)?;
            Some(GpuInfo { name: from_wide_slice(&names.AdapterString), dedicated: memory.DedicatedVideoMemorySize as f64 })
        }
    }

    /// Độ C; driver cũ không trả thì là 0.
    fn temperature(&self) -> Option<f64> {
        let data: D3DKMT_ADAPTER_PERFDATA = unsafe { self.ask(KMTQAITYPE_ADAPTERPERFDATA)? };
        believable(f64::from(data.Temperature) / 10.0)
    }
}

fn believable(celsius: f64) -> Option<f64> {
    (1.0..=125.0).contains(&celsius).then_some(celsius)
}

fn read_gpus(state: &mut State, engines: &[(String, f64)], dedicated: Vec<(String, f64)>, shared: Vec<(String, f64)>) -> (Vec<Gpu>, Vec<Temperature>) {
    let (load, dedicated, shared) = (gpu_load(engines), by_gpu(dedicated), by_gpu(shared));
    let mut luids: Vec<_> = dedicated.keys().copied().collect();
    luids.sort_unstable();
    let (mut gpus, mut heat) = (Vec::new(), Vec::new());
    for luid in luids {
        let info = state.gpus.entry(luid).or_insert_with(|| Adapter::open(luid)?.info());
        let Some(info) = info else { continue };
        // Card dùng chung RAM chỉ khai một mẩu bộ nhớ riêng, so với mẩu đó thì lúc nào cũng "đầy"
        let own_memory = info.dedicated >= 1024.0 * 1024.0 * 1024.0;
        let of = |map: &HashMap<_, f64>| map.get(&luid).copied().unwrap_or_default();
        gpus.push(Gpu {
            name: info.name.clone(),
            percent: (of(&load) * 10.0).round() / 10.0,
            memory_used: if own_memory { of(&dedicated) } else { of(&dedicated) + of(&shared) },
            memory_total: own_memory.then_some(info.dedicated),
        });
        if let Some(celsius) = Adapter::open(luid).and_then(|a| a.temperature()) {
            heat.push(Temperature { name: info.name.clone(), celsius });
        }
    }
    (gpus, heat)
}

// ==================== Nhân CPU, mạng, ổ đĩa ====================

fn core_times() -> Vec<(u64, u64)> {
    let mut buf: Vec<SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION> = vec![unsafe { zeroed() }; 256];
    let mut used = 0u32;
    let size = std::mem::size_of_val(buf.as_slice()) as u32;
    let status = unsafe { NtQuerySystemInformation(SystemProcessorPerformanceInformation, buf.as_mut_ptr().cast(), size, &mut used) };
    if status < 0 {
        return Vec::new();
    }
    buf.truncate(used as usize / size_of::<SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION>());
    // Giờ nhân hệ điều hành đã gồm giờ rảnh
    buf.iter().map(|c| (c.IdleTime as u64, (c.KernelTime + c.UserTime) as u64)).collect()
}

struct Card {
    id: u64,
    name: String,
    received: u64,
    sent: u64,
}

/// Card mạng thật đang nối. Lớp lọc và mạng ảo (VPN) đi qua chính card thật, tính vào là đếm hai lần.
fn network_cards() -> Vec<Card> {
    const HARDWARE: u8 = 1;
    let mut table = null_mut();
    if unsafe { GetIfTable2(&mut table) } != 0 {
        return Vec::new();
    }
    // SAFETY: bảng có `NumEntries` hàng, còn sống tới `FreeMibTable`.
    unsafe {
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        let cards = rows
            .iter()
            .filter(|r| r.InterfaceAndOperStatusFlags._bitfield & HARDWARE != 0 && r.OperStatus == IfOperStatusUp)
            .map(|r| Card { id: r.InterfaceLuid.Value, name: from_wide_slice(&r.Alias), received: r.InOctets, sent: r.OutOctets })
            .collect();
        FreeMibTable(table.cast());
        cards
    }
}

/// "0 C: D:" → (số ổ, tên cho người đọc)
fn disk_name(instance: &str) -> Option<(u32, String)> {
    let (index, letters) = instance.split_once(' ').unwrap_or((instance, ""));
    let index = index.parse().ok()?;
    Some((index, if letters.is_empty() { tr!("Ổ số {index}", "Disk {index}") } else { tr!("Ổ {letters}", "Drive {letters}") }))
}

fn drive_temperature(index: u32) -> Option<f64> {
    unsafe {
        // Quyền truy cập 0: chỉ hỏi thông tin, không đọc dữ liệu nên không cần Admin
        let path = to_wide_null(&format!(r"\\.\PhysicalDrive{index}"));
        let drive = CreateFileW(path.as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut());
        if drive == INVALID_HANDLE_VALUE {
            return None;
        }
        let drive = HandleGuard(drive);
        let query = STORAGE_PROPERTY_QUERY {
            PropertyId: StorageDeviceTemperatureProperty,
            QueryType: PropertyStandardQuery,
            AdditionalParameters: [0],
        };
        let mut buf = [0u64; 64];
        let mut got = 0u32;
        let ok = DeviceIoControl(
            drive.0,
            IOCTL_STORAGE_QUERY_PROPERTY,
            (&query as *const STORAGE_PROPERTY_QUERY).cast(),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            buf.as_mut_ptr().cast(),
            size_of_val(&buf) as u32,
            &mut got,
            null_mut(),
        );
        if ok == 0 || (got as usize) < size_of::<STORAGE_TEMPERATURE_DATA_DESCRIPTOR>() {
            return None;
        }
        let data = &*buf.as_ptr().cast::<STORAGE_TEMPERATURE_DATA_DESCRIPTOR>();
        (data.InfoCount > 0).then(|| f64::from(data.TemperatureInfo[0].Temperature)).and_then(believable)
    }
}

/// Cảm biến bo mạch: chỉ tin khi số có đổi.
fn board_heat(first: &mut HashMap<String, f64>, readings: Vec<(String, f64)>) -> Vec<Temperature> {
    readings
        .into_iter()
        .filter_map(|(name, kelvin)| {
            let start = *first.entry(name.clone()).or_insert(kelvin);
            // Đã đổi một lần thì nhớ luôn, kẻo số quay về chỗ cũ là biến mất
            if start != kelvin {
                first.insert(name, f64::NAN);
            }
            let celsius = believable((kelvin - 273.15).round()).filter(|_| start != kelvin)?;
            Some(Temperature { name: trs!("Bo mạch", "Mainboard").to_string(), celsius })
        })
        .collect()
}

// ==================== Một lần đo ====================

impl Baseline {
    fn take() -> Result<(Self, Vec<Card>), String> {
        let cards = network_cards();
        let networks = cards.iter().map(|c| (c.id, (c.received, c.sent))).collect();
        Ok((Self { at: Instant::now(), processes: cpu::snapshot()?, cores: core_times(), networks }, cards))
    }
}

/// Phần mềm đứng đầu theo CPU, RAM hoặc đọc ghi, gộp theo tên.
fn top_apps(processes: Vec<cpu::ProcessUsage>, seconds: f64) -> Vec<AppLoad> {
    let mut by_name: HashMap<String, AppLoad> = HashMap::new();
    for p in processes {
        let app = by_name.entry(p.name.to_lowercase()).or_insert_with(|| AppLoad { name: p.name, ..AppLoad::default() });
        app.count += 1;
        app.cpu_percent += p.cpu_percent;
        app.ram_mb += p.ram_mb;
        app.io_bytes += p.io_bytes as f64 / seconds;
    }
    let mut apps: Vec<AppLoad> = by_name.into_values().collect();
    let mut keep = HashSet::new();
    for key in [|a: &AppLoad| a.cpu_percent, |a: &AppLoad| a.ram_mb, |a: &AppLoad| a.io_bytes] {
        apps.sort_by(|a, b| key(b).total_cmp(&key(a)));
        keep.extend(apps.iter().take(TOP).map(|a| a.name.clone()));
    }
    apps.retain(|a| keep.contains(&a.name));
    apps
}

fn measure(state: &mut State) -> Result<MonitorReading, String> {
    if state.counters.is_none() {
        state.counters = Counters::open();
    }
    if state.before.as_ref().is_none_or(|b| b.at.elapsed() > STALE) {
        if let Some(c) = &state.counters {
            c.collect();
        }
        state.before = Some(Baseline::take()?.0);
        std::thread::sleep(FIRST_WAIT);
    }
    let read = |pick: fn(&Counters) -> Option<isize>| state.counters.as_ref().map(|c| values(pick(c))).unwrap_or_default();
    if let Some(c) = &state.counters {
        c.collect();
    }
    let (disk_read, disk_write) = (read(|c| c.disk_read), read(|c| c.disk_write));
    let (engines, dedicated, shared) = (read(|c| c.gpu_engine), read(|c| c.gpu_dedicated), read(|c| c.gpu_shared));
    let thermal = read(|c| c.thermal);

    let (now, cards) = Baseline::take()?;
    let before = state.before.take().ok_or("")?;
    let seconds = now.at.duration_since(before.at).as_secs_f64().max(0.05);

    let written: HashMap<String, f64> = disk_write.into_iter().collect();
    let mut disks: Vec<(u32, Flow)> = disk_read
        .into_iter()
        .filter_map(|(instance, incoming)| {
            let (index, name) = disk_name(&instance)?;
            Some((index, Flow { name, incoming, outgoing: written.get(&instance).copied().unwrap_or_default() }))
        })
        .collect();
    disks.sort_by_key(|(index, _)| *index);

    let (gpus, mut temperatures) = read_gpus(state, &engines, dedicated, shared);
    if state.drives.as_ref().is_none_or(|(at, _)| at.elapsed() > DRIVE_TEMPERATURE_EVERY) {
        let read = |(index, flow): &(u32, Flow)| Some(Temperature { name: flow.name.clone(), celsius: drive_temperature(*index)? });
        state.drives = Some((Instant::now(), disks.iter().filter_map(read).collect()));
    }
    temperatures.extend(state.drives.iter().flat_map(|(_, list)| list.clone()));
    temperatures.extend(board_heat(&mut state.first_thermal, thermal));

    let sample = cpu::compare(&before.processes, &now.processes);
    let (ram_used_gb, ram_total_gb) = read_ram_usage_gb();
    let reading = MonitorReading {
        cpu_percent: sample.total_percent,
        cores: before
            .cores
            .iter()
            .zip(&now.cores)
            .map(|(b, n)| {
                let whole = n.1.saturating_sub(b.1);
                percent(whole.saturating_sub(n.0.saturating_sub(b.0)), whole)
            })
            .collect(),
        ram_used_gb,
        ram_total_gb,
        disks: Some(disks.into_iter().map(|(_, flow)| flow).collect::<Vec<_>>()).filter(|d| !d.is_empty()),
        networks: cards
            .into_iter()
            .map(|c| {
                let (received, sent) = before.networks.get(&c.id).copied().unwrap_or((c.received, c.sent));
                let rate = |now: u64, before: u64| now.saturating_sub(before) as f64 / seconds;
                Flow { name: c.name, incoming: rate(c.received, received), outgoing: rate(c.sent, sent) }
            })
            .collect(),
        gpus,
        temperatures,
        processes: top_apps(sample.processes, seconds),
    };
    state.before = Some(now);
    Ok(reading)
}

pub fn read_monitor() -> Result<MonitorReading, String> {
    static STATE: Mutex<Option<State>> = Mutex::new(None);
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    measure(state.get_or_insert_with(State::default))
}

// ==================== Giải phóng RAM ====================

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FreedMemory {
    pub freed_gb: f64,
    pub count: u32,
}

/// Chỉ đụng phần mềm thường của người dùng: chừa Windows, dự án, công cụ AI và Vùng bảo vệ.
fn may_trim(name: &str, path: &str) -> bool {
    let win_dir = windows_dir();
    !path.is_empty()
        && classify_core_process(name, path, &win_dir) == CoreProcess::No
        && !is_windows_owned_path(path, &win_dir)
        && !is_work_related(name, path)
        && !is_excluded_path(Path::new(path))
}

fn session_of(pid: u32) -> Option<u32> {
    let mut session = 0;
    (unsafe { ProcessIdToSessionId(pid, &mut session) } != 0).then_some(session)
}

fn trim(pid: u32) -> bool {
    unsafe {
        let process = HandleGuard(OpenProcess(PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid));
        !process.0.is_null() && K32EmptyWorkingSet(process.0) != 0
    }
}

pub fn free_memory() -> Result<FreedMemory, String> {
    ensure_exclusions_ready()?;
    let own = std::process::id();
    let webviews = own_webview_pids();
    let session = session_of(own);
    let before = read_ram_usage_gb().0;
    let count = running_processes()?
        .into_iter()
        .filter(|(pid, _)| *pid != own && !webviews.contains(pid) && session_of(*pid) == session)
        .filter(|(pid, name)| process_identity(*pid).is_some_and(|id| may_trim(name, &id.path)))
        .filter(|(pid, _)| trim(*pid))
        .count() as u32;
    Ok(FreedMemory { freed_gb: (before - read_ram_usage_gb().0).max(0.0), count })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_real_hardware_and_stays_cheap() {
        let mut state = State::default();
        measure(&mut state).unwrap();
        let rounds: u32 = std::env::var("DO_THEO_DOI").ok().and_then(|n| n.parse().ok()).unwrap_or(2);
        let started = Instant::now();
        let cost = cpu_seconds();
        let mut busy = Duration::ZERO;
        let mut last = None;
        for _ in 0..rounds {
            std::thread::sleep(Duration::from_millis(if rounds > 2 { 1000 } else { 100 }));
            let at = Instant::now();
            last = Some(measure(&mut state).unwrap());
            busy += at.elapsed();
        }
        let r = last.unwrap();
        println!(
            "{rounds} lần: {:.1} ms mỗi lần, {:.2}% một nhân",
            busy.as_secs_f64() * 1000.0 / f64::from(rounds),
            (cpu_seconds() - cost) / started.elapsed().as_secs_f64() * 100.0
        );
        if rounds > 2 {
            println!("nhân={} ổ={:?} mạng={} card={:?} nhiệt={:?} dòng={}", r.cores.len(), r.disks, r.networks.len(), r.gpus, r.temperatures, r.processes.len());
        }
        assert!((0.0..=100.0).contains(&r.cpu_percent) && r.ram_used_gb > 0.0);
        assert!(!r.cores.is_empty() && r.cores.iter().all(|c| (0.0..=100.0).contains(c)));
        assert!(r.gpus.iter().all(|g| (0.0..=100.0).contains(&g.percent) && !g.name.is_empty()));
        assert!(r.temperatures.iter().all(|t| believable(t.celsius).is_some()));
        assert!((TOP..=TOP * 3).contains(&r.processes.len()));
    }

    /// Thời gian CPU chính tiến trình này đã dùng.
    fn cpu_seconds() -> f64 {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
        unsafe {
            let (mut a, mut b, mut kernel, mut user) = (zeroed(), zeroed(), zeroed(), zeroed());
            GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut kernel, &mut user);
            let ticks = |t: windows_sys::Win32::Foundation::FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
            (ticks(kernel) + ticks(user)) as f64 / 1e7
        }
    }

    #[test]
    fn gpu_load_is_the_busiest_part_not_the_sum() {
        let engine = |pid: u32, n: u32, value: f64| (format!("pid_{pid}_luid_0x00000000_0x0000D3A1_phys_0_eng_{n}_engtype_3D"), value);
        let load = gpu_load(&[engine(1, 0, 30.0), engine(2, 0, 20.0), engine(1, 1, 40.0), ("la".into(), 99.0)]);
        assert_eq!(load, HashMap::from([((0, 0xD3A1), 50.0)]));
        assert_eq!(gpu_load(&[engine(1, 0, 80.0), engine(2, 0, 70.0)])[&(0, 0xD3A1)], 100.0);
    }

    #[test]
    fn a_sensor_that_never_moves_is_not_shown() {
        let mut first = HashMap::new();
        let mut see = |kelvin: f64| board_heat(&mut first, vec![("TZ".into(), kelvin)]).len();
        assert_eq!([see(301.0), see(301.0), see(305.0), see(301.0)], [0, 0, 1, 1]);
    }

    #[test]
    fn only_ordinary_apps_are_trimmed() {
        let win = windows_dir();
        assert!(may_trim("ung-dung.exe", r"C:\Program Files\Ung Dung\ung-dung.exe"));
        assert!(!may_trim("svchost.exe", &win.join(r"System32\svchost.exe").to_string_lossy()));
        assert!(!may_trim("explorer.exe", &win.join("explorer.exe").to_string_lossy()));
        assert!(!may_trim("node.exe", r"C:\Program Files\nodejs\node.exe"));
        assert!(!may_trim("claude.exe", r"C:\Users\a\AppData\Local\AnthropicClaude\claude.exe"));
        assert!(!may_trim("bi-mat.exe", ""), "không đọc được đường dẫn thì chừa");
    }

    #[test]
    fn trimming_works_on_a_process_started_here() {
        let ping = crate::util::system_dir().join("ping.exe");
        let mut child = std::process::Command::new(ping)
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(500));
        let ram = |pid: u32| cpu::ram_by_pid()[&pid];
        let before = ram(child.id());
        let ok = trim(child.id());
        let after = ram(child.id());
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(ok && after < before / 2, "{before} → {after}");
    }

    #[test]
    fn disks_are_named_by_their_letters() {
        assert_eq!(disk_name("0 C: D:").unwrap().0, 0);
        assert!(disk_name("0 C: D:").unwrap().1.ends_with("C: D:"));
        assert!(disk_name("3").is_some());
        assert!(disk_name("_Total").is_none());
    }
}

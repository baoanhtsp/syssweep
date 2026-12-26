//! Docker, ổ ảo WSL và mô hình AI đã tải: những thứ nặng nhất trên máy làm AI mà các phần khác không đụng tới.

use super::store::delete_checked;
use super::{files_in, home, norm, subdirs};
use crate::cleaner::CleanResult;
use crate::optimizer::process::process_tree;
use crate::util::work::work_roots;
use crate::util::{
    ensure_exclusions_ready, ensure_same_account, env_path, is_admin, is_excluded_path, record_clean_history,
    reg_enum_subkeys, reg_open_key, reg_query_string, run_program, system_time_to_iso, to_wide_null,
};
use crate::{tr, trs};
use rayon::prelude::*;
use serde::Serialize;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Storage::Vhd::{
    CompactVirtualDisk, OpenVirtualDisk, COMPACT_VIRTUAL_DISK_FLAG_NONE, OPEN_VIRTUAL_DISK_FLAG_NONE,
    VIRTUAL_DISK_ACCESS_METAOPS, VIRTUAL_STORAGE_TYPE, VIRTUAL_STORAGE_TYPE_DEVICE_VHDX,
    VIRTUAL_STORAGE_TYPE_VENDOR_MICROSOFT,
};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, KEY_READ};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DockerUsage {
    /// "Images" | "Containers" | "Local Volumes" | "Build Cache", đúng tên Docker trả về.
    pub kind: String,
    pub count: String,
    pub size: String,
    pub reclaimable: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DockerReport {
    pub installed: bool,
    pub error: Option<String>,
    pub usage: Vec<DockerUsage>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WslDisk {
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub last_used: String,
    pub locked_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiModel {
    pub name: String,
    pub source: String,
    pub path: String,
    pub size_bytes: u64,
    pub last_used: String,
    pub locked_reason: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiModelsReport {
    pub docker: DockerReport,
    pub wsl: Vec<WslDisk>,
    pub models: Vec<AiModel>,
    pub projects_checked: usize,
    pub duration_ms: u64,
}

// ==================== Docker ====================

fn docker_exe() -> Option<PathBuf> {
    let program_files = env_path("ProgramFiles")?;
    let exe = program_files.join(r"Docker\Docker\resources\bin\docker.exe");
    exe.is_file().then_some(exe)
}

fn parse_docker_usage(text: &str) -> Vec<DockerUsage> {
    text.lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter_map(|v| {
            let get = |key: &str| {
                v.get(key).map(|x| x.as_str().map_or_else(|| x.to_string(), str::to_string)).unwrap_or_default()
            };
            Some(DockerUsage {
                kind: v.get("Type")?.as_str()?.to_string(),
                count: get("TotalCount"),
                size: get("Size"),
                reclaimable: get("Reclaimable"),
            })
        })
        .collect()
}

fn docker_report() -> DockerReport {
    let mut report = DockerReport { installed: false, error: None, usage: Vec::new() };
    let Some(exe) = docker_exe() else { return report };
    report.installed = true;
    let args = ["system", "df", "--format", "{{json .}}"];
    match run_program(&exe, &args, Duration::from_secs(30)) {
        Ok(text) => report.usage = parse_docker_usage(&text),
        Err(_) => {
            report.error = Some(tr!("Docker chưa chạy. Mở Docker Desktop rồi quét lại.", "Docker is not running. Open Docker Desktop and scan again."));
        }
    }
    report
}

/// Chỉ hai thứ Docker tự tạo lại được. Volume và container có thể chứa dữ liệu nên không có ở đây.
pub fn prune_docker(kind: &str) -> Result<String, String> {
    let args: &[&str] = match kind {
        "buildCache" => &["builder", "prune", "--force"],
        "danglingImages" => &["image", "prune", "--force"],
        _ => return Err(tr!("Không có loại dọn '{kind}'", "Unknown cleanup type '{kind}'")),
    };
    let exe = docker_exe().ok_or_else(|| tr!("Máy này chưa cài Docker", "Docker is not installed on this computer"))?;
    let text = run_program(&exe, args, Duration::from_secs(600))
        .map_err(|e| tr!("Docker không dọn được: {e}", "Docker could not clean up: {e}"))?;
    let freed = text.lines().rev().find(|l| l.starts_with("Total")).unwrap_or("Total: 0B");
    let freed = freed.rsplit([':', '\t']).next().unwrap_or("0B").trim();
    Ok(tr!("Docker đã dọn {freed}", "Docker freed {freed}"))
}

// ==================== WSL ====================

const LXSS: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";

fn wsl_is_running() -> bool {
    process_tree().iter().any(|p| {
        ["vmmem", "vmmemwsl", "vmmem.exe", "vmmemwsl.exe", "wslhost.exe"].contains(&p.name.to_lowercase().as_str())
    })
}

fn wsl_disks() -> Vec<WslDisk> {
    let mut disks: Vec<(String, PathBuf)> = Vec::new();
    if let Some(root) = reg_open_key(HKEY_CURRENT_USER, LXSS, KEY_READ) {
        for id in reg_enum_subkeys(root.0) {
            let Some(key) = reg_open_key(HKEY_CURRENT_USER, &format!(r"{LXSS}\{id}"), KEY_READ) else { continue };
            let Some(base) = reg_query_string(key.0, "BasePath") else { continue };
            let file = reg_query_string(key.0, "VhdFileName").unwrap_or_else(|| "ext4.vhdx".to_string());
            let name = reg_query_string(key.0, "DistributionName").unwrap_or(id);
            disks.push((name, PathBuf::from(base.trim_start_matches(r"\\?\")).join(file)));
        }
    }
    if let Some(local) = env_path("LOCALAPPDATA") {
        for file in [r"Docker\wsl\disk\docker_data.vhdx", r"Docker\wsl\data\ext4.vhdx"] {
            disks.push(("Docker Desktop".to_string(), local.join(file)));
        }
    }
    let running = wsl_is_running();
    disks
        .into_iter()
        .filter_map(|(name, path)| {
            let meta = fs::metadata(&path).ok()?;
            Some(WslDisk {
                name,
                path: path.to_string_lossy().to_string(),
                size_bytes: meta.len(),
                last_used: system_time_to_iso(meta.modified().unwrap_or(SystemTime::UNIX_EPOCH)),
                locked_reason: running.then(|| {
                    tr!(
                        "WSL đang chạy. Lưu việc trong đó, đóng Docker Desktop, chạy lệnh wsl --shutdown rồi quét lại.",
                        "WSL is running. Save your work in it, close Docker Desktop, run wsl --shutdown, then scan again."
                    )
                }),
            })
        })
        .collect()
}

struct Disk(HANDLE);

impl Drop for Disk {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// Trả lại cho Windows các khối mà Linux đã báo trống. Không đổi dữ liệu bên trong.
fn compact_vhd(path: &Path) -> Result<(), String> {
    let kind = VIRTUAL_STORAGE_TYPE {
        DeviceId: VIRTUAL_STORAGE_TYPE_DEVICE_VHDX,
        VendorId: VIRTUAL_STORAGE_TYPE_VENDOR_MICROSOFT,
    };
    let wide = to_wide_null(&path.to_string_lossy());
    let mut handle: HANDLE = std::ptr::null_mut();
    let failed = |code: u32| {
        let why = std::io::Error::from_raw_os_error(code as i32);
        tr!("Không thu gọn được ổ này, dữ liệu vẫn nguyên: {why}", "Could not compact this disk; its data is unchanged: {why}")
    };
    // SAFETY: các con trỏ trỏ vào biến sống hết lời gọi; handle đóng khi `disk` hết đời.
    unsafe {
        let code = OpenVirtualDisk(
            &kind,
            wide.as_ptr(),
            VIRTUAL_DISK_ACCESS_METAOPS,
            OPEN_VIRTUAL_DISK_FLAG_NONE,
            std::ptr::null(),
            &mut handle,
        );
        if code != 0 {
            return Err(failed(code));
        }
        let disk = Disk(handle);
        match CompactVirtualDisk(disk.0, COMPACT_VIRTUAL_DISK_FLAG_NONE, std::ptr::null(), std::ptr::null()) {
            0 => Ok(()),
            code => Err(failed(code)),
        }
    }
}

/// Trả số byte ổ đĩa trống thêm.
pub fn compact_wsl_disk(path: String) -> Result<u64, String> {
    ensure_same_account()?;
    let disk = wsl_disks()
        .into_iter()
        .find(|d| d.path == path)
        .ok_or_else(|| tr!("Không còn thấy ổ này, hãy quét lại", "This disk is gone; scan again"))?;
    if let Some(reason) = disk.locked_reason {
        return Err(reason);
    }
    compact_vhd(Path::new(&path))?;
    let after = fs::metadata(&path).map_or(disk.size_bytes, |m| m.len());
    let freed = disk.size_bytes.saturating_sub(after);
    if freed > 0 {
        let title = tr!("Thu gọn ổ ảo WSL {}", "Compacted WSL disk {}", disk.name);
        record_clean_history("wsl_compact", &title, freed, 0, 0, true);
    }
    Ok(freed)
}

// ==================== Mô hình AI ====================

struct Found {
    name: String,
    source: &'static str,
    path: PathBuf,
    /// Chữ mà mã dự án thường dùng để gọi mô hình này.
    keywords: Vec<String>,
}

/// `Systran/faster-whisper-medium` hay được gọi là `faster-whisper`, `faster_whisper`.
fn keywords(id: &str) -> Vec<String> {
    let last = id.rsplit('/').next().unwrap_or(id).to_lowercase();
    let parts: Vec<&str> = last.split('-').collect();
    let family = if parts.len() > 2 { parts[..2].join("-") } else { last.clone() };
    let mut words = BTreeSet::from([id.to_lowercase(), last, family.replace('-', "_"), family]);
    words.retain(|w| w.len() >= 5);
    words.into_iter().collect()
}

fn find_models() -> Result<Vec<Found>, String> {
    let home = home()?;
    let cache = home.join(".cache");
    let mut found = Vec::new();
    let hub = env_path("HF_HUB_CACHE")
        .or_else(|| env_path("HF_HOME").map(|p| p.join("hub")))
        .unwrap_or_else(|| cache.join(r"huggingface\hub"));
    for path in subdirs(&hub) {
        let folder = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        if let Some(id) = folder.strip_prefix("models--").or_else(|| folder.strip_prefix("datasets--")) {
            let name = id.replacen("--", "/", 1);
            found.push(Found { keywords: keywords(&name), name, source: "Hugging Face", path });
        }
    }
    for root in [home.join(r".lmstudio\models"), cache.join(r"lm-studio\models")] {
        for publisher in subdirs(&root) {
            let owner = publisher.file_name().unwrap_or_default().to_string_lossy().to_string();
            for path in subdirs(&publisher) {
                let name = format!("{owner}/{}", path.file_name().unwrap_or_default().to_string_lossy());
                found.push(Found { keywords: keywords(&name), name, source: "LM Studio", path });
            }
        }
    }
    let torch = env_path("TORCH_HOME").unwrap_or_else(|| cache.join("torch")).join(r"hub\checkpoints");
    for entry in fs::read_dir(torch).into_iter().flatten().flatten().filter(|e| e.path().is_file()) {
        let name = entry.file_name().to_string_lossy().to_string();
        let stem = name.split(['-', '.']).next().unwrap_or(&name).to_string();
        found.push(Found { keywords: keywords(&stem), name, source: "PyTorch", path: entry.path() });
    }
    Ok(found)
}

/// (dự án, chữ tìm thấy) trong các tệp git đang theo dõi của mọi dự án đã đăng ký.
/// Lỗi là câu nói dự án nào không dò được: khi đó không biết mô hình nào còn dùng.
fn mentions(roots: &[PathBuf], words: &BTreeSet<String>) -> Result<Vec<(String, String)>, String> {
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let found: Vec<Vec<(String, String)>> = roots
        .par_iter()
        .filter(|r| r.join(".git").exists())
        .map(|root| {
            let folder = root.to_string_lossy().to_string();
            let mut args = vec!["-C", &folder, "grep", "-h", "-o", "-i", "-I", "-F"];
            for word in words {
                args.extend(["-e", word]);
            }
            let name = root.file_name().unwrap_or_default().to_string_lossy().to_string();
            let text = match run_program(Path::new("git.exe"), &args, Duration::from_secs(20)) {
                Ok(text) => text,
                // `git grep` không thấy gì cũng thoát bằng mã lỗi, nhưng không in câu nào
                Err(e) if e.is_empty() => String::new(),
                Err(_) => {
                    return Err(tr!(
                        "Chưa dò được dự án {name} có dùng không nên chưa cho xóa",
                        "Kept because project {name} could not be checked"
                    ))
                }
            };
            let hits: BTreeSet<String> = text.lines().map(|l| l.trim().to_lowercase()).collect();
            Ok(hits.into_iter().map(|w| (name.clone(), w)).collect())
        })
        .collect::<Result<_, String>>()?;
    Ok(found.into_iter().flatten().collect())
}

fn lock_reason(model: &Found, mentions: &Result<Vec<(String, String)>, String>) -> Option<String> {
    if is_excluded_path(&model.path) {
        return Some(trs!("Nằm trong Vùng bảo vệ", "In Protected Folders").to_string());
    }
    let mentions = match mentions {
        Ok(mentions) => mentions,
        Err(reason) => return Some(reason.clone()),
    };
    let users: BTreeSet<&str> =
        mentions.iter().filter(|(_, w)| model.keywords.contains(w)).map(|(p, _)| p.as_str()).collect();
    let users = users.into_iter().collect::<Vec<_>>().join(", ");
    (!users.is_empty()).then(|| tr!("Dự án có nhắc tới: {users}", "Mentioned by: {users}"))
}

fn models_with_locks() -> Result<(Vec<(Found, Option<String>)>, usize), String> {
    let found = find_models()?;
    let roots = work_roots()?.projects;
    let words: BTreeSet<String> = found.iter().flat_map(|m| m.keywords.iter().cloned()).collect();
    // `git` tìm theo PATH của người dùng nên không gọi khi đang có quyền quản trị
    let mentions = if is_admin() {
        Err(tr!(
            "Đang có quyền Admin nên không kiểm được dự án nào dùng. Mở SysSweep bình thường để kiểm.",
            "Running as administrator, so project use can't be checked. Open SysSweep normally to check."
        ))
    } else {
        mentions(&roots, &words)
    };
    let list = found
        .into_iter()
        .map(|m| {
            let lock = lock_reason(&m, &mentions);
            (m, lock)
        })
        .collect();
    Ok((list, roots.len()))
}

/// Mô hình Ollama dùng chung các khối nên chỉ hiện; xóa phải qua `ollama rm`.
fn ollama_models() -> Vec<AiModel> {
    let Some(root) = env_path("OLLAMA_MODELS").or_else(|| Some(home().ok()?.join(r".ollama\models"))) else {
        return Vec::new();
    };
    let manifests = root.join("manifests");
    files_in(&manifests, &|_| true)
        .into_iter()
        .filter_map(|f| {
            let json: serde_json::Value = serde_json::from_str(&fs::read_to_string(&f.path).ok()?).ok()?;
            let size = |v: &serde_json::Value| v.get("size").and_then(serde_json::Value::as_u64).unwrap_or(0);
            let layers = json.get("layers")?.as_array()?;
            let tag = f.path.file_name()?.to_string_lossy().to_string();
            let name = format!("{}:{tag}", f.path.parent()?.file_name()?.to_string_lossy());
            Some(AiModel {
                source: "Ollama".to_string(),
                path: f.path.to_string_lossy().to_string(),
                size_bytes: layers.iter().map(size).sum::<u64>() + json.get("config").map_or(0, size),
                last_used: system_time_to_iso(f.meta.modified().ok()?),
                locked_reason: Some(tr!("Xóa bằng lệnh: ollama rm {name}", "Remove it with: ollama rm {name}")),
                note: None,
                name,
            })
        })
        .collect()
}

pub fn scan_ai_models() -> Result<AiModelsReport, String> {
    let started = Instant::now();
    ensure_same_account()?;
    ensure_exclusions_ready()?;
    let (docker, (wsl, models)) = rayon::join(docker_report, || rayon::join(wsl_disks, models_with_locks));
    let (models, projects_checked) = models?;
    let mut models: Vec<AiModel> = models
        .into_par_iter()
        .map(|(m, locked_reason)| {
            let (size_bytes, last) = if m.path.is_dir() {
                let files = files_in(&m.path, &|_| true);
                (files.iter().map(|f| f.meta.len()).sum(), files.iter().filter_map(|f| f.meta.modified().ok()).max())
            } else {
                fs::metadata(&m.path).map_or((0, None), |md| (md.len(), md.modified().ok()))
            };
            AiModel {
                note: (m.source == "LM Studio").then(|| {
                    tr!("Mô hình bạn tự làm thì không tải lại được", "A model you made yourself can't be downloaded again")
                }),
                name: m.name,
                source: m.source.to_string(),
                path: m.path.to_string_lossy().to_string(),
                size_bytes,
                last_used: system_time_to_iso(last.unwrap_or(SystemTime::UNIX_EPOCH)),
                locked_reason,
            }
        })
        .collect();
    models.extend(ollama_models());
    // Mục vài KB (chỉ có tệp cấu hình) xóa không được gì mà mô hình khác có thể đang cần
    models.retain(|m| m.size_bytes >= 1 << 20);
    models.sort_by_key(|m| (m.locked_reason.is_some(), std::cmp::Reverse(m.size_bytes)));
    Ok(AiModelsReport { docker, wsl, models, projects_checked, duration_ms: started.elapsed().as_millis() as u64 })
}

pub fn delete_ai_models(paths: Vec<String>) -> Result<CleanResult, String> {
    ensure_same_account()?;
    ensure_exclusions_ready()?;
    let (now, _) = models_with_locks()?;
    delete_checked(&paths, "ai_models", trs!("Xóa mô hình AI đã tải", "Deleted downloaded AI models"), |path| {
        let wanted = norm(&path.to_string_lossy());
        let (_, locked) = now
            .iter()
            .find(|(m, _)| norm(&m.path.to_string_lossy()) == wanted)
            .ok_or_else(|| tr!("Mục này đã đổi, hãy quét lại", "This item changed; scan again"))?;
        locked.clone().map_or(Ok(()), Err)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::safe_delete::test_tree::TempTree;

    #[test]
    fn docker_usage_lines_are_read() {
        let text = "{\"Active\":\"1\",\"Reclaimable\":\"2.1GB (80%)\",\"Size\":\"2.6GB\",\"TotalCount\":\"4\",\"Type\":\"Images\"}\nWARNING x\n{\"Reclaimable\":\"9GB\",\"Size\":\"9GB\",\"TotalCount\":12,\"Type\":\"Build Cache\"}";
        let usage = parse_docker_usage(text);
        assert_eq!(usage.len(), 2);
        assert_eq!((usage[1].kind.as_str(), usage[1].count.as_str()), ("Build Cache", "12"));
        assert!(prune_docker("volumes").is_err());
    }

    #[test]
    fn model_named_in_a_project_is_locked() {
        let model = |id: &str| Found { name: id.into(), source: "Hugging Face", path: PathBuf::from(r"C:\zz\m"), keywords: keywords(id) };
        let seen = Ok(vec![("my-app".to_string(), "faster_whisper".to_string())]);
        let reason = lock_reason(&model("Systran/faster-whisper-medium"), &seen).unwrap();
        assert!(reason.contains("my-app"));
        assert!(lock_reason(&model("stabilityai/TripoSR"), &seen).is_none());
        assert!(lock_reason(&model("stabilityai/TripoSR"), &Err("chưa dò".to_string())).is_some());
    }

    #[test]
    fn project_that_cannot_be_searched_is_not_read_as_unused() {
        let t = TempTree::new("donhinh");
        let words = BTreeSet::from(["triposr".to_string()]);
        std::fs::create_dir_all(t.0.join(".git")).unwrap(); // Kho hỏng: git báo lỗi chứ không phải không thấy
        assert!(mentions(&[t.0.clone()], &words).is_err());
    }

    #[test]
    fn compacting_a_virtual_disk_keeps_it_usable() {
        use windows_sys::Win32::Storage::Vhd::{
            CreateVirtualDisk, CREATE_VIRTUAL_DISK_FLAG_NONE, CREATE_VIRTUAL_DISK_PARAMETERS,
            CREATE_VIRTUAL_DISK_VERSION_2, VIRTUAL_DISK_ACCESS_NONE,
        };
        let t = TempTree::new("vhd");
        let path = t.0.join("thu.vhdx");
        let kind = VIRTUAL_STORAGE_TYPE {
            DeviceId: VIRTUAL_STORAGE_TYPE_DEVICE_VHDX,
            VendorId: VIRTUAL_STORAGE_TYPE_VENDOR_MICROSOFT,
        };
        unsafe {
            let mut params: CREATE_VIRTUAL_DISK_PARAMETERS = std::mem::zeroed();
            params.Version = CREATE_VIRTUAL_DISK_VERSION_2;
            params.Anonymous.Version2.MaximumSize = 64 * 1024 * 1024;
            let mut handle: HANDLE = std::ptr::null_mut();
            let wide = to_wide_null(&path.to_string_lossy());
            let code = CreateVirtualDisk(
                &kind, wide.as_ptr(), VIRTUAL_DISK_ACCESS_NONE, std::ptr::null_mut(),
                CREATE_VIRTUAL_DISK_FLAG_NONE, 0, &params, std::ptr::null(), &mut handle,
            );
            assert_eq!(code, 0);
            drop(Disk(handle));
        }
        compact_vhd(&path).unwrap();
        compact_vhd(&path).unwrap();
        assert!(compact_vhd(&t.file("khong-phai.vhdx", 1)).is_err());
    }

    #[test]
    #[ignore = "chỉ đọc, xem thử trên máy thật"]
    fn show_real_models() {
        let r = scan_ai_models().unwrap();
        println!("Docker cài: {}, {} dự án, {} ms", r.docker.installed, r.projects_checked, r.duration_ms);
        for d in &r.wsl {
            println!("WSL {} {} MB {:?}", d.name, d.size_bytes >> 20, d.locked_reason);
        }
        for m in &r.models {
            println!("{:>5} MB {} — {}", m.size_bytes >> 20, m.name, m.locked_reason.as_deref().unwrap_or("xóa được"));
        }
    }
}

//! Nhận ra tệp của các dự án và của các công cụ AI để không bao giờ xóa chúng.
//!
//! Ba lớp: dự án đăng ký trong Agent Hub (`projects.json`, nếu máy có dùng), thư mục riêng của công cụ AI, và mọi thư
//! mục mang dấu hiệu dự án (`.git`, `AGENTS.md`...) dù nằm ở đâu.

use super::{normalize_path_for_protection, path_matches_subtree};
use crate::tr;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, KEY_READ};

/// Có một trong các mục này là thư mục dự án, dù nằm ở đâu.
const PROJECT_MARKERS: &[&str] = &[
    ".git", ".hg", ".svn", ".jj", "agents.md", "claude.md", "gemini.md", ".claude", ".codex",
    ".gemini", ".cursor", ".agents", ".aider.conf.yml",
    // Thư mục dữ liệu của PostgreSQL, MySQL
    "pg_version", "ibdata1",
];

const REPO_MARKERS: &[&str] = &[".git", ".hg", ".svn", ".jj"];

/// Dấu hiệu yếu hơn: phần mềm đã cài và gói giải nén tạm cũng có, nên bỏ qua trong AppData.
const MANIFEST_MARKERS: &[&str] = &[
    "package.json", "cargo.toml", "pyproject.toml", "requirements.txt", "composer.json", "go.mod",
    "pom.xml", "build.gradle", "build.gradle.kts", "pubspec.yaml", "cmakelists.txt", ".env",
];

/// Tên thư mục công cụ AI ngay trong AppData\Local, AppData\Roaming, Temp (so phần đầu tên).
const AI_FOLDER_PREFIXES: &[&str] = &[
    "claude", "anthropic", "codex", "openai", "chatgpt", "antigravity", "gemini", "cursor",
    "windsurf", "codeium", "opencode", "aider", "ollama", "lm studio", "lm-studio", "lmstudio",
];

/// Công cụ lập trình mà dự án cần để chạy (so đúng cả tên).
const DEV_TOOL_FOLDERS: &[&str] = &["npm", "pnpm", "uv", "docker", "code", "github cli", "programs"];

/// Thư mục trong AppData, ProgramData mà công cụ lập trình còn dùng dù không có trong danh sách
/// đã cài (so phần đầu tên).
const DEV_DATA_PREFIXES: &[&str] = &[
    "android", "composer", "dbeaver", "jetbrains", "matplotlib", "ms-playwright", "mysql", "next-",
    "nuget", "packagemanagement", "postgres", "postman", "puppeteer", "tauri", "typescript", "yarn",
];

/// Phần mềm mà dự án cần để chạy; gỡ đi có khi mất cả cơ sở dữ liệu (so đúng từng từ).
const DEV_APP_WORDS: &[&str] = &[
    "laragon", "xampp", "wampserver", "mysql", "mariadb", "postgresql", "mongodb", "redis", "sqlite",
    "docker", "node.js", "python", "php", "git", "github", "rust", "java", "jdk", "android studio",
    "visual studio", "dbeaver", "heidisql", "postman", "jetbrains", "windows subsystem", "tailscale",
];

const DEV_CLEANABLE: &[&str] = &[
    "appdata\\roaming\\code\\cache\\",
    "appdata\\roaming\\code\\cacheddata\\",
    "appdata\\roaming\\code\\code cache\\",
    "appdata\\roaming\\code\\gpucache\\",
    "appdata\\roaming\\code\\cachedextensionvsixs\\",
    "appdata\\local\\uv\\cache\\",
    ".cargo\\registry\\cache\\",
    ".gradle\\caches\\",
    ".gradle\\daemon\\",
];

const DEV_PROCESSES: &[&str] = &[
    "node", "bun", "deno", "python", "pythonw", "php", "php-cgi", "ruby", "java", "dotnet", "go",
    "mysqld", "postgres", "redis-server", "mongod", "nginx", "httpd", "docker", "com.docker.backend",
    "wslservice", "vmmem", "vmmemwsl", "git", "bash", "cargo", "rustc", "uv", "uvx", "ffmpeg", "code",
    "laragon", "adb",
];

/// Thư mục trong hồ sơ người dùng thuộc công cụ AI hoặc lập trình. `inside` viết thường,
/// tính từ sau `C:\Users\<tên>\`.
pub(super) fn is_tool_data(inside: &str) -> bool {
    if DEV_CLEANABLE.iter().any(|p| inside.starts_with(p)) {
        return false;
    }
    // .claude, .codex, .gemini, .hub, .cargo, .local...: cấu hình và bộ công cụ, không phải rác
    if inside.starts_with('.') {
        return true;
    }
    let Some(rest) = ["appdata\\local\\", "appdata\\roaming\\", "appdata\\locallow\\"]
        .iter()
        .find_map(|p| inside.strip_prefix(p))
    else {
        return false;
    };
    let is_ai = |s: &str| AI_FOLDER_PREFIXES.iter().any(|p| s.starts_with(p));
    is_ai(rest)
        || rest.strip_prefix("temp\\").is_some_and(is_ai)
        || DEV_TOOL_FOLDERS.iter().any(|d| path_matches_subtree(rest, d))
}

/// Nơi chứa nhiều thứ khác nhau: một tệp lạc như `CLAUDE.md` ở đây không biến cả nơi thành dự án.
fn is_container(norm: &str) -> bool {
    if norm.len() <= 3 {
        return true;
    }
    let in_drive = &norm[3..];
    let Some(rest) = in_drive.strip_prefix("users") else {
        // Lỡ gõ `git init` trong cửa sổ Admin thì System32 có `.git`. Nơi này vốn đã khóa cả thư mục,
        // chỉ hàng đợi in bên trong là dọn được.
        return matches!(in_drive, "windows\\temp" | "windows\\system32");
    };
    match rest.strip_prefix('\\').and_then(|r| r.split_once('\\')) {
        None => true,
        Some((_, inside)) => matches!(
            inside,
            "appdata" | "appdata\\local" | "appdata\\roaming" | "appdata\\locallow" | "appdata\\local\\temp"
        ),
    }
}

/// Desktop, Downloads...: tệp `CLAUDE.md` hay `package.json` tải về nằm lẫn ở đây là chuyện
/// thường, chỉ kho mã nguồn mới tính.
fn is_library_folder(norm: &str) -> bool {
    norm.get(3..)
        .and_then(|s| s.strip_prefix("users\\"))
        .and_then(|s| s.split_once('\\'))
        .is_some_and(|(_, inside)| {
            matches!(inside, "desktop" | "documents" | "downloads" | "pictures" | "videos" | "music")
        })
}

/// Các dấu hiệu dự án có giá trị ở thư mục này.
fn markers_for(dir: &Path) -> Vec<&'static str> {
    let Some(norm) = normalize_path_for_protection(dir).filter(|n| !is_container(n)) else {
        return Vec::new();
    };
    let mut markers = if is_library_folder(&norm) {
        REPO_MARKERS.to_vec()
    } else {
        PROJECT_MARKERS.to_vec()
    };
    if manifests_count(&norm) {
        markers.extend(MANIFEST_MARKERS);
    }
    markers
}

fn manifests_count(norm: &str) -> bool {
    !norm.contains("\\appdata\\")
        && !is_library_folder(norm)
        && !["programdata\\", "program files", "windows\\"]
            .iter()
            .any(|p| norm.get(3..).is_some_and(|s| s.starts_with(p)))
}

/// `dir` là thư mục dự án, xét theo tên các mục nằm ngay bên trong nó.
pub fn is_project_listing<'a>(dir: &Path, names: impl IntoIterator<Item = &'a OsStr>) -> bool {
    let is_marker = |n: &&str| {
        PROJECT_MARKERS.iter().chain(MANIFEST_MARKERS).any(|m| n.eq_ignore_ascii_case(m))
    };
    let found: Vec<&str> = names.into_iter().filter_map(OsStr::to_str).filter(is_marker).collect();
    // Phần lớn thư mục không có dấu hiệu nào, nên xét nơi chốn sau cùng.
    !found.is_empty()
        && markers_for(dir).iter().any(|m| found.iter().any(|f| f.eq_ignore_ascii_case(m)))
}

/// Như trên nhưng tự nhìn vào ổ đĩa.
pub fn is_project_dir(dir: &Path) -> bool {
    markers_for(dir).iter().any(|m| fs::symlink_metadata(dir.join(m)).is_ok())
}

/// Dự án chứa `path` (kể cả khi `path` là chính thư mục dự án).
pub fn project_containing(path: &Path) -> Option<PathBuf> {
    path.ancestors().find(|p| is_project_dir(p)).map(Path::to_path_buf)
}

/// Dự án đầu tiên tìm thấy bên trong `dir`. Chỗ không đọc được thì bỏ qua: xóa cũng không được.
pub fn project_inside(dir: &Path) -> Option<PathBuf> {
    let entries: Vec<_> = fs::read_dir(dir).ok()?.flatten().collect();
    let names: Vec<_> = entries.iter().map(|e| e.file_name()).collect();
    if is_project_listing(dir, names.iter().map(|n| n.as_os_str())) {
        return Some(dir.to_path_buf());
    }
    entries
        .iter()
        .filter(|e| e.metadata().is_ok_and(|md| md.is_dir() && !super::is_reparse_point(&md)))
        .find_map(|e| project_inside(&e.path()))
}

// ==================== Dự án đăng ký trong Agent Hub ====================
// Agent Hub là công cụ giao việc cho AI, giữ danh sách dự án ở `HUB_HOME` hoặc `~\.hub`. Máy không dùng thì phần này trống.

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkRoots {
    /// Thư mục dữ liệu của Agent Hub.
    pub hubs: Vec<PathBuf>,
    pub projects: Vec<PathBuf>,
    /// Thư mục chứa từ ba dự án trở lên, khóa luôn cả thư mục.
    pub workspaces: Vec<PathBuf>,
}

impl WorkRoots {
    pub fn all(&self) -> impl Iterator<Item = &PathBuf> {
        self.hubs.iter().chain(&self.projects).chain(&self.workspaces)
    }
}

/// Đường dẫn đã chuẩn hóa để so nhanh.
#[derive(Debug, Default)]
struct Kept {
    all: Vec<String>,
    /// Bị khóa chỉ vì chứa nhiều dự án, bản thân không phải dự án.
    only_workspaces: Vec<String>,
    claude_temp: Vec<String>,
}

impl Kept {
    /// Tệp tạm của Claude nằm chung thư mục với các dự án không phải là dự án.
    fn is_work(&self, norm: &str) -> bool {
        let temp = self.is_claude_temp(norm);
        self.all
            .iter()
            .any(|r| path_matches_subtree(norm, r) && !(temp && self.only_workspaces.contains(r)))
    }

    fn is_claude_temp(&self, norm: &str) -> bool {
        self.claude_temp.iter().any(|r| path_matches_subtree(norm, r))
    }
}

static ROOTS: RwLock<Option<Result<Kept, String>>> = RwLock::new(None);

const CLAUDE_TEMP_VAR: &str = "CLAUDE_CODE_TMPDIR";

/// Nơi Claude Code để tệp tạm: chỗ mặc định, và chỗ người dùng đặt bằng `CLAUDE_CODE_TMPDIR`.
/// Đọc cả registry vì biến vừa đặt chưa tới được SysSweep đang mở.
pub fn claude_temp_dirs() -> Vec<PathBuf> {
    let saved = super::reg_open_key(HKEY_CURRENT_USER, "Environment", KEY_READ).and_then(|key| {
        super::reg_enum_string_values(key.0)
            .into_iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(CLAUDE_TEMP_VAR))
            .map(|(_, value)| PathBuf::from(value))
    });
    claude_dirs_in(
        [
            super::env_path("LOCALAPPDATA").map(|p| p.join("Temp")),
            super::env_path(CLAUDE_TEMP_VAR),
            saved,
        ]
        .into_iter()
        .flatten(),
    )
}

fn claude_dirs_in(parents: impl Iterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut seen = BTreeSet::new();
    parents
        .map(|p| p.components().collect::<PathBuf>())
        .filter(|p| p.is_absolute())
        .map(|p| p.join("claude"))
        .filter(|p| normalize_path_for_protection(p).is_some_and(|n| seen.insert(n)))
        .collect()
}

fn hub_homes() -> Vec<PathBuf> {
    let mut homes: Vec<PathBuf> = [
        super::env_path("HUB_HOME"),
        super::env_path("USERPROFILE").map(|p| p.join(".hub")),
    ]
    .into_iter()
    .flatten()
    .filter(|p| p.is_dir())
    .collect();
    homes.dedup();
    homes
}

fn project_dirs(json: &serde_json::Value) -> Option<Vec<PathBuf>> {
    let list = json.get("projects").unwrap_or(json);
    let items: Vec<&serde_json::Value> = match list {
        serde_json::Value::Array(a) => a.iter().collect(),
        serde_json::Value::Object(o) => o.values().collect(),
        _ => return None,
    };
    Some(
        items
            .into_iter()
            .filter_map(|p| p.get("dir").or_else(|| p.get("path")).unwrap_or(p).as_str())
            .map(|s| PathBuf::from(s.trim()))
            .filter(|p| p.is_absolute())
            .collect(),
    )
}

fn workspaces_of(projects: &[PathBuf]) -> Vec<PathBuf> {
    let mut parents: BTreeMap<String, (PathBuf, usize)> = BTreeMap::new();
    for parent in projects.iter().filter_map(|p| p.parent()) {
        if let Some(norm) = normalize_path_for_protection(parent).filter(|n| !is_container(n)) {
            parents.entry(norm).or_insert((parent.to_path_buf(), 0)).1 += 1;
        }
    }
    parents.into_values().filter(|(_, n)| *n >= 3).map(|(p, _)| p).collect()
}

fn read_roots(homes: Vec<PathBuf>) -> Result<WorkRoots, String> {
    let mut seen = BTreeSet::new();
    let mut projects = Vec::new();
    for home in &homes {
        let file = home.join("projects.json");
        let text = match fs::read_to_string(&file) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(tr!("Không đọc được {}: {e}", "Could not read {}: {e}", file.display())),
        };
        let dirs = serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .ok()
            .as_ref()
            .and_then(project_dirs)
            .ok_or_else(|| tr!("Tệp {} bị hỏng", "The file {} is damaged", file.display()))?;
        projects.extend(dirs.into_iter().filter(|d| {
            normalize_path_for_protection(d).is_some_and(|n| n.len() > 3 && seen.insert(n))
        }));
    }
    let workspaces = workspaces_of(&projects);
    Ok(WorkRoots { hubs: homes, projects, workspaces })
}

pub fn work_roots() -> Result<WorkRoots, String> {
    read_roots(hub_homes())
}

fn kept_from(roots: &WorkRoots, claude_temp: &[PathBuf]) -> Kept {
    let normalized = |paths: &mut dyn Iterator<Item = &PathBuf>| {
        paths
            .flat_map(|p| [super::safe_delete::real_path(p), Some(p.clone())])
            .flatten()
            .filter_map(|p| normalize_path_for_protection(&p))
            .collect::<BTreeSet<_>>()
    };
    let own = normalized(&mut roots.hubs.iter().chain(&roots.projects));
    Kept {
        all: normalized(&mut roots.all()).into_iter().collect(),
        only_workspaces: normalized(&mut roots.workspaces.iter()).difference(&own).cloned().collect(),
        claude_temp: claude_temp.iter().filter_map(|p| normalize_path_for_protection(p)).collect(),
    }
}

/// Đọc lại danh sách dự án; gọi trước mỗi lần quét hay xóa vì có thể vừa thêm dự án.
pub fn refresh_work_roots() -> Result<(), String> {
    let prefixes = work_roots().map(|roots| kept_from(&roots, &claude_temp_dirs()));
    let result = prefixes.as_ref().map(|_| ()).map_err(|e| {
        tr!(
            "Đã khóa việc xóa vì không đọc được danh sách dự án của Agent Hub, nên không biết chỗ nào phải giữ. ({e})",
            "Deletion is locked because the Agent Hub project list could not be read, so SysSweep cannot tell what must be kept. ({e})"
        )
    });
    if let Ok(mut guard) = ROOTS.write() {
        *guard = Some(prefixes);
    }
    result
}

fn with_kept(check: impl Fn(&Kept) -> bool) -> bool {
    if ROOTS.read().is_ok_and(|g| g.is_none()) {
        let _ = refresh_work_roots();
    }
    // Không đọc được danh sách thì coi như thuộc dự án.
    ROOTS.read().map_or(true, |g| match g.as_ref() {
        Some(Ok(kept)) => check(kept),
        _ => true,
    })
}

fn with_roots(check: impl Fn(&[String]) -> bool) -> bool {
    with_kept(|kept| check(&kept.all))
}

/// `norm` nằm trong một dự án đã đăng ký.
pub(super) fn is_in_work_roots(norm: &str) -> bool {
    with_kept(|kept| kept.is_work(norm))
}

/// `norm` là tệp tạm của Claude, dù để ở ổ nào. Chỉ `disk::ai_temp` được xóa ở đây.
pub(super) fn is_claude_temp(norm: &str) -> bool {
    with_kept(|kept| kept.is_claude_temp(norm))
}

/// Thư mục tên `name` trong AppData, ProgramData là của công cụ lập trình hoặc của một phần mềm
/// do dự án đã đăng ký làm ra (`my-app-updater` thuộc dự án `my-app`).
pub fn is_work_data_folder(name: &str) -> bool {
    let name = name.trim().to_lowercase();
    DEV_DATA_PREFIXES.iter().any(|p| name.starts_with(p))
        || with_roots(|roots| {
            roots.iter().any(|r| {
                let project = r.rsplit('\\').next().unwrap_or_default();
                belongs_to_project(&name, project)
            })
        })
}

/// Phần mềm đã cài này là công cụ AI, công cụ lập trình, hoặc do một dự án đã đăng ký làm ra.
pub fn is_work_app(name: &str, uninstall_command: &str) -> bool {
    let name = name.trim().to_lowercase();
    let has_words = |words: &str| {
        name.match_indices(words).any(|(i, _)| {
            let edge = |c: Option<char>| !c.is_some_and(char::is_alphanumeric);
            edge(name[..i].chars().next_back()) && edge(name[i + words.len()..].chars().next())
        })
    };
    if AI_FOLDER_PREFIXES.iter().any(|p| name.starts_with(p)) || DEV_APP_WORDS.iter().any(|w| has_words(w)) {
        return true;
    }
    let command = uninstall_command.to_lowercase();
    let in_folder_of = |project: &str| command.split(['\\', '/']).any(|part| belongs_to_project(part, project));
    with_roots(|roots| roots.iter().filter_map(|r| r.rsplit('\\').next()).any(in_folder_of))
}

fn belongs_to_project(folder: &str, project: &str) -> bool {
    let plain = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    !project.is_empty()
        && (plain(folder) == plain(project)
            || folder
                .strip_prefix(project)
                .is_some_and(|rest| rest.starts_with(['-', '_', '.', ' '])))
}

/// Tiến trình, tác vụ, dịch vụ này có đang phục vụ dự án hay công cụ AI không.
/// `command` là đường dẫn hoặc cả dòng lệnh.
pub fn is_work_related(name: &str, command: &str) -> bool {
    let name = name.trim().to_lowercase();
    let base = name.strip_suffix(".exe").unwrap_or(&name);
    if DEV_PROCESSES.contains(&base) || AI_FOLDER_PREFIXES.iter().any(|p| base.starts_with(p)) {
        return true;
    }
    let command = command.to_lowercase().replace('/', "\\");
    AI_FOLDER_PREFIXES
        .iter()
        .any(|p| command.contains(&format!("\\{p}")) || command.contains(&format!("\\.{p}")))
        || with_roots(|roots| roots.iter().any(|r| command.contains(r.as_str())))
}

/// Phần của kịch bản tự dọn Temp: cùng luật, viết bằng PowerShell.
pub fn powershell_rules() -> String {
    let list = |items: &[&str]| items.iter().map(|s| format!("'{s}'")).collect::<Vec<_>>().join(", ");
    format!(
        "$aiPrefixes = @({})\n$projectMarkers = @({})\n",
        list(AI_FOLDER_PREFIXES),
        list(PROJECT_MARKERS)
    )
}

#[cfg(test)]
mod tests {
    use super::super::safe_delete::test_tree::TempTree;
    use super::*;

    #[test]
    fn tool_data_of_ai_and_dev_is_kept() {
        for kept in [
            ".claude\\projects", ".codex\\.tmp\\x", ".hub", ".cargo\\bin",
            "appdata\\roaming\\claude\\cache", "appdata\\local\\anthropicclaude",
            "appdata\\local\\claude-cli-nodejs\\x", "appdata\\local\\temp\\claude\\s\\1",
            "appdata\\roaming\\antigravity ide", "appdata\\roaming\\npm\\claude.cmd",
            "appdata\\local\\pnpm\\store",
        ] {
            assert!(is_tool_data(kept), "{kept}");
        }
        for cleanable in [
            "downloads\\a.zip", "appdata\\local\\temp\\abc.tmp", "appdata\\local\\npm-cache\\_cacache",
            "appdata\\roaming\\code\\cache\\f_1", "appdata\\local\\crashdumps\\a.dmp",
        ] {
            assert!(!is_tool_data(cleanable), "{cleanable}");
        }
    }

    #[test]
    fn projects_are_recognized_by_what_is_inside() {
        let names = |v: &'static [&'static str]| v.iter().map(OsStr::new).collect::<Vec<_>>();
        let project = |dir: &str, v| is_project_listing(Path::new(dir), names(v));
        assert!(project(r"E:\viec\web", &["src", ".git"]));
        assert!(project(r"E:\viec\web", &["Package.json"]));
        assert!(project(r"C:\Users\A\AppData\Local\Temp\ban-sao", &["CLAUDE.md"]));
        assert!(!project(r"C:\Users\A\AppData\Local\Temp\goi", &["package.json"]));
        assert!(!project(r"E:\anh", &["a.jpg"]));
        // Tệp lạc ở nơi chứa chung không khóa cả nơi đó
        for container in [r"E:\", r"C:\Users\A", r"C:\Users\A\AppData\Local\Temp"] {
            assert!(!project(container, &[".git", "CLAUDE.md"]), "{container}");
        }
        assert!(!project(r"C:\Users\A\Downloads", &["CLAUDE.md", "package.json"]));
        assert!(project(r"C:\Users\A\Documents", &[".git"]));
    }

    #[test]
    fn nested_and_outer_projects_are_found() {
        let t = TempTree::new("duan");
        t.file(r"kho\sau\web\.git\HEAD", 0);
        let inner = t.file(r"kho\sau\web\src\a.txt", 0);
        t.file(r"rac\b.txt", 0);
        assert_eq!(project_containing(&inner), Some(t.0.join(r"kho\sau\web")));
        assert_eq!(project_inside(&t.0.join("kho")), Some(t.0.join(r"kho\sau\web")));
        assert_eq!(project_inside(&t.0.join("rac")), None);
        assert_eq!(project_containing(&t.0.join(r"rac\b.txt")), None);
    }

    #[test]
    fn hub_projects_are_read_and_a_broken_list_is_an_error() {
        let t = TempTree::new("tram");
        let list = t.file("projects.json", 0);
        fs::write(
            &list,
            r#"{"projects":[{"dir":"D:\\viec\\a"},{"dir":"D:\\viec\\b"},{"dir":"d:/viec/A"},{"dir":"D:\\viec\\c"},{"dir":"E:\\le"}]}"#,
        )
        .unwrap();
        let roots = read_roots(vec![t.0.clone()]).unwrap();
        assert_eq!(roots.projects.len(), 4);
        assert_eq!(roots.workspaces, [PathBuf::from(r"D:\viec")]);
        fs::write(&list, "{hong").unwrap();
        assert!(read_roots(vec![t.0.clone()]).is_err());
        fs::remove_file(&list).unwrap();
        assert_eq!(read_roots(vec![t.0.clone()]).unwrap().hubs.len(), 1);
    }

    #[test]
    fn claude_temp_beside_projects_is_only_unlocked_for_itself() {
        let paths = |list: &[&str]| list.iter().map(PathBuf::from).collect::<Vec<_>>();
        let dirs = claude_dirs_in(paths(&[r"C:\t", "D:/viec/tam/", r"d:\VIEC\tam", "tuong-doi"]).into_iter());
        assert_eq!(dirs, paths(&[r"C:\t\claude", r"D:\viec\tam\claude"]));

        let mut roots = WorkRoots {
            hubs: Vec::new(),
            projects: paths(&[r"D:\viec\a", r"D:\viec\tam\claude\s\du-an"]),
            workspaces: paths(&[r"D:\viec"]),
        };
        let kept = kept_from(&roots, &dirs);
        assert!(!kept.is_work(r"d:\viec\tam\claude\s\1\scratchpad\cu"));
        for locked in [r"d:\viec\a\x", r"d:\viec\tam", r"d:\viec\tam\claude-khac", r"d:\viec\tam\claude\s\du-an\x"] {
            assert!(kept.is_work(locked), "{locked}");
        }

        // Chỗ tạm đặt trong một dự án thật thì dự án thắng
        roots.projects = paths(&[r"D:\viec"]);
        assert!(kept_from(&roots, &dirs).is_work(r"d:\viec\tam\claude\s\1"));
    }

    #[test]
    fn data_of_project_apps_and_dev_tools_is_not_a_leftover() {
        assert!(belongs_to_project("my-app-updater", "my-app"));
        assert!(belongs_to_project("myapp", "my-app"));
        assert!(!belongs_to_project("gong", "gon") && !belongs_to_project("x", ""));
        assert!(is_work_data_folder("MySQL") && is_work_data_folder("DBeaverData"));

        assert!(is_work_app("Laragon 8.6.1", "") && is_work_app("Antigravity IDE (User)", ""));
        assert!(is_work_app("Microsoft Visual Studio Code (User)", "") && is_work_app("Git", ""));
        assert!(!is_work_app("Digital Clock", r"C:\Program Files\Clock\unins000.exe"));

        let t = TempTree::new("csdl");
        t.file(r"thu\cluster\PG_VERSION", 0);
        assert!(project_inside(&t.0).is_some());
    }

    #[test]
    fn work_processes_are_flagged() {
        assert!(is_work_related("node.exe", ""));
        assert!(is_work_related("Claude", r"C:\Program Files\WindowsApps\Claude\claude.exe"));
        assert!(is_work_related("tac-vu", r#"wscript.exe "C:\Users\A\.codex\chay.vbs""#));
        assert!(!is_work_related("UniKeyNT", r"C:\Program Files\UniKey\UniKeyNT.exe"));
    }
}

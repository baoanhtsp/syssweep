//! Tệp tạm cũ do các phiên Claude Code để lại trong `%LOCALAPPDATA%\Temp\claude` và nơi đặt bằng
//! `CLAUDE_CODE_TMPDIR`.
//!
//! Mọi nơi khác của SysSweep coi thư mục này là của công cụ AI và không đụng tới. Ở đây chỉ cho xóa
//! từng mục, khi có đủ bằng chứng là không còn ai dùng; thiếu một bằng chứng thì mục đó bị khóa.

use super::{name_of, ScanTicket, AI_TEMP_SCAN};
use crate::cleaner::{CleanItemResult, CleanResult};
use crate::util::run_powershell;
use crate::util::safe_delete::{delete_ai_temp, real_path};
use crate::util::work::{claude_temp_dirs, work_roots};
use crate::util::{
    ensure_exclusions_ready, ensure_same_account, env_path, is_excluded_path, is_reparse_point,
    record_clean_history, system_time_to_iso,
};
use crate::{tr, trs};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Mục nhỏ hơn mức này chỉ cộng vào tổng, không liệt kê và không xóa.
const MIN_LISTED_BYTES: u64 = 50 * 1024 * 1024;
/// Người dùng không chọn được mức thấp hơn: một lượt việc của AI có thể kéo dài nhiều giờ.
const MIN_IDLE_HOURS: u32 = 12;
const DOC_MAX_AGE_DAYS: u64 = 30;
const DOC_MAX_BYTES: u64 = 4 * 1024 * 1024;
const TRANSCRIPT_TAIL: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiTempItem {
    pub path: String,
    pub name: String,
    /// Dự án mà phiên AI đó làm; `None` là không tìm ra.
    pub project: Option<String>,
    pub size_bytes: u64,
    pub file_count: u64,
    pub last_used: String,
    /// Lý do bị khóa; `None` là xóa được.
    pub locked_reason: Option<String>,
    /// Điều nên biết trước khi xóa.
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiTempReport {
    pub root_paths: Vec<String>,
    pub total_bytes: u64,
    pub deletable_bytes: u64,
    pub items: Vec<AiTempItem>,
    /// Phần còn lại, gồm các mục quá nhỏ để liệt kê.
    pub other_bytes: u64,
    pub min_idle_hours: u32,
    pub duration_ms: u64,
}

// ==================== Đo ====================

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Danger {
    Unreadable,
    EnvFile,
    Repository,
    Database,
    Excluded,
}

impl Danger {
    fn from_name(name: &str) -> Option<Self> {
        match name.to_lowercase().as_str() {
            ".git" | ".hg" | ".svn" | ".jj" => Some(Self::Repository),
            "pg_version" | "ibdata1" => Some(Self::Database),
            ".env" => Some(Self::EnvFile),
            _ => None,
        }
    }

    fn reason(self) -> &'static str {
        match self {
            Self::Unreadable => trs!("Có thư mục không đọc được nên không kiểm hết", "Some folders could not be read, so not everything was checked"),
            Self::EnvFile => trs!("Có tệp .env, có thể chứa khóa thật", "Contains a .env file that may hold real keys"),
            Self::Repository => trs!("Có kho mã nguồn, có thể còn mã chưa lưu", "Contains a code repository that may have unsaved work"),
            Self::Database => trs!("Có cơ sở dữ liệu, có thể chứa dữ liệu thật", "Contains a database that may hold real data"),
            Self::Excluded => trs!("Nằm trong Vùng bảo vệ hoặc dự án của bạn", "In Protected Folders or one of your projects"),
        }
    }
}

#[derive(Debug, Clone)]
struct Node {
    path: PathBuf,
    is_dir: bool,
    bytes: u64,
    files: u64,
    last_used: SystemTime,
    danger: Option<Danger>,
    /// Chỉ giữ ở vài tầng đầu.
    children: Vec<Node>,
}

impl Node {
    fn name(&self) -> String {
        name_of(&self.path)
    }
}

/// `real` có dạng `\\?\` để đọc được đường dẫn dài; `shown` là đường dẫn thường.
fn measure(real: &Path, shown: &Path, keep_levels: usize, ticket: ScanTicket) -> Result<Node, String> {
    ticket.check()?;
    let mut node = Node {
        path: shown.to_path_buf(),
        is_dir: true,
        bytes: 0,
        files: 0,
        last_used: SystemTime::UNIX_EPOCH,
        danger: is_excluded_path(shown).then_some(Danger::Excluded),
        children: Vec::new(),
    };
    let entries = match fs::read_dir(real).and_then(|rd| rd.collect::<Result<Vec<_>, _>>()) {
        Ok(entries) => entries,
        Err(_) => {
            node.danger = node.danger.max(Some(Danger::Unreadable));
            return Ok(node);
        }
    };
    let children: Vec<Node> = entries
        .par_iter()
        .map(|entry| {
            let name = entry.file_name();
            let shown = shown.join(&name);
            let danger = Danger::from_name(&name.to_string_lossy());
            let Ok(md) = entry.metadata() else {
                return Ok(Some(Node {
                    danger: Some(Danger::Unreadable),
                    ..leaf(shown, 0, SystemTime::UNIX_EPOCH)
                }));
            };
            if is_reparse_point(&md) {
                // Liên kết chỉ bị gỡ, nơi nó trỏ tới không đổi. Loại không rõ thì không xóa được.
                let danger = (!md.file_type().is_symlink()).then_some(Danger::Unreadable);
                return Ok(danger.map(|d| Node { danger: Some(d), ..leaf(shown, 0, SystemTime::UNIX_EPOCH) }));
            }
            let modified = md.modified().unwrap_or_else(|_| SystemTime::now());
            let used = modified.max(md.created().unwrap_or(modified));
            let mut child = if md.is_dir() {
                measure(&entry.path(), &shown, keep_levels.saturating_sub(1), ticket)?
            } else {
                let excluded = is_excluded_path(&shown).then_some(Danger::Excluded);
                Node { danger: excluded, files: 1, ..leaf(shown, md.len(), used) }
            };
            child.last_used = child.last_used.max(used);
            child.danger = child.danger.max(danger);
            Ok(Some(child))
        })
        .collect::<Result<Vec<_>, String>>()?
        .into_iter()
        .flatten()
        .collect();
    ticket.count_files(children.iter().filter(|c| !c.is_dir).count() as u64);
    for child in &children {
        node.bytes += child.bytes;
        node.files += child.files;
        node.last_used = node.last_used.max(child.last_used);
        node.danger = node.danger.max(child.danger);
    }
    if keep_levels > 0 {
        node.children = children;
    }
    Ok(node)
}

fn leaf(path: PathBuf, bytes: u64, last_used: SystemTime) -> Node {
    Node { path, is_dir: false, bytes, files: 0, last_used, danger: None, children: Vec::new() }
}

// ==================== Bằng chứng còn dùng ====================

struct Doc {
    /// "my-app › docs/todo.md"
    label: String,
    text: String,
    /// Dự án của tài liệu; `None` là tài liệu nói về mọi dự án.
    project: Option<String>,
}

/// Tên thư mục, tệp xuất hiện trong tài liệu → tài liệu nhắc tới nó.
#[derive(Default)]
struct Mentions {
    /// Cả tên đứng riêng (`goi-2512`) lẫn cặp `cha/con`, tách ở mọi ký tự không thuộc tên.
    index: HashMap<String, Vec<usize>>,
    docs: Vec<Doc>,
}

impl Mentions {
    fn new(docs: Vec<Doc>) -> Self {
        let found: Vec<HashSet<String>> = docs.par_iter().map(|d| mentioned_names(&d.text)).collect();
        let mut index: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, names) in found.into_iter().enumerate() {
            for name in names {
                index.entry(name).or_default().push(i);
            }
        }
        Self {
            index,
            docs: docs.into_iter().map(|d| Doc { text: String::new(), ..d }).collect(),
        }
    }

    /// Tài liệu của dự án khác hay trùng tên ngẫu nhiên, nên chỉ xét khi chưa rõ mục thuộc dự án nào.
    fn lookup(&self, name: &str, project: Option<&str>) -> Option<&str> {
        let found: Vec<&Doc> = self
            .index
            .get(name)?
            .iter()
            .map(|i| &self.docs[*i])
            .filter(|d| project.is_none() || d.project.is_none() || d.project.as_deref() == project)
            .collect();
        let own = project.map(|p| format!("{p} › "));
        found
            .iter()
            .find(|d| own.as_ref().is_some_and(|o| d.label.starts_with(o.as_str())))
            .or(found.first())
            .map(|d| d.label.as_str())
    }

    fn find(&self, node: &Node, project: Option<&str>) -> Option<&str> {
        let name = first_word(&node.path)?;
        self.find_pair(node, project)
            .or_else(|| self.lookup(&name, project).filter(|_| is_distinct(&name)))
    }

    /// Được nhắc kèm thư mục cha: `cha/con`.
    fn find_pair(&self, node: &Node, project: Option<&str>) -> Option<&str> {
        let parent = node.path.parent().and_then(first_word)?;
        self.lookup(&format!("{parent}/{}", first_word(&node.path)?), project)
    }
}

/// "b5j4.output" được nhắc là "b5j4"; tên có dấu cách thì so từ đầu tiên, thà giữ nhầm.
fn first_word(path: &Path) -> Option<String> {
    name_of(path).split(|c| !is_word_char(c)).find(|w| !w.is_empty()).map(str::to_string)
}

fn mentioned_names(text: &str) -> HashSet<String> {
    let mut names = HashSet::new();
    let mut previous: Option<(&str, usize)> = None;
    let mut start = None;
    for (i, c) in text.char_indices().chain([(text.len(), '\n')]) {
        match (is_word_char(c), start) {
            (true, None) => start = Some(i),
            (false, Some(from)) => {
                let word = &text[from..i];
                if is_distinct(word) {
                    names.insert(word.to_string());
                }
                if let Some((parent, end)) = previous {
                    // `a/b`, `a\b`, và `a\\b` trong chuỗi JSON
                    if matches!(&text[end..from], "/" | "\\" | "\\\\") {
                        names.insert(format!("{parent}/{word}"));
                    }
                }
                previous = Some((word, i));
                start = None;
            }
            _ => {}
        }
    }
    names
}

struct Evidence {
    /// Dòng lệnh của mọi tiến trình, viết thường, dấu `\`.
    commands: Vec<String>,
    mentions: Mentions,
    idle_since: SystemTime,
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-'
}

fn has_token(text: &str, token: &str) -> bool {
    text.match_indices(token).any(|(i, _)| {
        !text[..i].chars().next_back().is_some_and(is_word_char)
            && !text[i + token.len()..].chars().next().is_some_and(is_word_char)
    })
}

/// Tên đủ riêng để tìm một mình; `perf`, `bench` thì phải đi kèm thư mục cha.
fn is_distinct(name: &str) -> bool {
    name.len() >= 4 && name.contains(|c: char| c.is_ascii_digit() || c == '-' || c == '_')
}

impl Evidence {
    fn gather(idle_hours: u32) -> Result<Self, String> {
        let commands = run_powershell(
            "Get-CimInstance Win32_Process -ErrorAction Stop | Where-Object CommandLine | ForEach-Object { $_.CommandLine -replace '\\s+', ' ' }",
        )
        .map_err(|e| tr!("Không đọc được danh sách chương trình đang chạy nên chưa cho xóa. ({e})", "Could not read the list of running programs, so deleting is blocked. ({e})"))?;
        let commands: Vec<String> =
            commands.lines().map(|l| l.to_lowercase().replace('/', "\\")).filter(|l| !l.trim().is_empty()).collect();
        if commands.is_empty() {
            return Err(tr!("Không đọc được danh sách chương trình đang chạy nên chưa cho xóa.", "Could not read the list of running programs, so deleting is blocked."));
        }
        Ok(Self {
            commands,
            mentions: Mentions::new(read_docs()?),
            idle_since: SystemTime::now() - Duration::from_secs(u64::from(idle_hours) * 3600),
        })
    }

    /// Lý do khóa không liên quan tới việc được nhắc tên.
    fn in_use(&self, node: &Node) -> Option<String> {
        if let Some(danger) = node.danger {
            return Some(danger.reason().to_string());
        }
        let path = node.path.to_string_lossy().to_lowercase();
        // Đường dẫn trong dòng lệnh có thể viết tắt phần đầu, nên so từ sau `\claude\`.
        let tail = path
            .split_once("\\temp\\claude\\")
            .or_else(|| path.split_once("\\claude\\"))
            .map_or(path.as_str(), |(_, t)| t);
        if self.commands.iter().any(|c| has_token(c, tail)) {
            return Some(tr!("Có chương trình đang chạy dùng tới", "Used by a running program"));
        }
        (node.last_used > self.idle_since).then(|| tr!("Mới dùng gần đây", "Used recently"))
    }
}

fn collect_markdown(dir: &Path, levels: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let Ok(md) = entry.metadata() else { continue };
        if is_reparse_point(&md) {
            continue;
        }
        let path = entry.path();
        if md.is_dir() {
            if levels > 0 {
                collect_markdown(&path, levels - 1, out);
            }
        } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("md"))
            && md.len() <= DOC_MAX_BYTES
            && md
                .modified()
                .is_ok_and(|t| t.elapsed().map_or(true, |a| a.as_secs() < DOC_MAX_AGE_DAYS * 86_400))
        {
            out.push(path);
        }
    }
}

/// Tài liệu gần đây của mọi dự án đã đăng ký và ghi nhớ của Claude: nơi ghi việc còn dở.
fn read_docs() -> Result<Vec<Doc>, String> {
    let mut files: Vec<(Option<String>, PathBuf, PathBuf)> = Vec::new();
    for project in work_roots()?.projects {
        let mut found = Vec::new();
        collect_markdown(&project, 0, &mut found);
        collect_markdown(&project.join("docs"), 4, &mut found);
        files.extend(found.into_iter().map(|f| (Some(name_of(&project)), project.clone(), f)));
    }
    for dir in transcript_dirs() {
        let mut found = Vec::new();
        collect_markdown(&dir.join("memory"), 0, &mut found);
        files.extend(found.into_iter().map(|f| (None, dir.clone(), f)));
    }
    Ok(files
        .par_iter()
        .filter_map(|(owner, base, file)| {
            let text = String::from_utf8_lossy(&fs::read(file).ok()?).into_owned();
            let inside = file.strip_prefix(base).unwrap_or(file).to_string_lossy().replace('\\', "/");
            let label = format!("{} › {inside}", owner.as_deref().unwrap_or(trs!("Ghi nhớ của Claude", "Claude memory")));
            // Hàng việc hay nhắc thư mục của dự án khác đang làm chung.
            let project = owner.clone().filter(|_| inside != "docs/hang-viec.md");
            Some(Doc { label, text, project })
        })
        .collect())
}

/// Chữ trong các tập lệnh nhỏ nằm ở hai tầng đầu của `dir`.
fn script_text(node: &Node) -> String {
    const SCRIPTS: &[&str] = &["sh", "ps1", "bat", "cmd", "js", "mjs", "cjs", "ts", "mts", "py", "json", "md"];
    let is_script = |n: &&Node| {
        !n.is_dir
            && n.bytes <= 256 * 1024
            && n.path.extension().is_some_and(|e| SCRIPTS.contains(&e.to_string_lossy().to_lowercase().as_str()))
    };
    let nested = node.children.iter().flat_map(|c| &c.children);
    node.children
        .iter()
        .chain(nested)
        .filter(is_script)
        .filter_map(|n| fs::read(&n.path).ok())
        .map(|b| String::from_utf8_lossy(&b).into_owned() + "\n")
        .collect()
}

// ==================== Xét từng mục ====================

struct Verdict<'a> {
    node: &'a Node,
    locked: Option<String>,
    note: Option<String>,
}

fn judge<'a>(node: &'a Node, project: Option<&str>, evidence: &Evidence, out: &mut Vec<Verdict<'a>>) {
    if node.bytes < MIN_LISTED_BYTES {
        return;
    }
    let locked = evidence.in_use(node);
    if locked.is_some() {
        out.push(Verdict { node, locked, note: None });
        return;
    }
    let mentions = &evidence.mentions;
    let doc = mentions
        .find(node, project)
        .or_else(|| node.children.iter().find_map(|c| mentions.find(c, project)));
    let Some(doc) = doc else {
        out.push(Verdict { node, locked: None, note: None });
        return;
    };
    let reason = tr!("Còn được nhắc trong {doc}", "Still mentioned in {doc}");
    let parts = split_mentioned(node, project, evidence);
    if parts.iter().any(|v| v.locked.is_none()) {
        let note = tr!("Thư mục mẹ {} còn được nhắc trong {doc}", "Its parent folder {} is still mentioned in {doc}", node.name());
        out.extend(parts.into_iter().map(|v| Verdict {
            note: v.locked.is_none().then(|| note.clone()),
            ..v
        }));
    } else {
        out.push(Verdict { node, locked: Some(reason), note: None });
    }
}

/// Tài liệu nêu đích danh thư mục con nào thì chỉ giữ con đó và những gì tập lệnh của nó dùng tới.
/// Không nêu con nào thì cả thư mục còn cần: trả danh sách rỗng.
fn split_mentioned<'a>(
    node: &'a Node,
    project: Option<&str>,
    evidence: &Evidence,
) -> Vec<Verdict<'a>> {
    let dirs: Vec<&Node> = node.children.iter().filter(|c| c.is_dir).collect();
    let mut reasons: HashMap<&Path, String> = HashMap::new();
    for dir in &dirs {
        let mentions = &evidence.mentions;
        let doc = mentions
            .find(dir, project)
            .or_else(|| dir.children.iter().find_map(|c| mentions.find_pair(c, project)));
        if let Some(doc) = doc {
            reasons.insert(&dir.path, tr!("Còn được nhắc trong {doc}", "Still mentioned in {doc}"));
        }
    }
    if reasons.is_empty() {
        return Vec::new();
    }
    let mut queue: Vec<&Node> = dirs.iter().filter(|d| reasons.contains_key(d.path.as_path())).copied().collect();
    while let Some(user) = queue.pop() {
        let text = script_text(user);
        for dir in &dirs {
            if !reasons.contains_key(dir.path.as_path()) && uses(&text, &dir.name()) {
                reasons.insert(&dir.path, tr!("Tập lệnh trong {} còn dùng", "Still used by a script in {}", user.name()));
                queue.push(dir);
            }
        }
    }
    dirs.into_iter()
        .filter(|d| d.bytes >= MIN_LISTED_BYTES)
        .map(|d| Verdict {
            node: d,
            locked: evidence.in_use(d).or_else(|| reasons.remove(d.path.as_path())),
            note: None,
        })
        .collect()
}

/// Tập lệnh hay ghép tên lúc chạy (`fb9-b2-$BO-cu`), nên tên bắt đầu bằng phần cố định cũng tính.
fn uses(script: &str, name: &str) -> bool {
    if has_token(script, name) {
        return true;
    }
    name.char_indices().filter(|(i, c)| *i >= 3 && matches!(c, '-' | '_')).any(|(i, c)| {
        let stem = &name[..i + c.len_utf8()];
        script.match_indices(stem).any(|(at, _)| {
            !script[..at].chars().next_back().is_some_and(is_word_char)
                && script[at + stem.len()..].starts_with(['$', '%', '{', '\'', '"', '`'])
        })
    })
}

// ==================== Phiên và dự án ====================

fn transcript_dirs() -> Vec<PathBuf> {
    env_path("USERPROFILE")
        .and_then(|p| fs::read_dir(p.join(".claude").join("projects")).ok())
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect())
        .unwrap_or_default()
}

/// Claude đặt tên thư mục theo đường dẫn làm việc, mọi ký tự lạ thành `-`.
fn slug(path: &Path) -> String {
    path.to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect()
}

fn project_of_slug(folder: &str, projects: &[(String, String)]) -> Option<String> {
    let folder = folder.to_lowercase();
    projects
        .iter()
        .filter(|(slug, _)| folder.strip_prefix(slug.as_str()).is_some_and(|r| r.is_empty() || r.starts_with('-')))
        .max_by_key(|(slug, _)| slug.len())
        .map(|(_, name)| name.clone())
}

/// Bản ghi hội thoại nhắc mã phiên nhiều nhất là của phiên đó; bản nhắc nhiều mã khác nhau (phiên
/// điều phối) thì bị giảm điểm. Chỉ đếm mã, không lấy nội dung.
fn owners_from_transcripts(ids: &HashMap<String, SystemTime>, dirs: &[PathBuf]) -> HashMap<String, String> {
    if ids.is_empty() {
        return HashMap::new();
    }
    // Phiên ghi hội thoại sau khi dùng tệp tạm, nên bản ghi cũ hơn lần dùng cuối không phải của nó.
    let written_after = |written: SystemTime, used: SystemTime| written + Duration::from_secs(600) >= used;
    let files: Vec<(String, PathBuf, SystemTime)> = dirs
        .iter()
        .flat_map(|d| fs::read_dir(d).into_iter().flatten().flatten().map(move |e| (name_of(d), e)))
        .filter(|(_, e)| e.file_name().to_string_lossy().ends_with(".jsonl"))
        .filter_map(|(folder, e)| {
            let md = e.metadata().ok().filter(|md| md.len() > 200 * 1024)?;
            let written = md.modified().ok()?;
            ids.values().any(|used| written_after(written, *used)).then(|| (folder, e.path(), written))
        })
        .collect();
    let counts: Vec<(String, String, usize)> = files
        .par_iter()
        .flat_map_iter(|(folder, file, written)| {
            let text = read_tail(file).unwrap_or_default();
            let hits: Vec<_> = ids
                .iter()
                .filter(|(_, used)| written_after(*written, **used))
                .map(|(id, _)| (id.clone(), text.matches(id.as_str()).count()))
                .filter(|(_, n)| *n > 0)
                .collect();
            let kinds = hits.len();
            hits.into_iter().map(move |(id, n)| (id, folder.clone(), n / (kinds * kinds)))
        })
        .collect();
    let mut best: HashMap<String, (String, usize)> = HashMap::new();
    for (id, folder, n) in counts {
        if best.get(&id).is_none_or(|(_, m)| n > *m) {
            best.insert(id, (folder, n));
        }
    }
    best.into_iter().map(|(id, (folder, _))| (id, folder)).collect()
}

fn read_tail(file: &Path) -> Option<String> {
    let mut f = File::open(file).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(TRANSCRIPT_TAIL))).ok()?;
    let mut bytes = Vec::new();
    f.take(TRANSCRIPT_TAIL).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Tên dự án của từng thư mục phiên (`s\<mã>` hoặc `<dự án>\<mã>`).
fn name_projects(sessions: &HashMap<PathBuf, SystemTime>) -> HashMap<PathBuf, String> {
    let projects: Vec<(String, String)> = work_roots()
        .map(|r| r.projects.iter().map(|p| (slug(p), name_of(p))).collect())
        .unwrap_or_default();
    let dirs = transcript_dirs();
    let mut named = HashMap::new();
    let mut unknown = HashMap::new();
    for (session, last_used) in sessions {
        let id = name_of(session);
        let group = session.parent().map(name_of).unwrap_or_default();
        let by_name = project_of_slug(&group, &projects).or_else(|| {
            let transcript = format!("{id}.jsonl");
            let dir = dirs.iter().find(|d| d.join(&transcript).is_file())?;
            project_of_slug(&name_of(dir), &projects)
        });
        match by_name {
            Some(p) => {
                named.insert(session.clone(), p);
            }
            None => {
                unknown.insert(id, *last_used);
            }
        }
    }
    let owners = owners_from_transcripts(&unknown, &dirs);
    for session in sessions.keys() {
        if let Some(p) = owners.get(&name_of(session)).and_then(|f| project_of_slug(f, &projects)) {
            named.entry(session.clone()).or_insert(p);
        }
    }
    named
}

// ==================== Lệnh ====================

/// Các thư mục gốc, đã chắc là thư mục thật chứ không phải liên kết sang nơi khác.
fn root_dirs() -> Result<Vec<PathBuf>, String> {
    let checked: Vec<Result<PathBuf, String>> =
        claude_temp_dirs().into_iter().filter(|p| p.is_dir()).map(checked_root).collect();
    let good: Vec<PathBuf> = checked.iter().flatten().cloned().collect();
    // Một chỗ hỏng không che mất chỗ còn lại
    match checked.into_iter().find_map(Result::err) {
        Some(e) if good.is_empty() => Err(e),
        _ => Ok(good),
    }
}

fn checked_root(root: PathBuf) -> Result<PathBuf, String> {
    let real = real_path(&root).ok_or_else(|| tr!("Không mở được thư mục tạm của Claude", "Could not open Claude's temp folder"))?;
    if real.to_string_lossy().to_lowercase() != root.to_string_lossy().to_lowercase() {
        return Err(tr!("Thư mục tạm của Claude là liên kết sang nơi khác nên không xét", "Claude's temp folder is a link to another place, so it was skipped"));
    }
    Ok(root)
}

fn verbatim(path: &Path) -> PathBuf {
    PathBuf::from(format!(r"\\?\{}", path.display()))
}

/// Các mục có thể chọn trong một phiên: `<phiên>\scratchpad\*`, `<phiên>\tasks\*`...
fn units(session: &Node) -> impl Iterator<Item = &Node> {
    session.children.iter().flat_map(|kind| &kind.children)
}

/// Lần dùng cuối của các mục lớn trong phiên.
fn big_items_used(session: &Node) -> SystemTime {
    units(session)
        .filter(|u| u.bytes >= MIN_LISTED_BYTES)
        .map(|u| u.last_used)
        .max()
        .unwrap_or(session.last_used)
}

/// Số tầng cần giữ: loại, mục, con của mục, hai tầng tập lệnh.
const KEEP_LEVELS: usize = 5;

pub fn scan_ai_temp(min_idle_hours: u32) -> Result<AiTempReport, String> {
    let started = Instant::now();
    ensure_same_account()?;
    ensure_exclusions_ready()?;
    let min_idle_hours = min_idle_hours.max(MIN_IDLE_HOURS);
    let ticket = AI_TEMP_SCAN.begin();
    let mut report = AiTempReport {
        root_paths: Vec::new(),
        total_bytes: 0,
        deletable_bytes: 0,
        items: Vec::new(),
        other_bytes: 0,
        min_idle_hours,
        duration_ms: 0,
    };
    let roots = root_dirs()?;
    if roots.is_empty() {
        return Ok(report);
    }
    report.root_paths = roots.iter().map(|r| r.to_string_lossy().to_string()).collect();

    let (trees, evidence) = rayon::join(
        || {
            roots
                .iter()
                .map(|root| measure(&verbatim(root), root, KEEP_LEVELS + 2, ticket))
                .collect::<Result<Vec<_>, _>>()
        },
        || Evidence::gather(min_idle_hours),
    );
    let (trees, evidence) = (trees?, evidence?);
    ticket.check()?;

    let sessions: Vec<&Node> = trees
        .iter()
        .flat_map(|root| &root.children)
        .flat_map(|group| &group.children)
        .filter(|s| units(s).any(|u| u.bytes >= MIN_LISTED_BYTES))
        .collect();
    let projects = name_projects(&sessions.iter().map(|s| (s.path.clone(), big_items_used(s))).collect());
    ticket.check()?;
    let mut found: Vec<(PathBuf, Verdict)> = Vec::new();
    for session in sessions {
        let mut verdicts = Vec::new();
        let project = projects.get(&session.path).map(String::as_str);
        units(session).for_each(|unit| judge(unit, project, &evidence, &mut verdicts));
        found.extend(verdicts.into_iter().map(|v| (session.path.clone(), v)));
    }

    report.items = found
        .into_iter()
        .map(|(session, v)| AiTempItem {
            path: v.node.path.to_string_lossy().to_string(),
            name: v.node.name(),
            project: projects.get(&session).cloned(),
            size_bytes: v.node.bytes,
            file_count: v.node.files,
            last_used: system_time_to_iso(v.node.last_used),
            locked_reason: v.locked,
            note: v.note,
        })
        .collect();
    report.items.sort_by(|a, b| {
        a.locked_reason.is_some().cmp(&b.locked_reason.is_some()).then(b.size_bytes.cmp(&a.size_bytes))
    });
    report.total_bytes = trees.iter().map(|t| t.bytes).sum();
    report.deletable_bytes =
        report.items.iter().filter(|i| i.locked_reason.is_none()).map(|i| i.size_bytes).sum();
    report.other_bytes = report.total_bytes.saturating_sub(report.items.iter().map(|i| i.size_bytes).sum());
    report.duration_ms = started.elapsed().as_millis() as u64;
    Ok(report)
}

/// `root\<nhóm>\<mã phiên>` chứa `path`; từ chối đường dẫn có `..` hay nằm ngoài gốc.
fn session_of(path: &Path, root: &Path) -> Option<PathBuf> {
    let inside: Vec<_> = path.strip_prefix(root).ok()?.components().collect();
    let plain = inside.iter().all(|c| matches!(c, std::path::Component::Normal(_)));
    (plain && inside.len() >= 4).then(|| root.join(inside[0]).join(inside[1]))
}

pub fn delete_ai_temp_items(
    paths: Vec<String>,
    min_idle_hours: u32,
) -> Result<CleanResult, String> {
    ensure_same_account()?;
    ensure_exclusions_ready()?;
    let roots = root_dirs()?;
    if roots.is_empty() {
        return Err(tr!("Không còn thư mục tạm của Claude", "Claude's temp folder no longer exists"));
    }
    let evidence = Evidence::gather(min_idle_hours.max(MIN_IDLE_HOURS))?;
    delete_in(&roots, &paths, &evidence, name_projects)
}

/// Xét lại từ đầu ngay trước khi xóa: từ lúc quét tới lúc bấm có thể đã có phiên dùng lại.
fn delete_in(
    roots: &[PathBuf],
    paths: &[String],
    evidence: &Evidence,
    name_projects: impl Fn(&HashMap<PathBuf, SystemTime>) -> HashMap<PathBuf, String>,
) -> Result<CleanResult, String> {
    let started = Instant::now();
    if paths.is_empty() {
        return Err(tr!("Chưa chọn mục nào để xóa", "Nothing selected to delete"));
    }
    let mut by_session: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
    for path in paths.iter().map(PathBuf::from) {
        let session = roots
            .iter()
            .find_map(|root| session_of(&path, root))
            .ok_or_else(|| tr!("Không phải tệp tạm của AI: {}", "Not an AI temp file: {}", path.display()))?;
        by_session.entry(session).or_default().push(path);
    }

    let ticket = AI_TEMP_SCAN.begin();
    let trees = by_session
        .keys()
        .map(|s| measure(&verbatim(s), s, KEEP_LEVELS, ticket))
        .collect::<Result<Vec<_>, _>>()?;
    let projects = name_projects(&trees.iter().map(|t| (t.path.clone(), big_items_used(t))).collect());
    let mut result = CleanResult::default();
    for ((session, paths), tree) in by_session.into_iter().zip(trees) {
        let mut verdicts = Vec::new();
        let project = projects.get(&session).map(String::as_str);
        units(&tree).for_each(|unit| judge(unit, project, evidence, &mut verdicts));
        for path in paths {
            let mut item = CleanItemResult {
                id: path.to_string_lossy().to_string(),
                name: name_of(&path),
                ..Default::default()
            };
            let outcome = match verdicts.iter().find(|v| v.node.path == path) {
                None => Err(tr!("Mục này đã đổi, hãy quét lại", "This item changed; scan again")),
                Some(Verdict { locked: Some(reason), .. }) => Err(reason.clone()),
                Some(_) => delete_ai_temp(&path),
            };
            match outcome {
                Ok(tally) => {
                    item.add_tally(tally, true);
                    result.deleted_dirs += tally.dirs;
                    if tally.skipped > 0 {
                        item.error = Some(tr!("Còn {} mục không xóa được", "{} items could not be deleted", tally.skipped));
                    }
                }
                Err(reason) => {
                    item.skipped = 1;
                    item.error = Some(reason);
                }
            }
            result.push(item);
        }
    }

    let done: Vec<&str> =
        result.details.iter().filter(|d| d.deleted_files > 0).map(|d| d.name.as_str()).collect();
    if !done.is_empty() && !cfg!(test) {
        let extra = if done.len() > 3 { tr!(" (+{} mục)", " (+{} more)", done.len() - 3) } else { String::new() };
        record_clean_history(
            "ai_temp",
            &tr!("Xóa tệp tạm của AI: {}{extra}", "Deleted AI temp files: {}{extra}", done[..done.len().min(3)].join(", ")),
            result.freed_bytes,
            result.trashed_bytes,
            result.deleted_files,
            true,
        );
    }
    result.duration_ms = started.elapsed().as_millis() as u64;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Sandbox {
        base: PathBuf,
        root: PathBuf,
    }

    impl Sandbox {
        fn new(name: &str) -> Self {
            let temp = real_path(&std::env::temp_dir()).unwrap();
            let base = temp.join(format!("syssweep-ai-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&base);
            let root = base.join("Temp").join("claude");
            fs::create_dir_all(&root).unwrap();
            Self { base, root }
        }

        /// Mục 60 MB (tệp thưa trên đĩa) trong phiên `s\111122223333`.
        fn item(&self, inside: &str) -> PathBuf {
            let dir = self.root.join("s").join("111122223333").join("scratchpad").join(inside);
            fs::create_dir_all(&dir).unwrap();
            File::create(dir.join("to.bin")).unwrap().set_len(60 * 1024 * 1024).unwrap();
            dir
        }

        fn verdicts(&self, evidence: &Evidence) -> BTreeMap<String, Option<String>> {
            let tree = measure(&verbatim(&self.root), &self.root, KEEP_LEVELS + 2, AI_TEMP_SCAN.begin()).unwrap();
            let mut out = Vec::new();
            for session in tree.children.iter().flat_map(|g| &g.children) {
                units(session).for_each(|u| judge(u, Some("Thử"), evidence, &mut out));
            }
            out.into_iter().map(|v| (v.node.name(), v.locked)).collect()
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.base);
        }
    }

    fn evidence(docs: &[&str], commands: &[&str]) -> Evidence {
        Evidence {
            commands: commands.iter().map(|c| c.to_string()).collect(),
            mentions: Mentions::new(
                docs.iter()
                    .map(|t| Doc {
                        label: "Thử › hang-viec.md".into(),
                        text: t.to_string(),
                        project: t.strip_prefix("[khác]").map(|_| "Khác".to_string()),
                    })
                    .collect(),
            ),
            // Mọi tệp vừa tạo đều coi như đã cũ
            idle_since: SystemTime::now() + Duration::from_secs(3600),
        }
    }

    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn test_locks_items_that_may_still_matter() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let sb = Sandbox::new("khoa");
        for name in ["cu-1", "kho-2", "csdl-3", "khoa-4", "chay-5", "nhac-6/ben-trong", "perf", "bench/x"] {
            sb.item(name);
        }
        fs::create_dir_all(sb.item("kho-2").join("sau").join(".git")).unwrap();
        fs::write(sb.item("csdl-3").join("PG_VERSION"), "16").unwrap();
        fs::write(sb.item("khoa-4").join(".env"), "x").unwrap();
        let ev = evidence(
            &["[khác] cu-1", "đo lại bằng `nhac-6`, xem thêm perf và cu-11, bench/x/kq.txt"],
            &[r"bash c:\u\temp\claude\s\111122223333\scratchpad\chay-5\a.sh"],
        );
        let got = sb.verdicts(&ev);
        assert_eq!(got["cu-1"], None);
        assert_eq!(got["perf"], None, "tên quá chung thì phải đi kèm thư mục cha");
        for (name, word) in [
            ("kho-2", "kho mã nguồn"),
            ("csdl-3", "cơ sở dữ liệu"),
            ("khoa-4", ".env"),
            ("chay-5", "đang chạy"),
            ("nhac-6", "hang-viec.md"),
            ("bench", "hang-viec.md"),
        ] {
            assert!(got[name].as_ref().is_some_and(|r| r.contains(word)), "{name}: {:?}", got[name]);
        }

        let recent = Evidence { idle_since: SystemTime::now() - Duration::from_secs(3600), ..evidence(&[], &[]) };
        assert!(sb.verdicts(&recent).values().all(Option::is_some));
    }

    #[test]
    fn test_mentioned_folder_is_split_and_keeps_what_its_scripts_use() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let sb = Sandbox::new("tach");
        for name in ["do-1/cong-cu-9", "do-1/mau-7", "do-1/kq-8-cu", "do-1/cu-1/nguon-chung-5"] {
            sb.item(name);
        }
        let tool = sb.item("do-1/cong-cu-9");
        fs::write(tool.join("chay.sh"), "node x.mjs ../mau-7 ../kq-8-$BO").unwrap();
        let got = sb.verdicts(&evidence(&["chạy `do-1/cong-cu-9/chay.sh`, đồ đo ở `do-1`, từ nguon-chung-5"], &[]));
        assert_eq!(got["cu-1"], None);
        assert!(!got.contains_key("do-1"));
        for name in ["cong-cu-9", "mau-7", "kq-8-cu"] {
            assert!(got[name].is_some(), "{name} phải được giữ");
        }
    }

    #[test]
    fn test_delete_removes_links_but_not_their_targets() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let sb = Sandbox::new("xoa");
        let project = sb.base.join("du-an-that");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("quan-trong.txt"), "giữ").unwrap();
        let old = sb.item("cu-1");
        let kept = sb.item("giu-2");
        fs::write(old.join("package.json"), "{}").unwrap();
        let link = old.join("node_modules");
        let ok = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([&link, &project])
            .output()
            .is_ok_and(|o| o.status.success());
        assert!(ok && link.join("quan-trong.txt").exists());
        let mut perms = fs::metadata(old.join("package.json")).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(old.join("package.json"), perms).unwrap();

        let ev = evidence(&["còn cần giu-2"], &[]);
        let ask = |p: &Path| delete_in(std::slice::from_ref(&sb.root), &[p.to_string_lossy().to_string()], &ev, |_| HashMap::new());

        // Đang có chương trình mở tệp bên trong: không mất tệp nào
        let open = File::open(old.join("to.bin")).unwrap();
        let res = ask(&old).unwrap();
        assert_eq!((res.deleted_files, res.skipped_count), (0, 1));
        assert!(old.join("package.json").exists() && link.exists());
        drop(open);

        let res = ask(&old).unwrap();
        assert_eq!((res.deleted_files, res.skipped_count), (2, 0), "{:?}", res.details);
        assert!(!old.exists());
        assert_eq!(fs::read_to_string(project.join("quan-trong.txt")).unwrap(), "giữ");

        assert_eq!(ask(&kept).unwrap().deleted_files, 0);
        assert!(kept.join("to.bin").exists());
    }

    #[test]
    fn test_delete_refuses_paths_outside_a_session() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let sb = Sandbox::new("ngoai");
        let item = sb.item("cu-1");
        let ev = evidence(&[], &[]);
        for bad in [
            sb.root.clone(),
            item.parent().unwrap().to_path_buf(),
            item.join("..").join("..").join("..").join("..").join("..").join("khac"),
            sb.base.join("du-an"),
            PathBuf::from(r"D:\viec"),
        ] {
            let res = delete_in(std::slice::from_ref(&sb.root), &[bad.to_string_lossy().to_string()], &ev, |_| HashMap::new());
            assert!(res.is_err(), "{}", bad.display());
        }
        // Tệp bên trong một mục cũng không phải thứ đã được xét
        let inner = item.join("to.bin").to_string_lossy().to_string();
        assert_eq!(delete_in(std::slice::from_ref(&sb.root), &[inner], &ev, |_| HashMap::new()).unwrap().deleted_files, 0);
        assert!(item.join("to.bin").exists());
    }

    #[test]
    fn test_second_temp_folder_is_cleaned_and_running_programs_are_seen() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let (old, new) = (Sandbox::new("goc-cu"), Sandbox::new("goc-moi"));
        let roots = [old.root.clone(), new.root.clone()];
        let (free, busy) = (new.item("cu-1"), new.item("chay-2"));
        let ev = evidence(&[], &["bash /d/tam/claude/s/111122223333/scratchpad/chay-2/a.sh".replace('/', "\\").as_str()]);
        let ask = |p: &Path| delete_in(&roots, &[p.to_string_lossy().to_string()], &ev, |_| HashMap::new()).unwrap();
        assert_eq!(ask(&free).deleted_files, 1);
        assert_eq!(ask(&busy).deleted_files, 0);
        assert!(!free.exists() && busy.exists());
    }

    #[test]
    fn test_session_folder_names_map_to_projects() {
        let projects = vec![
            (slug(Path::new(r"D:\viec\shop")), "shop".to_string()),
            (slug(Path::new(r"D:\viec\shop-manager_v2")), "shop-manager_v2".to_string()),
        ];
        let find = |f: &str| project_of_slug(f, &projects);
        assert_eq!(find("D--viec-shop-manager-v2-wt-KM1").as_deref(), Some("shop-manager_v2"));
        assert_eq!(find("D--viec-shop").as_deref(), Some("shop"));
        assert_eq!(find("D--viec-shopxx"), None);
    }

    /// Chỉ đọc, chạy tay: `cargo test thu_tren_may_that -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn thu_tren_may_that() {
        for hours in [12, 24] {
            let r = scan_ai_temp(hours).unwrap();
            println!(
                "== {hours} giờ: tổng {} MB, xóa được {} MB, nhỏ {} MB, {} ms",
                r.total_bytes >> 20, r.deletable_bytes >> 20, r.other_bytes >> 20, r.duration_ms
            );
            println!("JSON {}", serde_json::to_string(&r).unwrap());
            for i in &r.items {
                println!(
                    "{:>7} MB {} [{}] {} | {} | {}",
                    i.size_bytes >> 20, i.last_used, i.project.as_deref().unwrap_or("?"), i.name,
                    i.locked_reason.as_deref().unwrap_or("XÓA ĐƯỢC"), i.note.as_deref().unwrap_or("")
                );
            }
        }
    }
}

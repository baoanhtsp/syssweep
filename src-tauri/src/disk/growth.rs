//! Nhớ dung lượng từng thư mục sau mỗi lần quét, để lần sau chỉ ra chỗ nào phình ra.
//! Chỉ lưu tên và dung lượng, không đọc nội dung tệp.

use crate::tr;
use crate::util::{app_data_dir, is_admin, now_iso};
use chrono::Local;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub(super) const MIN_DIR_BYTES: u64 = 1024 * 1024;
/// serde_json dừng ở 128 tầng lồng nhau, mỗi thư mục tốn hai tầng.
const MAX_DEPTH: usize = 50;
const KEEP_PER_ROOT: usize = 12;
/// Tăng ít hơn mức này thì không đáng nêu thành "chỗ phình ra".
const MIN_HOTSPOT_BYTES: u64 = 10 * 1024 * 1024;
const MAX_HOTSPOTS: usize = 8;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
struct Node {
    #[serde(rename = "s")]
    size: u64,
    #[serde(rename = "f", default, skip_serializing_if = "std::ops::Not::not")]
    is_file: bool,
    #[serde(rename = "c", default, skip_serializing_if = "BTreeMap::is_empty")]
    children: BTreeMap<String, Node>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotInfo {
    #[serde(default)]
    pub id: String,
    pub root: String,
    pub taken_at: String,
    pub total_bytes: u64,
    pub total_files: u64,
    /// Quét với quyền Admin đọc được nhiều thư mục hơn, nên so với bản không có quyền thì lệch.
    pub admin: bool,
    pub unreadable_dirs: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GrowthNode {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub before: u64,
    pub after: u64,
    /// "new" | "gone" | "changed"
    pub status: &'static str,
    pub children: Vec<GrowthNode>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GrowthReport {
    pub before: SnapshotInfo,
    pub after: SnapshotInfo,
    /// Các chỗ sâu nhất giải thích được phần tăng thêm, lớn nhất trước.
    pub hotspots: Vec<GrowthNode>,
    pub changes: Vec<GrowthNode>,
}

/// Một thư mục hoặc tệp lớn gặp trong lúc quét.
pub(super) struct Seen {
    pub path: PathBuf,
    pub size: u64,
    pub is_file: bool,
}

struct Snapshot {
    info: SnapshotInfo,
    tree: Node,
}

/// Lần quét gần nhất, để người dùng bấm lưu mà không phải quét lại.
static LAST_SCAN: Mutex<Option<Snapshot>> = Mutex::new(None);

fn build_tree(root: &Path, seen: Vec<Seen>, total: u64) -> Node {
    let mut tree = Node { size: total, ..Default::default() };
    for item in seen {
        let Ok(rel) = item.path.strip_prefix(root) else { continue };
        let parts: Vec<_> = rel.iter().map(|p| p.to_string_lossy().to_string()).collect();
        if parts.is_empty() || parts.len() > MAX_DEPTH {
            continue;
        }
        let node = parts.into_iter().fold(&mut tree, |at, name| at.children.entry(name).or_default());
        node.size = item.size;
        node.is_file = item.is_file;
    }
    tree
}

fn root_key(root: &str) -> String {
    let text = root.trim_end_matches('\\').to_lowercase();
    Sha256::digest(text.as_bytes())[..8].iter().map(|b| format!("{b:02x}")).collect()
}

fn snapshots_dir() -> Result<PathBuf, String> {
    let dir = app_data_dir()?.join("snapshots");
    fs::create_dir_all(&dir)
        .map_err(|e| tr!("Không tạo được thư mục lưu lần quét: {e}", "Could not create the scan history folder: {e}"))?;
    Ok(dir)
}

fn is_valid_id(id: &str) -> bool {
    id.split_once('-').is_some_and(|(key, at)| {
        key.len() == 16
            && key.bytes().all(|b| b.is_ascii_hexdigit())
            && (14..=20).contains(&at.len())
            && at.bytes().all(|b| b.is_ascii_digit())
    })
}

fn snapshot_file(dir: &Path, id: &str) -> Result<PathBuf, String> {
    if is_valid_id(id) {
        Ok(dir.join(format!("{id}.json")))
    } else {
        Err(tr!("Mã lần quét không hợp lệ", "Invalid scan ID"))
    }
}

/// Dòng đầu là thông tin chung, phần sau là cây: liệt kê các lần quét không phải đọc cả cây.
fn write_snapshot(dir: &Path, id: &str, snapshot: &Snapshot) -> Result<(), String> {
    let failed = |e: String| tr!("Không lưu được lần quét: {e}", "Could not save this scan: {e}");
    let file = snapshot_file(dir, id)?;
    let tmp = file.with_extension("tmp");
    let write = || -> std::io::Result<()> {
        let mut out = BufWriter::new(File::create(&tmp)?);
        serde_json::to_writer(&mut out, &snapshot.info)?;
        out.write_all(b"\n")?;
        serde_json::to_writer(&mut out, &snapshot.tree)?;
        out.flush()?;
        drop(out);
        fs::rename(&tmp, &file)
    };
    write().map_err(|e| {
        let _ = fs::remove_file(&tmp);
        failed(e.to_string())
    })
}

fn read_info(file: &Path) -> Option<(SnapshotInfo, BufReader<File>)> {
    let id = file.file_stem()?.to_str().filter(|id| is_valid_id(id))?.to_string();
    let mut reader = BufReader::new(File::open(file).ok()?);
    let mut line = String::new();
    reader.by_ref().take(64 * 1024).read_line(&mut line).ok()?;
    let info: SnapshotInfo = serde_json::from_str(&line).ok()?;
    Some((SnapshotInfo { id, ..info }, reader))
}

fn read_snapshot(dir: &Path, id: &str) -> Result<Snapshot, String> {
    let file = snapshot_file(dir, id)?;
    read_info(&file)
        .and_then(|(info, reader)| Some(Snapshot { info, tree: serde_json::from_reader(reader).ok()? }))
        .ok_or_else(|| tr!("Không đọc được lần quét này, có thể tệp đã hỏng hoặc đã bị xóa", "This scan could not be read. Its file may be damaged or deleted"))
}

/// Mới nhất trước.
fn list_in(dir: &Path) -> Vec<SnapshotInfo> {
    let mut found: Vec<SnapshotInfo> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| Some(read_info(&e.path())?.0))
        .collect();
    found.sort_by(|a, b| stamp(&b.id).cmp(stamp(&a.id)));
    found
}

fn stamp(id: &str) -> &str {
    id.split_once('-').map_or("", |(_, at)| at)
}

fn stamp_value(id: &str) -> i64 {
    chrono::NaiveDateTime::parse_from_str(stamp(id).get(..14).unwrap_or(""), "%Y%m%d%H%M%S")
        .map_or(0, |t| t.and_utc().timestamp())
}

/// Bản nên bỏ khi quá nhiều: bản nằm sát hai bản bên cạnh nhất. Quét liền tay nhiều lần
/// không đẩy mất bản của tuần trước; bản cũ nhất và mới nhất luôn được giữ.
fn one_to_drop(newest_first: &[SnapshotInfo]) -> Option<&str> {
    if newest_first.len() <= KEEP_PER_ROOT {
        return None;
    }
    newest_first
        .windows(3)
        .min_by_key(|w| stamp_value(&w[0].id) - stamp_value(&w[2].id))
        .map(|w| w[1].id.as_str())
}

fn save_in(dir: &Path, snapshot: &Snapshot) -> Result<SnapshotInfo, String> {
    let key = root_key(&snapshot.info.root);
    let id = format!("{key}-{}", Local::now().format("%Y%m%d%H%M%S%3f"));
    write_snapshot(dir, &id, snapshot)?;
    let mine: Vec<SnapshotInfo> = list_in(dir).into_iter().filter(|s| s.id.starts_with(&key)).collect();
    if let Some(old) = one_to_drop(&mine) {
        let _ = fs::remove_file(snapshot_file(dir, old)?);
    }
    Ok(SnapshotInfo { id, ..snapshot.info.clone() })
}

/// Gọi sau mỗi lần quét xong. Tự lưu khi quét cả ổ, hoặc thư mục đã từng được lưu.
pub(super) fn remember_scan(root: &Path, seen: Vec<Seen>, totals: (u64, u64, u64), keep: bool) {
    let (total_bytes, total_files, unreadable_dirs) = totals;
    let root_text = root.to_string_lossy().to_string();
    let snapshot = Snapshot {
        tree: build_tree(root, seen, total_bytes),
        info: SnapshotInfo {
            id: String::new(),
            root: root_text.clone(),
            taken_at: now_iso(),
            total_bytes,
            total_files,
            admin: is_admin(),
            unreadable_dirs,
        },
    };
    if keep {
        if let Ok(dir) = snapshots_dir() {
            let key = root_key(&root_text);
            let is_drive = root.parent().is_none();
            if is_drive || list_in(&dir).iter().any(|s| s.id.starts_with(&key)) {
                // Lưu không được thì lần quét vẫn dùng bình thường.
                let _ = save_in(&dir, &snapshot);
            }
        }
    }
    if let Ok(mut last) = LAST_SCAN.lock() {
        *last = Some(snapshot);
    }
}

pub fn save_last_scan(root: String) -> Result<SnapshotInfo, String> {
    let last = LAST_SCAN.lock().map_err(|e| e.to_string())?;
    let snapshot = last
        .as_ref()
        .filter(|s| root_key(&s.info.root) == root_key(&root))
        .ok_or_else(|| tr!("Hãy quét lại thư mục này rồi mới lưu", "Scan this folder again before saving"))?;
    save_in(&snapshots_dir()?, snapshot)
}

pub fn list_snapshots() -> Result<Vec<SnapshotInfo>, String> {
    Ok(list_in(&snapshots_dir()?))
}

pub fn delete_snapshots(ids: Vec<String>) -> Result<Vec<SnapshotInfo>, String> {
    let dir = snapshots_dir()?;
    for id in &ids {
        match fs::remove_file(snapshot_file(&dir, id)?) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(tr!("Không xóa được lần quét: {e}", "Could not delete this scan: {e}"));
            }
            _ => {}
        }
    }
    Ok(list_in(&dir))
}

/// Một ô của biểu đồ. `path` rỗng là phần gộp các mục nhỏ.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MapNode {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub is_dir: bool,
    pub children: Vec<MapNode>,
}

const MAP_DEPTH: usize = 4;
const MAP_MAX_CHILDREN: usize = 40;

fn map_node(name: &str, path: &str, node: &Node, depth: usize, floor: u64) -> MapNode {
    let mut kids: Vec<(&String, &Node)> = if depth == 0 { Vec::new() } else { node.children.iter().collect() };
    kids.sort_by_key(|(_, n)| std::cmp::Reverse(n.size));
    let mut children: Vec<MapNode> = kids
        .into_iter()
        .take(MAP_MAX_CHILDREN)
        .filter(|(_, n)| n.size >= floor)
        .map(|(child, n)| map_node(child, &format!("{}\\{child}", path.trim_end_matches('\\')), n, depth - 1, floor))
        .collect();
    let rest = node.size.saturating_sub(children.iter().map(|c| c.size).sum());
    if !children.is_empty() && rest >= floor {
        children.push(MapNode { name: String::new(), path: String::new(), size: rest, is_dir: false, children: Vec::new() });
        children.sort_by_key(|c| std::cmp::Reverse(c.size));
    }
    MapNode { name: name.to_string(), path: path.to_string(), size: node.size, is_dir: !node.is_file, children }
}

/// Cây dung lượng của lần quét gần nhất, đủ cho biểu đồ mà không phải quét lại.
pub fn disk_map(path: String) -> Result<MapNode, String> {
    let last = LAST_SCAN.lock().map_err(|e| e.to_string())?;
    let snapshot = last
        .as_ref()
        .filter(|s| root_key(&s.info.root) == root_key(&path))
        .ok_or_else(|| tr!("Hãy quét lại thư mục này để xem biểu đồ", "Scan this folder again to see the chart"))?;
    let floor = (snapshot.tree.size / 1000).max(MIN_DIR_BYTES);
    Ok(map_node(&snapshot.info.root, &snapshot.info.root, &snapshot.tree, MAP_DEPTH, floor))
}

fn change_of(name: &str, path: &str, before: Option<&Node>, after: Option<&Node>, floor: u64) -> GrowthNode {
    let none = Node::default();
    let (old, new) = (before.unwrap_or(&none), after.unwrap_or(&none));
    let mut names: Vec<&String> = old.children.keys().chain(new.children.keys()).collect();
    names.sort_unstable();
    names.dedup();
    let mut children: Vec<GrowthNode> = names
        .into_iter()
        .map(|n| {
            let child_path = format!("{}\\{n}", path.trim_end_matches('\\'));
            change_of(n, &child_path, old.children.get(n), new.children.get(n), floor)
        })
        .filter(|c| c.before.abs_diff(c.after) >= floor)
        .collect();
    children.sort_by_key(|c| std::cmp::Reverse(c.before.abs_diff(c.after)));
    GrowthNode {
        name: name.to_string(),
        path: path.to_string(),
        is_dir: !after.or(before).is_some_and(|n| n.is_file),
        before: old.size,
        after: new.size,
        status: match (before, after) {
            (None, _) => "new",
            (_, None) => "gone",
            _ => "changed",
        },
        children,
    }
}

/// Đi xuống chừng nào các con lớn còn giải thích được phần lớn mức tăng của cha.
fn collect_hotspots(node: &GrowthNode, big: u64, out: &mut Vec<GrowthNode>) {
    let grew = |n: &GrowthNode| n.after.saturating_sub(n.before);
    let main: Vec<&GrowthNode> = node.children.iter().filter(|c| grew(c) >= big).collect();
    let explained: u64 = main.iter().map(|c| grew(c)).sum();
    if explained > 0 && explained as f64 >= grew(node) as f64 * 0.6 {
        main.into_iter().for_each(|c| collect_hotspots(c, big, out));
    } else if grew(node) >= big {
        out.push(GrowthNode { children: Vec::new(), ..node.clone() });
    }
}

fn compare(before: Snapshot, after: Snapshot) -> GrowthReport {
    let root = after.info.root.clone();
    let whole = change_of(&root, &root, Some(&before.tree), Some(&after.tree), MIN_DIR_BYTES);
    let growth: u64 = whole.children.iter().map(|c| c.after.saturating_sub(c.before)).sum();
    let big = MIN_HOTSPOT_BYTES.max(growth / 20);
    let mut hotspots = Vec::new();
    for child in &whole.children {
        collect_hotspots(child, big, &mut hotspots);
    }
    hotspots.sort_by_key(|h| std::cmp::Reverse(h.after - h.before));
    hotspots.truncate(MAX_HOTSPOTS);
    GrowthReport { before: before.info, after: after.info, hotspots, changes: whole.children }
}

pub fn compare_snapshots(before_id: String, after_id: String) -> Result<GrowthReport, String> {
    let dir = snapshots_dir()?;
    let (before, after) = rayon::join(|| read_snapshot(&dir, &before_id), || read_snapshot(&dir, &after_id));
    let (before, after) = (before?, after?);
    if root_key(&before.info.root) != root_key(&after.info.root) {
        return Err(tr!("Hai lần quét không cùng một thư mục", "The two scans are not of the same folder"));
    }
    Ok(compare(before, after))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1024 * 1024;

    fn seen(path: &str, mb: u64, is_file: bool) -> Seen {
        Seen { path: PathBuf::from(path), size: mb * MB, is_file }
    }

    fn snapshot(items: Vec<Seen>, total_mb: u64) -> Snapshot {
        Snapshot {
            tree: build_tree(Path::new(r"C:\"), items, total_mb * MB),
            info: SnapshotInfo {
                id: String::new(),
                root: r"C:\".into(),
                taken_at: "2026-12-26T10:00:00+07:00".into(),
                total_bytes: total_mb * MB,
                total_files: 9,
                admin: false,
                unreadable_dirs: 0,
            },
        }
    }

    fn folder(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("syssweep-growth-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn points_at_the_deepest_folder_that_grew() {
        let before = snapshot(vec![seen(r"C:\Users", 100, false), seen(r"C:\Users\a", 100, false), seen(r"C:\Users\a\Temp", 20, false), seen(r"C:\Windows", 500, false)], 600);
        let after = snapshot(
            vec![
                seen(r"C:\Users", 1100, false),
                seen(r"C:\Users\a", 1100, false),
                seen(r"C:\Users\a\Temp", 720, false),
                seen(r"C:\Users\a\Video", 300, false),
                seen(r"C:\Users\a\Video\phim.mp4", 290, true),
                seen(r"C:\Windows", 505, false),
            ],
            1605,
        );
        let report = compare(before, after);
        let hot: Vec<_> = report.hotspots.iter().map(|h| (h.path.as_str(), h.after - h.before, h.status)).collect();
        assert_eq!(
            hot,
            [(r"C:\Users\a\Temp", 700 * MB, "changed"), (r"C:\Users\a\Video\phim.mp4", 290 * MB, "new")],
            "Windows chỉ tăng 5 MB nên không nêu"
        );
        assert!(!report.hotspots[1].is_dir);
        assert_eq!(report.changes[0].path, r"C:\Users");
        assert_eq!(report.changes[1].path, r"C:\Windows");
    }

    #[test]
    fn growth_spread_over_many_small_folders_stays_at_the_parent() {
        let many = |mb: u64| {
            let mut items: Vec<Seen> = (0..100).map(|i| seen(&format!(r"C:\Kho\{i}"), mb, false)).collect();
            items.push(seen(r"C:\Kho", mb * 100, false));
            items
        };
        let report = compare(snapshot(many(2), 200), snapshot(many(5), 500));
        assert_eq!(report.hotspots.len(), 1);
        assert_eq!(report.hotspots[0].path, r"C:\Kho");
    }

    #[test]
    fn shrinking_and_vanished_folders_are_listed_but_not_blamed() {
        let report = compare(
            snapshot(vec![seen(r"C:\Cu", 300, false), seen(r"C:\Bot", 50, false)], 350),
            snapshot(vec![seen(r"C:\Bot", 10, false)], 10),
        );
        assert!(report.hotspots.is_empty());
        let rows: Vec<_> = report.changes.iter().map(|c| (c.name.as_str(), c.before / MB, c.after / MB, c.status)).collect();
        assert_eq!(rows, [("Cu", 300, 0, "gone"), ("Bot", 50, 10, "changed")]);
    }

    #[test]
    fn saves_lists_reads_back_and_ignores_broken_files() {
        let dir = folder("luu");
        let saved = save_in(&dir, &snapshot(vec![seen(r"C:\Ảnh cưới", 40, false)], 40)).unwrap();
        fs::write(dir.join("0123456789abcdef-20261226000000000.json"), "hỏng").unwrap();
        fs::write(dir.join("ghi-chu.json"), "{}").unwrap();
        let listed = list_in(&dir);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, saved.id);
        assert_eq!(listed[0].root, r"C:\");
        let back = read_snapshot(&dir, &saved.id).unwrap();
        assert_eq!(back.tree.children["Ảnh cưới"].size, 40 * MB);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn ids_cannot_point_outside_the_folder() {
        for bad in ["..", r"..\..\x", "0123456789abcdef-1", "0123456789abcdef-2026122600000012x", "xyz-20261226000000000", ""] {
            assert!(!is_valid_id(bad), "{bad}");
        }
        assert!(is_valid_id("0123456789abcdef-20261226000000000"));
    }

    #[test]
    fn crowded_scans_are_dropped_before_old_ones() {
        let info = |at: &str| SnapshotInfo { id: format!("0123456789abcdef-{at}000"), ..snapshot(vec![], 1).info };
        // Mới nhất trước: 11 lần quét trong cùng một giờ và hai lần của các tuần trước.
        let mut list: Vec<_> = (0..11).rev().map(|m| info(&format!("2026122610{m:02}00"))).collect();
        list.push(info("20261219100000"));
        list.push(info("20261201100000"));
        let dropped = one_to_drop(&list).unwrap().to_string();
        assert!(dropped.contains("20261226"), "{dropped}");
        assert_ne!(dropped, list[0].id);
        list.truncate(KEEP_PER_ROOT);
        assert!(one_to_drop(&list).is_none());
    }

    #[test]
    fn chart_groups_small_items_and_adds_up() {
        let snap = snapshot(vec![seen(r"C:\Lon", 700, false), seen(r"C:\Lon\a", 500, false), seen(r"C:\Vua", 200, false)], 1000);
        let map = map_node(r"C:\", r"C:\", &snap.tree, MAP_DEPTH, MB);
        let rows: Vec<_> = map.children.iter().map(|c| (c.path.as_str(), c.size / MB)).collect();
        assert_eq!(rows, [(r"C:\Lon", 700), (r"C:\Vua", 200), ("", 100)]);
        assert_eq!(map.children[0].children.iter().map(|c| c.size).sum::<u64>(), 700 * MB);
        assert!(map.children[1].children.is_empty(), "không có gì bên trong thì không vẽ phần còn lại");
    }

    #[test]
    fn very_deep_folders_still_round_trip() {
        let deep = (0..MAX_DEPTH).fold(String::from("C:"), |p, i| format!(r"{p}\{i}"));
        let dir = folder("sau");
        let saved = save_in(&dir, &snapshot(vec![seen(&deep, 5, false), seen(&format!(r"{deep}\nua"), 5, false)], 5)).unwrap();
        assert!(read_snapshot(&dir, &saved.id).is_ok());
        let _ = fs::remove_dir_all(dir);
    }
}

//! Bộ đệm của từng phần mềm. Chỉ liệt kê phần mềm có trên máy, và không mục nào được chọn sẵn.
//!
//! Luật thêm mục mới: chỉ nhận thư mục mà phần mềm tự tạo lại được. Không bao giờ nhận
//! `Service Worker`, `IndexedDB`, `Local Storage`, cookie, tin nhắn, bản nháp hay tệp chưa đồng bộ.

use super::CleanTargetSpec;
use crate::util::{env_path, is_reparse_point, reg_read_string_path};
use crate::{tr, trs};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use windows_sys::Win32::System::Registry::HKEY_CURRENT_USER;

/// Bộ đệm mà nhân Chromium (trình duyệt, Electron, WebView2) tự dựng lại.
const WEB_CACHES: [&str; 9] = [
    "Cache",
    "Code Cache",
    "GPUCache",
    "DawnCache",
    "DawnGraphiteCache",
    "DawnWebGPUCache",
    "GrShaderCache",
    "ShaderCache",
    "GPUPersistentCache",
];

const STALE_DOWNLOAD_DAYS: u64 = 7;

struct Dirs {
    local: PathBuf,
    roaming: PathBuf,
    home: PathBuf,
    program_data: PathBuf,
    windir: PathBuf,
}

/// Cách tìm thư mục của một mục.
enum At {
    Local(&'static [&'static str]),
    Roaming(&'static [&'static str]),
    Home(&'static [&'static str]),
    ProgramData(&'static [&'static str]),
    Windows(&'static [&'static str]),
    /// Bộ đệm web trong thư mục dữ liệu của phần mềm viết bằng Electron hoặc WebView2.
    LocalWeb(&'static str),
    RoamingWeb(&'static str),
    /// `(thư mục cha, đầu tên thư mục con, các thư mục bên trong)`.
    LocalEach(&'static str, &'static str, &'static [&'static str]),
    RoamingEach(&'static str, &'static str, &'static [&'static str]),
}

/// Câu mô tả dùng chung cho nhiều phần mềm.
enum About {
    Chat,
    Browser,
    App,
    Launcher,
    Logs,
    Package,
    Build,
}

impl About {
    fn text(&self) -> &'static str {
        match self {
            About::Chat => trs!(
                "Trang và ảnh lưu tạm. Tin nhắn, tệp đã tải và đăng nhập giữ nguyên",
                "Cached pages and pictures. Messages, downloaded files and your sign-in are kept"
            ),
            About::Browser => trs!(
                "Bộ đệm trang web. Mật khẩu, cookie, lịch sử và tiện ích giữ nguyên",
                "Web page cache. Passwords, cookies, history and extensions are kept"
            ),
            About::App => trs!(
                "Tệp lưu tạm, phần mềm tự tạo lại khi mở. Tài liệu và cài đặt giữ nguyên",
                "Temporary files the app rebuilds when it opens. Documents and settings are kept"
            ),
            About::Launcher => trs!(
                "Trang cửa hàng lưu tạm. Trò chơi và đăng nhập giữ nguyên",
                "Cached store pages. Games and your sign-in are kept"
            ),
            About::Logs => trs!("Nhật ký cũ, chỉ cần khi tìm lỗi", "Old logs, only needed for troubleshooting"),
            About::Package => trs!(
                "Gói đã tải về, lần cài sau tải lại từ mạng",
                "Downloaded packages, downloaded again on the next install"
            ),
            About::Build => trs!(
                "Kết quả dựng lưu tạm. Lần dựng sau sẽ chậm hơn, mã nguồn giữ nguyên",
                "Cached build output. The next build is slower; source code is kept"
            ),
        }
    }
}

struct Rule {
    id: &'static str,
    category: &'static str,
    name: &'static str,
    about: About,
    places: &'static [At],
    /// Phần mềm phải đóng trước khi dọn.
    close_first: &'static [&'static str],
}

const fn rule(
    id: &'static str,
    category: &'static str,
    name: &'static str,
    about: About,
    places: &'static [At],
    close_first: &'static [&'static str],
) -> Rule {
    Rule { id, category, name, about, places, close_first }
}

const RULES: &[Rule] = &[
    // Nhắn tin, họp
    rule("zalo_cache", "apps", "Zalo", About::Chat, &[At::RoamingWeb("ZaloData")], &["zalo.exe"]),
    rule(
        "telegram_cache",
        "apps",
        "Telegram",
        About::Chat,
        &[At::RoamingEach(r"Telegram Desktop\tdata", "user_data", &["cache", "media_cache"])],
        &["telegram.exe"],
    ),
    rule("discord_cache", "apps", "Discord", About::Chat, &[At::RoamingWeb("discord")], &["discord.exe"]),
    rule("slack_cache", "apps", "Slack", About::Chat, &[At::RoamingWeb("Slack")], &["slack.exe"]),
    rule(
        "teams_cache",
        "apps",
        "Microsoft Teams",
        About::Chat,
        &[
            At::RoamingWeb(r"Microsoft\Teams"),
            At::LocalWeb(r"Packages\MSTeams_8wekyb3d8bbwe\LocalCache\Microsoft\MSTeams\EBWebView"),
        ],
        &["teams.exe", "ms-teams.exe"],
    ),
    rule("signal_cache", "apps", "Signal", About::Chat, &[At::RoamingWeb("Signal")], &["signal.exe"]),
    rule(
        "whatsapp_cache",
        "apps",
        "WhatsApp",
        About::Chat,
        &[At::LocalWeb(r"Packages\5319275A.WhatsAppDesktop_cv1g1gvanyjgm\LocalCache\EBWebView")],
        &["whatsapp.exe", "whatsapp.root.exe"],
    ),
    rule("zoom_logs", "apps", "Zoom", About::Logs, &[At::Roaming(&[r"Zoom\logs"])], &["zoom.exe"]),
    // Làm việc, đồ họa, video
    rule("notion_cache", "apps", "Notion", About::App, &[At::RoamingWeb("Notion")], &["notion.exe"]),
    rule("postman_cache", "apps", "Postman", About::App, &[At::RoamingWeb("Postman")], &["postman.exe"]),
    rule(
        "spotify_cache",
        "apps",
        "Spotify",
        About::App,
        &[At::LocalWeb(r"Spotify\Browser")],
        &["spotify.exe"],
    ),
    rule(
        "adobe_media_cache",
        "apps",
        "Adobe Premiere, After Effects",
        About::App,
        &[At::Roaming(&[
            r"Adobe\Common\Media Cache Files",
            r"Adobe\Common\Media Cache",
            r"Adobe\Common\Peak Files",
        ])],
        &["adobe premiere pro.exe", "afterfx.exe", "adobe media encoder.exe", "adobe audition.exe"],
    ),
    rule(
        "obs_cache",
        "apps",
        "OBS Studio",
        About::App,
        &[
            At::RoamingWeb(r"obs-studio\plugin_config\obs-browser"),
            At::Roaming(&[r"obs-studio\logs", r"obs-studio\crashes", r"obs-studio\profiler_data"]),
        ],
        &["obs64.exe"],
    ),
    rule("vlc_cache", "apps", "VLC", About::App, &[At::Roaming(&[r"vlc\art"])], &["vlc.exe"]),
    // Trò chơi
    rule("steam_cache", "apps", "Steam", About::Launcher, &[At::LocalWeb(r"Steam\htmlcache")], &["steam.exe"]),
    rule(
        "epic_cache",
        "apps",
        "Epic Games",
        About::Launcher,
        &[At::LocalEach(r"EpicGamesLauncher\Saved", "webcache", WEB_CACHES_REF), At::Local(&[r"EpicGamesLauncher\Saved\Logs"])],
        &["epicgameslauncher.exe"],
    ),
    rule(
        "battlenet_cache",
        "apps",
        "Battle.net",
        About::Launcher,
        &[At::Local(&[r"Battle.net\Cache"]), At::ProgramData(&[r"Blizzard Entertainment\Battle.net\Cache"])],
        &["battle.net.exe"],
    ),
    rule(
        "ea_cache",
        "apps",
        "EA app",
        About::Launcher,
        &[At::LocalWeb(r"Electronic Arts\EA Desktop\CEF\BrowserCache\EADesktop")],
        &["eadesktop.exe"],
    ),
    // Trình duyệt khác
    rule(
        "opera_cache",
        "browsers",
        "Opera",
        About::Browser,
        &[
            At::LocalWeb(r"Opera Software\Opera Stable"),
            At::LocalWeb(r"Opera Software\Opera GX Stable"),
        ],
        &["opera.exe"],
    ),
    rule("vivaldi_cache", "browsers", "Vivaldi", About::Browser, &[At::LocalWeb(r"Vivaldi\User Data")], &["vivaldi.exe"]),
    rule("chromium_cache", "browsers", "Chromium", About::Browser, &[At::LocalWeb(r"Chromium\User Data")], &[]),
    // Đồ họa, Windows
    rule(
        "gpu_shaders",
        "system",
        "Shader Cache DirectX, AMD, Intel",
        About::App,
        &[
            At::Local(&["D3DSCache", r"AMD\DxCache", r"AMD\DxcCache", r"AMD\GLCache", r"AMD\VkCache"]),
            At::Home(&[r"AppData\LocalLow\Intel\ShaderCache"]),
        ],
        &[],
    ),
    // Công cụ lập trình
    rule("yarn_cache", "dev_ai", "Yarn", About::Package, &[At::Local(&[r"Yarn\Cache", r"Yarn\Berry\cache"])], &[]),
    rule("composer_cache", "dev_ai", "Composer (PHP)", About::Package, &[At::Local(&[r"Composer\files", r"Composer\repo", r"Composer\vcs"])], &[]),
    rule("poetry_cache", "dev_ai", "Poetry (Python)", About::Package, &[At::Local(&[r"pypoetry\Cache\cache", r"pypoetry\Cache\artifacts"])], &[]),
    rule(
        "cargo_cache",
        "dev_ai",
        "Cargo (Rust)",
        About::Package,
        &[At::Home(&[r".cargo\registry\cache"])],
        &["cargo.exe", "rustc.exe", "rust-analyzer.exe"],
    ),
    rule("go_cache", "dev_ai", "Go", About::Build, &[At::Local(&["go-build"])], &["go.exe"]),
    rule(
        "gradle_cache",
        "dev_ai",
        "Gradle (Android, Java)",
        About::Build,
        &[At::Home(&[r".gradle\caches", r".gradle\daemon"])],
        &["java.exe", "studio64.exe", "idea64.exe"],
    ),
    rule(
        "electron_cache",
        "dev_ai",
        "Electron, node-gyp",
        About::Package,
        &[At::Local(&[r"electron\Cache", r"electron-builder\Cache", r"node-gyp\Cache"])],
        &[],
    ),
    rule(
        "jetbrains_cache",
        "dev_ai",
        "JetBrains, Android Studio",
        About::Build,
        // `LocalHistory` nằm ngay bên cạnh, là lịch sử sửa mã: không đụng tới.
        &[
            At::LocalEach("JetBrains", "", &["caches", "index", "log"]),
            At::LocalEach("Google", "AndroidStudio", &["caches", "index", "log"]),
        ],
        &[
            "idea64.exe", "pycharm64.exe", "webstorm64.exe", "phpstorm64.exe", "goland64.exe", "clion64.exe",
            "rider64.exe", "rubymine64.exe", "datagrip64.exe", "rustrover64.exe", "studio64.exe",
        ],
    ),
    rule(
        "visual_studio_cache",
        "dev_ai",
        "Visual Studio",
        About::App,
        &[At::LocalEach(r"Microsoft\VisualStudio", "", &["ComponentModelCache"])],
        &["devenv.exe"],
    ),
];

const WEB_CACHES_REF: &[&str] = &WEB_CACHES;

fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|md| md.is_dir() && !is_reparse_point(&md))
}

fn child_dirs(parent: &Path, prefix: &str) -> Vec<PathBuf> {
    fs::read_dir(parent)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().to_lowercase().starts_with(&prefix.to_lowercase()))
        .map(|e| e.path())
        .filter(|p| is_real_dir(p))
        .collect()
}

/// Bộ đệm web nằm ngay trong thư mục dữ liệu, trong từng hồ sơ, hoặc trong từng `Partitions`.
fn web_caches(base: &Path) -> Vec<PathBuf> {
    let profiles = child_dirs(base, "").into_iter().filter(|p| {
        let name = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        name == "default" || name.starts_with("profile ") || name.starts_with("wv2profile_")
    });
    std::iter::once(base.to_path_buf())
        .chain(profiles)
        .chain(child_dirs(&base.join("Partitions"), ""))
        .flat_map(|dir| WEB_CACHES.map(|name| dir.join(name)))
        .collect()
}

impl At {
    fn find(&self, dirs: &Dirs) -> Vec<PathBuf> {
        let join = |base: &Path, subs: &[&str]| subs.iter().map(|s| base.join(s)).collect::<Vec<_>>();
        let each = |base: PathBuf, prefix: &str, subs: &[&str]| {
            child_dirs(&base, prefix).iter().flat_map(|d| join(d, subs)).collect::<Vec<_>>()
        };
        let found = match self {
            At::Local(subs) => join(&dirs.local, subs),
            At::Roaming(subs) => join(&dirs.roaming, subs),
            At::Home(subs) => join(&dirs.home, subs),
            At::ProgramData(subs) => join(&dirs.program_data, subs),
            At::Windows(subs) => join(&dirs.windir, subs),
            At::LocalWeb(base) => web_caches(&dirs.local.join(base)),
            At::RoamingWeb(base) => web_caches(&dirs.roaming.join(base)),
            At::LocalEach(base, prefix, subs) => each(dirs.local.join(base), prefix, subs),
            At::RoamingEach(base, prefix, subs) => each(dirs.roaming.join(base), prefix, subs),
        };
        found.into_iter().filter(|p| is_real_dir(p)).collect()
    }
}

fn downloads_folder(home: &Path) -> PathBuf {
    reg_read_string_path(
        HKEY_CURRENT_USER,
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\Shell Folders",
        "{374DE290-123F-4565-9164-39C4925E467B}",
    )
    .map(PathBuf::from)
    .filter(|p| p.is_absolute())
    .unwrap_or_else(|| home.join("Downloads"))
}

/// Tệp trình duyệt tải dở rồi bỏ, nằm ngay trong thư mục tải về và đã lâu không ai đụng.
fn stale_downloads(folder: &Path, now: SystemTime) -> Vec<PathBuf> {
    let old = Duration::from_secs(STALE_DOWNLOAD_DAYS * 24 * 3600);
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let path = e.path();
            let partial = path
                .extension()
                .is_some_and(|x| ["crdownload", "part", "partial", "opdownload"].iter().any(|k| x.eq_ignore_ascii_case(k)));
            partial
                && fs::symlink_metadata(&path).is_ok_and(|md| {
                    md.is_file()
                        && !is_reparse_point(&md)
                        && md.modified().is_ok_and(|m| now.duration_since(m).is_ok_and(|age| age > old))
                })
        })
        .map(|e| e.path())
        .collect()
}

fn build(dirs: &Dirs) -> Vec<CleanTargetSpec> {
    let mut specs: Vec<CleanTargetSpec> = RULES
        .iter()
        .map(|r| CleanTargetSpec {
            id: r.id,
            category_id: r.category,
            name: r.name,
            description: r.about.text(),
            paths: r.places.iter().flat_map(|at| at.find(dirs)).collect(),
            recommended: false,
            requires_admin: false,
            warning_note: None,
            is_recycle_bin: false,
            close_first: r.close_first,
        })
        .collect();

    specs.push(CleanTargetSpec {
        id: "partial_downloads",
        category_id: "system",
        name: trs!("Tệp tải về dở dang", "Unfinished downloads"),
        description: trs!(
            "Tệp trình duyệt tải chưa xong, đã hơn 7 ngày không đụng tới",
            "Files a browser never finished downloading, untouched for more than 7 days"
        ),
        paths: stale_downloads(&downloads_folder(&dirs.home), SystemTime::now()),
        recommended: false,
        requires_admin: false,
        warning_note: None,
        is_recycle_bin: false,
        close_first: &[],
    });
    specs.push(CleanTargetSpec {
        id: "windows_logs",
        category_id: "windows_deep",
        name: trs!("Nhật ký cài đặt của Windows", "Windows setup logs"),
        description: trs!(
            "Nhật ký cũ hơn 24 giờ của cập nhật, DISM và SFC",
            "Update, DISM and SFC logs older than 24 hours"
        ),
        paths: At::Windows(&[r"Logs\CBS", r"Logs\DISM", r"Logs\MoSetup", r"Logs\WindowsUpdate"]).find(dirs),
        recommended: false,
        requires_admin: true,
        warning_note: None,
        is_recycle_bin: false,
        close_first: &[],
    });
    specs.push(CleanTargetSpec {
        id: "crash_reports",
        category_id: "windows_deep",
        name: trs!("Bản ghi lỗi màn hình xanh", "Blue screen crash dumps"),
        description: trs!(
            "Ảnh chụp bộ nhớ lúc Windows sập",
            "Memory snapshots taken when Windows crashed"
        ),
        paths: At::Windows(&["Minidump", "LiveKernelReports"]).find(dirs),
        recommended: false,
        requires_admin: true,
        warning_note: Some(tr!(
            "Đang tìm nguyên nhân máy sập thì đừng dọn mục này",
            "Do not clean this while you are looking into why the PC crashes"
        )),
        is_recycle_bin: false,
        close_first: &[],
    });
    specs.push(CleanTargetSpec {
        id: super::DELIVERY_CACHE_ID,
        category_id: "windows_deep",
        name: trs!("Bản cập nhật chia sẻ cho máy khác", "Updates shared with other PCs"),
        description: trs!(
            "Windows giữ lại để gửi cho máy khác trong mạng. Dọn bằng lệnh của Windows",
            "Windows keeps these to send to other PCs on your network. Cleaned with a Windows command"
        ),
        paths: At::Windows(&[
            r"ServiceProfiles\NetworkService\AppData\Local\Microsoft\Windows\DeliveryOptimization\Cache",
        ])
        .find(dirs),
        recommended: false,
        requires_admin: true,
        warning_note: None,
        is_recycle_bin: false,
        close_first: &[],
    });
    let drive = dirs.windir.parent().unwrap_or(Path::new(r"C:\"));
    specs.push(CleanTargetSpec {
        id: super::OLD_WINDOWS_ID,
        category_id: "windows_deep",
        name: trs!("Bản Windows cũ sau khi nâng cấp", "Previous Windows version"),
        description: trs!(
            "Thư mục Windows.old và tệp cài đặt còn lại. Dọn bằng công cụ Disk Cleanup của Windows",
            "The Windows.old folder and leftover setup files. Cleaned with Windows Disk Cleanup"
        ),
        paths: ["Windows.old", "$Windows.~BT", "$Windows.~WS"].iter().map(|n| drive.join(n)).filter(|p| is_real_dir(p)).collect(),
        recommended: false,
        requires_admin: true,
        warning_note: Some(tr!(
            "Dọn xong thì không quay lại bản Windows trước được. Xem Windows.old\\Users còn tệp nào của bạn không",
            "You cannot go back to the previous Windows version afterwards. Check Windows.old\\Users for files of yours first"
        )),
        is_recycle_bin: false,
        close_first: &[],
    });
    specs.retain(|s| !s.paths.is_empty());
    specs
}

/// Chỉ trả về mục có thật trên máy này.
pub(super) fn targets() -> Vec<CleanTargetSpec> {
    let (Some(local), Some(roaming), Some(home)) = (env_path("LOCALAPPDATA"), env_path("APPDATA"), env_path("USERPROFILE")) else {
        return Vec::new();
    };
    build(&Dirs {
        local,
        roaming,
        home,
        program_data: env_path("ProgramData").unwrap_or_else(|| PathBuf::from(r"C:\ProgramData")),
        windir: env_path("WINDIR").unwrap_or_else(|| PathBuf::from(r"C:\Windows")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::safe_delete::test_tree::TempTree;

    fn dirs(t: &TempTree) -> Dirs {
        Dirs {
            local: t.0.join(r"AppData\Local"),
            roaming: t.0.join(r"AppData\Roaming"),
            home: t.0.clone(),
            program_data: t.0.join("ProgramData"),
            windir: t.0.join("Windows"),
        }
    }

    fn paths_of(specs: &[CleanTargetSpec], id: &str, root: &Path) -> Vec<String> {
        let mut found: Vec<String> = specs
            .iter()
            .filter(|s| s.id == id)
            .flat_map(|s| &s.paths)
            .map(|p| p.strip_prefix(root).unwrap().to_string_lossy().to_string())
            .collect();
        found.sort();
        found
    }

    #[test]
    fn only_caches_of_installed_apps_are_offered() {
        let t = TempTree::new("luat-ungdung");
        for file in [
            r"AppData\Roaming\ZaloData\Cache\a",
            r"AppData\Roaming\ZaloData\Database\tin.db",
            r"AppData\Roaming\ZaloData\media\anh.jpg",
            r"AppData\Roaming\ZaloData\Partitions\zalo\Code Cache\b",
            r"AppData\Roaming\ZaloData\Partitions\zalo\Service Worker\c",
            r"AppData\Roaming\ZaloData\Partitions\zalo\IndexedDB\d",
            r"AppData\Roaming\Telegram Desktop\tdata\user_data\media_cache\e",
            r"AppData\Roaming\Telegram Desktop\tdata\user_data#2\cache\f",
            r"AppData\Roaming\Telegram Desktop\tdata\key_datas",
            r"AppData\Local\JetBrains\IntelliJIdea2026.1\caches\g",
            r"AppData\Local\JetBrains\IntelliJIdea2026.1\LocalHistory\h",
        ] {
            t.file(file, 0);
        }
        let specs = build(&dirs(&t));
        assert_eq!(paths_of(&specs, "zalo_cache", &t.0), [r"AppData\Roaming\ZaloData\Cache", r"AppData\Roaming\ZaloData\Partitions\zalo\Code Cache"]);
        assert_eq!(
            paths_of(&specs, "telegram_cache", &t.0),
            [r"AppData\Roaming\Telegram Desktop\tdata\user_data#2\cache", r"AppData\Roaming\Telegram Desktop\tdata\user_data\media_cache"]
        );
        assert_eq!(paths_of(&specs, "jetbrains_cache", &t.0), [r"AppData\Local\JetBrains\IntelliJIdea2026.1\caches"]);
        assert!(!specs.iter().any(|s| s.id == "discord_cache"), "chưa cài thì không hiện");
        assert!(specs.iter().all(|s| !s.recommended));
    }

    #[test]
    fn only_old_unfinished_downloads_are_offered() {
        let t = TempTree::new("luat-taido");
        let old = t.file("phim.mkv.crdownload", 24 * 9);
        t.file("moi.crdownload", 24);
        t.file("tai-lieu.pdf", 24 * 90);
        t.file(r"du-an\x.part", 24 * 90);
        assert_eq!(stale_downloads(&t.0, SystemTime::now()), [old]);
    }

    #[test]
    fn rules_never_name_personal_data() {
        let mut ids: Vec<_> = RULES.iter().map(|r| r.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), RULES.len(), "mã trùng nhau");
        for r in RULES {
            assert!(r.close_first.iter().all(|exe| *exe == exe.to_lowercase() && exe.ends_with(".exe")), "{}", r.id);
            for at in r.places {
                let subs: Vec<&str> = match at {
                    At::Local(s) | At::Roaming(s) | At::Home(s) | At::ProgramData(s) | At::Windows(s) => s.to_vec(),
                    At::LocalWeb(_) | At::RoamingWeb(_) => WEB_CACHES.to_vec(),
                    At::LocalEach(_, _, s) | At::RoamingEach(_, _, s) => s.to_vec(),
                };
                for sub in subs {
                    let sub = sub.to_lowercase();
                    for bad in ["service worker", "indexeddb", "local storage", "cookie", "database", "localhistory", "user data\\projects", ".m2"] {
                        assert!(!sub.contains(bad), "{}: {sub}", r.id);
                    }
                }
            }
        }
    }
}

//! Các nút chỉnh Windows. Mỗi nút là vài giá trị registry cố định; bật thì ghi, tắt thì trả về mặc định
//! của Windows, và lần đổi nào cũng ghi lại giá trị cũ để hoàn tác đúng như trước.
//!
//! Không nhận nút nào tắt Defender, SmartScreen, tường lửa, UAC hay cập nhật Windows.

use crate::util::{
    is_admin, needs_admin, reg_create_key, reg_open_key, reg_query_dword, reg_query_string, reg_read_string_path,
    to_wide_null, with_rollback, RegKeyGuard, RollbackDraft,
};
use crate::tr;
use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegDeleteTreeW, RegDeleteValueW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ,
    KEY_SET_VALUE, KEY_WOW64_64KEY, REG_DWORD, REG_SZ,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE};

const WIN11_BUILD: u32 = 22000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Root {
    User,
    Machine,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Val {
    Dword(u32),
    Text(String),
}

#[derive(Clone, Copy)]
enum Want {
    Num(u32),
    Str(&'static str),
    /// Không có giá trị này: Windows tự dùng mặc định.
    Absent,
}

struct Edit {
    root: Root,
    key: &'static str,
    name: &'static str,
    on: Want,
    off: Want,
}

/// Khi nào thì thấy thay đổi.
#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Takes {
    Now,
    Explorer,
    SignOut,
    Restart,
}

struct Tweak {
    id: &'static str,
    group: &'static str,
    name: (&'static str, &'static str),
    note: (&'static str, &'static str),
    /// Nên bật cho hầu hết mọi người: chỉ bớt quảng cáo, gợi ý, không mất tính năng nào.
    suggested: bool,
    win11_only: bool,
    win10_only: bool,
    takes: Takes,
    edits: &'static [Edit],
}

const fn user(key: &'static str, name: &'static str, on: u32, off: Want) -> Edit {
    Edit { root: Root::User, key, name, on: Want::Num(on), off }
}

const fn user_text(key: &'static str, name: &'static str, on: &'static str, off: &'static str) -> Edit {
    Edit { root: Root::User, key, name, on: Want::Str(on), off: Want::Str(off) }
}

const fn machine(key: &'static str, name: &'static str, on: u32, off: Want) -> Edit {
    Edit { root: Root::Machine, key, name, on: Want::Num(on), off }
}

const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const EXPLORER: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer";
const CONTENT: &str = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
const SEARCH: &str = r"Software\Microsoft\Windows\CurrentVersion\Search";
const THEME: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
/// Khóa có mặt là menu kiểu cũ, nên tắt thì phải xóa cả khóa.
const CLASSIC_MENU: &str = r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}\InprocServer32";
const CLASSIC_MENU_PARENT: &str = r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}";

const BASE: Tweak = Tweak {
    id: "",
    group: "",
    name: ("", ""),
    note: ("", ""),
    suggested: false,
    win11_only: false,
    win10_only: false,
    takes: Takes::Now,
    edits: &[],
};

const TWEAKS: &[Tweak] = &[
    // ===== Quảng cáo, gợi ý =====
    Tweak {
        id: "no_ad_id",
        group: "ads",
        name: ("Tắt mã quảng cáo", "Turn off the advertising ID"),
        note: ("Ứng dụng không dùng được mã này để chọn quảng cáo cho bạn", "Apps can no longer use it to pick ads for you"),
        suggested: true,
        edits: &[user(r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo", "Enabled", 0, Want::Num(1))],
        ..BASE
    },
    Tweak {
        id: "no_start_ads",
        group: "ads",
        name: ("Bỏ ứng dụng gợi ý trong menu Start", "Remove suggested apps from Start"),
        note: ("Menu Start chỉ còn thứ bạn đã cài", "Start only shows what you installed"),
        suggested: true,
        edits: &[
            user(CONTENT, "SystemPaneSuggestionsEnabled", 0, Want::Num(1)),
            user(CONTENT, "SubscribedContent-338388Enabled", 0, Want::Num(1)),
        ],
        ..BASE
    },
    Tweak {
        id: "no_start_recommendations",
        group: "ads",
        name: ("Bỏ mẹo và ứng dụng đề xuất trong Start", "Remove tips and promoted apps from Start"),
        note: ("Tệp vừa mở vẫn hiện như cũ", "Recently opened files still show"),
        suggested: true,
        win11_only: true,
        edits: &[user(ADVANCED, "Start_IrisRecommendations", 0, Want::Num(1))],
        ..BASE
    },
    Tweak {
        id: "no_settings_ads",
        group: "ads",
        name: ("Bỏ gợi ý trong Cài đặt", "Remove suggestions from Settings"),
        note: ("Trang Cài đặt không còn mời dùng dịch vụ khác", "Settings no longer promotes other services"),
        suggested: true,
        edits: &[
            user(CONTENT, "SubscribedContent-338393Enabled", 0, Want::Num(1)),
            user(CONTENT, "SubscribedContent-353694Enabled", 0, Want::Num(1)),
            user(CONTENT, "SubscribedContent-353696Enabled", 0, Want::Num(1)),
        ],
        ..BASE
    },
    Tweak {
        id: "no_tips",
        group: "ads",
        name: ("Tắt thông báo mẹo của Windows", "Turn off Windows tips"),
        note: ("Không còn thông báo mời dùng thử tính năng", "No more notifications inviting you to try features"),
        suggested: true,
        edits: &[
            user(CONTENT, "SubscribedContent-338389Enabled", 0, Want::Num(1)),
            user(CONTENT, "SoftLandingEnabled", 0, Want::Num(1)),
        ],
        ..BASE
    },
    Tweak {
        id: "no_lock_screen_ads",
        group: "ads",
        name: ("Bỏ mẹo và quảng cáo trên màn hình khóa", "Remove tips and ads from the lock screen"),
        note: ("Ảnh màn hình khóa giữ nguyên", "Your lock screen picture stays"),
        suggested: true,
        edits: &[
            user(CONTENT, "RotatingLockScreenOverlayEnabled", 0, Want::Num(1)),
            user(CONTENT, "SubscribedContent-338387Enabled", 0, Want::Num(1)),
        ],
        ..BASE
    },
    Tweak {
        id: "no_silent_installs",
        group: "ads",
        name: ("Chặn Windows tự cài ứng dụng quảng cáo", "Stop Windows installing promoted apps"),
        note: ("Trò chơi, ứng dụng lạ không tự xuất hiện nữa", "Games and apps you did not ask for stop appearing"),
        suggested: true,
        edits: &[
            user(CONTENT, "SilentInstalledAppsEnabled", 0, Want::Num(1)),
            user(CONTENT, "PreInstalledAppsEnabled", 0, Want::Num(1)),
            user(CONTENT, "OemPreInstalledAppsEnabled", 0, Want::Num(1)),
        ],
        ..BASE
    },
    Tweak {
        id: "no_explorer_ads",
        group: "ads",
        name: ("Bỏ quảng cáo trong File Explorer", "Remove ads from File Explorer"),
        note: ("Thông báo mời mua OneDrive, Microsoft 365", "Offers for OneDrive and Microsoft 365"),
        suggested: true,
        edits: &[user(ADVANCED, "ShowSyncProviderNotifications", 0, Want::Num(1))],
        ..BASE
    },
    Tweak {
        id: "no_finish_setup",
        group: "ads",
        name: ("Tắt màn hình \"Hoàn tất thiết lập máy\"", "Turn off \"Finish setting up your device\""),
        note: ("Màn hình hay hiện sau khi cập nhật Windows", "The screen that shows up after Windows updates"),
        suggested: true,
        edits: &[
            user(r"Software\Microsoft\Windows\CurrentVersion\UserProfileEngagement", "ScoobeSystemSettingEnabled", 0, Want::Num(1)),
            user(CONTENT, "SubscribedContent-310093Enabled", 0, Want::Num(1)),
        ],
        ..BASE
    },
    // ===== Riêng tư =====
    Tweak {
        id: "no_tailored",
        group: "privacy",
        name: ("Không dùng dữ liệu chẩn đoán để gợi ý", "Do not use diagnostic data for suggestions"),
        note: ("Microsoft không dựa vào cách bạn dùng máy để hiện mẹo, quảng cáo", "Microsoft does not use how you use the PC for tips and ads"),
        suggested: true,
        edits: &[user(
            r"Software\Microsoft\Windows\CurrentVersion\Privacy",
            "TailoredExperiencesWithDiagnosticDataEnabled",
            0,
            Want::Num(1),
        )],
        ..BASE
    },
    Tweak {
        id: "no_feedback",
        group: "privacy",
        name: ("Không hỏi ý kiến phản hồi", "Never ask for feedback"),
        note: ("Windows thôi hiện câu hỏi khảo sát", "Windows stops showing survey questions"),
        suggested: true,
        edits: &[user(r"Software\Microsoft\Siuf\Rules", "NumberOfSIUFInPeriod", 0, Want::Absent)],
        ..BASE
    },
    Tweak {
        id: "no_language_list",
        group: "privacy",
        name: ("Không cho trang web đọc danh sách ngôn ngữ", "Do not let websites read your language list"),
        note: ("Vài trang có thể hiện tiếng Anh thay vì tiếng Việt", "Some sites may show another language"),
        edits: &[user(r"Control Panel\International\User Profile", "HttpAcceptLanguageOptOut", 1, Want::Absent)],
        ..BASE
    },
    Tweak {
        id: "no_online_speech",
        group: "privacy",
        name: ("Tắt nhận giọng nói qua mạng", "Turn off online speech recognition"),
        note: ("Gõ bằng giọng nói của Windows sẽ không dùng được", "Windows voice typing will not work"),
        edits: &[user(r"Software\Microsoft\Speech_OneCore\Settings\OnlineSpeechPrivacy", "HasAccepted", 0, Want::Num(1))],
        ..BASE
    },
    Tweak {
        id: "no_typing_data",
        group: "privacy",
        name: ("Không thu thập chữ bạn gõ và viết tay", "Do not collect typing and handwriting"),
        note: ("Gợi ý từ của bàn phím cảm ứng kém chính xác hơn", "Touch keyboard suggestions get less accurate"),
        edits: &[
            user(r"Software\Microsoft\InputPersonalization", "RestrictImplicitTextCollection", 1, Want::Num(0)),
            user(r"Software\Microsoft\InputPersonalization", "RestrictImplicitInkCollection", 1, Want::Num(0)),
            user(r"Software\Microsoft\InputPersonalization\TrainedDataStore", "HarvestContacts", 0, Want::Num(1)),
        ],
        ..BASE
    },
    Tweak {
        id: "no_launch_tracking",
        group: "privacy",
        name: ("Không ghi lại phần mềm bạn mở", "Do not track which apps you open"),
        note: (
            "Mất danh sách hay dùng trong Start. Trang Ứng dụng cũng không còn biết lần mở cuối",
            "Start loses its most used list, and the Apps page can no longer show when an app was last opened",
        ),
        edits: &[user(ADVANCED, "Start_TrackProgs", 0, Want::Num(1))],
        ..BASE
    },
    Tweak {
        id: "no_activity_history",
        group: "privacy",
        name: ("Tắt lịch sử hoạt động", "Turn off activity history"),
        note: ("Windows thôi ghi các tệp và trang bạn đã mở", "Windows stops recording files and pages you opened"),
        takes: Takes::Restart,
        edits: &[
            machine(r"SOFTWARE\Policies\Microsoft\Windows\System", "PublishUserActivities", 0, Want::Absent),
            machine(r"SOFTWARE\Policies\Microsoft\Windows\System", "UploadUserActivities", 0, Want::Absent),
        ],
        ..BASE
    },
    Tweak {
        id: "less_telemetry",
        group: "privacy",
        name: ("Chỉ gửi dữ liệu chẩn đoán bắt buộc", "Send only required diagnostic data"),
        note: ("Mức thấp nhất mà Windows Home và Pro cho phép", "The lowest level Windows Home and Pro allow"),
        takes: Takes::Restart,
        edits: &[machine(r"SOFTWARE\Policies\Microsoft\Windows\DataCollection", "AllowTelemetry", 1, Want::Absent)],
        ..BASE
    },
    // ===== Tìm kiếm, AI, thanh tác vụ =====
    Tweak {
        id: "no_web_search",
        group: "taskbar",
        name: ("Không tìm trên mạng từ menu Start", "No web results in Start search"),
        note: ("Gõ tìm trong Start chỉ ra phần mềm và tệp trên máy", "Searching in Start only finds apps and files on this PC"),
        suggested: true,
        takes: Takes::Explorer,
        edits: &[user(SEARCH, "BingSearchEnabled", 0, Want::Num(1)), user(SEARCH, "CortanaConsent", 0, Want::Num(1))],
        ..BASE
    },
    Tweak {
        id: "no_search_highlights",
        group: "taskbar",
        name: ("Bỏ hình và tin trong ô tìm kiếm", "Remove pictures and news from the search box"),
        note: ("Ô tìm kiếm gọn hơn", "A plainer search box"),
        suggested: true,
        edits: &[user(
            r"Software\Microsoft\Windows\CurrentVersion\SearchSettings",
            "IsDynamicSearchBoxEnabled",
            0,
            Want::Num(1),
        )],
        ..BASE
    },
    Tweak {
        id: "small_search",
        group: "taskbar",
        name: ("Thu ô tìm kiếm thành biểu tượng", "Shrink the search box to an icon"),
        note: ("Thanh tác vụ rộng chỗ hơn", "More room on the taskbar"),
        edits: &[user(SEARCH, "SearchboxTaskbarMode", 1, Want::Num(2))],
        ..BASE
    },
    Tweak {
        id: "no_task_view",
        group: "taskbar",
        name: ("Ẩn nút Task View", "Hide the Task View button"),
        note: ("Phím Windows + Tab vẫn dùng được", "Windows + Tab still works"),
        edits: &[user(ADVANCED, "ShowTaskViewButton", 0, Want::Num(1))],
        ..BASE
    },
    Tweak {
        id: "no_copilot_button",
        group: "taskbar",
        name: ("Ẩn nút Copilot", "Hide the Copilot button"),
        note: ("Chỉ ẩn nút trên thanh tác vụ", "Only hides the taskbar button"),
        win11_only: true,
        edits: &[user(ADVANCED, "ShowCopilotButton", 0, Want::Num(1))],
        ..BASE
    },
    Tweak {
        id: "no_copilot",
        group: "taskbar",
        name: ("Tắt Copilot của Windows", "Turn off Windows Copilot"),
        note: ("Ứng dụng Copilot cài từ Store không bị ảnh hưởng", "The Copilot app from the Store is not affected"),
        win11_only: true,
        takes: Takes::Restart,
        edits: &[machine(r"SOFTWARE\Policies\Microsoft\Windows\WindowsCopilot", "TurnOffWindowsCopilot", 1, Want::Absent)],
        ..BASE
    },
    Tweak {
        id: "no_recall",
        group: "taskbar",
        name: ("Không cho Recall chụp màn hình", "Stop Recall taking screenshots"),
        note: ("Chỉ có tác dụng trên máy Copilot+", "Only matters on Copilot+ PCs"),
        win11_only: true,
        takes: Takes::Restart,
        edits: &[machine(r"SOFTWARE\Policies\Microsoft\Windows\WindowsAI", "DisableAIDataAnalysis", 1, Want::Absent)],
        ..BASE
    },
    Tweak {
        id: "no_widgets",
        group: "taskbar",
        name: ("Tắt Widget", "Turn off Widgets"),
        note: ("Bỏ bảng tin tức, thời tiết và tiến trình chạy nền của nó", "Removes the news and weather board and its background process"),
        win11_only: true,
        takes: Takes::Restart,
        edits: &[machine(r"SOFTWARE\Policies\Microsoft\Dsh", "AllowNewsAndInterests", 0, Want::Absent)],
        ..BASE
    },
    Tweak {
        id: "no_news",
        group: "taskbar",
        name: ("Tắt tin tức trên thanh tác vụ", "Turn off news on the taskbar"),
        note: ("Bỏ ô thời tiết, tin tức ở góc phải", "Removes the weather and news box on the right"),
        win10_only: true,
        takes: Takes::Explorer,
        edits: &[machine(r"SOFTWARE\Policies\Microsoft\Windows\Windows Feeds", "EnableFeeds", 0, Want::Absent)],
        ..BASE
    },
    Tweak {
        id: "taskbar_left",
        group: "taskbar",
        name: ("Đưa thanh tác vụ về bên trái", "Align the taskbar to the left"),
        note: ("Giống Windows 10", "As in Windows 10"),
        win11_only: true,
        edits: &[user(ADVANCED, "TaskbarAl", 0, Want::Num(1))],
        ..BASE
    },
    Tweak {
        id: "taskbar_end_task",
        group: "taskbar",
        name: ("Thêm \"Kết thúc tác vụ\" vào menu thanh tác vụ", "Add \"End task\" to the taskbar menu"),
        note: ("Nhấn chuột phải vào phần mềm bị treo để tắt", "Right-click a frozen app to close it"),
        win11_only: true,
        edits: &[user(
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced\TaskbarDeveloperSettings",
            "TaskbarEndTask",
            1,
            Want::Num(0),
        )],
        ..BASE
    },
    Tweak {
        id: "clock_seconds",
        group: "taskbar",
        name: ("Hiện giây trên đồng hồ", "Show seconds on the clock"),
        note: ("Tốn thêm một chút pin", "Uses slightly more battery"),
        takes: Takes::Explorer,
        edits: &[user(ADVANCED, "ShowSecondsInSystemClock", 1, Want::Num(0))],
        ..BASE
    },
    // ===== File Explorer =====
    Tweak {
        id: "show_extensions",
        group: "explorer",
        name: ("Hiện đuôi tệp", "Show file extensions"),
        note: ("Dễ nhận ra tệp giả mạo như anh.jpg.exe", "Makes fake files such as photo.jpg.exe easy to spot"),
        suggested: true,
        edits: &[user(ADVANCED, "HideFileExt", 0, Want::Num(1))],
        ..BASE
    },
    Tweak {
        id: "show_hidden",
        group: "explorer",
        name: ("Hiện tệp ẩn", "Show hidden files"),
        note: ("Tệp hệ thống quan trọng vẫn ẩn", "Important system files stay hidden"),
        edits: &[user(ADVANCED, "Hidden", 1, Want::Num(2))],
        ..BASE
    },
    Tweak {
        id: "open_this_pc",
        group: "explorer",
        name: ("Mở File Explorer vào This PC", "Open File Explorer to This PC"),
        note: ("Thấy ngay các ổ đĩa", "Shows your drives right away"),
        edits: &[user(ADVANCED, "LaunchTo", 1, Want::Num(2))],
        ..BASE
    },
    Tweak {
        id: "full_path",
        group: "explorer",
        name: ("Hiện đường dẫn đầy đủ trên tiêu đề", "Show the full path in the title bar"),
        note: ("Biết rõ đang đứng ở thư mục nào", "Always see which folder you are in"),
        edits: &[user(r"Software\Microsoft\Windows\CurrentVersion\Explorer\CabinetState", "FullPath", 1, Want::Num(0))],
        ..BASE
    },
    Tweak {
        id: "no_recent",
        group: "explorer",
        name: ("Không hiện tệp vừa mở trong Quick Access", "Hide recent files in Quick Access"),
        note: ("Thư mục bạn đã ghim vẫn còn", "Folders you pinned stay"),
        edits: &[user(EXPLORER, "ShowRecent", 0, Want::Num(1)), user(EXPLORER, "ShowFrequent", 0, Want::Num(1))],
        ..BASE
    },
    Tweak {
        id: "compact_view",
        group: "explorer",
        name: ("Khoảng cách dòng gọn như Windows 10", "Compact spacing as in Windows 10"),
        note: ("Mỗi màn hình thấy nhiều tệp hơn", "See more files on one screen"),
        win11_only: true,
        edits: &[user(ADVANCED, "UseCompactMode", 1, Want::Num(0))],
        ..BASE
    },
    Tweak {
        id: "classic_menu",
        group: "explorer",
        name: ("Menu chuột phải đầy đủ như Windows 10", "Full right-click menu as in Windows 10"),
        note: ("Không phải bấm thêm \"Hiện thêm tùy chọn\"", "No need to click \"Show more options\""),
        win11_only: true,
        takes: Takes::Explorer,
        edits: &[Edit { root: Root::User, key: CLASSIC_MENU, name: "", on: Want::Str(""), off: Want::Absent }],
        ..BASE
    },
    // ===== Nhẹ máy, chơi game =====
    Tweak {
        id: "no_startup_delay",
        group: "speed",
        name: ("Bỏ thời gian chờ khi mở phần mềm khởi động", "Remove the startup app delay"),
        note: ("Phần mềm chạy cùng Windows mở sớm hơn vài giây", "Startup apps open a few seconds sooner"),
        takes: Takes::Restart,
        edits: &[user(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Serialize", "StartupDelayInMSec", 0, Want::Absent)],
        ..BASE
    },
    Tweak {
        id: "fast_menus",
        group: "speed",
        name: ("Mở menu con nhanh hơn", "Open submenus faster"),
        note: ("Chờ 0,1 giây thay vì 0,4 giây", "Waits 0.1 seconds instead of 0.4"),
        takes: Takes::SignOut,
        edits: &[user_text(r"Control Panel\Desktop", "MenuShowDelay", "100", "400")],
        ..BASE
    },
    Tweak {
        id: "no_transparency",
        group: "speed",
        name: ("Tắt hiệu ứng trong suốt", "Turn off transparency"),
        note: ("Đỡ việc cho card đồ họa yếu", "Less work for a slow graphics card"),
        edits: &[user(THEME, "EnableTransparency", 0, Want::Num(1))],
        ..BASE
    },
    Tweak {
        id: "no_window_animation",
        group: "speed",
        name: ("Tắt hiệu ứng thu phóng cửa sổ", "Turn off window animations"),
        note: ("Cửa sổ hiện ra ngay", "Windows appear at once"),
        takes: Takes::SignOut,
        edits: &[user_text(r"Control Panel\Desktop\WindowMetrics", "MinAnimate", "0", "1")],
        ..BASE
    },
    Tweak {
        id: "no_background_apps",
        group: "speed",
        name: ("Không cho ứng dụng Store chạy ngầm", "Stop Store apps running in the background"),
        note: ("Ứng dụng thư, lịch sẽ không báo khi đang đóng", "Mail and calendar apps will not notify while closed"),
        win10_only: true,
        takes: Takes::SignOut,
        edits: &[user(
            r"Software\Microsoft\Windows\CurrentVersion\BackgroundAccessApplications",
            "GlobalUserDisabled",
            1,
            Want::Num(0),
        )],
        ..BASE
    },
    Tweak {
        id: "no_game_recording",
        group: "speed",
        name: ("Tắt quay màn hình ngầm khi chơi game", "Turn off background game recording"),
        note: ("Không quay lại được đoạn vừa chơi bằng Game Bar", "Game Bar can no longer save what just happened"),
        edits: &[
            user(r"System\GameConfigStore", "GameDVR_Enabled", 0, Want::Num(1)),
            user(r"Software\Microsoft\Windows\CurrentVersion\GameDVR", "AppCaptureEnabled", 0, Want::Num(1)),
        ],
        ..BASE
    },
    Tweak {
        id: "gpu_scheduling",
        group: "speed",
        name: ("Để card đồ họa tự xếp việc", "Hardware-accelerated GPU scheduling"),
        note: ("Cần card từ 2017 trở lên. Máy lỗi hình thì tắt lại", "Needs a 2017 or newer card. Turn it off if you see glitches"),
        takes: Takes::Restart,
        edits: &[machine(r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers", "HwSchMode", 2, Want::Num(1))],
        ..BASE
    },
    Tweak {
        id: "no_update_sharing",
        group: "speed",
        name: ("Không gửi bản cập nhật cho máy khác", "Do not send updates to other PCs"),
        note: ("Máy này vẫn tải cập nhật như thường", "This PC still downloads updates normally"),
        edits: &[machine(r"SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization", "DODownloadMode", 0, Want::Absent)],
        ..BASE
    },
    // ===== Khác =====
    Tweak {
        id: "dark_mode",
        group: "other",
        name: ("Giao diện tối cho Windows và ứng dụng", "Dark mode for Windows and apps"),
        note: ("Dễ chịu hơn khi dùng buổi tối", "Easier on the eyes at night"),
        edits: &[user(THEME, "AppsUseLightTheme", 0, Want::Num(1)), user(THEME, "SystemUsesLightTheme", 0, Want::Num(1))],
        ..BASE
    },
    Tweak {
        id: "no_sticky_keys",
        group: "other",
        name: ("Bấm Shift 5 lần không hiện hộp thoại", "No pop-up when pressing Shift five times"),
        note: ("Hay gặp khi chơi game", "Common while gaming"),
        takes: Takes::SignOut,
        edits: &[user_text(r"Control Panel\Accessibility\StickyKeys", "Flags", "506", "510")],
        ..BASE
    },
    Tweak {
        id: "no_mouse_acceleration",
        group: "other",
        name: ("Tắt gia tốc chuột", "Turn off mouse acceleration"),
        note: ("Con trỏ đi đúng theo tay, hợp chơi game bắn súng", "The pointer follows your hand exactly, good for shooters"),
        takes: Takes::SignOut,
        edits: &[
            user_text(r"Control Panel\Mouse", "MouseSpeed", "0", "1"),
            user_text(r"Control Panel\Mouse", "MouseThreshold1", "0", "6"),
            user_text(r"Control Panel\Mouse", "MouseThreshold2", "0", "10"),
        ],
        ..BASE
    },
    Tweak {
        id: "long_paths",
        group: "other",
        name: ("Cho phép đường dẫn dài hơn 260 ký tự", "Allow paths longer than 260 characters"),
        note: ("Có ích khi lập trình với thư mục lồng sâu", "Helps when programming with deeply nested folders"),
        takes: Takes::Restart,
        edits: &[machine(r"SYSTEM\CurrentControlSet\Control\FileSystem", "LongPathsEnabled", 1, Want::Num(0))],
        ..BASE
    },
    Tweak {
        id: "no_fast_startup",
        group: "other",
        name: ("Tắt khởi động nhanh", "Turn off fast startup"),
        note: ("Tắt máy là tắt hẳn. Bật máy lâu hơn, đỡ lỗi driver", "Shutting down is a full shutdown. Slower start, fewer driver problems"),
        takes: Takes::Restart,
        edits: &[machine(r"SYSTEM\CurrentControlSet\Control\Session Manager\Power", "HiberbootEnabled", 0, Want::Num(1))],
        ..BASE
    },
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TweakItem {
    pub id: &'static str,
    pub group: &'static str,
    pub name: &'static str,
    pub note: &'static str,
    pub on: bool,
    pub suggested: bool,
    pub requires_admin: bool,
    pub takes: Takes,
}

impl std::fmt::Debug for Takes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Takes::Now => "now",
            Takes::Explorer => "explorer",
            Takes::SignOut => "signOut",
            Takes::Restart => "restart",
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct TweakChange {
    pub id: String,
    pub on: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Saved {
    id: String,
    /// Giá trị cũ của từng ô, theo thứ tự `edits`; `None` là trước đó không có.
    old: Vec<Option<Val>>,
}

/// Bài kiểm đổi hai gốc registry sang một khóa thử, để không đụng cài đặt thật của máy.
pub(super) struct Registry {
    pub(super) test_key: Option<String>,
}

pub(super) const REAL: Registry = Registry { test_key: None };

impl Registry {
    fn place(&self, root: Root, key: &str) -> (HKEY, String, u32) {
        match (&self.test_key, root) {
            (Some(base), Root::User) => (HKEY_CURRENT_USER, format!(r"{base}\User\{key}"), 0),
            (Some(base), Root::Machine) => (HKEY_CURRENT_USER, format!(r"{base}\Machine\{key}"), 0),
            (None, Root::User) => (HKEY_CURRENT_USER, key.to_string(), 0),
            (None, Root::Machine) => (HKEY_LOCAL_MACHINE, key.to_string(), KEY_WOW64_64KEY),
        }
    }

    pub(super) fn open(&self, root: Root, key: &str) -> Option<RegKeyGuard> {
        let (root, key, view) = self.place(root, key);
        reg_open_key(root, &key, KEY_READ | view)
    }

    pub(super) fn read_at(&self, root: Root, key: &str, name: &str) -> Option<Val> {
        let key = self.open(root, key)?;
        reg_query_dword(key.0, name).map(Val::Dword).or_else(|| reg_query_string(key.0, name).map(Val::Text))
    }

    fn read(&self, edit: &Edit) -> Option<Val> {
        self.read_at(edit.root, edit.key, edit.name)
    }

    fn write(&self, edit: &Edit, value: Option<&Val>) -> Result<(), String> {
        self.write_at(edit.root, edit.key, edit.name, value)
    }

    pub(super) fn write_at(&self, at: Root, key: &str, name: &str, value: Option<&Val>) -> Result<(), String> {
        let (root, path, view) = self.place(at, key);
        let failed = |code: u32| {
            tr!(
                "Không ghi được cài đặt '{name}' (mã lỗi {code})",
                "Could not write the setting '{name}' (error code {code})"
            )
        };
        let wide = to_wide_null(name);
        let (kind, data) = match value {
            Some(Val::Dword(n)) => (REG_DWORD, n.to_le_bytes().to_vec()),
            Some(Val::Text(s)) => (REG_SZ, to_wide_null(s).iter().flat_map(|c| c.to_le_bytes()).collect()),
            None if key == CLASSIC_MENU => {
                let (_, parent, _) = self.place(at, CLASSIC_MENU_PARENT);
                let code = unsafe { RegDeleteTreeW(root, to_wide_null(&parent).as_ptr()) };
                return if code == ERROR_SUCCESS || code == ERROR_FILE_NOT_FOUND { Ok(()) } else { Err(failed(code)) };
            }
            None => {
                let Some(key) = reg_open_key(root, &path, KEY_SET_VALUE | view) else {
                    // Khóa không có thì giá trị cũng không có.
                    return if self.read_at(at, key, name).is_none() { Ok(()) } else { Err(failed(5)) };
                };
                let code = unsafe { RegDeleteValueW(key.0, wide.as_ptr()) };
                return if code == ERROR_SUCCESS || code == ERROR_FILE_NOT_FOUND { Ok(()) } else { Err(failed(code)) };
            }
        };
        let key = reg_create_key(root, &path, KEY_SET_VALUE | view)?;
        let code = unsafe { RegSetValueExW(key.0, wide.as_ptr(), 0, kind, data.as_ptr(), data.len() as u32) };
        if code == ERROR_SUCCESS { Ok(()) } else { Err(failed(code)) }
    }

    fn is_on(&self, tweak: &Tweak) -> bool {
        tweak.edits.iter().all(|e| self.read(e) == want(e.on))
    }

    fn save(&self, tweak: &Tweak) -> Saved {
        Saved { id: tweak.id.to_string(), old: tweak.edits.iter().map(|e| self.read(e)).collect() }
    }

    fn set(&self, tweak: &Tweak, on: bool) -> Result<(), String> {
        tweak.edits.iter().try_for_each(|e| self.write(e, want(if on { e.on } else { e.off }).as_ref()))
    }

    fn restore(&self, saved: &[Saved]) -> Result<(), String> {
        for s in saved {
            let Some(tweak) = find(&s.id) else { continue };
            for (edit, old) in tweak.edits.iter().zip(&s.old) {
                self.write(edit, old.as_ref())?;
            }
        }
        Ok(())
    }
}

fn want(w: Want) -> Option<Val> {
    match w {
        Want::Num(n) => Some(Val::Dword(n)),
        Want::Str(s) => Some(Val::Text(s.to_string())),
        Want::Absent => None,
    }
}

fn find(id: &str) -> Option<&'static Tweak> {
    TWEAKS.iter().find(|t| t.id == id)
}

fn needs_admin_rights(tweak: &Tweak) -> bool {
    tweak.edits.iter().any(|e| e.root == Root::Machine)
}

fn windows_build() -> u32 {
    reg_read_string_path(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuildNumber")
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

fn fits(tweak: &Tweak, build: u32) -> bool {
    let win11 = build >= WIN11_BUILD;
    (!tweak.win11_only || win11) && (!tweak.win10_only || !win11)
}

fn pick(text: (&'static str, &'static str)) -> &'static str {
    if crate::util::lang::is_english() { text.1 } else { text.0 }
}

pub fn list_tweaks() -> Result<Vec<TweakItem>, String> {
    let build = windows_build();
    Ok(TWEAKS
        .iter()
        .filter(|t| fits(t, build))
        .map(|t| TweakItem {
            id: t.id,
            group: t.group,
            name: pick(t.name),
            note: pick(t.note),
            on: REAL.is_on(t),
            suggested: t.suggested,
            requires_admin: needs_admin_rights(t),
            takes: t.takes,
        })
        .collect())
}

/// Báo cho Explorer và phần mềm đang mở là cài đặt đã đổi.
fn announce() {
    for area in ["ImmersiveColorSet", "TraySettings", "Environment"] {
        let text = to_wide_null(area);
        let mut ignored = 0usize;
        unsafe {
            SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, text.as_ptr() as isize, SMTO_ABORTIFHUNG, 300, &mut ignored);
        }
    }
}

pub fn apply_tweaks(changes: Vec<TweakChange>) -> Result<Vec<TweakItem>, String> {
    crate::util::ensure_same_account()?;
    let build = windows_build();
    let mut todo: Vec<(&'static Tweak, bool)> = Vec::new();
    for c in &changes {
        let tweak = find(&c.id)
            .filter(|t| fits(t, build))
            .ok_or_else(|| tr!("Không có mục chỉnh này: {}", "Unknown setting: {}", c.id))?;
        if REAL.is_on(tweak) != c.on {
            todo.push((tweak, c.on));
        }
    }
    if todo.iter().any(|(t, _)| needs_admin_rights(t)) && !is_admin() {
        return Err(needs_admin(tr!("Mục này áp dụng cho cả máy nên cần quyền Admin", "This setting applies to the whole PC and needs Admin rights")));
    }
    let Some((first, on)) = todo.first().copied() else {
        return list_tweaks();
    };
    let saved: Vec<Saved> = todo.iter().map(|(t, _)| REAL.save(t)).collect();
    let single = todo.len() == 1;
    with_rollback(
        RollbackDraft {
            category: "tweak",
            target: if single { pick(first.name).to_string() } else { tr!("{} mục chỉnh Windows", "{} Windows settings", todo.len()) },
            description: if single {
                tr!("Chỉnh Windows", "Windows setting")
            } else {
                todo.iter().map(|(t, _)| pick(t.name)).collect::<Vec<_>>().join("; ")
            },
            previous_value: serde_json::to_string(&saved).map_err(|e| e.to_string())?,
            new_value: if single && !on { "disabled" } else { "enabled" }.to_string(),
            snapshot: None,
        },
        || todo.iter().try_for_each(|(t, on)| REAL.set(t, *on)),
        || todo.iter().zip(&saved).all(|((t, _), old)| REAL.save(t) == *old),
    )?;
    announce();
    list_tweaks()
}

/// Trả lại đúng các giá trị trước lần đổi.
pub fn restore_tweaks(previous: &str) -> Result<String, String> {
    let saved: Vec<Saved> = serde_json::from_str(previous)
        .map_err(|_| tr!("Bản ghi hoàn tác đã hỏng", "The rollback record is damaged"))?;
    let tweaks: Vec<&Tweak> = saved.iter().filter_map(|s| find(&s.id)).collect();
    if tweaks.iter().any(|t| needs_admin_rights(t)) && !is_admin() {
        return Err(needs_admin(tr!("Hoàn tác mục này cần quyền Admin", "Reverting this needs Admin rights")));
    }
    REAL.restore(&saved)?;
    announce();
    Ok(tr!("Đã trả lại {} cài đặt Windows như cũ", "Windows settings put back: {}", tweaks.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    struct TestKey(Registry);

    impl TestKey {
        fn new(tag: &str) -> Self {
            Self(Registry { test_key: Some(format!(r"Software\SysSweepThu-{tag}-{}", std::process::id())) })
        }
    }

    impl Drop for TestKey {
        fn drop(&mut self) {
            let key = to_wide_null(self.0.test_key.as_ref().unwrap());
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) };
        }
    }

    #[test]
    fn every_tweak_turns_on_turns_off_and_goes_back_exactly() {
        let reg = TestKey::new("nut");
        for t in TWEAKS {
            let before = reg.0.save(t);
            assert!(!reg.0.is_on(t), "{}: khóa thử đang trống", t.id);
            reg.0.set(t, true).unwrap();
            assert!(reg.0.is_on(t), "{}", t.id);
            reg.0.set(t, false).unwrap();
            assert!(!reg.0.is_on(t), "{}: bật và tắt phải khác nhau", t.id);
            reg.0.set(t, true).unwrap();
            reg.0.restore(&[before.clone()]).unwrap();
            assert_eq!(reg.0.save(t), before, "{}", t.id);
        }
    }

    #[test]
    fn undo_brings_back_a_value_the_user_had_set() {
        let reg = TestKey::new("cu");
        let menus = find("fast_menus").unwrap();
        reg.0.write(&menus.edits[0], Some(&Val::Text("250".into()))).unwrap();
        let saved = reg.0.save(menus);
        reg.0.set(menus, true).unwrap();
        let json = serde_json::to_string(&[saved]).unwrap();
        reg.0.restore(&serde_json::from_str::<Vec<Saved>>(&json).unwrap()).unwrap();
        assert_eq!(reg.0.read(&menus.edits[0]), Some(Val::Text("250".into())));
    }

    #[test]
    fn catalogue_is_complete_and_never_weakens_security() {
        let ids: HashSet<_> = TWEAKS.iter().map(|t| t.id).collect();
        assert_eq!(ids.len(), TWEAKS.len());
        for t in TWEAKS {
            assert!(!t.edits.is_empty() && !t.name.0.is_empty() && !t.name.1.is_empty(), "{}", t.id);
            assert!(!t.note.0.is_empty() && !t.note.1.is_empty(), "{}", t.id);
            assert!(["ads", "privacy", "taskbar", "explorer", "speed", "other"].contains(&t.group), "{}", t.id);
            assert!(!(t.suggested && needs_admin_rights(t)), "{}: mục gợi ý không được đòi Admin", t.id);
            for e in t.edits {
                let all = format!(r"{}\{}", e.key, e.name).to_lowercase();
                for bad in ["defender", "smartscreen", "firewall", "enablelua", "windowsupdate", "deviceguard", "noautoupdate"] {
                    assert!(!all.contains(bad), "{}: {all}", t.id);
                }
                assert!(!e.key.starts_with(r"Software\Policies"), "{}: người dùng thường không ghi được", t.id);
            }
        }
    }
}

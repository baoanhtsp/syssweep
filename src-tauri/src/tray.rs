//! Khay cạnh đồng hồ, mặc định tắt. Bật thì nút đóng chỉ ẩn cửa sổ; rê chuột vào biểu tượng thấy CPU và RAM.

use crate::overview::live_load;
use crate::{tr, trs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, WindowEvent};

const TRAY_ID: &str = "main";
static KEEP: AtomicBool = AtomicBool::new(false);

fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Bật hoặc tắt khay. Gọi lại khi đang bật để đổi chữ theo ngôn ngữ.
#[tauri::command]
pub fn set_tray(app: AppHandle, on: bool) -> Result<(), String> {
    let failed = |e: tauri::Error| tr!("Không tạo được biểu tượng cạnh đồng hồ: {e}", "Could not create the tray icon: {e}");
    app.remove_tray_by_id(TRAY_ID);
    KEEP.store(false, Ordering::Relaxed);
    if !on {
        return Ok(());
    }
    let open = MenuItem::with_id(&app, "open", trs!("Mở SysSweep", "Open SysSweep"), true, None::<&str>).map_err(failed)?;
    let quit = MenuItem::with_id(&app, "quit", trs!("Thoát", "Exit"), true, None::<&str>).map_err(failed)?;
    let mut tray = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&Menu::with_items(&app, &[&open, &quit]).map_err(failed)?)
        .show_menu_on_left_click(false)
        .tooltip("SysSweep")
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show_window(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(&app).map_err(failed)?;
    KEEP.store(true, Ordering::Relaxed);
    start_tooltip(app);
    Ok(())
}

/// Chỉ đo khi cửa sổ đang ẩn: lúc mở thì trang Tổng quan đã đo rồi.
fn start_tooltip(app: AppHandle) {
    static RUNNING: AtomicBool = AtomicBool::new(false);
    if RUNNING.swap(true, Ordering::Relaxed) {
        return;
    }
    std::thread::spawn(move || {
        while KEEP.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_secs(5));
            let hidden = app.get_webview_window("main").is_some_and(|w| !w.is_visible().unwrap_or(true));
            if !hidden {
                continue;
            }
            if let (Ok(load), Some(tray)) = (live_load(), app.tray_by_id(TRAY_ID)) {
                let ram = load.ram_used_gb / load.ram_total_gb.max(0.1) * 100.0;
                let _ = tray.set_tooltip(Some(format!("SysSweep · CPU {:.0}% · RAM {ram:.0}%", load.cpu_percent)));
            }
        }
        RUNNING.store(false, Ordering::Relaxed);
    });
}

pub fn on_window_event(window: &tauri::Window, event: &WindowEvent) {
    if let WindowEvent::CloseRequested { api, .. } = event {
        if KEEP.load(Ordering::Relaxed) {
            api.prevent_close();
            let _ = window.hide();
        }
    }
}

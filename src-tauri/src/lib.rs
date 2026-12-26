pub mod ai;
pub mod apps;
pub mod cleaner;
pub mod cli;
pub mod disk;
pub mod optimizer;
pub mod overview;
pub mod security;
mod tray;
pub mod util;

use apps::{LeftoverScanResult, UwpApp, UwpRemoveResult, Win32App};
use cleaner::{
    AutoTempSchedule, CleanPreviewResult, CleanResult, DismCleanupResult, QuickCleanReport,
};
use disk::{ai_temp::AiTempReport, breakdown::DriveBreakdown, growth::{GrowthReport, MapNode, SnapshotInfo}, DiskScanResult, DriveInfo, DuplicateDeleteRequest, DuplicateScanResult};
use optimizer::{
    process::ProcessIdentity, AclCleanResult, BootDiagnostics, PowerPlanReport,
    ProcessMonitorReport, ScheduledTaskItem, ServiceItem, StartupItem,
};
use overview::{LiveLoad, SystemOverview};
use security::{DriveHealthReport, SecurityReport};
use std::collections::HashMap;
use util::{
    ensure_same_account, AccountMismatch, CleanHistoryReport, ExclusionsReport, ExportReportResult,
    RollbackEntry,
};

async fn run_blocking<F, T>(f: F) -> Result<T, String>
where
    F: FnOnce() -> Result<T, String> + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| tr!("Lỗi tác vụ nền: {e}", "Background task failed: {e}"))?
}

// ==================== 2.1 System & Overview ====================

#[tauri::command]
fn set_language(code: String) -> Result<(), String> {
    util::lang::set_language(&code)
}

#[tauri::command]
async fn get_live_load() -> Result<LiveLoad, String> {
    run_blocking(overview::live_load).await
}

#[tauri::command]
async fn get_app_icons(sources: Vec<String>) -> Result<HashMap<String, String>, String> {
    run_blocking(move || Ok(util::icons::app_icons(sources))).await
}

#[tauri::command]
async fn get_drive_breakdown() -> Result<DriveBreakdown, String> {
    run_blocking(disk::breakdown::system_drive_breakdown).await
}

#[tauri::command]
async fn get_system_overview() -> Result<SystemOverview, String> {
    run_blocking(overview::get_system_overview).await
}

#[tauri::command]
async fn set_alert_ignored(id: String, ignored: bool) -> Result<(), String> {
    run_blocking(move || overview::set_alert_ignored(id, ignored)).await
}

#[tauri::command]
async fn relaunch_as_admin() -> Result<bool, String> {
    run_blocking(util::relaunch_as_admin).await
}

#[tauri::command]
fn get_account_mismatch() -> Option<AccountMismatch> {
    util::account_mismatch()
}

#[tauri::command]
async fn open_in_explorer(path: String) -> Result<(), String> {
    run_blocking(move || util::open_in_explorer(path)).await
}

#[tauri::command]
async fn open_project_page(page: String) -> Result<(), String> {
    run_blocking(move || util::open_project_page(&page)).await
}

#[tauri::command]
async fn get_rollback_history() -> Result<Vec<RollbackEntry>, String> {
    run_blocking(util::get_rollback_history).await
}

#[tauri::command]
async fn revert_rollback_entry(id: String) -> Result<String, String> {
    run_blocking(move || util::revert_rollback_entry(&id)).await
}

// ==================== 3.1 Exclusions, Clean History & Report Export ====================

#[tauri::command]
async fn get_exclusions() -> Result<ExclusionsReport, String> {
    run_blocking(util::get_exclusions).await
}

#[tauri::command]
async fn add_exclusion(path: String, reason: String) -> Result<ExclusionsReport, String> {
    run_blocking(move || util::add_exclusion(path, reason)).await
}

#[tauri::command]
async fn remove_exclusion(id: String) -> Result<ExclusionsReport, String> {
    run_blocking(move || util::remove_exclusion(id)).await
}

#[tauri::command]
async fn reset_broken_exclusions() -> Result<ExclusionsReport, String> {
    run_blocking(util::reset_broken_exclusions).await
}

#[tauri::command]
async fn get_clean_history() -> Result<CleanHistoryReport, String> {
    run_blocking(util::get_clean_history).await
}

#[tauri::command]
async fn export_health_report(format: String) -> Result<ExportReportResult, String> {
    run_blocking(move || util::export_health_report(format)).await
}

// ==================== 2.2 & 3.2 Quick Clean & Deep Clean ====================

#[tauri::command]
async fn scan_quick_clean(temp_min_age_hours: Option<u32>) -> Result<QuickCleanReport, String> {
    run_blocking(move || cleaner::scan_quick_clean(temp_min_age_hours)).await
}

#[tauri::command]
async fn run_quick_clean(
    item_ids: Vec<String>,
    permanent: bool,
    temp_min_age_hours: Option<u32>,
) -> Result<CleanResult, String> {
    run_blocking(move || cleaner::run_quick_clean(item_ids, permanent, temp_min_age_hours)).await
}

#[tauri::command]
async fn close_item_app(item_id: String) -> Result<(), String> {
    run_blocking(move || cleaner::close_item_app(item_id)).await
}

#[tauri::command]
async fn preview_clean_item(
    item_id: String,
    temp_min_age_hours: Option<u32>,
    limit: Option<usize>,
) -> Result<CleanPreviewResult, String> {
    run_blocking(move || cleaner::preview_clean_item(item_id, temp_min_age_hours, limit)).await
}

#[tauri::command]
async fn run_dism_cleanup() -> Result<DismCleanupResult, String> {
    run_blocking(cleaner::run_dism_cleanup).await
}

#[tauri::command]
async fn set_auto_temp_schedule(
    enabled: bool,
    older_than_days: u32,
) -> Result<AutoTempSchedule, String> {
    run_blocking(move || cleaner::set_auto_temp_schedule(enabled, older_than_days)).await
}

// ==================== 2.3 & 3.3 Disk Analyzer & Duplicate Finder ====================

#[tauri::command]
async fn list_drives() -> Result<Vec<DriveInfo>, String> {
    run_blocking(disk::list_drives).await
}

#[tauri::command]
async fn scan_directory(path: String, remember: bool) -> Result<DiskScanResult, String> {
    run_blocking(move || disk::scan_directory(path, remember)).await
}

#[tauri::command]
async fn list_disk_snapshots() -> Result<Vec<SnapshotInfo>, String> {
    run_blocking(disk::growth::list_snapshots).await
}

#[tauri::command]
async fn save_disk_snapshot(root: String) -> Result<SnapshotInfo, String> {
    run_blocking(move || disk::growth::save_last_scan(root)).await
}

#[tauri::command]
async fn delete_disk_snapshots(ids: Vec<String>) -> Result<Vec<SnapshotInfo>, String> {
    run_blocking(move || disk::growth::delete_snapshots(ids)).await
}

#[tauri::command]
async fn get_disk_map(path: String) -> Result<MapNode, String> {
    run_blocking(move || disk::growth::disk_map(path)).await
}

#[tauri::command]
async fn compare_disk_snapshots(before_id: String, after_id: String) -> Result<GrowthReport, String> {
    run_blocking(move || disk::growth::compare_snapshots(before_id, after_id)).await
}

#[tauri::command]
fn cancel_scan(kind: String) -> Result<(), String> {
    disk::cancel_scan(&kind)
}

#[tauri::command]
fn get_scan_progress(kind: String) -> Result<u64, String> {
    disk::scan_progress(&kind)
}

#[tauri::command]
async fn delete_paths(paths: Vec<String>, permanent: bool, leftovers: bool) -> Result<CleanResult, String> {
    run_blocking(move || disk::delete_paths(paths, permanent, leftovers)).await
}

#[tauri::command]
async fn scan_ai_temp(min_idle_hours: u32) -> Result<AiTempReport, String> {
    run_blocking(move || disk::ai_temp::scan_ai_temp(min_idle_hours)).await
}

#[tauri::command]
async fn delete_ai_temp(paths: Vec<String>, min_idle_hours: u32) -> Result<CleanResult, String> {
    run_blocking(move || disk::ai_temp::delete_ai_temp_items(paths, min_idle_hours)).await
}

#[tauri::command]
async fn scan_duplicates(
    root_path: String,
    min_size_mb: Option<u64>,
) -> Result<DuplicateScanResult, String> {
    run_blocking(move || disk::scan_duplicates(root_path, min_size_mb)).await
}

#[tauri::command]
async fn delete_duplicates(groups: Vec<DuplicateDeleteRequest>) -> Result<CleanResult, String> {
    run_blocking(move || disk::delete_duplicates(groups)).await
}

// ==================== 2.4 Windows Optimizer ====================

#[tauri::command]
async fn get_boot_diagnostics() -> Result<BootDiagnostics, String> {
    run_blocking(optimizer::get_boot_diagnostics).await
}

#[tauri::command]
async fn clean_temp_orphaned_sids() -> Result<AclCleanResult, String> {
    ensure_same_account()?;
    run_blocking(optimizer::clean_temp_orphaned_sids).await
}

#[tauri::command]
async fn list_startup_items() -> Result<Vec<StartupItem>, String> {
    run_blocking(optimizer::list_startup_items).await
}

#[tauri::command]
async fn toggle_startup_item(id: String, enabled: bool) -> Result<StartupItem, String> {
    if !id.starts_with("HKLM") && !id.starts_with("CommonStartup") {
        ensure_same_account()?;
    }
    run_blocking(move || optimizer::toggle_startup_item(id, enabled)).await
}

#[tauri::command]
async fn list_third_party_tasks() -> Result<Vec<ScheduledTaskItem>, String> {
    run_blocking(optimizer::list_third_party_tasks).await
}

#[tauri::command]
async fn manage_scheduled_task(
    task_path: String,
    task_name: String,
    action: String,
) -> Result<String, String> {
    run_blocking(move || optimizer::manage_scheduled_task(task_path, task_name, action)).await
}

#[tauri::command]
async fn list_third_party_services() -> Result<Vec<ServiceItem>, String> {
    run_blocking(optimizer::list_third_party_services).await
}

#[tauri::command]
async fn set_service_start_mode(
    name: String,
    start_mode: String,
    stop_now: bool,
) -> Result<ServiceItem, String> {
    run_blocking(move || optimizer::set_service_start_mode(name, start_mode, stop_now)).await
}

#[tauri::command]
async fn list_power_plans() -> Result<PowerPlanReport, String> {
    run_blocking(optimizer::list_power_plans).await
}

#[tauri::command]
async fn set_power_plan(guid: String) -> Result<PowerPlanReport, String> {
    run_blocking(move || optimizer::set_power_plan(guid)).await
}

#[tauri::command]
async fn list_top_processes() -> Result<ProcessMonitorReport, String> {
    run_blocking(optimizer::list_top_processes).await
}

#[tauri::command]
async fn terminate_process(
    pid: u32,
    name: String,
    identity: ProcessIdentity,
) -> Result<String, String> {
    run_blocking(move || optimizer::process::terminate_process(pid, &name, &identity)).await
}

// ==================== 2.5 & 3.5 Apps, Bloatware & Leftover Scanner ====================

#[tauri::command]
async fn list_win32_apps() -> Result<Vec<Win32App>, String> {
    run_blocking(apps::list_win32_apps).await
}

#[tauri::command]
async fn uninstall_win32_app(id: String, confirmed_command: String) -> Result<String, String> {
    run_blocking(move || apps::uninstall_win32_app(id, confirmed_command)).await
}

#[tauri::command]
async fn list_uwp_apps() -> Result<Vec<UwpApp>, String> {
    run_blocking(apps::list_uwp_apps).await
}

#[tauri::command]
async fn remove_uwp_apps(package_names: Vec<String>) -> Result<UwpRemoveResult, String> {
    ensure_same_account()?;
    run_blocking(move || apps::remove_uwp_apps(package_names)).await
}

#[tauri::command]
async fn scan_app_leftovers() -> Result<LeftoverScanResult, String> {
    run_blocking(apps::scan_app_leftovers).await
}

// ==================== 12.3 & 12.4 Cập nhật phần mềm, sửa lỗi thường gặp ====================

#[tauri::command]
async fn list_app_updates() -> Result<apps::updates::AppUpdateReport, String> {
    run_blocking(apps::updates::list_app_updates).await
}

#[tauri::command]
async fn update_app(id: String) -> Result<String, String> {
    run_blocking(move || apps::updates::update_app(id)).await
}

#[tauri::command]
async fn list_repairs() -> Result<Vec<optimizer::repair::RepairItem>, String> {
    run_blocking(optimizer::repair::list_repairs).await
}

#[tauri::command]
async fn list_tweaks() -> Result<Vec<optimizer::tweaks::TweakItem>, String> {
    run_blocking(optimizer::tweaks::list_tweaks).await
}

#[tauri::command]
async fn apply_tweaks(changes: Vec<optimizer::tweaks::TweakChange>) -> Result<Vec<optimizer::tweaks::TweakItem>, String> {
    run_blocking(move || optimizer::tweaks::apply_tweaks(changes)).await
}

#[tauri::command]
async fn read_crashes() -> Result<optimizer::crashes::CrashReport, String> {
    run_blocking(optimizer::crashes::read_crashes).await
}

#[tauri::command]
async fn list_driver_updates() -> Result<optimizer::drivers::DriverReport, String> {
    run_blocking(optimizer::drivers::list_driver_updates).await
}

#[tauri::command]
async fn install_driver_update(id: String, without_point: bool) -> Result<optimizer::drivers::DriverResult, String> {
    run_blocking(move || optimizer::drivers::install_driver_update(id, without_point)).await
}

#[tauri::command]
async fn autostart_changes() -> Result<Vec<optimizer::watch::AutostartChange>, String> {
    run_blocking(optimizer::watch::autostart_changes).await
}

#[tauri::command]
async fn accept_autostart(items: Vec<optimizer::watch::AutostartChange>) -> Result<(), String> {
    run_blocking(move || optimizer::watch::accept_autostart(items)).await
}

#[tauri::command]
async fn space_history() -> Result<Vec<disk::space_log::SpaceHistory>, String> {
    run_blocking(disk::space_log::space_history).await
}

#[tauri::command]
async fn plan_force_remove(id: String) -> Result<apps::force_remove::ForceRemovePlan, String> {
    run_blocking(move || apps::force_remove::plan_force_remove(id)).await
}

#[tauri::command]
async fn force_remove(id: String, confirmed: apps::force_remove::ConfirmedPlan) -> Result<String, String> {
    run_blocking(move || apps::force_remove::force_remove(id, confirmed)).await
}

#[tauri::command]
async fn install_watch_started() -> Result<Option<String>, String> {
    run_blocking(apps::install_watch::install_watch_started).await
}

#[tauri::command]
async fn start_install_watch() -> Result<String, String> {
    run_blocking(apps::install_watch::start_install_watch).await
}

#[tauri::command]
async fn check_install_watch() -> Result<apps::install_watch::InstallChanges, String> {
    run_blocking(apps::install_watch::check_install_watch).await
}

#[tauri::command]
async fn stop_install_watch() -> Result<(), String> {
    run_blocking(apps::install_watch::stop_install_watch).await
}

#[tauri::command]
async fn recover_status() -> Result<disk::recover::RecoverStatus, String> {
    run_blocking(disk::recover::recover_status).await
}

#[tauri::command]
async fn start_recover(request: disk::recover::RecoverRequest) -> Result<String, String> {
    run_blocking(move || disk::recover::start_recover(request)).await
}

#[tauri::command]
async fn list_menu_items() -> Result<Vec<optimizer::menus::MenuItem>, String> {
    run_blocking(optimizer::menus::list_menu_items).await
}

#[tauri::command]
async fn set_menu_item(id: String, on: bool) -> Result<(), String> {
    run_blocking(move || optimizer::menus::set_menu_item(&id, on)).await
}

#[tauri::command]
async fn read_monitor() -> Result<optimizer::monitor::MonitorReading, String> {
    run_blocking(optimizer::monitor::read_monitor).await
}

#[tauri::command]
async fn free_memory() -> Result<optimizer::monitor::FreedMemory, String> {
    run_blocking(optimizer::monitor::free_memory).await
}

#[tauri::command]
async fn run_repair(id: String) -> Result<optimizer::repair::RepairResult, String> {
    run_blocking(move || optimizer::repair::run_repair(id)).await
}

// ==================== 2.6 & 3.6 Security, Trusted Processes & Drive Health ====================

#[tauri::command]
async fn run_security_audit() -> Result<SecurityReport, String> {
    run_blocking(security::run_security_audit).await
}

#[tauri::command]
async fn get_drive_health() -> Result<DriveHealthReport, String> {
    run_blocking(security::get_drive_health).await
}

#[tauri::command]
async fn get_trusted_processes() -> Result<Vec<String>, String> {
    run_blocking(security::get_trusted_processes).await
}

#[tauri::command]
async fn toggle_trusted_process(path: String, trusted: bool) -> Result<Vec<String>, String> {
    run_blocking(move || security::toggle_trusted_process(path, trusted)).await
}

#[tauri::command]
async fn list_privacy_traces() -> Result<Vec<security::privacy::PrivacyTrace>, String> {
    run_blocking(security::privacy::list_privacy_traces).await
}

#[tauri::command]
async fn clear_privacy_traces(ids: Vec<String>) -> Result<Vec<security::privacy::TraceResult>, String> {
    run_blocking(move || security::privacy::clear_privacy_traces(ids)).await
}

// ==================== Dữ liệu AI ====================

#[tauri::command]
async fn scan_ai_store(min_idle_days: u32) -> Result<ai::store::AiStoreReport, String> {
    run_blocking(move || ai::store::scan_ai_store(min_idle_days)).await
}

#[tauri::command]
async fn compress_ai_conversations(ids: Vec<String>, min_idle_days: u32) -> Result<ai::store::CompressResult, String> {
    run_blocking(move || ai::store::compress_conversations(ids, min_idle_days)).await
}

#[tauri::command]
async fn expand_ai_conversations(ids: Vec<String>) -> Result<ai::store::CompressResult, String> {
    run_blocking(move || ai::store::expand_conversations(ids)).await
}

#[tauri::command]
async fn delete_ai_store_items(paths: Vec<String>) -> Result<CleanResult, String> {
    run_blocking(move || ai::store::delete_ai_store_items(paths)).await
}

#[tauri::command]
async fn scan_ai_orphans() -> Result<ai::orphans::AiOrphanReport, String> {
    run_blocking(move || ai::orphans::scan_ai_orphans()).await
}

#[tauri::command]
async fn stop_ai_orphan(pid: u32, expected: ProcessIdentity) -> Result<String, String> {
    run_blocking(move || ai::orphans::stop_ai_orphan(pid, expected)).await
}

#[tauri::command]
async fn scan_ai_models() -> Result<ai::models::AiModelsReport, String> {
    run_blocking(move || ai::models::scan_ai_models()).await
}

#[tauri::command]
async fn prune_docker(kind: String) -> Result<String, String> {
    run_blocking(move || ai::models::prune_docker(&kind)).await
}

#[tauri::command]
async fn compact_wsl_disk(path: String) -> Result<u64, String> {
    run_blocking(move || ai::models::compact_wsl_disk(path)).await
}

#[tauri::command]
async fn delete_ai_models(paths: Vec<String>) -> Result<CleanResult, String> {
    run_blocking(move || ai::models::delete_ai_models(paths)).await
}

#[tauri::command]
async fn scan_black_box(days: u32) -> Result<ai::blackbox::BlackBoxReport, String> {
    run_blocking(move || ai::blackbox::scan_black_box(days)).await
}

#[tauri::command]
async fn restore_black_box(id: String) -> Result<String, String> {
    run_blocking(move || ai::blackbox::restore_black_box(id)).await
}

#[tauri::command]
async fn set_black_box_recording(enabled: bool) -> Result<bool, String> {
    run_blocking(move || ai::hook::set_recording(enabled)).await
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Cửa sổ ẩn tới khi giao diện tải xong, khỏi thấy khung trắng lúc mở
        .on_page_load(|webview, payload| {
            if payload.event() == tauri::webview::PageLoadEvent::Finished {
                let _ = webview.window().show();
            }
        })
        .on_window_event(tray::on_window_event)
        .invoke_handler(tauri::generate_handler![
            // System & Overview
            set_language,
            tray::set_tray,
            get_system_overview,
            get_live_load,
            get_app_icons,
            get_drive_breakdown,
            set_alert_ignored,
            relaunch_as_admin,
            get_account_mismatch,
            open_in_explorer,
            open_project_page,
            get_rollback_history,
            revert_rollback_entry,
            // Exclusions, Clean History & Report Export
            get_exclusions,
            add_exclusion,
            remove_exclusion,
            reset_broken_exclusions,
            get_clean_history,
            export_health_report,
            // Quick Clean & Deep Clean
            scan_quick_clean,
            run_quick_clean,
            close_item_app,
            preview_clean_item,
            run_dism_cleanup,
            set_auto_temp_schedule,
            // Disk Analyzer & Duplicate Finder
            list_drives,
            scan_directory,
            list_disk_snapshots,
            save_disk_snapshot,
            delete_disk_snapshots,
            compare_disk_snapshots,
            get_disk_map,
            cancel_scan,
            get_scan_progress,
            delete_paths,
            scan_ai_temp,
            delete_ai_temp,
            scan_ai_store,
            compress_ai_conversations,
            expand_ai_conversations,
            delete_ai_store_items,
            scan_ai_orphans,
            stop_ai_orphan,
            scan_ai_models,
            prune_docker,
            compact_wsl_disk,
            delete_ai_models,
            scan_black_box,
            restore_black_box,
            set_black_box_recording,
            scan_duplicates,
            delete_duplicates,
            // Windows Optimizer & Live Process Monitor
            get_boot_diagnostics,
            clean_temp_orphaned_sids,
            list_startup_items,
            toggle_startup_item,
            list_third_party_tasks,
            manage_scheduled_task,
            list_third_party_services,
            set_service_start_mode,
            list_power_plans,
            set_power_plan,
            list_top_processes,
            terminate_process,
            // Apps, Bloatware & Leftover Scanner
            list_win32_apps,
            uninstall_win32_app,
            list_uwp_apps,
            remove_uwp_apps,
            scan_app_leftovers,
            // Cập nhật phần mềm, sửa lỗi thường gặp
            list_app_updates,
            update_app,
            list_repairs,
            run_repair,
            list_tweaks,
            apply_tweaks,
            read_crashes,
            list_driver_updates,
            install_driver_update,
            autostart_changes,
            accept_autostart,
            space_history,
            plan_force_remove,
            force_remove,
            install_watch_started,
            start_install_watch,
            check_install_watch,
            stop_install_watch,
            recover_status,
            start_recover,
            list_menu_items,
            set_menu_item,
            read_monitor,
            free_memory,
            // Security & Drive Health
            run_security_audit,
            get_drive_health,
            get_trusted_processes,
            toggle_trusted_process,
            list_privacy_traces,
            clear_privacy_traces,
        ])
        .run(tauri::generate_context!())
        .expect("error while running SysSweep");
}

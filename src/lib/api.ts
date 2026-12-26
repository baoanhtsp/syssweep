import { invoke } from "@tauri-apps/api/core";
import { getLang, locale, pick, type Language } from "./lang";
import type {
  AccountMismatch,
  AclCleanResult,
  AutoTempSchedule,
  BootDiagnostics,
  CleanHistoryReport,
  CleanPreviewResult,
  CleanResult,
  DiskScanResult,
  DismCleanupResult,
  DriveBreakdown,
  DriveHealthReport,
  DriveInfo,
  DuplicateDeleteRequest,
  DuplicateScanResult,
  ExclusionsReport,
  ExportReportResult,
  GrowthReport,
  LeftoverScanResult,
  LiveLoad,
  LiveProcessItem,
  MapNode,
  PowerPlanReport,
  ProcessMonitorReport,
  QuickCleanReport,
  RollbackEntry,
  ScheduledTaskItem,
  ScanKind,
  AppUpdateReport,
  RepairItem,
  RepairResult,
  AiModelsReport,
  AiOrphan,
  AiOrphanReport,
  AiStoreReport,
  AiTempReport,
  BlackBoxReport,
  CompressResult,
  DockerPruneKind,
  SecurityReport,
  ServiceItem,
  SnapshotInfo,
  StartupItem,
  SystemOverview,
  UwpApp,
  UwpRemoveResult,
  Win32App,
  AutostartChange,
  CrashReport,
  DriverReport,
  DriverResult,
  ForceRemovePlan,
  InstallChanges,
  RecoverRequest,
  RecoverStatus,
  SpaceHistory,
  TweakChange,
  TweakItem,
  PrivacyTrace,
  MenuItem,
  MonitorReading,
  FreedMemory,
  TraceResult,
} from "../types/api";

// 2.1 System & Overview
export const setBackendLanguage = (code: Language): Promise<void> =>
  invoke<void>("set_language", { code });

export const setTray = (on: boolean): Promise<void> => invoke<void>("set_tray", { on });

export const getSystemOverview = (): Promise<SystemOverview> =>
  invoke<SystemOverview>("get_system_overview");

export const getLiveLoad = (): Promise<LiveLoad> => invoke<LiveLoad>("get_live_load");

/** Trả hình dạng data URL cho các nguồn có hình; nguồn không có hình thì vắng mặt. */
export const getAppIcons = (sources: string[]): Promise<Record<string, string>> =>
  invoke<Record<string, string>>("get_app_icons", { sources });

export const getDriveBreakdown = (): Promise<DriveBreakdown> =>
  invoke<DriveBreakdown>("get_drive_breakdown");

export const setAlertIgnored = (id: string, ignored: boolean): Promise<void> =>
  invoke<void>("set_alert_ignored", { id, ignored });

export const relaunchAsAdmin = (): Promise<boolean> =>
  invoke<boolean>("relaunch_as_admin");

export const getAccountMismatch = (): Promise<AccountMismatch | null> =>
  invoke<AccountMismatch | null>("get_account_mismatch");

export const openInExplorer = (path: string): Promise<void> =>
  invoke<void>("open_in_explorer", { path });

export type ProjectPage = "home" | "releases" | "issues" | "winfr";
export const openProjectPage = (page: ProjectPage): Promise<void> => invoke<void>("open_project_page", { page });

export const getRollbackHistory = (): Promise<RollbackEntry[]> =>
  invoke<RollbackEntry[]>("get_rollback_history");

export const revertRollbackEntry = (id: string): Promise<string> =>
  invoke<string>("revert_rollback_entry", { id });

// 3.1 Exclusions, Clean History & Export Report (v1.1)
export const getExclusions = (): Promise<ExclusionsReport> =>
  invoke<ExclusionsReport>("get_exclusions");

export const addExclusion = (
  path: string,
  reason: string
): Promise<ExclusionsReport> =>
  invoke<ExclusionsReport>("add_exclusion", { path, reason });

export const removeExclusion = (id: string): Promise<ExclusionsReport> =>
  invoke<ExclusionsReport>("remove_exclusion", { id });

export const resetBrokenExclusions = (): Promise<ExclusionsReport> =>
  invoke<ExclusionsReport>("reset_broken_exclusions");

export const getCleanHistory = (): Promise<CleanHistoryReport> =>
  invoke<CleanHistoryReport>("get_clean_history");

export const exportHealthReport = (
  format: "html" | "json"
): Promise<ExportReportResult> =>
  invoke<ExportReportResult>("export_health_report", { format });

// 12.3 Cập nhật phần mềm, 12.4 Sửa lỗi thường gặp
export const listAppUpdates = (): Promise<AppUpdateReport> => invoke<AppUpdateReport>("list_app_updates");
export const updateApp = (id: string): Promise<string> => invoke<string>("update_app", { id });
export const listTweaks = (): Promise<TweakItem[]> => invoke<TweakItem[]>("list_tweaks");
export const applyTweaks = (changes: TweakChange[]): Promise<TweakItem[]> =>
  invoke<TweakItem[]>("apply_tweaks", { changes });
export const spaceHistory = (): Promise<SpaceHistory[]> => invoke<SpaceHistory[]>("space_history");
export const autostartChanges = (): Promise<AutostartChange[]> => invoke<AutostartChange[]>("autostart_changes");
export const acceptAutostart = (items: AutostartChange[]): Promise<void> => invoke<void>("accept_autostart", { items });
export const listDriverUpdates = (): Promise<DriverReport> => invoke<DriverReport>("list_driver_updates");
export const installDriverUpdate = (id: string, withoutPoint: boolean): Promise<DriverResult> =>
  invoke<DriverResult>("install_driver_update", { id, withoutPoint });
export const planForceRemove = (id: string): Promise<ForceRemovePlan> =>
  invoke<ForceRemovePlan>("plan_force_remove", { id });
export const forceRemove = (plan: ForceRemovePlan): Promise<string> =>
  invoke<string>("force_remove", { id: plan.id, confirmed: { folder: plan.folder, shortcuts: plan.shortcuts } });
export const installWatchStarted = (): Promise<string | null> => invoke<string | null>("install_watch_started");
export const startInstallWatch = (): Promise<string> => invoke<string>("start_install_watch");
export const checkInstallWatch = (): Promise<InstallChanges> => invoke<InstallChanges>("check_install_watch");
export const stopInstallWatch = (): Promise<void> => invoke<void>("stop_install_watch");
export const recoverStatus = (): Promise<RecoverStatus> => invoke<RecoverStatus>("recover_status");
export const startRecover = (request: RecoverRequest): Promise<string> => invoke<string>("start_recover", { request });
export const readCrashes = (): Promise<CrashReport> => invoke<CrashReport>("read_crashes");
export const listRepairs = (): Promise<RepairItem[]> => invoke<RepairItem[]>("list_repairs");
export const runRepair = (id: string): Promise<RepairResult> => invoke<RepairResult>("run_repair", { id });

// 2.2 & 3.2 Quick Clean, Dry-Run Preview & DISM
export const scanQuickClean = (
  tempMinAgeHours?: number
): Promise<QuickCleanReport> =>
  invoke<QuickCleanReport>("scan_quick_clean", { tempMinAgeHours });

/** Nhờ phần mềm đang giữ mục này tự đóng, không ép dừng. */
export const closeItemApp = (itemId: string): Promise<void> => invoke<void>("close_item_app", { itemId });
export const runQuickClean = (
  itemIds: string[],
  permanent: boolean,
  tempMinAgeHours?: number
): Promise<CleanResult> =>
  invoke<CleanResult>("run_quick_clean", {
    itemIds,
    permanent,
    tempMinAgeHours,
  });

export const previewCleanItem = (
  itemId: string,
  tempMinAgeHours?: number,
  limit?: number
): Promise<CleanPreviewResult> =>
  invoke<CleanPreviewResult>("preview_clean_item", {
    itemId,
    tempMinAgeHours,
    limit,
  });

export const runDismCleanup = (): Promise<DismCleanupResult> =>
  invoke<DismCleanupResult>("run_dism_cleanup");

export const setAutoTempSchedule = (
  enabled: boolean,
  olderThanDays: number
): Promise<AutoTempSchedule> =>
  invoke<AutoTempSchedule>("set_auto_temp_schedule", {
    enabled,
    olderThanDays,
  });

// 2.3 & 3.3 Disk Analyzer & Duplicate File Finder
export const listDrives = (): Promise<DriveInfo[]> =>
  invoke<DriveInfo[]>("list_drives");

/** `remember`: lưu dung lượng từng thư mục để so với lần quét sau. */
export const scanDirectory = (path: string, remember: boolean): Promise<DiskScanResult> =>
  invoke<DiskScanResult>("scan_directory", { path, remember });

export const listDiskSnapshots = (): Promise<SnapshotInfo[]> =>
  invoke<SnapshotInfo[]>("list_disk_snapshots");

export const saveDiskSnapshot = (root: string): Promise<SnapshotInfo> =>
  invoke<SnapshotInfo>("save_disk_snapshot", { root });

export const deleteDiskSnapshots = (ids: string[]): Promise<SnapshotInfo[]> =>
  invoke<SnapshotInfo[]>("delete_disk_snapshots", { ids });

/** Cây dung lượng của lần quét gần nhất, cho biểu đồ. */
export const getDiskMap = (path: string): Promise<MapNode> => invoke<MapNode>("get_disk_map", { path });

export const compareDiskSnapshots = (beforeId: string, afterId: string): Promise<GrowthReport> =>
  invoke<GrowthReport>("compare_disk_snapshots", { beforeId, afterId });

export const cancelScan = (kind: ScanKind): Promise<void> =>
  invoke<void>("cancel_scan", { kind });

export const getScanProgress = (kind: ScanKind): Promise<number> =>
  invoke<number>("get_scan_progress", { kind });

/** Lượt quét bị hủy hoặc bị lượt mới thay thế: không phải lỗi cần báo. */
export const isScanCancelled = (err: unknown): boolean =>
  extractErrorMessage(err) === "SCAN_CANCELLED";

export const deletePaths = (
  paths: string[],
  permanent: boolean,
  leftovers = false
): Promise<CleanResult> =>
  invoke<CleanResult>("delete_paths", { paths, permanent, leftovers });

export const scanAiStore = (minIdleDays: number): Promise<AiStoreReport> =>
  invoke<AiStoreReport>("scan_ai_store", { minIdleDays });

export const compressAiConversations = (ids: string[], minIdleDays: number): Promise<CompressResult> =>
  invoke<CompressResult>("compress_ai_conversations", { ids, minIdleDays });

export const expandAiConversations = (ids: string[]): Promise<CompressResult> =>
  invoke<CompressResult>("expand_ai_conversations", { ids });

export const deleteAiStoreItems = (paths: string[]): Promise<CleanResult> =>
  invoke<CleanResult>("delete_ai_store_items", { paths });

export const scanAiOrphans = (): Promise<AiOrphanReport> => invoke<AiOrphanReport>("scan_ai_orphans");

export const stopAiOrphan = (item: AiOrphan): Promise<string> =>
  invoke<string>("stop_ai_orphan", { pid: item.pid, expected: item.identity });

export const scanAiModels = (): Promise<AiModelsReport> => invoke<AiModelsReport>("scan_ai_models");

export const pruneDocker = (kind: DockerPruneKind): Promise<string> =>
  invoke<string>("prune_docker", { kind });

export const compactWslDisk = (path: string): Promise<number> =>
  invoke<number>("compact_wsl_disk", { path });

export const deleteAiModels = (paths: string[]): Promise<CleanResult> =>
  invoke<CleanResult>("delete_ai_models", { paths });

export const scanBlackBox = (days: number): Promise<BlackBoxReport> =>
  invoke<BlackBoxReport>("scan_black_box", { days });

export const restoreBlackBox = (id: string): Promise<string> =>
  invoke<string>("restore_black_box", { id });

export const setBlackBoxRecording = (enabled: boolean): Promise<boolean> =>
  invoke<boolean>("set_black_box_recording", { enabled });

export const scanAiTemp = (minIdleHours: number): Promise<AiTempReport> =>
  invoke<AiTempReport>("scan_ai_temp", { minIdleHours });

export const deleteAiTemp = (paths: string[], minIdleHours: number): Promise<CleanResult> =>
  invoke<CleanResult>("delete_ai_temp", { paths, minIdleHours });

export const scanDuplicates = (
  rootPath: string,
  minSizeMb?: number
): Promise<DuplicateScanResult> =>
  invoke<DuplicateScanResult>("scan_duplicates", { rootPath, minSizeMb });

export const deleteDuplicates = (
  groups: DuplicateDeleteRequest[]
): Promise<CleanResult> => invoke<CleanResult>("delete_duplicates", { groups });

// 2.4 & 3.4 Windows Optimizer & Live Process Monitor
export const getBootDiagnostics = (): Promise<BootDiagnostics> =>
  invoke<BootDiagnostics>("get_boot_diagnostics");

export const cleanTempOrphanedSids = (): Promise<AclCleanResult> =>
  invoke<AclCleanResult>("clean_temp_orphaned_sids");

export const listStartupItems = (): Promise<StartupItem[]> =>
  invoke<StartupItem[]>("list_startup_items");

export const toggleStartupItem = (
  id: string,
  enabled: boolean
): Promise<StartupItem> =>
  invoke<StartupItem>("toggle_startup_item", { id, enabled });

export const listThirdPartyTasks = (): Promise<ScheduledTaskItem[]> =>
  invoke<ScheduledTaskItem[]>("list_third_party_tasks");

export const manageScheduledTask = (
  taskPath: string,
  taskName: string,
  action: "disable" | "enable" | "delete"
): Promise<string> =>
  invoke<string>("manage_scheduled_task", { taskPath, taskName, action });

export const listThirdPartyServices = (): Promise<ServiceItem[]> =>
  invoke<ServiceItem[]>("list_third_party_services");

export const setServiceStartMode = (
  name: string,
  startMode: "Manual" | "Disabled" | "Auto",
  stopNow: boolean
): Promise<ServiceItem> =>
  invoke<ServiceItem>("set_service_start_mode", { name, startMode, stopNow });

export const listPowerPlans = (): Promise<PowerPlanReport> =>
  invoke<PowerPlanReport>("list_power_plans");

export const setPowerPlan = (guid: string): Promise<PowerPlanReport> =>
  invoke<PowerPlanReport>("set_power_plan", { guid });

export const listTopProcesses = (): Promise<ProcessMonitorReport> =>
  invoke<ProcessMonitorReport>("list_top_processes");

export const terminateProcess = (proc: LiveProcessItem): Promise<string> =>
  invoke<string>("terminate_process", {
    pid: proc.pid,
    name: proc.name,
    identity: { path: proc.path, startedAt: proc.startedAt },
  });

// 2.5 & 3.5 Apps, Bloatware & Leftovers
export const listWin32Apps = (): Promise<Win32App[]> =>
  invoke<Win32App[]>("list_win32_apps");

export const uninstallWin32App = (app: Win32App): Promise<string> =>
  invoke<string>("uninstall_win32_app", {
    id: app.id,
    confirmedCommand: app.uninstallString,
  });

export const listUwpApps = (): Promise<UwpApp[]> =>
  invoke<UwpApp[]>("list_uwp_apps");

export const removeUwpApps = (packageNames: string[]): Promise<UwpRemoveResult> =>
  invoke<UwpRemoveResult>("remove_uwp_apps", { packageNames });

export const scanAppLeftovers = (): Promise<LeftoverScanResult> =>
  invoke<LeftoverScanResult>("scan_app_leftovers");

// 2.6 & 3.6 Security, Trusted Processes & Drive Health
export const runSecurityAudit = (): Promise<SecurityReport> =>
  invoke<SecurityReport>("run_security_audit");

export const getDriveHealth = (): Promise<DriveHealthReport> =>
  invoke<DriveHealthReport>("get_drive_health");

export const getTrustedProcesses = (): Promise<string[]> =>
  invoke<string[]>("get_trusted_processes");

export const toggleTrustedProcess = (
  path: string,
  trusted: boolean
): Promise<string[]> =>
  invoke<string[]>("toggle_trusted_process", { path, trusted });

// 12.8 Dấu vết riêng tư
export const listPrivacyTraces = (): Promise<PrivacyTrace[]> => invoke<PrivacyTrace[]>("list_privacy_traces");

export const clearPrivacyTraces = (ids: string[]): Promise<TraceResult[]> =>
  invoke<TraceResult[]>("clear_privacy_traces", { ids });

// 12.9 Menu chuột phải
export const listMenuItems = (): Promise<MenuItem[]> => invoke<MenuItem[]>("list_menu_items");

export const setMenuItem = (id: string, on: boolean): Promise<void> => invoke<void>("set_menu_item", { id, on });

// 12.10 Theo dõi máy
export const readMonitor = (): Promise<MonitorReading> => invoke<MonitorReading>("read_monitor");

export const freeMemory = (): Promise<FreedMemory> => invoke<FreedMemory>("free_memory");

// Utility formatters
export function fmtDecimal(n: number, digits: number): string {
  const text = n.toFixed(digits);
  return getLang() === "en" ? text : text.replace(".", ",");
}

export function fmtBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unitIndex = 0;
  while (value >= 1024 && unitIndex < units.length - 1) {
    value /= 1024;
    unitIndex += 1;
  }
  const decimals = unitIndex === 0 ? 0 : value >= 100 ? 0 : value >= 10 ? 1 : 2;
  return `${fmtDecimal(value, decimals)} ${units[unitIndex]}`;
}

export function fmtNumber(n: number): string {
  if (!Number.isFinite(n)) return "0";
  return new Intl.NumberFormat(locale()).format(Math.round(n));
}

export function fmtDurationSec(sec: number | null | undefined): string {
  if (sec === null || sec === undefined || !Number.isFinite(sec)) return "—";
  if (sec < 60) {
    const value = sec < 10 ? fmtDecimal(sec, 1) : Math.round(sec);
    return pick(`${value} giây`, `${value}s`);
  }
  const mins = Math.floor(sec / 60);
  const rem = Math.round(sec % 60);
  return rem > 0
    ? pick(`${mins} phút ${rem} giây`, `${mins}m ${rem}s`)
    : pick(`${mins} phút`, `${mins}m`);
}

export function fmtMs(ms: number): string {
  if (!Number.isFinite(ms) || ms < 0) return "—";
  return fmtDurationSec(ms / 1000);
}

export function fmtDateTime(value: string | null | undefined): string {
  if (!value) return "—";
  const parsed = new Date(value);
  if (Number.isNaN(parsed.getTime())) return value;
  // Bản tiếng Anh viết tên tháng ("26 Dec 2026"): người đọc ở Mỹ và châu Âu hiểu 02/03 khác nhau
  return new Intl.DateTimeFormat(pick("vi-VN", "en-GB"), {
    day: "2-digit",
    month: getLang() === "en" ? "short" : "2-digit",
    year: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  }).format(parsed);
}

export function fmtTime(at: number): string {
  return new Intl.DateTimeFormat(pick("vi-VN", "en-GB"), { hour: "2-digit", minute: "2-digit" }).format(at);
}

/** Ngày không kèm giờ, từ chuỗi "2026-12-23"; chuỗi lạ thì để nguyên. */
export function fmtDate(value: string | null | undefined): string {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value ?? "");
  if (!m) return value ?? "";
  const month = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3])).toLocaleString("en-GB", { month: "short" });
  return pick(`${m[3]}/${m[2]}/${m[1]}`, `${m[3]} ${month} ${m[1]}`);
}

export function fmtDayMonth(value: string): string {
  const parsed = new Date(value);
  if (Number.isNaN(parsed.getTime())) return "—";
  const month = parsed.toLocaleString("en-GB", { month: "short" });
  return pick(`${parsed.getDate()}/${parsed.getMonth() + 1}`, `${parsed.getDate()} ${month}`);
}

export function fmtAgeHours(hours: number): string {
  if (!Number.isFinite(hours) || hours < 0) return "—";
  if (hours < 1) return pick("< 1 giờ", "< 1h");
  if (hours < 48) return pick(`${Math.round(hours)} giờ`, `${Math.round(hours)}h`);
  const days = Math.floor(hours / 24);
  return pick(`${days} ngày`, `${days}d`);
}

export function extractErrorMessage(err: unknown): string {
  if (typeof err === "string") return err;
  if (err instanceof Error) return err.message;
  if (err && typeof err === "object" && "message" in err) {
    return String((err as { message: unknown }).message);
  }
  return pick("Đã xảy ra lỗi không xác định.", "An unknown error occurred.");
}

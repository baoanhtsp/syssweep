# SPEC.md — Hợp đồng API & Kiến trúc SysSweep v1.0

Mọi tên lệnh Tauri (`#[tauri::command]`), tên tham số (camelCase trên JS ↔ snake_case trên Rust qua Tauri default), và kiểu dữ liệu JSON (`#[serde(rename_all = "camelCase")]`) dưới đây là **nguồn chân lý duy nhất** giữa Backend Rust (`src-tauri/src`) và Frontend React (`src/`).

---

## 1. Quy ước chung
- Toàn bộ struct trả về từ Rust gắn `#[derive(Debug, Clone, Serialize, Deserialize)]` và `#[serde(rename_all = "camelCase")]`.
- Mọi lệnh bất đồng bộ nặng (quét ổ đĩa, xóa tệp, chạy PowerShell/WMI) chạy trên luồng nền (`tokio::task::spawn_blocking` hoặc `async fn` với `spawn_blocking`) để **không bao giờ treo UI**.
- Tất cả lệnh trả `Result<T, String>` (thông báo lỗi tiếng Việt rõ ràng).

---

## 2. Danh sách Tauri Commands & Structs

### 2.1. System & Overview (`util` + `dashboard`)
- `get_system_overview() -> SystemOverview`
  ```ts
  interface SystemOverview {
    isAdmin: boolean;
    osName: string;              // e.g. "Windows 10 Pro 22H2 (19045.7940)"
    computerName: string;
    cpuName: string;
    cpuCores: number;
    cpuThreads: number;
    cpuLoadPercent: number;
    ramTotalGb: number;
    ramUsedGb: number;
    ramFreeGb: number;
    systemDriveFreeGb: number;
    systemDriveTotalGb: number;
    powerPlanName: string;
    powerPlanGuid: string;
    minCpuPercent: number;
    lastWelcomeSeconds: number | null; // Thời gian <Profiles> lần đăng nhập gần nhất
    tempFileCount: number;
    tempSizeBytes: number;
    tempOrphanedSids: number;
    bootErrorCount: number;      // Lỗi trong 10 phút đầu sau khi bật máy
    runtimeErrorCount: number;   // Ứng dụng sập, dịch vụ lỗi về sau; không trừ điểm
    bootEventsReadable: boolean;
    antivirusState: CheckState;  // "on" | "off" | "unknown"; unknown không trừ điểm
    otherAntivirus: string[];    // Diệt virus hãng khác đang bật
    firewallState: CheckState;
    healthScore: number;         // 0..100
    alerts: OverviewAlert[];
  }
  interface OverviewAlert {
    id: string;
    severity: "info" | "warn" | "danger";
    title: string;
    detail: string;
    targetPage: "clean" | "disk" | "optimize" | "apps" | "security";
  }
  ```
- `relaunch_as_admin() -> bool` — Xin nâng quyền UAC bằng `ShellExecuteW("runas", current_exe)` rồi thoát phiên cũ nếu người dùng bấm Yes.
- `open_in_explorer(path: String) -> ()` — Mở thư mục/tệp trong File Explorer (đã kiểm tra tồn tại).
- `get_rollback_history() -> Vec<RollbackEntry>`
  ```ts
  interface RollbackEntry {
    id: string;
    timestamp: string;
    category: "startup" | "service" | "power" | "task";
    target: string;
    description: string;
    previousValue: string;
    newValue: string;
    canRevert: boolean;
    pending?: boolean; // Ghi trước khi đổi, chưa rõ đã đổi xong hay chưa
    snapshot?: object; // Trạng thái đầy đủ để hoàn tác (dịch vụ, tác vụ đã xóa)
  }
  ```
- `revert_rollback_entry(id: String) -> String`
- **Quy tắc hoàn tác (v1.2.0):** ghi bản hoàn tác trước, ghi không được thì không đổi. Đổi hỏng mà trạng thái còn nguyên thì gỡ bản ghi; không chắc thì giữ với `pending: true`. Dịch vụ lưu cả trạng thái chạy, dịch vụ phụ thuộc bị dừng theo và khởi động trễ. Tệp lịch sử hỏng được cất sang `rollback-hong-*.json`, không ghi đè.

---

### 2.2. Quick Clean (`cleaner`)
- `scan_quick_clean() -> QuickCleanReport`
  ```ts
  interface QuickCleanReport {
    scannedAt: string;
    totalBytes: number;
    totalFiles: number;
    categories: CleanCategory[];
    autoTempTask: AutoTempSchedule;
  }
  interface CleanCategory {
    id: string;                  // "system" | "browsers" | "dev_ai"
    name: string;
    items: CleanItem[];
  }
  interface CleanItem {
    id: string;
    categoryId: string;
    name: string;
    description: string;
    paths: string[];
    sizeBytes: number;
    fileCount: number;
    dirCount: number;
    recommended: boolean;        // Tích chọn sẵn hay không
    requiresAdmin: boolean;
    warningNote: string | null;  // VD: "Có 29 SID rác ACL" hoặc "Giữ nguyên Cookie/Mật khẩu"
  }
  interface AutoTempSchedule {
    enabled: boolean;
    taskName: string;            // "SysSweep_AutoCleanTemp"
    olderThanDays: number;       // Mặc định 2 ngày
    lastRunTime: string | null;
  }
  ```
  **Danh sách mục quét bắt buộc:**
  - Nhóm `system`:
    - `user_temp`: `%LOCALAPPDATA%\Temp` (recommended: true)
    - `windows_temp`: `C:\Windows\Temp` (requiresAdmin: true, recommended: true)
    - `crash_dumps`: `%LOCALAPPDATA%\CrashDumps`, `C:\ProgramData\Microsoft\Windows\WER\ReportArchive`, `ReportQueue`, `Temp` (recommended: true)
    - `recent_custom`: `%APPDATA%\Microsoft\Windows\Recent\CustomDestinations` (recommended: true)
    - `nvidia_dxcache`: `%LOCALAPPDATA%\NVIDIA\DXCache`, `GLCache` (recommended: true)
    - `recycle_bin`: Thùng rác Windows (recommended: false — để người dùng tự tích)
  - Nhóm `browsers` *(tuyệt đối CHỈ quét `Cache`, `Cache\Cache_Data`, `Code Cache`, `GPUCache`, `DawnCache`, `cache2`; KHÔNG bao giờ đụng Cookies/Login Data/History)*:
    - `chrome_cache`, `edge_cache`, `coccoc_cache`, `brave_cache`, `firefox_cache`
  - Nhóm `dev_ai`:
    - `pip_cache`: `%LOCALAPPDATA%\pip\cache`
    - `npm_cache`: `%LOCALAPPDATA%\npm-cache`, `%APPDATA%\npm-cache`
    - `pnpm_locks_cache`: `%LOCALAPPDATA%\pnpm-store-operation-locks`, `%LOCALAPPDATA%\pnpm-dir-locks`, `%LOCALAPPDATA%\pnpm-cache`
    - `uv_cache`: `%LOCALAPPDATA%\uv\cache` *(TUYỆT ĐỐI KHÔNG đụng `%APPDATA%\uv`)*
    - `nuget_cache`: `%LOCALAPPDATA%\NuGet\v3-cache`
    - `ide_ai_caches`: `%APPDATA%\Claude\Cache`, `%APPDATA%\Claude\Code Cache`, `%APPDATA%\Code\Cache`, `%APPDATA%\Code\CachedData`, `%APPDATA%\Antigravity\Cache`, `%USERPROFILE%\.codex\.tmp`
- `run_quick_clean(itemIds: Vec<String>, permanent: bool) -> CleanResult`
  ```ts
  interface CleanResult {
    freedBytes: number;
    deletedFiles: number;
    deletedDirs: number;
    skippedCount: number;
    durationMs: number;
    details: CleanItemResult[];
  }
  interface CleanItemResult {
    id: string;
    name: string;
    freedBytes: number;
    deletedFiles: number;
    skipped: number;
    error: string | null;
  }
  ```
- `set_auto_temp_schedule(enabled: bool, olderThanDays: u32) -> AutoTempSchedule`
  - Tạo/cập nhật hoặc xóa Windows Scheduled Task `SysSweep_AutoCleanTemp` chạy hằng ngày lúc 03:00 (và khi đăng nhập nếu lỡ lịch), chỉ xóa tệp/thư mục cũ hơn `olderThanDays` ngày trong `%LOCALAPPDATA%\Temp` (bỏ qua ReparsePoint và tệp đang khóa).

---

### 2.3. Disk Analyzer (`disk`)
- `list_drives() -> Vec<DriveInfo>`
  ```ts
  interface DriveInfo {
    letter: string;       // "C:"
    label: string;
    totalBytes: number;
    freeBytes: number;
    usedBytes: number;
  }
  ```
- `scan_directory(path: String, maxDepth: u32) -> DiskScanResult`
  - Dùng `rayon` quét đa luồng **bỏ qua toàn bộ Symlink/Junction (`ReparsePoint`)**.
  ```ts
  interface DiskScanResult {
    rootPath: string;
    totalBytes: number;
    totalFiles: number;
    totalDirs: number;
    durationMs: number;
    children: DiskNode[];        // Sắp xếp giảm dần theo sizeBytes
    largeFiles: LargeFileEntry[];// Top 30 tệp > 50MB trong phạm vi quét
    devJunkFolders: DevJunkEntry[]; // Thư mục node_modules, target, dist, .next, __pycache__ lớn
  }
  interface DiskNode {
    name: string;
    path: string;
    isDir: boolean;
    sizeBytes: number;
    fileCount: number;
    percentOfParent: number;
    lastModified: string;
  }
  interface LargeFileEntry {
    name: string;
    path: string;
    sizeBytes: number;
    lastModified: string;
  }
  interface DevJunkEntry {
    kind: string;   // "node_modules" | "target" | "build" | "__pycache__"
    path: string;
    sizeBytes: number;
    fileCount: number;
  }
  ```
- `delete_paths(paths: Vec<String>, permanent: bool) -> CleanResult` (từ chối tuyệt đối các đường dẫn hệ thống như `C:\`, `C:\Windows`, `C:\Program Files`, `C:\Users`, `C:\Users\<user>`).

---

### 2.4. Windows Optimizer (`optimizer`)
- `get_boot_diagnostics() -> BootDiagnostics`
  ```ts
  interface BootDiagnostics {
    lastBootTime: string;
    latestWelcomeSeconds: number | null;
    welcomeHistory: WelcomeLogonEntry[]; // Tối đa 12 lần đăng nhập gần nhất từ User Profile Service
    bootErrors: BootErrorEntry[];        // Lỗi 7000, 7023, 7034, 6006 và 1000 (chỉ nguồn "Application Error") trong 10 phút đầu
    runtimeErrors: BootErrorEntry[];     // Cùng loại, xảy ra về sau
    eventsReadable: boolean;
    tempPath: string;
    tempAclCount: number;
    tempOrphanedSids: string[];          // Danh sách SID mồ côi S-1-5-21-... trên %TEMP%
  }
  interface WelcomeLogonEntry {
    timestamp: string;
    durationSeconds: number;
    status: "fast" | "warn" | "slow";    // <10s fast, 10-30s warn, >30s slow
  }
  interface BootErrorEntry {
    timestamp: string;
    logName: string;
    eventId: number;
    provider: string;
    message: string;
    relatedService: string | null;
  }
  ```
- `clean_temp_orphaned_sids() -> AclCleanResult`
  ```ts
  interface AclCleanResult {
    removedCount: number;
    remainingAceCount: number;
    message: string;
  }
  ```
- `list_startup_items() -> Vec<StartupItem>`
  ```ts
  interface StartupItem {
    id: string;       // "{scope}::{name}"; RunOnce có mã riêng cho từng gốc registry
    name: string;
    command: string;
    scope: "HKCU" | "HKLM" | "HKLM32" | "StartupFolder" | "CommonStartup" | "RunOnce" | "StoreApp";
    enabled: boolean;
    canToggle: boolean; // RunOnce và StoreApp chỉ để xem
    requiresAdmin: boolean;
    category: "system" | "hardware" | "app";
  }
  ```
- `toggle_startup_item(id: String, enabled: bool) -> StartupItem` (sửa `StartupApproved` binary byte `[2,0,...]` / `[3,0,...]`, lưu rollback).
- `list_third_party_tasks() -> Vec<ScheduledTaskItem>`
  ```ts
  interface ScheduledTaskItem {
    taskPath: string;
    taskName: string;
    state: string;     // "Ready" | "Running" | "Disabled"
    enabled: boolean;
    action: string;
    author: string;
    needsPassword: boolean; // Xóa rồi thì phải tự nhập lại mật khẩu trong Task Scheduler
  }
  ```
- `manage_scheduled_task(taskPath: String, taskName: String, action: String) -> String` (`action`: `"disable" | "enable" | "delete"`, lưu rollback cả ba; `delete` cất XML vào `HKLM\SOFTWARE\SysSweep\DeletedTasks` khi có quyền Admin, `HKCU` khi không).
- `list_third_party_services() -> Vec<ServiceItem>`
  ```ts
  interface ServiceItem {
    name: string;
    displayName: string;
    state: string;      // "Running" | "Stopped"
    startMode: string;  // "Auto" | "Manual" | "Disabled"
    pathName: string;
    isErrorProne: boolean;
    note: string | null;
    runningDependents: string[];
    stopError: string | null; // Đổi chế độ được nhưng không dừng được
  }
  ```
- `set_service_start_mode(name: String, startMode: String, stopNow: bool) -> ServiceItem` (`startMode`: `"Manual" | "Disabled" | "Auto"`, lưu rollback).
- `list_power_plans() -> PowerPlanReport`
  ```ts
  interface PowerPlanReport {
    plans: PowerPlanItem[];
    activeGuid: string;
    minProcessorStateAc: number;
    maxProcessorStateAc: number;
    highIdleHeatWarning: boolean; // true nếu active = High performance & min >= 90% & cpuCores >= 8
  }
  interface PowerPlanItem {
    guid: string;
    name: string;
    active: boolean;
  }
  ```
- `set_power_plan(guid: String) -> PowerPlanReport` (lưu rollback).

---

### 2.5. Apps & Bloatware (`apps`)
- `list_win32_apps() -> Vec<Win32App>`
  ```ts
  interface Win32App {
    id: string;
    name: string;
    publisher: string;
    version: string;
    installDate: string | null;
    sizeBytes: number;
    uninstallString: string;
    quietUninstallString: string | null;
    tag: "normal" | "rgb_hardware" | "old_or_heavy" | "conflict";
    tagReason: string | null;
  }
  ```
- `uninstall_win32_app(id: String, confirmedCommand: String) -> String` — đọc lại lệnh từ registry theo `id`; khác `confirmedCommand` (lệnh người dùng đã thấy) thì từ chối. Mục `HKCU::` khi SysSweep đang có quyền Admin chạy bằng quyền thường của Explorer, không được thì từ chối kèm hướng dẫn.
- `list_uwp_apps() -> Vec<UwpApp>`
  ```ts
  interface UwpApp {
    name: string;
    packageFullName: string;
    publisher: string;
    version: string;
    friendlyLabel: string;
    isRecommendedBloat: boolean; // Phone Link, Cortana, Solitaire, Xbox Overlay, Maps, 3DViewer, MixedReality, FeedbackHub...
    bloatReason: string | null;
  }
  ```
- `remove_uwp_apps(packageNames: Vec<String>) -> UwpRemoveResult`
  ```ts
  interface UwpRemoveResult {
    removed: string[];
    failed: { name: string; error: string }[];
  }
  ```

---

### 2.6. Security & Drive Health (`security`)
- `run_security_audit() -> SecurityReport`
  ```ts
  interface SecurityReport {
    auditedAt: string;
    defender: DefenderStatus;
    antivirusState: CheckState;
    otherAntivirus: string[];
    firewallState: CheckState;
    firewall: FirewallStatus[];
    processesChecked: number;
    processesSkipped: number;    // Windows không cho đọc đường dẫn hoặc chữ ký
    unsignedProcesses: ProcessSecurityEntry[];
    unusualPathProcesses: ProcessSecurityEntry[];
    outboundConnections: OutboundGroup[];
    proxyEnabled: boolean;
    proxyServer: string;
    hostsCustomEntries: HostsEntry[];
    recentThreats: ThreatEntry[];
    unchecked: ("antivirus" | "firewall" | "processes" | "connections" | "hosts" | "threats")[];
    verdict: "clean" | "attention" | "risk" | "unknown"; // Còn phần chưa kiểm được thì không bao giờ là "clean"
  }
  interface DefenderStatus {
    readable: boolean; // false: các trường dưới không có nghĩa là đang tắt
    antivirusEnabled: boolean;
    realTimeProtection: boolean;
    behaviorMonitor: boolean;
    ioavProtection: boolean;
    nisEnabled: boolean;
    signatureVersion: string;
    signatureUpdated: string;
    lastQuickScan: string | null;
  }
  interface FirewallStatus { name: string; enabled: boolean; }
  interface ProcessSecurityEntry { pid: number; name: string; path: string; status: string; isTrusted: boolean; isImpostor: boolean; }
  interface OutboundGroup { processName: string; connectionCount: number; sampleRemotes: string[]; }
  interface HostsEntry { ip: string; host: string; comment: string; isLocalSafe: boolean; }
  interface ThreatEntry { name: string; isActive: boolean; didExecute: boolean; severity: number; lastSeen: string | null; isOld: boolean; }
  ```
- `get_drive_health() -> DriveHealthReport`
  ```ts
  interface DriveHealthReport {
    physicalDisks: PhysicalDiskInfo[];
    physicalDisksError: string | null;
    volumes: DriveInfo[];
  }
  interface PhysicalDiskInfo {
    friendlyName: string;
    mediaType: string;
    healthStatus: string;
    operationalStatus: string;
    sizeBytes: number;
    busType: string;
    temperatureC: number | null;
  }
  ```

---

## 3. Bổ sung hợp đồng API cho **SysSweep v1.1** (Bảo vệ đa lớp & Tính năng Pro)

### 3.1. Vùng Bảo Vệ (Exclusions) & Lịch sử dọn dẹp (`util`)
- **Lưu trữ:** `%LOCALAPPDATA%\SysSweep\exclusions.json` & `%LOCALAPPDATA%\SysSweep\clean-history.json` & `%LOCALAPPDATA%\SysSweep\trusted-processes.json`.
- **Bảo vệ cứng hệ thống & AI mặc định (không thể tắt):**
  - Toàn bộ cây `C:\Windows\*` *(ngoại trừ đúng `C:\Windows\Temp` và `C:\Windows\SoftwareDistribution\Download`)*.
  - Toàn bộ cây `C:\Program Files\*`, `C:\Program Files (x86)\*`, `C:\Recovery\*`, `C:\Boot\*`, `C:\System Volume Information\*`, `C:\$Recycle.Bin\*`.
  - Toàn bộ cây `OneDrive\*`, `%USERPROFILE%\.ssh\*`, `%USERPROFILE%\.gnupg\*`, mọi tệp tên `.env` hoặc `.env.*`.
  - Toàn bộ cây `%USERPROFILE%\.gemini\*`, `%USERPROFILE%\.claude\*`, `%USERPROFILE%\.codex\*` *(ngoại trừ đúng 1 đường dẫn `.codex\.tmp`)*, và `%APPDATA%\uv\*`.
  - `exclusions.json` lần đầu là danh sách rỗng (từ v1.7; trước đó tự thêm một thư mục dự án).
- **Commands mới:**
  - `get_exclusions() -> ExclusionsReport`
    ```ts
    interface ExclusionsReport {
      builtinRules: ExclusionRule[];  // Quy tắc bảo vệ cứng của hệ thống (read-only)
      userRules: ExclusionRule[];     // Quy tắc người dùng tự thêm
    }
    interface ExclusionRule {
      id: string;
      path: string;
      reason: string;
      builtin: boolean;
      addedAt: string;
    }
    ```
  - `add_exclusion(path: String, reason: String) -> ExclusionsReport`
  - `remove_exclusion(id: String) -> ExclusionsReport`
  - `get_clean_history() -> CleanHistoryReport`
    ```ts
    interface CleanHistoryReport {
      totalFreedBytesAllTime: number;
      totalFilesDeletedAllTime: number;
      entries: CleanHistoryEntry[];
    }
    interface CleanHistoryEntry {
      id: string;
      timestamp: string;
      source: "quick_clean" | "disk_delete" | "duplicates" | "leftovers" | "dism";
      summary: string;
      freedBytes: number;
      deletedFiles: number;
      permanent: boolean;
    }
    ```
  - `export_health_report(format: String) -> ExportReportResult` (`format`: `"html" | "json"`, lưu vào `%USERPROFILE%\Desktop` hoặc `%USERPROFILE%\Documents\SysSweep-Report-YYYYMMDD-HHMMSS.{html|json}`)
    ```ts
    interface ExportReportResult {
      filePath: string;
      format: string;
      sizeBytes: number;
    }
    ```

### 3.2. Nâng cấp Quick Clean: Bảo vệ tuổi tệp Temp, Dry-Run Preview & DISM WinSxS (`cleaner`)
- Cập nhật `scan_quick_clean(tempMinAgeHours: Option<u32>) -> QuickCleanReport` (mặc định `24` giờ cho `user_temp` nếu `None`; bổ sung thêm nhóm `"windows_deep"` chứa `windows_update_cache` (`C:\Windows\SoftwareDistribution\Download`, `requiresAdmin: true`, `recommended: false`)).
- Cập nhật `run_quick_clean(itemIds: Vec<String>, permanent: bool, tempMinAgeHours: Option<u32>) -> CleanResult` (tôn trọng `tempMinAgeHours` trên `user_temp`, bỏ qua mọi đường dẫn chạm Vùng Bảo Vệ, tự ghi nhận vào `clean-history.json`).
- **Commands mới:**
  - `preview_clean_item(itemId: String, tempMinAgeHours: Option<u32>, limit: Option<usize>) -> CleanPreviewResult`
    ```ts
    interface CleanPreviewResult {
      itemId: string;
      itemName: string;
      totalMatchedFiles: number;
      totalMatchedBytes: number;
      entries: PreviewFileEntry[]; // Top N tệp/thư mục con lớn nhất (mặc định 100)
    }
    interface PreviewFileEntry {
      name: string;
      path: string;
      isDir: boolean;
      sizeBytes: number;
      lastModified: string;
      ageHours: number;
    }
    ```
  - `run_dism_cleanup() -> DismCleanupResult` (yêu cầu quyền Admin, chạy `DISM.exe /Online /Cleanup-Image /StartComponentCleanup`, ghi vào `clean-history.json`)
    ```ts
    interface DismCleanupResult {
      success: boolean;
      freedBytesEstimate: number;
      durationMs: number;
      outputSummary: string;
    }
    ```
- `set_auto_temp_schedule`: dùng hàm đệ quy kiểm tra `ReparsePoint` TRƯỚC KHI bước vào thư mục con và đọc `exclusions.json` để bỏ qua Vùng Bảo Vệ.

### 3.3. Nâng cấp Disk Analyzer & Duplicate File Finder SHA-256 (`disk`)
- `DiskNode` bổ sung trường `isProtected: boolean` (true nếu thuộc Vùng Bảo Vệ hệ thống hoặc người dùng như `D:\du-an` → vẫn xem được dung lượng trong cây thư mục, nhưng **KHÓA nút Xóa**!).
- `scan_directory` luôn ẩn/bỏ qua các mục thuộc Vùng Bảo Vệ khỏi `largeFiles` và `devJunkFolders`, đồng thời bổ sung trường `daysSinceModified: number` vào `DevJunkEntry` để phân biệt dự án đang làm vs dự án cũ > 30 ngày.
- `delete_paths` chặn cả `is_protected_system_path` lẫn **Vùng Bảo Vệ người dùng (`is_excluded_path`)**, ghi vào `clean-history.json`.
- **Command mới — Duplicate File Finder (3-stage SHA-256):**
  - `scan_duplicates(rootPath: String, minSizeMb: Option<u64>) -> DuplicateScanResult` (mặc định `minSizeMb = 1`, bỏ qua tuyệt đối ReparsePoints & Vùng Bảo Vệ!)
    ```ts
    interface DuplicateScanResult {
      rootPath: string;
      scannedFiles: number;
      duplicateGroupCount: number;
      wastedBytes: number;
      durationMs: number;
      groups: DuplicateGroup[];
    }
    interface DuplicateGroup {
      sha256: string;
      sizeBytes: number;
      wastedBytes: number;
      files: DuplicateFileItem[];
    }
    interface DuplicateFileItem {
      name: string;
      path: string;
      lastModified: string;
      keepRecommended: boolean; // Tự giữ 1 bản gốc (cũ nhất)
      autoSelect: boolean; // Chỉ tích sẵn bản sao dữ liệu thường; tệp của chương trình thì không (v1.1.1)
    }
    ```

- **v1.1.1 — an toàn khi xóa:**
  - `devJunkFolders` chỉ gồm thư mục chắc chắn dựng lại được: ngoài nơi cài chương trình (`is_program_location`) và có dấu dự án. `node_modules` cần `package.json` cùng tệp khóa; `dist`/`build` cần `.gitignore` ghi tên; `target` cần `Cargo.toml` hoặc `CACHEDIR.TAG`.
  - Tệp liên kết cứng không tính là trùng; bỏ qua thư mục `.git`.
  - `delete_duplicates(groups: { sha256, paths, deletePaths }[]) -> CleanResult`: băm lại ngay trước khi xóa, mỗi nhóm luôn còn ít nhất một bản đúng nội dung, tệp đã đổi thì bỏ qua. Giao diện dùng lệnh này thay cho `delete_paths` khi xóa tệp trùng.

### 3.4. Nâng cấp Optimizer: Sửa Event 6006 & Live Process Monitor (`optimizer`)
- Sửa `get_boot_diagnostics`: đọc Winlogon `6006` từ log **`Application`** (`ProviderName = 'Microsoft-Windows-Winlogon'`), bỏ `6006` khỏi log `System`.
- **Commands mới — Live Process Monitor:**
  - `list_top_processes() -> ProcessMonitorReport` (đo CPU thực tế trong 1 giây + WorkingSet RAM của Top 20 tiến trình, phát hiện tiến trình ăn CPU bất thường > 25% trên toàn máy hoặc > 3 nhân!)
    ```ts
    interface ProcessMonitorReport {
      sampledAt: string;
      totalCpuPercent: number;
      ramUsedGb: number;
      ramTotalGb: number;
      highCpuAlert: string | null;
      processes: LiveProcessItem[];
    }
    interface LiveProcessItem {
      pid: number;
      name: string;
      cpuPercent: number;
      ramMb: number;
      path: string;
      startedAt: string;          // FILETIME dạng chữ; rỗng: Windows không cho đọc nên không dừng được
      isProtectedSystem: boolean; // Đúng tên VÀ đúng thư mục của tiến trình Windows/Defender, hoặc là SysSweep và WebView2 của nó
      isImpostor: boolean;        // Tên tiến trình Windows nhưng tệp nằm sai chỗ
    }
    ```
  - `terminate_process(pid: u32, name: String, identity: { path, startedAt }) -> String` — so tên, đường dẫn, giờ bắt đầu rồi dừng trên cùng một handle; từ chối tiến trình được bảo vệ và tiến trình Windows đánh dấu sống còn.

### 3.5. Nâng cấp Apps: App Leftover Scanner như Revo Pro (`apps`)
- **Command mới:**
  - `scan_app_leftovers() -> LeftoverScanResult`
    - Quét `AppData\Local`, `AppData\Roaming`, `ProgramData` (tầng 1), loại trừ hoàn toàn Vùng Bảo Vệ + danh sách trắng hệ thống/IDE/AI/driver thiết yếu, so khớp với danh sách phần mềm Win32 + UWP đang cài hiện tại để chỉ ra các thư mục tàn dư cũ (kèm dung lượng, số tệp, ngày sửa cuối, lý do nghi tàn dư).
    ```ts
    interface LeftoverScanResult {
      scannedAt: string;
      totalBytes: number;
      items: LeftoverItem[];
    }
    interface LeftoverItem {
      id: string;
      folderName: string;
      path: string;
      location: "AppData\\Local" | "AppData\\Roaming" | "ProgramData";
      sizeBytes: number;
      fileCount: number;
      lastModified: string;
      reason: string;
      recentlyUsed: boolean; // Có tệp ghi trong 90 ngày (v1.1.1): hiện nhãn đỏ, xếp cuối, hộp xác nhận cảnh báo
    }
    ```
  - Thư mục có tiến trình đang chạy bên trong hoặc được biến môi trường trỏ tới thì không liệt kê; không có nút chọn tất cả (v1.1.1).
  - Xóa tàn dư dùng lại `delete_paths` (luôn qua kiểm tra Vùng Bảo Vệ & mặc định Thùng rác).

### 3.6. Nâng cấp Security: Hosts nội bộ thông minh & Whitelist tiến trình tin cậy (`security`)
- `HostsEntry` bổ sung `isLocalSafe: boolean` (true nếu IP là `127.0.0.1`, `::1`, hoặc dải Tailscale `100.64.0.0/10` — không bị báo vàng oan!).
- `ProcessSecurityEntry` bổ sung `isTrusted: boolean`.
- `SecurityReport` chỉ tính vào cảnh báo `"attention"` các `hosts` trỏ IP lạ ngoài mạng và các tiến trình chưa ký số **chưa được đánh dấu tin cậy**.
- Từ 1.7.1, mỗi tiến trình có `appName`, `origin` (`installed` | `loose` | `unknown`) và `needsReview` (`security/origin.rs`):
  - `installed`: phần mềm cài cho cả máy khai thư mục này, tệp nằm trong Program Files và người dùng thường không ghi được vào thư mục chứa tệp. Chỉ thiếu chữ ký thì `needsReview = false`: không tính vào kết luận, giao diện ghi "Thuộc Git..." và không có nút tin cậy.
  - `loose`: trùng thư mục phần mềm đã cài nhưng không được bảo vệ như trên. `unknown`: không khớp phần mềm nào.
  - Chữ ký hỏng, chữ ký bị từ chối, tên giả tiến trình Windows hoặc chạy từ chỗ lạ thì luôn phải xem lại, dù thuộc phần mềm quen.
- **Commands mới:**
  - `get_trusted_processes() -> Vec<String>`
  - `toggle_trusted_process(path: String, trusted: bool) -> Vec<String>` — lưu kèm SHA-256; tệp đổi nội dung thì mất tin cậy. Bản ghi cũ chỉ có đường dẫn được chốt mã băm ở lần kiểm tra đầu tiên.

---

## 4. Thay đổi hợp đồng ở **SysSweep v1.2** (rà soát 26/12/2026)

Mục này thắng các mục trên khi khác nhau.

### 4.1. Xóa tệp (`util::safe_delete`)
- Mọi chỗ xóa tệp đi qua `delete_path` / `clean_contents`. Xét tuổi **từng tệp** (lấy ngày sửa hoặc ngày tạo, cái nào mới hơn), kể cả tệp nằm sâu; thư mục chỉ bị gỡ khi rỗng và cũ.
- Không đi qua junction/symlink; thư mục đang dọn được giữ để không bị tráo giữa chừng.
- `CleanResult`, `CleanItemResult`, `CleanHistoryEntry` có thêm `trashedBytes`. `freedBytes` chỉ tính phần đã xóa thật.

### 4.2. Vùng Bảo Vệ (`util`)
- `exclusions.json` không đọc được thì **mọi thao tác xóa bị khóa**, không coi là danh sách trống. Bản dự phòng: `exclusions.json.bak`.
- `reset_broken_exclusions() -> ExclusionsReport`: cất tệp hỏng sang tên khác, tạo danh sách mới.
- `get_account_mismatch() -> AccountMismatch | null` (`runningAs`, `calledBy`): bản quyền quản trị chạy bằng tài khoản khác người bấm; khi đó các việc riêng của từng người dùng bị từ chối.

### 4.3. Phân tích ổ đĩa (`disk`)
- `scan_directory(path)` bỏ `maxDepth`, luôn cộng đủ mọi tầng; kết quả có thêm `unreadableDirs`.
- `cancel_scan(kind)`, `get_scan_progress(kind) -> number` với `kind` là `"disk"` hoặc `"duplicates"`. Lượt quét mới tự hủy lượt cũ cùng loại, lượt bị hủy trả lỗi `Đã hủy quét`.
- Quét trùng bỏ qua tệp chỉ có trên mây.

### 4.4. Dọn nhanh (`cleaner`)
- Thùng rác được làm rỗng **trước** các mục khác. Ô chọn cả nhóm không chọn Thùng rác.
- Tuổi tối thiểu áp cho `user_temp`, `windows_temp`, `crash_dumps`.
- Lệnh PowerShell tối đa 60 giây, DISM tối đa 2 giờ và chỉ một lượt cùng lúc.

## 5. Thay đổi hợp đồng ở **SysSweep v1.3** (26/12/2026)

Mục này thắng các mục trên khi khác nhau.

### 5.1. Tệp của dự án và công cụ AI (`util::work`)
Không thao tác xóa nào của SysSweep được chạm tới các chỗ sau. Luật nằm trong mã, người dùng không gỡ được:
- **Dự án đăng ký trong Agent Hub (nếu máy có dùng):** mọi `dir` trong `projects.json` của `HUB_HOME` và `~\.hub`, chính hai thư mục đó, và thư mục mẹ nào chứa từ ba dự án trở lên (khóa cả thư mục). Đọc lại trước mỗi lần quét hay xóa. Tệp `projects.json` hỏng thì **khóa mọi thao tác xóa**.
- **Dự án bất kỳ:** thư mục có `.git`, `AGENTS.md`, `CLAUDE.md`, `.claude`, `.codex`, `.cursor`…, dữ liệu PostgreSQL/MySQL; ngoài AppData và Program Files thì cả `package.json`, `Cargo.toml`, `.env`… Áp cả khi dự án nằm trong Temp. Thư mục chứa một dự án ở bên trong cũng không xóa nguyên cả cây được.
- **Công cụ AI và lập trình:** mọi thư mục bắt đầu bằng dấu chấm trong hồ sơ người dùng; thư mục Claude, Codex, Gemini, Antigravity, Cursor… trong AppData và Temp; npm, pnpm, uv, Docker, VS Code (trừ bộ đệm).
- Kịch bản tự dọn Temp theo lịch dùng cùng danh sách (`powershell_rules`).
- Tàn dư ứng dụng bỏ qua dữ liệu của công cụ lập trình và của phần mềm mang tên một dự án.

Trường mới: `ExclusionRule.kind` (`user`, `system`, `project`, `ai`); `DevJunkEntry.isProtected`; `workRelated` ở `Win32App`, `LiveProcessItem`, `ScheduledTaskItem`, `StartupItem`, `ServiceItem` (chỉ để giao diện cảnh báo, không chặn).

### 5.2. Dọn nhanh (`cleaner`)
- Nhóm `dev_ai` đổi tên thành "Bộ đệm công cụ lập trình", không mục nào được chọn sẵn.
- `ide_ai_caches` thay bằng `vscode_cache` (chỉ bộ đệm VS Code); `pnpm_locks_cache` thay bằng `pnpm_cache` (không đụng tệp khóa).
- `npm_cache` chỉ dọn `_cacache`, `_logs`, `_prebuilds`, giữ `_npx`. `uv_cache` nhờ `uv cache prune`, không chạy bằng quyền Admin.
- `windows_update_cache` tạm dừng `wuauserv` và `bits` rồi bật lại; dừng không được thì bỏ qua mục này.
- `recent_custom` không chọn sẵn vì làm mất mục đã ghim.

### 5.3. Tổng quan (`overview`)
- `OverviewAlert` thêm `points`, `targetTab`, `canIgnore`; `SystemOverview` thêm `ignoredAlerts`. `healthScore` bằng 100 trừ tổng `points` của các cảnh báo đang hiện.
- `set_alert_ignored(id, ignored)`: nhớ trong `ignored-alerts.json`. Cảnh báo `disk-failing` không bỏ qua được.
- Cảnh báo mới: `disk-failing`, `disk-warning`, `disk-unknown`.

### 5.4. Tối ưu, ứng dụng, bảo mật
- Dịch vụ của Windows và lá chắn bảo mật không được liệt kê, `set_service_start_mode` cũng từ chối. "Hay lỗi" chỉ khi dừng với mã lỗi khác 0 và 1077.
- Tiến trình đo bằng `NtQuerySystemInformation`. Cảnh báo khi một tiến trình dùng hơn 25% cả máy hoặc hơn 3 luồng.
- Lệnh gỡ MSI dạng `/I{mã}` được đổi thành `/X{mã}`, cả trong danh sách lẫn lúc chạy. Nhãn ứng dụng so cả từ.
- `remove_uwp_apps` chỉ nhận gói có trong danh sách vừa đọc.
- Giao diện có chính sách nội dung (CSP): không chạy mã lạ, chỉ gọi máy chủ của chính ứng dụng.

### 5.5. Đóng gói
- `scripts/cong-cu.ps1` dựng bộ công cụ vào `.cong-cu/` từ bộ Rust GNU chính thức và `scripts/windres.rs`.
- Số phiên bản lấy từ `package.json`; `Cargo.toml` phải khớp. `build-release.ps1` từ chối khi còn tệp chưa commit.

## 6. Thay đổi hợp đồng ở **SysSweep v1.4** (26/12/2026)

### 6.1. Tệp tạm cũ của AI (`disk::ai_temp`)
Khóa ở 5.1 giữ nguyên cho mọi chức năng khác. Chỉ hai lệnh dưới đây được xóa trong `%LOCALAPPDATA%\Temp\claude`:
- `scan_ai_temp(minIdleHours) -> AiTempReport`: liệt kê mục từ 50 MB trong từng phiên; mỗi mục có `project`, `lastUsed`, `lockedReason` (null là xóa được), `note`. Mức thấp nhất là 12 giờ. Hủy và tiến độ dùng `kind = "aiTemp"`.
- `delete_ai_temp(paths, minIdleHours) -> CleanResult`: luôn xóa hẳn (các mục này quá nặng cho Thùng rác). Đo và xét lại từ đầu rồi mới xóa; chỉ nhận đúng mục mà lần xét lại cho phép.

Một mục bị khóa khi có một trong các dấu hiệu:
- có tệp mới dùng trong khoảng thời gian đã chọn, hoặc có tiến trình nhắc đường dẫn đó trong dòng lệnh;
- bên trong có kho mã (`.git`...), cơ sở dữ liệu (`PG_VERSION`, `ibdata1`), tệp `.env`, chỗ không đọc được, Vùng bảo vệ của người dùng hoặc dự án đã đăng ký;
- được nhắc tên trong tài liệu 30 ngày gần đây của chính dự án đó, trong `docs/hang-viec.md` của mọi dự án, hoặc trong ghi nhớ của Claude. Tài liệu nêu đích danh thư mục con thì chỉ khóa con đó và những thư mục mà tập lệnh của nó dùng.

Không đọc được danh sách tiến trình hoặc danh sách dự án thì cả hai lệnh báo lỗi, không xóa.

Khi xóa (`safe_delete::delete_ai_temp`): đổi tên mục trước, Windows từ chối nếu còn chương trình mở tệp bên trong, khi đó không mất tệp nào. Junction và symlink chỉ bị gỡ, nơi chúng trỏ tới giữ nguyên. Tệp liên kết cứng với nơi khác không tính vào dung lượng đã giải phóng.

## 7. Thay đổi hợp đồng ở **SysSweep v1.5** (26/12/2026)

Trang mới **Dữ liệu AI** (`src-tauri/src/ai/`), bốn thẻ. Luật chung: chỉ cho thao tác khi có bằng chứng, thiếu bằng chứng thì khóa và ghi lý do; phần Rust tự quét lại ngay trước khi làm, không tin đường dẫn hay PID giao diện gửi lên.

### 7.1. Hai ngôn ngữ (`util::lang`)
- Giao diện gọi `set_language(code: "vi" | "en")` trước lệnh đầu tiên. Đổi ngôn ngữ thì nạp lại cả giao diện.
- Mọi câu gửi lên giao diện viết bằng `tr!("vi", "en", ...)` hoặc `trs!("vi", "en")`; `test/language.test.ts` đỏ khi có câu thiếu bản Anh. Mã mà giao diện so sánh (`SCAN_CANCELLED`) thì không dịch.

### 7.2. Rác AI (`ai::store`, `disk::ai_temp`)
- `scan_ai_temp`, `delete_ai_temp`: như mục 6.1, chuyển sang trang này.
- `scan_ai_store(min_idle_days)`: hội thoại đã lưu của Claude, Codex, Gemini, Antigravity và các mục tạo lại được (bộ nhớ đệm, phiên bản cũ, trình duyệt Playwright không gói nào dùng).
- Hội thoại **không bao giờ bị xóa**, chỉ nén bằng NTFS/WOF (LZX): đọc lại như thường, giờ sửa giữ nguyên, chương trình ghi vào thì Windows tự bung. Bỏ qua cơ sở dữ liệu và tệp đang được ghi. `compress_ai_conversations(ids, min_idle_days)`, `expand_ai_conversations(ids)`.
- `delete_ai_store_items(paths)`: chỉ xóa mục tạo lại được và không bị khóa.

### 7.3. Tiến trình bỏ quên (`ai::orphans`)
- `scan_ai_orphans()`: cây tiến trình đã mất cha và có dấu hiệu do công cụ AI mở. Khóa khi: còn phiên AI mở từ trước nó mà không loại trừ được là chủ; trong cây có Agent Hub, cơ sở dữ liệu, đường hầm; chạy chưa tới 1 giờ; không có dấu hiệu do AI mở.
- `stop_ai_orphan(pid, expected)`: dừng gốc rồi tới các con, mỗi tiến trình đều so đường dẫn và giờ bắt đầu.
- Không đọc biến môi trường của tiến trình; dòng lệnh chỉ dùng để nhận dạng, giao diện chỉ thấy tên tệp lệnh.

### 7.4. Docker, WSL, mô hình AI (`ai::models`)
- `scan_ai_models()`, `prune_docker(kind: "buildCache" | "danglingImages")`, `compact_wsl_disk(path)`, `delete_ai_models(paths)`.
- Volume và container Docker chỉ hiện, không xóa. Ổ WSL chỉ thu gọn khi WSL đã tắt; SysSweep không tự tắt WSL. Mô hình được dự án nào nhắc tên thì khóa.

### 7.5. Hộp đen AI (`ai::blackbox`, `ai::hook`)
- `scan_black_box(days)`: tệp mà Claude, Codex đã tạo, sửa, xóa **ngoài** thư mục dự án của phiên, đọc từ bản ghi hội thoại và kho giữ.
- `restore_black_box(id)`: ghi lại nội dung trước khi AI đụng vào; nội dung hiện tại được cất vào kho giữ trước.
- `set_black_box_recording(enabled)`: gắn hoặc gỡ một hook `PreToolUse` trong `settings.json` của Claude Code (sao lưu tệp cũ trước). Hook giữ lại tệp ngoài dự án sắp bị lệnh xóa; luôn cho lệnh chạy tiếp, quá 2 giây thì thôi. Mặc định tắt.

---

## 8. Thay đổi ở **SysSweep v1.6** (26/12/2026): giao diện gọn

### 8.1. Khung chung (`src/components/ui.tsx`)
- Mọi trang ghép từ `Section`, `Row`, `Tabs`, `SearchBox`, `Switch`, `Note`. Mỗi hàng tối đa hai dòng; lời giải thích chung nằm ở `hint` của `Section`, không lặp ở từng hàng (`commonText` tìm câu lặp).
- Màu chỉ dùng khi cần để ý: vàng là nên xem lại, đỏ là nguy hiểm hoặc xóa, xanh là bấm được. Trạng thái bình thường để chữ xám.

### 8.2. Tổng quan
- "Quét tất cả" chạy song song năm lệnh quét chỉ đọc rồi ghi vào bộ nhớ của từng trang (`clean.<giờ>`, `aiStore`, `aiTemp`, `aiModels`, `leftovers`), nên mở trang nào cũng có sẵn số. Tổng "dọn được" chỉ cộng mục tích sẵn và bộ nhớ đệm AI không khóa (`src/lib/reclaim.ts`).
- "Xử lý nhanh" (`src/lib/quickFix.ts`): dọn `user_temp` cũ hơn 24 giờ vào Thùng rác và gỡ quyền của tài khoản đã xóa, hỏi xác nhận một lần.
- `SystemOverview.tempSizeBytes` và `tempFileCount` chỉ tính tệp cũ hơn 24 giờ, tức đúng phần Dọn nhanh dọn được.
- Cảnh báo lỗi khởi động không đếm sự kiện 6006 (đã có cảnh báo đăng nhập chậm); 7000, 7023, 7034 chỉ nhận từ Service Control Manager.

### 8.3. Sửa lỗi
- `clean_temp_orphaned_sids` trước đây luôn báo gỡ 0 quyền vì đếm bằng kết quả của `RemoveAccessRuleSpecific` (hàm không trả về gì).

### 8.4. Tệp tạm của Claude ở nơi khác (v1.6.1)
- `util::work::claude_temp_dirs()`: chỗ mặc định `%LOCALAPPDATA%\Temp\claude` và `<CLAUDE_CODE_TMPDIR>\claude` (đọc biến môi trường, rồi `HKCU\Environment`).
- `scan_ai_temp`, `delete_ai_temp` xét mọi chỗ đó; `AiTempReport.rootPath` đổi thành `rootPaths: string[]`.
- Thư mục chứa từ ba dự án trở lên vẫn khóa cả thư mục, và vùng do bản cũ tự thêm (`excl-seed-baoanh`) vẫn khóa, trừ đúng nhánh tệp tạm của Claude; chỉ `disk::ai_temp` được xóa ở đó. Dự án đã đăng ký hay Vùng bảo vệ nằm bên trong vẫn khóa.

---

## 9. Thay đổi ở **SysSweep v1.7** (26/12/2026): bản chia sẻ cho cộng đồng
- Không còn đường dẫn hay tên dự án của máy nào viết sẵn trong mã. Dự án nhận ra bằng dấu hiệu trong thư mục, và bằng `projects.json` của Agent Hub nếu máy có dùng.
- Chữ trên giao diện nói "dự án của bạn".
- `scripts/build-release.ps1` bỏ đường dẫn của máy dựng khỏi tệp phát hành và dừng nếu còn sót.
---

## 10. Thay đổi ở **SysSweep v1.8** (26/12/2026): giao diện mới và Chăm sóc máy

### 10.1. Lệnh mới
- `get_app_icons(sources) -> Record<string, string>`: hình phần mềm dạng `data:image/png`. Nguồn là đường dẫn trên ổ trong máy hoặc `app:<tên>.exe` (App Paths). Nguồn nào không có hình thì không có trong kết quả. Giao diện hỏi theo đợt, mỗi nguồn một lần (`src/lib/appIcons.ts`); không có hình thì hiện ô màu với chữ cái đầu.
- `get_live_load() -> { cpuPercent, ramTotalGb, ramUsedGb }`: số cho biểu đồ 90 giây.
- `get_drive_breakdown() -> DriveBreakdown`: đếm ổ hệ thống theo Windows, phần mềm, ảnh và video, tệp tạm, tệp khác. Chỉ chạy khi người dùng bấm, chỉ đọc, bốn luồng ưu tiên thấp.
- `open_project_page("home" | "releases" | "issues")`: chỉ mở ba trang GitHub viết sẵn trong mã.

### 10.2. Chăm sóc máy (`src/lib/care.ts`, `CareDialog.tsx`)
- Quét chỉ đọc, hiện một bảng, chỉ làm khi người dùng bấm. Không có lịch, không chạy nền.
- Dọn rác: các mục Dọn nhanh chọn sẵn, xóa hẳn, tệp tạm phải cũ hơn 24 giờ. Không bao giờ có Thùng rác Windows.
- Sửa lỗi: chỉ gỡ quyền của tài khoản đã xóa trên thư mục tạm. Cảnh báo khác chỉ dẫn tới trang của nó. Bảo mật chỉ báo.
- Khởi động: chỉ gợi ý phần mềm thường, không tích sẵn, không liệt kê công cụ của dự án hay phần cứng.
- Mỗi việc chạy riêng, việc lỗi không chặn việc sau. Việc cần quyền Admin thì ẩn khi đang chạy quyền thường.
- Mọi thao tác xóa vẫn đi qua `util::safe_delete` và Vùng bảo vệ.

### 10.3. Giao diện
- Mỗi trang một màu (`src/lib/pageTheme.ts`). Thanh tiêu đề riêng (`WindowBar.tsx`), cửa sổ chỉ hiện khi trang đã tải xong. F5 đo lại trang đang mở.
- Hộp Cài đặt: sáng, tối hoặc theo Windows; ngôn ngữ; giới thiệu.
---

## 11. Thay đổi ở **SysSweep v1.9** (26/12/2026): danh sách dễ đọc

Chỉ đổi cách hiện. Cách dọn, xóa và khóa giữ nguyên.

- Nhật ký dọn dẹp (`CleanHistoryPanel.tsx`, `src/lib/cleanHistory.ts`) chuyển từ Vùng bảo vệ sang thẻ thứ hai của Dọn rác nhanh. Tổng đã giải phóng, thanh màu theo bốn nhóm, rồi từng buổi trong ngày. Lượt cùng loại liền nhau gom một hàng, bấm để xem từng lượt. Phần còn nằm trong Thùng rác không cộng vào số đã giải phóng.
- Khung chung có thêm `SubHead` (tiêu đề nhóm), `Fold` (nhóm đóng sẵn) và hàng mở ra được (`onExpand`). Điều cả nhóm cùng mang thì nói ở tiêu đề nhóm, không lặp ở từng hàng.
- Tên hiển thị (`src/lib/displayNames.ts`) bỏ mã máy, đuôi `.lnk`, tham số dòng lệnh. Tên đầy đủ nằm ở chú thích khi rê chuột. Hai dịch vụ rút gọn thành trùng tên thì giữ tên gốc.
- Tiến trình gom theo tệp chương trình (`src/lib/processGroups.ts`); tiến trình giả danh Windows luôn đứng riêng. RAM của nhóm là tổng từng tiến trình.
- Cây thư mục gom các mục chưa tới 1% (`src/lib/smallNodes.ts`).
- Kết quả Dọn rác (`junkOutcome`): tệp còn lại vì phần mềm khác đang mở không phải lỗi, báo hoàn tất và ghi rõ còn mấy tệp ở mục nào. Chỉ mục có lời báo lỗi mới là cảnh báo. Xóa tệp do người dùng tự chọn vẫn cảnh báo khi còn sót.
- Chọn tất cả (`SelectAll`): có ở mọi danh sách xóa nhiều mục (Dọn rác, Thư mục còn sót, Dữ liệu AI, Thư mục dựng lại được), chọn theo từng nhóm; nhóm vừa dùng có lời nhắc riêng, mục khóa không bao giờ được chọn. Không có ở Ứng dụng Store (chỉ chọn các mục nên gỡ), Tệp trùng (luôn giữ một bản) và Tệp lớn (xóa từng tệp).
- Thư mục còn sót bỏ qua thư mục có tệp chạy còn tồn tại mà dịch vụ, mục khởi động, lịch chạy hoặc lối tắt trỏ tới.
- Thư mục còn sót cũng bỏ qua: thư mục chứa tệp của trình điều khiển Windows (CPUID đi kèm iCUE), dữ liệu của hãng có tệp chạy mang tên khác (`RENAMED_VENDORS`: A-Volute và Nahimic), và thư mục vừa ghi trong 7 ngày.
- Xóa thư mục người dùng tự chọn (`DeleteOptions::whole`): xóa cả tệp chỉ đọc và gỡ liên kết nằm bên trong; nơi liên kết trỏ tới giữ nguyên. Dọn rác nhanh vẫn bỏ qua hai loại này.
- `StartupItem.missing`, `ScheduledTaskItem.missing`: tệp chạy không còn trên máy, giao diện nhắc nên tắt.
- Mô hình AI dưới 1 MB không liệt kê: chỉ là tệp cấu hình mà mô hình khác có thể đang cần.
- Bản Portable khi mở sẽ xóa các bản cũ đã giải nén cạnh nó (`portable-*`, hoặc `<bản>` trong Program Files): chỉ hai tệp do nó ghi ra, bản đang mở thì để lại.
- Vùng cấm thêm: ổ ảo `.vhdx`/`.vhd` ở mọi nơi (WSL, Docker), tin nhắn của Zalo, Telegram, Viber, Signal, Skype, WhatsApp và thư Outlook (`CHAT_DATA`, chỉ thư mục đệm bên trong xóa được).
- Phân tích ổ đĩa khóa thư mục của phần mềm đang cài (`apps::installed_folders`: nơi cài và nơi có tệp gỡ, tệp gỡ phải còn): muốn bỏ thì gỡ ở trang Ứng dụng. `delete_paths` cũng từ chối, kể cả với thư mục còn sót.

---

## 12. **SysSweep v2.0**, phần 1 (26/12/2026): đủ chức năng như phần mềm cùng loại, đợt 1

Mọi chức năng đều **tự viết**: không chép mã, câu chữ hay bộ luật của phần mềm khác. Nguồn được dùng: tài liệu của Microsoft và của từng phần mềm, cộng việc xem thư mục thật. Giữ giấy phép MIT.

### 12.1 Cái gì phình ra (`disk/growth.rs`)
- Mỗi lần quét xong ở Phân tích ổ đĩa thì lưu một bản ghi vào `%LOCALAPPDATA%\SysSweep\snapshots`: thư mục từ 1 MB và tệp từ 50 MB, kèm giờ quét và có quyền Admin hay không. Chỉ lưu tên và dung lượng, không lưu nội dung. Tắt được, xóa được.
- Mỗi gốc quét giữ 12 bản: bản cũ nhất và 11 bản mới nhất.
- So hai bản: nêu trước "chỗ phình ra" là thư mục sâu nhất giải thích được phần tăng, rồi mới tới cây chi tiết. Hai bản khác quyền Admin thì nhắc vì số có thể lệch.

### 12.2 Thêm loại rác (`cleaner/rules.rs`)
- Bảng luật cho ứng dụng: nơi lưu bộ đệm, tiến trình phải đóng, ghi chú. Chỉ hiện ứng dụng có trên máy. Không mục nào được chọn sẵn.
- Ứng dụng đang chạy thì không dọn, báo tên để người dùng đóng.
- Không bao giờ dọn `Service Worker`, `IndexedDB`, `Local Storage`, cookie, tin nhắn, tệp chưa đồng bộ, kho Maven.

### 12.3 Cập nhật phần mềm (`apps/updates.rs`, thẻ trong trang Ứng dụng)
- `list_app_updates() -> AppUpdateReport { available: bool, updates: AppUpdate[] }`, `AppUpdate { id, name, installedVersion, availableVersion, workRelated, heldBack, iconSource }`; `update_app(id) -> string`.
- Dùng winget của Windows. Máy không có winget thì nói rõ, không báo lỗi. Công cụ lập trình và AI không được chọn sẵn, có lời nhắc.
- `heldBack`: gói winget chỉ cập nhật khi gọi đích danh (tự cập nhật, hoặc người dùng đã ghim). Đứng nhóm riêng, "Chọn tất cả" phần mềm thường không kéo theo.
- Bảng của winget được cắt theo vị trí cột của dòng tiêu đề, không theo tên cột. Mã gói bị cắt "…" thì bỏ hàng đó.
- `update_app` chỉ nhận mã vừa có trong danh sách, chạy từng phần mềm một. Đang có quyền Admin thì chỉ chạy `winget.exe` trong `Program Files\WindowsApps`.

### 12.4 Sửa lỗi thường gặp (`optimizer/repair.rs`, trang `repair`)
- `list_repairs() -> RepairItem[]`, `RepairItem { id, group, name, description, effect, requiresAdmin, needsRestart, slow }`; `run_repair(id) -> RepairResult { ok, message }`. Mã cố định, không nhận lệnh từ giao diện.
- Dịch vụ và Explorer luôn được bật lại khi một bước hỏng hay quá giờ. Mỗi lúc chỉ một việc.
- `ok: false` là chưa sửa được hoặc còn lỗi; câu trả lời theo đúng kết quả công cụ của Windows (SFC đọc thêm nhật ký CBS vì chữ in ra theo ngôn ngữ máy).
- Bản cập nhật tải dở được đổi tên thành `SoftwareDistribution\Download.syssweep`, lần sửa sau mới xóa. Kiểm tra ổ đĩa dùng `chkdsk /scan /forceofflinefix`: không sửa gì.
- Xóa tệp hình và lệnh in đi qua `util::safe_delete`; hai chỗ mở thêm trong `SYSTEM_CLEANABLE` là hàng đợi in và `Download.syssweep`.

### 12.5 Menu
- Thanh bên chia nhóm có tiêu đề: Dọn dẹp, Hệ thống, An toàn.

### 12.6 Chỉnh Windows (`optimizer/tweaks.rs`, trang `tweaks`)
- `list_tweaks() -> TweakItem[]`; `apply_tweaks([{ id, on }]) -> TweakItem[]`. Danh mục cố định, mỗi nút là vài giá trị registry; chỉ hiện nút hợp với Windows 10 hoặc 11 trên máy.
- Mỗi lần đổi ghi một bản hoàn tác loại `tweak` giữ giá trị cũ của từng ô (kể cả "trước đó không có").
- Không có nút nào đụng Defender, SmartScreen, tường lửa, UAC, cập nhật Windows. Bài kiểm chặn việc thêm vào.

### 12.7 Biểu đồ và lần mở gần nhất
- `get_disk_map`: 4 tầng, mỗi tầng 40 mục, phần còn lại gộp vào ô "phần khác". Vẽ ô vuông hoặc vòng tròn.
- `Win32App.lastUsed` đọc từ `UserAssist` của Windows. Không có ngày nghĩa là không rõ, không phải chưa từng dùng.

### 12.8 Dấu vết riêng tư (`security/privacy.rs`, trang `privacy`)
- `list_privacy_traces() -> PrivacyTrace[]`, `PrivacyTrace { id, group: "windows" | "browser", name, profile, note, loses, count, openApp, iconSource }`; `clear_privacy_traces(ids) -> TraceResult[]`, `TraceResult { name, error }`. Chỉ gửi số lượng lên giao diện, không gửi tên tệp hay địa chỉ trang.
- Không mục nào chọn sẵn. Hộp xác nhận nêu điều mất của từng mục và nói rõ không lấy lại được. Không có mục cookie, phiên đăng nhập, mật khẩu.
- Không bao giờ xóa `f01b4d95cf55d32a.automaticDestinations-ms`: mục ghim ở Truy cập nhanh nằm trong đó. Khóa registry chỉ xóa phần bên trong, giữ chính khóa.
- Trình duyệt phải đóng. Trình duyệt nhân Chromium: xóa đúng 6 tệp lịch sử trong hồ sơ qua `safe_delete::delete_browser_history`; các đường xóa khác vẫn không chạm được vào hồ sơ. Firefox để lịch sử chung tệp với dấu trang nên xóa từng hàng bằng `winsqlite3.dll` của Windows (`util/sqlite.rs`), giữ trang đã đánh dấu.
- Danh sách Windows + V xóa bằng `Clipboard.ClearHistory` của Windows, mục đã ghim còn nguyên.

### 12.9 Menu chuột phải (`optimizer/menus.rs`, thẻ trong trang `tweaks`)
- `list_menu_items() -> MenuItem[]`, `MenuItem { id, name, app, publisher, file, places, on, windows, shiftOnly, missingFile, takes, requiresAdmin }`; `set_menu_item(id, on)`. Đọc cả HKCU và HKLM; cùng một mục hiện ở nhiều chỗ thì chung một nút.
- Tắt không xóa khóa nào: lệnh tĩnh ghi giá trị `LegacyDisable`, thành phần DLL ghi mã vào `Shell Extensions\Blocked`. Ô nằm ở HKLM cần quyền Admin.
- Mục của Windows (lệnh chuẩn, khóa do TrustedInstaller giữ, tệp Microsoft trong thư mục Windows) chỉ để xem; phần Rust cũng từ chối tắt. Không rõ của ai mà do hệ thống tạo thì coi là của Windows.
- Mỗi lần đổi là một bản ghi hoàn tác loại `menu`. Lúc trả lại chỉ ghi vào đúng hai loại ô trên, vì tệp bản ghi người dùng thường sửa được.

### 12.10 Theo dõi máy (`optimizer/monitor.rs`, trang `monitor`)
- `read_monitor() -> MonitorReading`: CPU cả máy và từng nhân, RAM, tốc độ từng ổ và từng card mạng (byte mỗi giây), card đồ họa, nhiệt độ, 10 phần mềm đứng đầu theo CPU, RAM, đọc ghi. Mỗi lần gọi trả mức dùng từ lần trước; nghỉ quá 5 giây thì đo lại từ đầu.
- Giao diện hỏi mỗi giây một lần, chỉ khi trang đang mở và cửa sổ không ẩn. Biểu đồ 60 giây vẽ bằng SVG.
- Nhiệt độ chỉ lấy từ chỗ Windows cho đọc mà không cần driver riêng: card đồ họa, ổ đĩa, cảm biến bo mạch (chỉ khi số có đổi). Không có thì ghi "Không có trên máy này", không đoán.
- `free_memory() -> { freedGb, count }`: `EmptyWorkingSet` cho phần mềm thường của người dùng, chừa Windows, SysSweep, dự án, công cụ AI, Vùng bảo vệ và tiến trình không đọc được đường dẫn. Giao diện nói rõ hiệu quả ngắn.

### 12.11 Dòng lệnh (`cli.rs`)
- `--quet`/`--scan`: in JSON `{ scannedAt, totalBytes, totalFiles, categories: [{ id, name, sizeBytes, fileCount, items }] }`, chỉ đọc, không có đường dẫn. `--don-tam`/`--clean-temp`: chạy đúng kịch bản và số ngày của lịch dọn mỗi ngày. `--help`, `--version`.
- Không mở cửa sổ. Mã thoát: 0 xong, 1 lỗi, 2 lệnh lạ (in hướng dẫn, không làm gì). Lỗi viết ra stderr nên không lẫn vào JSON.
- Lệnh viết tiếng nào thì trả lời tiếng đó; hướng dẫn theo ngôn ngữ của Windows. Hai tham số riêng của ứng dụng (`--ai-hook`, `--nguoi-goi`) giữ nguyên.

### Giới hạn
- Không làm: nút tắt Defender, SmartScreen, cập nhật Windows, VBS hay UAC.

## 13. **SysSweep v2.0**, phần 2 (26/12/2026): các chức năng như phần mềm trả phí
Lệnh nào nhận mã mục (`id`) thì phần Rust tự tra lại trong danh sách của nó, không nhận đường dẫn hay lệnh từ giao diện.

### 13.1 Vì sao máy sập (`optimizer/crashes.rs`, thẻ trong trang Sửa lỗi)
- `read_crashes() -> { days, readable, findings, apps }`: đọc nhật ký hệ thống và nhật ký ứng dụng, chỉ đọc. Gom thành nguyên nhân (phần cứng, ổ đĩa, RAM, card đồ họa, driver, tắt bằng nút nguồn, mất điện…), mỗi nguyên nhân có số lần, bằng chứng và việc nên làm.
- `dwm.exe` sập được tính cho card đồ họa. `readable: false` là Windows không cho đọc hết.

### 13.2 Dung lượng trống theo ngày (`disk/space_log.rs`)
- `space_history()`: mỗi ngày một số đo cho mỗi ổ, giữ 400 ngày trong `space-history.json`. `fullInDays` chỉ có khi ổ đang đầy dần và đủ số đo.

### 13.3 Mục mới tự chạy (`optimizer/watch.rs`, trang Tổng quan)
- `autostart_changes()` so khởi động, dịch vụ, tác vụ hẹn giờ với `autostart-known.json`; lần đầu chỉ ghi mốc. `accept_autostart(items)` ghi nhận mục người dùng đã xem. Chỉ báo, không chặn. Không phải trình diệt virus.

### 13.4 Driver (`optimizer/drivers.rs`, thẻ trong trang Sửa lỗi)
- `list_driver_updates()`: thiết bị báo lỗi và driver mới trên Windows Update. Không dùng kho nào khác. Bản cũ hơn bản đang dùng thì không cho cài.
- `install_driver_update(id, withoutPoint)`: cần Admin, tạo điểm khôi phục trước. Không tạo được thì dừng, trả `needsPoint` để giao diện hỏi riêng.

### 13.5 Dọn phần mềm hỏng trình gỡ (`apps/force_remove.rs`)
- Chỉ hiện khi tệp gỡ đã mất (`Win32App.uninstallerMissing`) và không phải công cụ của dự án.
- `plan_force_remove(id)` trả thư mục, lối tắt sẽ xóa; `force_remove(id, confirmed)` lập lại kế hoạch, khác với bản đã xem thì không làm.
- Thứ tự: sao lưu mục registry ra `%LOCALAPPDATA%\SysSweep\da-go\*.reg`, cả thư mục vào Thùng rác, lối tắt, rồi mới bỏ mục registry.
- Giữ thư mục khi: tên không giống phần mềm, nhiều phần mềm dùng chung, có phần mềm khác bên trong, đang chạy, nằm trong Vùng bảo vệ hoặc dự án.

### 13.6 Theo dõi cài đặt (`apps/install_watch.rs`, thẻ trong trang Ứng dụng)
- `start_install_watch` ghi danh sách phần mềm, thư mục và mục tự chạy vào `install-watch.json`; `check_install_watch` so lại; `stop_install_watch` bỏ mốc. Không tự chạy bộ cài.

### 13.7 Cứu tệp đã xóa (`disk/recover.rs`, thẻ trong trang Sửa lỗi)
- Mở `winfr.exe` của Microsoft trong cửa sổ riêng (Windows hỏi quyền Admin). Bắt buộc lưu sang ổ khác. Ô nhập có ký tự phá dòng lệnh thì từ chối.

### 13.8 Việc nhỏ
- `run_repair("optimize_drives")`: `defrag /O` cho từng ổ gắn trong máy; SSD chỉ TRIM.
- `close_item_app(itemId)`: gửi lệnh đóng cửa sổ cho phần mềm đang giữ mục dọn, không ép dừng, không áp cho công cụ lập trình.
- Nút hỏi AI trong Phân tích ổ đĩa: chép sẵn câu hỏi vào bộ nhớ tạm, tên tài khoản Windows đổi thành `<user>`. SysSweep không gọi AI và không gửi gì ra ngoài.
- `set_tray(on)` (`tray.rs`, mặc định tắt): bật thì nút đóng chỉ ẩn cửa sổ; rê chuột vào biểu tượng thấy CPU và RAM, chỉ đo khi cửa sổ đang ẩn.

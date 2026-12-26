// Exact TypeScript types matching docs/SPEC.md (SysSweep v1.1)

export type PageId =
  | "dashboard"
  | "clean"
  | "disk"
  | "ai"
  | "optimize"
  | "apps"
  | "security"
  | "exclusions";

export type OptimizerTab = "boot" | "startup" | "tasks" | "services" | "power" | "processes";
export type CleanTab = "clean" | "history";
/** Thẻ con mở sẵn khi chuyển trang. */
export type PageTab = OptimizerTab | CleanTab;

// 2.1 System & Overview
export interface OverviewAlert {
  id: string;
  severity: "info" | "warn" | "danger";
  title: string;
  detail: string;
  targetPage: "clean" | "disk" | "optimize" | "apps" | "security";
  targetTab: OptimizerTab | null;
  points: number; // Số điểm bị trừ, 0 nếu chỉ nhắc
  canIgnore: boolean;
}

/** "unknown": Windows không trả lời, không được hiểu là đang tắt. */
export type CheckState = "on" | "off" | "unknown";

export interface LiveLoad {
  cpuPercent: number;
  ramTotalGb: number;
  ramUsedGb: number;
}

/** Ổ hệ thống chia theo nhóm; năm nhóm cộng lại đúng bằng phần đã dùng. */
export interface DriveBreakdown {
  letter: string;
  totalBytes: number;
  freeBytes: number;
  windowsBytes: number;
  appsBytes: number;
  mediaBytes: number;
  tempBytes: number;
  otherBytes: number;
  measuredAt: string;
}

export interface SystemOverview {
  isAdmin: boolean;
  osName: string;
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
  lastWelcomeSeconds: number | null;
  tempFileCount: number;
  tempSizeBytes: number;
  tempOrphanedSids: number;
  bootErrorCount: number; // Lỗi trong 10 phút đầu sau khi bật máy
  runtimeErrorCount: number; // Ứng dụng sập, dịch vụ lỗi về sau
  bootEventsReadable: boolean;
  antivirusState: CheckState;
  otherAntivirus: string[];
  firewallState: CheckState;
  healthScore: number; // 100 trừ tổng điểm của alerts; ignoredAlerts không trừ
  alerts: OverviewAlert[];
  ignoredAlerts: OverviewAlert[];
}

export interface RollbackEntry {
  id: string;
  timestamp: string;
  category: "startup" | "service" | "power" | "task";
  target: string;
  description: string;
  previousValue: string;
  newValue: string;
  canRevert: boolean;
  pending?: boolean; // Chưa rõ thay đổi đã xong hay chưa
}

// 2.2 Quick Clean
export interface AutoTempSchedule {
  enabled: boolean;
  taskName: string;
  olderThanDays: number;
  lastRunTime: string | null;
}

export interface CleanItem {
  id: string;
  categoryId: string;
  name: string;
  description: string;
  paths: string[];
  sizeBytes: number;
  fileCount: number;
  dirCount: number;
  recommended: boolean;
  requiresAdmin: boolean;
  warningNote: string | null;
}

export interface CleanCategory {
  id: string;
  name: string;
  items: CleanItem[];
}

export interface QuickCleanReport {
  scannedAt: string;
  totalBytes: number;
  totalFiles: number;
  categories: CleanCategory[];
  autoTempTask: AutoTempSchedule;
}

export interface CleanItemResult {
  id: string;
  name: string;
  freedBytes: number;
  trashedBytes: number;
  deletedFiles: number;
  skipped: number;
  error: string | null;
}

export interface CleanResult {
  freedBytes: number;
  trashedBytes: number;
  deletedFiles: number;
  deletedDirs: number;
  skippedCount: number;
  durationMs: number;
  details: CleanItemResult[];
}

// 2.3 Disk Analyzer
export interface DriveInfo {
  letter: string;
  label: string;
  totalBytes: number;
  freeBytes: number;
  usedBytes: number;
}

export interface DiskNode {
  name: string;
  path: string;
  isDir: boolean;
  sizeBytes: number;
  fileCount: number;
  percentOfParent: number;
  lastModified: string;
  isProtected: boolean;
}

export interface LargeFileEntry {
  name: string;
  path: string;
  sizeBytes: number;
  lastModified: string;
  isProtected?: boolean;
}

export interface DevJunkEntry {
  kind: string;
  path: string;
  sizeBytes: number;
  fileCount: number;
  daysSinceModified: number;
  isProtected: boolean; // Nằm trong dự án: chỉ xem
}

export type ScanKind = "disk" | "duplicates" | "aiTemp" | "aiStore" | "aiCompress" | "blackBox";

export interface AiConversationGroup {
  id: string;
  tool: string;
  path: string;
  totalBytes: number;
  diskBytes: number; // Chỗ thật chiếm trên ổ sau khi nén
  fileCount: number;
  compressibleFiles: number;
  compressibleBytes: number;
  compressedFiles: number;
}

export interface AiStoreItem {
  path: string;
  name: string;
  tool: string;
  kind: "cache" | "oldVersion" | "browser";
  sizeBytes: number;
  fileCount: number;
  lastUsed: string;
  lockedReason: string | null;
}

export interface AiStoreReport {
  conversations: AiConversationGroup[];
  items: AiStoreItem[];
  minIdleDays: number;
  durationMs: number;
}

export interface CompressResult {
  files: number;
  skipped: number;
  beforeBytes: number;
  afterBytes: number;
  cancelled: boolean;
}

export interface AiOrphan {
  pid: number;
  identity: { path: string; startedAt: string };
  started: string;
  label: string;
  tool: string | null;
  folder: string | null;
  ports: number[];
  ramBytes: number;
  children: string[];
  lockedReason: string | null;
}

export interface AiOrphanReport {
  items: AiOrphan[];
  liveSessions: number;
}

export interface DockerUsage {
  kind: string;
  count: string;
  size: string;
  reclaimable: string;
}

export type DockerPruneKind = "buildCache" | "danglingImages";

export interface WslDisk {
  name: string;
  path: string;
  sizeBytes: number;
  lastUsed: string;
  lockedReason: string | null;
}

export interface AiModel {
  name: string;
  source: string;
  path: string;
  sizeBytes: number;
  lastUsed: string;
  lockedReason: string | null;
  note: string | null;
}

export interface AiModelsReport {
  docker: { installed: boolean; error: string | null; usage: DockerUsage[] };
  wsl: WslDisk[];
  models: AiModel[];
  projectsChecked: number;
  durationMs: number;
}

export interface BlackBoxEntry {
  id: string;
  tool: string;
  time: string;
  project: string;
  path: string;
  action: "created" | "edited" | "deleted";
  changes: number;
  exists: boolean;
  inRepo: boolean;
  restorable: boolean;
  note: string | null;
}

export interface BlackBoxReport {
  entries: BlackBoxEntry[];
  days: number;
  sessions: number;
  recording: boolean;
  durationMs: number;
}

export interface AiTempItem {
  path: string;
  name: string;
  project: string | null;
  sizeBytes: number;
  fileCount: number;
  lastUsed: string;
  lockedReason: string | null; // null là xóa được
  note: string | null;
}

export interface AiTempReport {
  rootPaths: string[];
  totalBytes: number;
  deletableBytes: number;
  items: AiTempItem[];
  otherBytes: number; // Các mục quá nhỏ, không liệt kê
  minIdleHours: number;
  durationMs: number;
}

export interface DiskScanResult {
  rootPath: string;
  totalBytes: number;
  totalFiles: number;
  totalDirs: number;
  unreadableDirs: number;
  durationMs: number;
  children: DiskNode[];
  largeFiles: LargeFileEntry[];
  devJunkFolders: DevJunkEntry[];
}

// 2.4 Windows Optimizer
export interface WelcomeLogonEntry {
  timestamp: string;
  durationSeconds: number;
  status: "fast" | "warn" | "slow";
}

export interface BootErrorEntry {
  timestamp: string;
  logName: string;
  eventId: number;
  provider: string;
  message: string;
  relatedService: string | null;
}

export interface BootDiagnostics {
  lastBootTime: string;
  latestWelcomeSeconds: number | null;
  welcomeHistory: WelcomeLogonEntry[];
  bootErrors: BootErrorEntry[];
  runtimeErrors: BootErrorEntry[];
  eventsReadable: boolean;
  tempPath: string;
  tempAclCount: number;
  tempOrphanedSids: string[];
}

export interface AclCleanResult {
  removedCount: number;
  remainingAceCount: number;
  message: string;
}

export interface StartupItem {
  id: string;
  name: string;
  command: string;
  scope:
    | "HKCU"
    | "HKLM"
    | "HKLM32"
    | "StartupFolder"
    | "CommonStartup"
    | "RunOnce"
    | "StoreApp";
  enabled: boolean;
  requiresAdmin: boolean;
  category: "system" | "hardware" | "app";
  canToggle: boolean;
  workRelated: boolean; // Đang phục vụ dự án hoặc công cụ AI
  missing: boolean; // Tệp chạy không còn trên máy
}

export interface ScheduledTaskItem {
  taskPath: string;
  taskName: string;
  state: string;
  enabled: boolean;
  action: string;
  author: string;
  needsPassword: boolean;
  workRelated: boolean; // Đang phục vụ dự án hoặc công cụ AI
  missing: boolean; // Tệp chạy không còn trên máy
}

export interface ServiceItem {
  name: string;
  displayName: string;
  state: string;
  startMode: string;
  pathName: string;
  isErrorProne: boolean;
  note: string | null;
  runningDependents: string[];
  stopError: string | null; // Đổi chế độ được nhưng không dừng được
  workRelated: boolean; // Đang phục vụ dự án hoặc công cụ AI
}

export interface PowerPlanItem {
  guid: string;
  name: string;
  active: boolean;
}

export interface PowerPlanReport {
  plans: PowerPlanItem[];
  activeGuid: string;
  minProcessorStateAc: number;
  maxProcessorStateAc: number;
  highIdleHeatWarning: boolean;
}

// 2.5 Apps & Bloatware
export interface Win32App {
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
  workRelated: boolean; // Công cụ AI, lập trình hoặc phần mềm của dự án
  iconSource: string;
}

export interface UwpApp {
  name: string;
  packageFullName: string;
  publisher: string;
  version: string;
  friendlyLabel: string;
  isRecommendedBloat: boolean;
  bloatReason: string | null;
  iconSource: string;
  iconColor: string; // Màu nền ứng dụng tự chọn cho logo, rỗng khi để Windows chọn
}

export interface UwpRemoveFailure {
  name: string;
  error: string;
}

export interface UwpRemoveResult {
  removed: string[];
  failed: UwpRemoveFailure[];
}

// 2.6 Security & Drive Health
export interface DefenderStatus {
  readable: boolean;
  antivirusEnabled: boolean;
  realTimeProtection: boolean;
  behaviorMonitor: boolean;
  ioavProtection: boolean;
  nisEnabled: boolean;
  signatureVersion: string;
  signatureUpdated: string;
  lastQuickScan: string | null;
}

export interface FirewallStatus {
  name: string;
  enabled: boolean;
}

export interface ProcessSecurityEntry {
  pid: number;
  name: string;
  path: string;
  status: string;
  isTrusted: boolean;
  isImpostor: boolean; // Tên tiến trình Windows nhưng tệp nằm sai chỗ
  appName: string; // Phần mềm đã cài mà tệp thuộc về; rỗng khi không rõ
  origin: "installed" | "loose" | "unknown";
  needsReview: boolean;
}

export interface OutboundGroup {
  processName: string;
  path: string; // Rỗng khi Windows không cho biết
  connectionCount: number;
  sampleRemotes: string[];
}

export interface HostsEntry {
  ip: string;
  host: string;
  comment: string;
  isLocalSafe: boolean;
}

export interface ThreatEntry {
  name: string;
  isActive: boolean;
  didExecute: boolean;
  severity: number;
  lastSeen: string | null;
  isOld: boolean;
}

export type SecurityPart =
  | "antivirus"
  | "firewall"
  | "processes"
  | "connections"
  | "hosts"
  | "threats";

export interface SecurityReport {
  auditedAt: string;
  defender: DefenderStatus;
  antivirusState: CheckState;
  otherAntivirus: string[];
  firewallState: CheckState;
  firewall: FirewallStatus[];
  processesChecked: number;
  processesSkipped: number;
  unsignedProcesses: ProcessSecurityEntry[];
  unusualPathProcesses: ProcessSecurityEntry[];
  outboundConnections: OutboundGroup[];
  proxyEnabled: boolean;
  proxyServer: string;
  hostsCustomEntries: HostsEntry[];
  recentThreats: ThreatEntry[];
  unchecked: SecurityPart[];
  verdict: "clean" | "attention" | "risk" | "unknown";
}

export interface PhysicalDiskInfo {
  friendlyName: string;
  mediaType: string;
  healthStatus: string;
  operationalStatus: string;
  sizeBytes: number;
  busType: string;
  temperatureC: number | null;
}

export interface DriveHealthReport {
  physicalDisks: PhysicalDiskInfo[];
  physicalDisksError: string | null;
  volumes: DriveInfo[];
}

// 3.1 Exclusions, Clean History & Export Report (v1.1)
export type ExclusionKind = "user" | "system" | "project" | "ai";

export interface ExclusionRule {
  id: string;
  path: string;
  reason: string;
  builtin: boolean;
  addedAt: string;
  kind: ExclusionKind;
}

export interface ExclusionsReport {
  builtinRules: ExclusionRule[];
  userRules: ExclusionRule[];
}

export type CleanHistorySource =
  | "quick_clean"
  | "disk_delete"
  | "ai_temp"
  | "ai_store"
  | "ai_compress"
  | "ai_models"
  | "wsl_compact"
  | "duplicates"
  | "leftovers"
  | "dism";

export interface CleanHistoryEntry {
  id: string;
  timestamp: string;
  source: string; // Thường là CleanHistorySource
  summary: string;
  freedBytes: number;
  trashedBytes: number;
  deletedFiles: number;
  permanent: boolean;
}

export interface CleanHistoryReport {
  totalFreedBytesAllTime: number;
  totalFilesDeletedAllTime: number;
  entries: CleanHistoryEntry[];
}

export interface ExportReportResult {
  filePath: string;
  format: string;
  sizeBytes: number;
}

// 3.2 Dry-Run Preview & DISM Cleanup (v1.1)
export interface PreviewFileEntry {
  name: string;
  path: string;
  isDir: boolean;
  sizeBytes: number;
  lastModified: string;
  ageHours: number;
}

export interface CleanPreviewResult {
  itemId: string;
  itemName: string;
  totalMatchedFiles: number;
  totalMatchedBytes: number;
  entries: PreviewFileEntry[];
}

export interface DismCleanupResult {
  success: boolean;
  freedBytesEstimate: number;
  durationMs: number;
  outputSummary: string;
}

// 3.3 Duplicate File Finder SHA-256 (v1.1)
export interface DuplicateFileItem {
  name: string;
  path: string;
  lastModified: string;
  keepRecommended: boolean;
  autoSelect: boolean;
}

export interface DuplicateGroup {
  sha256: string;
  sizeBytes: number;
  wastedBytes: number;
  files: DuplicateFileItem[];
}

export interface DuplicateDeleteRequest {
  sha256: string;
  paths: string[];
  deletePaths: string[];
}

export interface DuplicateScanResult {
  rootPath: string;
  scannedFiles: number;
  duplicateGroupCount: number;
  wastedBytes: number;
  durationMs: number;
  groups: DuplicateGroup[];
}

// 3.4 Live Process Monitor (v1.1)
export interface LiveProcessItem {
  pid: number;
  name: string;
  cpuPercent: number;
  ramMb: number;
  path: string;
  startedAt: string; // Rỗng: Windows không cho đọc nên không dừng được từ đây
  isProtectedSystem: boolean;
  isImpostor: boolean;
  workRelated: boolean; // Đang phục vụ dự án hoặc công cụ AI
}

export interface ProcessMonitorReport {
  sampledAt: string;
  totalCpuPercent: number;
  ramUsedGb: number;
  ramTotalGb: number;
  highCpuAlert: string | null;
  processes: LiveProcessItem[];
}

// 3.5 App Leftover Scanner (v1.1)
export interface LeftoverItem {
  id: string;
  folderName: string;
  path: string;
  location: "AppData\\Local" | "AppData\\Roaming" | "ProgramData";
  sizeBytes: number;
  fileCount: number;
  lastModified: string;
  reason: string;
  recentlyUsed: boolean;
}

export interface LeftoverScanResult {
  scannedAt: string;
  totalBytes: number;
  items: LeftoverItem[];
}

// Shared UI Types
export type ToastKind = "success" | "error" | "warning" | "info";

export interface ToastAction {
  label: string;
  onClick: () => void;
}

export interface ToastMessage {
  id: string;
  kind: ToastKind;
  title: string;
  detail?: string;
  action?: ToastAction;
}

/** Bản quyền quản trị đang chạy bằng tài khoản khác người bấm nâng quyền. */
export interface AccountMismatch {
  runningAs: string;
  calledBy: string;
}

export interface ConfirmOptions {
  title: string;
  description: string;
  items?: string[];
  warningNote?: string;
  workRelated?: boolean; // Thêm câu cảnh báo việc của dự án hoặc AI có thể bị ngắt
  workNote?: string; // Thay câu cảnh báo đó
  confirmLabel?: string;
  cancelLabel?: string;
  tone?: "danger" | "warning" | "primary";
  onConfirm: () => Promise<void> | void;
}

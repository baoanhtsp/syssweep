const GUID = /[_\s-]*\{[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}\}$/i;
const SID = /[_\s-]*S-1-5-21(?:-\d+){3,}$/i;
const HASH = /_[0-9a-f]{24,}$/i;
const SHORTCUT = /\.(?:lnk|url)$/i;

/**
 * Tên mục khởi động, tác vụ: bỏ đuôi mã máy dài mà người dùng không đọc.
 * Cả tên chỉ là mã thì lấy tên tệp chương trình, không có nữa mới giữ tên gốc.
 */
export function plainName(name: string, command = ""): string {
  const short = [GUID, SID, HASH, SHORTCUT].reduce((s, tail) => s.replace(tail, ""), name).trim();
  return short || (/([^\\/]+)\.exe$/i.exec(programPath(command))?.[1] ?? name);
}

/** Chương trình chạy hộ tệp khác: phải thấy cả dòng lệnh mới biết nó mở gì. */
const RUNNERS = /(?:^|\\)(?:cmd|conhost|cscript|java|javaw|mshta|node|powershell|pwsh|python|pythonw|regsvr32|rundll32|svchost|wscript)(?:\.exe)?$/i;

/** Đường dẫn chương trình trong một dòng lệnh, bỏ dấu nháy và tham số. */
export function programPath(command: string): string {
  const text = command.trim();
  const path =
    /^"([^"]+)"/.exec(text)?.[1] ?? /^(.+?\.(?:exe|cmd|bat|com|lnk))(?=\s|$)/i.exec(text)?.[1] ?? text;
  return RUNNERS.test(path) ? text : path;
}

/** Phiên bản đã nằm sẵn trong tên ("Zalo 26.11.20") thì không nhắc lại. */
export function versionBeside(name: string, version: string): string {
  if (!version || name.includes(version)) return "";
  const inName = name.match(/\d+(?:\.\d+)+/g) ?? [];
  return inName.some((v) => version.startsWith(v)) ? "" : version;
}

interface NamedService {
  name: string;
  displayName: string;
}

const shortTitle = ({ name, displayName }: NamedService): string =>
  displayName.endsWith(` (${name})`) ? displayName.slice(0, -name.length - 3) : displayName;

/**
 * Tên dịch vụ không lặp mã trong ngoặc, theo mã dịch vụ. Hai dịch vụ thành trùng tên
 * (Edge Update có hai bản) thì giữ nguyên tên để còn phân biệt.
 */
export function serviceTitles(services: NamedService[]): Map<string, string> {
  const times = new Map<string, number>();
  for (const s of services) times.set(shortTitle(s), (times.get(shortTitle(s)) ?? 0) + 1);
  return new Map(services.map((s) => [s.name, times.get(shortTitle(s)) === 1 ? shortTitle(s) : s.displayName]));
}

/** Tên trong menu Start của những gói có tên mã khác hẳn. */
const STORE_NAMES: Record<string, string> = {
  "microsoft.desktopappinstaller": "App Installer",
  "microsoft.microsoftedge.stable": "Microsoft Edge",
  "microsoft.microsoftstickynotes": "Sticky Notes",
  "microsoft.screensketch": "Snipping Tool",
  "microsoft.windows.photos": "Microsoft Photos",
  "microsoft.windowsalarms": "Alarms & Clock",
  "microsoft.windowscalculator": "Calculator",
  "microsoft.windowscamera": "Camera",
  "microsoft.windowscommunicationsapps": "Mail and Calendar",
  "microsoft.windowsnotepad": "Notepad",
  "microsoft.windowssoundrecorder": "Sound Recorder",
  "microsoft.windowsstore": "Microsoft Store",
  "microsoft.zunemusic": "Windows Media Player",
  "microsoft.zunevideo": "Movies & TV",
  "microsoftcorporationii.windowssubsystemforlinux": "Windows Subsystem for Linux",
};

const splitWords = (text: string): string =>
  text.includes(" ")
    ? text
    : text.replace(/(?<=[a-z]{2})(?=[A-Z])/g, " ").replace(/(?<=[A-Z0-9])(?=[A-Z][a-z]{2})/g, " ");

/** Tên ứng dụng Store viết liền ("ArmouryCrate") thành tên đọc được. */
export const storeAppName = (packageName: string, label: string): string =>
  STORE_NAMES[packageName.toLowerCase()] ?? splitWords(label);

/** Nhà phát hành từ chứng thư ("CN=…, O=Microsoft Corporation, …"); chỉ có mã thì lấy phần đầu tên gói. */
export function storePublisher(publisher: string, packageName: string): string {
  for (const field of ["O", "CN"]) {
    const found = new RegExp(`(?:^|,\\s*)${field}=(?:"([^"]+)"|([^,]+))`).exec(publisher);
    const value = (found?.[1] ?? found?.[2] ?? "").trim();
    if (value && !/^[0-9A-F-]{36}$/i.test(value)) return value;
  }
  const prefix = packageName.split(".")[0];
  return /^[0-9A-F]+$/i.test(prefix) || prefix === packageName ? "" : splitWords(prefix);
}

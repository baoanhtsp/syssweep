/** Gom các hình được hỏi cùng lúc thành từng đợt, mỗi nguồn chỉ hỏi phần lõi một lần. */
export class IconStore {
  /** null: đã hỏi nhưng phần mềm không có hình. */
  private icons = new Map<string, string | null>();
  private waiting = new Set<string>();
  private listeners = new Set<() => void>();
  private scheduled = false;
  private fetch: (sources: string[]) => Promise<Record<string, string>>;
  private batch: number;

  constructor(fetch: (sources: string[]) => Promise<Record<string, string>>, batch = 60) {
    this.fetch = fetch;
    this.batch = batch;
  }

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  get(source: string): string | null | undefined {
    return this.icons.get(source);
  }

  request(source: string): void {
    if (!source || this.icons.has(source) || this.waiting.has(source)) return;
    this.waiting.add(source);
    if (this.scheduled) return;
    this.scheduled = true;
    setTimeout(() => void this.flush(), 20);
  }

  private async flush(): Promise<void> {
    while (this.waiting.size > 0) {
      const sources = [...this.waiting].slice(0, this.batch);
      const found = await this.fetch(sources).catch((): Record<string, string> => ({}));
      for (const source of sources) {
        this.waiting.delete(source);
        this.icons.set(source, found[source] ?? null);
      }
      for (const listener of [...this.listeners]) listener();
    }
    this.scheduled = false;
  }
}

/** Màu của ô chữ cái, cố định theo tên để lần sau mở vẫn là màu đó. */
export function tileIndex(name: string, count: number): number {
  let hash = 7;
  for (const ch of name.toLowerCase()) hash = (hash * 31 + ch.codePointAt(0)!) >>> 0;
  return hash % count;
}

export const firstLetter = (name: string): string =>
  (name.match(/[\p{L}\p{N}]/u)?.[0] ?? "?").toUpperCase();

/** Mục dọn rác thuộc phần mềm nào, để hiện đúng hình phần mềm đó. */
const CLEAN_ITEM_APP: Record<string, string | undefined> = {
  chrome_cache: "app:chrome.exe",
  edge_cache: "app:msedge.exe",
  coccoc_cache: "app:browser.exe",
  brave_cache: "app:brave.exe",
  firefox_cache: "app:firefox.exe",
  vscode_cache: "app:code.exe",
  zalo_cache: "%LOCALAPPDATA%\\Programs\\Zalo\\Zalo.exe",
  telegram_cache: "%APPDATA%\\Telegram Desktop\\Telegram.exe",
  discord_cache: "%LOCALAPPDATA%\\Discord\\app.ico",
  slack_cache: "%LOCALAPPDATA%\\slack\\app.ico",
  teams_cache: "app:ms-teams.exe",
  signal_cache: "%LOCALAPPDATA%\\Programs\\signal-desktop\\Signal.exe",
  whatsapp_cache: "app:whatsapp.exe",
  zoom_logs: "%APPDATA%\\Zoom\\bin\\Zoom.exe",
  notion_cache: "%LOCALAPPDATA%\\Programs\\Notion\\Notion.exe",
  postman_cache: "%LOCALAPPDATA%\\Postman\\app.ico",
  spotify_cache: "%APPDATA%\\Spotify\\Spotify.exe",
  obs_cache: "%ProgramFiles%\\obs-studio\\bin\\64bit\\obs64.exe",
  vlc_cache: "%ProgramFiles%\\VideoLAN\\VLC\\vlc.exe",
  steam_cache: "app:steam.exe",
  epic_cache: "app:epicgameslauncher.exe",
  battlenet_cache: "app:battle.net.exe",
  ea_cache: "app:eadesktop.exe",
  opera_cache: "%LOCALAPPDATA%\\Programs\\Opera\\opera.exe",
  vivaldi_cache: "%LOCALAPPDATA%\\Vivaldi\\Application\\vivaldi.exe",
};

export const cleanItemIcon = (id: string): string =>
  Object.hasOwn(CLEAN_ITEM_APP, id) ? CLEAN_ITEM_APP[id]! : "";

/** Chỗ cài mặc định của từng công cụ AI; chưa cài thì hiện ô chữ cái. */
const AI_TOOL_APP: Record<string, string> = {
  Claude: "%LOCALAPPDATA%\\AnthropicClaude\\claude.exe",
  "Antigravity IDE": "%LOCALAPPDATA%\\Programs\\Antigravity IDE\\Antigravity IDE.exe",
  Antigravity: "%LOCALAPPDATA%\\Programs\\antigravity\\Antigravity.exe",
  Gemini: "%LOCALAPPDATA%\\Programs\\antigravity\\Antigravity.exe",
  Ollama: "%LOCALAPPDATA%\\Programs\\Ollama\\ollama app.exe",
  "LM Studio": "%LOCALAPPDATA%\\Programs\\LM Studio\\LM Studio.exe",
  Docker: "%ProgramFiles%\\Docker\\Docker\\Docker Desktop.exe",
  WSL: "%SystemRoot%\\System32\\wsl.exe",
};

/** `tool` có thể kèm phần sau, ví dụ "Antigravity · nhật ký làm việc"; khóa dài đứng trước khóa ngắn. */
export const aiToolIcon = (tool: string): string =>
  Object.entries(AI_TOOL_APP).find(([name]) => tool === name || tool.startsWith(`${name} `))?.[1] ?? "";

import type {
  AiModelsReport,
  AiStoreReport,
  AiTempReport,
  LeftoverScanResult,
  QuickCleanReport,
} from "../types/api";
import { defaultSelection } from "./cleanSelection.ts";

export interface ReclaimInput {
  clean: QuickCleanReport | null;
  aiStore: AiStoreReport | null;
  aiTemp: AiTempReport | null;
  aiModels: AiModelsReport | null;
  leftovers: LeftoverScanResult | null;
}

export type ReclaimPart = "clean" | "aiCache" | "aiTemp" | "compress" | "leftovers" | "models";

export interface Reclaim {
  /** null: phần đó chưa có số. */
  bytes: Record<ReclaimPart, number | null>;
  /** Chỉ cộng rác thường và bộ nhớ đệm AI; phần nén và phần cần người xem không nằm trong số này. */
  safeBytes: number;
}

const sum = (list: { sizeBytes: number }[]) => list.reduce((total, i) => total + i.sizeBytes, 0);
const unlocked = <T extends { lockedReason: string | null }>(list: T[]) => list.filter((i) => !i.lockedReason);

/** Gộp kết quả các lượt quét thành con số cho trang Tổng quan. */
export function reclaim(r: ReclaimInput): Reclaim {
  const picked = r.clean && defaultSelection(r.clean);
  const bytes: Reclaim["bytes"] = {
    clean: r.clean && sum(r.clean.categories.flatMap((c) => c.items).filter((i) => picked!.has(i.id))),
    aiCache: r.aiStore && sum(unlocked(r.aiStore.items)),
    aiTemp: r.aiTemp && r.aiTemp.deletableBytes,
    compress: r.aiStore && r.aiStore.conversations.reduce((total, g) => total + g.compressibleBytes, 0),
    leftovers: r.leftovers && r.leftovers.totalBytes,
    models: r.aiModels && sum(unlocked(r.aiModels.models)),
  };
  return { bytes, safeBytes: (bytes.clean ?? 0) + (bytes.aiCache ?? 0) };
}

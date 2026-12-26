import type {
  AclCleanResult,
  CleanItem,
  CleanResult,
  OverviewAlert,
  QuickCleanReport,
  StartupItem,
} from "../types/api";
import { defaultSelection } from "./cleanSelection.ts";
import { quickFixOf } from "./quickFix.ts";

/** Tệp tạm mới hơn mốc này có thể đang được dùng nên không đụng tới. */
export const CARE_MIN_AGE_HOURS = 24;

export interface CareInput {
  clean: QuickCleanReport | null;
  alerts: OverviewAlert[];
  startup: StartupItem[] | null;
  isAdmin: boolean;
}

export interface CarePlan {
  clean: CleanItem[];
  /** Thư mục tạm còn quyền của tài khoản đã xóa. */
  sids: boolean;
  /** Việc làm máy chậm nhưng phải mở trang mới xử lý được. */
  slow: OverviewAlert[];
  security: OverviewAlert[];
  /** Chỉ phần mềm thường, bật tắt được ngay; không gồm Windows, trình điều khiển, đồ nghề của dự án. */
  startup: StartupItem[];
}

export function carePlan({ clean, alerts, startup, isAdmin }: CareInput): CarePlan {
  const recommended = clean ? defaultSelection(clean) : new Set<string>();
  const manual = alerts.filter((a) => !quickFixOf(a.id));
  return {
    clean: (clean?.categories ?? [])
      .flatMap((c) => c.items)
      .filter((i) => recommended.has(i.id) && (isAdmin || !i.requiresAdmin)),
    sids: alerts.some((a) => quickFixOf(a.id) === "sids"),
    slow: manual.filter((a) => a.targetPage !== "security"),
    security: manual.filter((a) => a.targetPage === "security"),
    startup: (startup ?? []).filter(
      (s) => s.enabled && s.canToggle && s.category === "app" && !s.workRelated && (isAdmin || !s.requiresAdmin)
    ),
  };
}

export interface CareChoice {
  cleanIds: string[];
  sids: boolean;
  startup: StartupItem[];
}

export const careSteps = (choice: CareChoice): number =>
  (choice.cleanIds.length > 0 ? 1 : 0) + (choice.sids ? 1 : 0) + choice.startup.length;

export interface CareActions {
  clean: (ids: string[], permanent: boolean, minAgeHours: number) => Promise<CleanResult>;
  sids: () => Promise<AclCleanResult>;
  startup: (id: string, enabled: boolean) => Promise<StartupItem>;
}

export type CareOutcome =
  | { step: "clean"; result: CleanResult }
  | { step: "sids"; message: string }
  | { step: "startup"; name: string }
  | { step: "clean" | "sids" | "startup"; name?: string; error: unknown };

/** Làm lần lượt; một việc lỗi thì ghi lại rồi làm tiếp việc sau. */
export async function runCare(
  choice: CareChoice,
  actions: CareActions,
  onStep: (done: number) => void = () => undefined
): Promise<CareOutcome[]> {
  const outcomes: CareOutcome[] = [];
  const attempt = async (
    step: CareOutcome["step"],
    name: string | undefined,
    work: () => Promise<CareOutcome>
  ) => {
    try {
      outcomes.push(await work());
    } catch (error) {
      outcomes.push({ step, name, error });
    }
    onStep(outcomes.length);
  };

  // Dọn tệp trước: ít tệp hơn thì Windows gỡ quyền nhanh hơn
  if (choice.cleanIds.length > 0) {
    await attempt("clean", undefined, async () => ({
      step: "clean",
      result: await actions.clean(choice.cleanIds, true, CARE_MIN_AGE_HOURS),
    }));
  }
  if (choice.sids) {
    await attempt("sids", undefined, async () => ({ step: "sids", message: (await actions.sids()).message }));
  }
  for (const item of choice.startup) {
    await attempt("startup", item.name, async () => {
      await actions.startup(item.id, false);
      return { step: "startup", name: item.name };
    });
  }
  return outcomes;
}

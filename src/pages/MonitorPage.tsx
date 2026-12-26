import React, { useEffect, useState } from "react";
import { Loader2 } from "lucide-react";
import { ErrorBanner } from "../components/ErrorBanner";
import { MonitorChart } from "../components/MonitorChart";
import { PageHeader } from "../components/PageHeader";
import { Busy, MUTED, Row, SECONDARY, Section, STRONG, Tabs } from "../components/ui";
import { useI18n } from "../i18n";
import { extractErrorMessage, fmtBytes, fmtDecimal, freeMemory, readMonitor } from "../lib/api";
import { keepRecent, MONITOR_STEP_MS, rateTop, topApps, type AppSort, type MonitorSample } from "../lib/monitor";
import { useRemembered } from "../lib/usePageData";
import type { MonitorFlow, ToastKind } from "../types/api";

interface MonitorPageProps {
  onToast: (kind: ToastKind, title: string, detail?: string) => void;
}

/** Giữ khi đổi trang để quay lại vẫn thấy đoạn vừa đo. */
let kept: MonitorSample[] = [];

/** Chỉ hỏi khi trang đang ở trước mắt, và chỉ hỏi tiếp khi lần trước đã xong. */
function useMonitor() {
  const [samples, setSamples] = useState(kept);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let timer = 0;
    let gone = false;
    const tick = async () => {
      if (!document.hidden) {
        try {
          const reading = await readMonitor();
          if (gone) return;
          setSamples((kept = keepRecent(kept, { ...reading, at: Date.now() })));
          setError(null);
        } catch (err) {
          if (gone) return;
          setError(extractErrorMessage(err));
        }
      }
      timer = window.setTimeout(tick, MONITOR_STEP_MS);
    };
    void tick();
    return () => {
      gone = true;
      window.clearTimeout(timer);
    };
  }, []);
  return { samples, error };
}

const SORTS: AppSort[] = ["cpu", "ram", "io"];

export const MonitorPage: React.FC<MonitorPageProps> = ({ onToast }) => {
  const { t } = useI18n();
  const { samples, error } = useMonitor();
  const [sort, setSort] = useRemembered<AppSort>("monitor.sort", "cpu");
  const [busy, setBusy] = useState(false);
  const last = samples.at(-1);

  const perSecond = (bytes: number) => t("mon.perSecond").replace("{v}", fmtBytes(bytes));
  const line = (pick: (s: MonitorSample) => number | undefined) =>
    samples.flatMap((s) => {
      const value = pick(s);
      return value === undefined ? [] : [{ at: s.at, value }];
    });

  const free = async () => {
    setBusy(true);
    try {
      const { freedGb } = await freeMemory();
      const some = freedGb >= 0.05;
      onToast(
        some ? "success" : "info",
        some ? t("mon.freed").replace("{n}", fmtDecimal(freedGb, 1)) : t("mon.freedNone"),
        some ? t("mon.freedNote") : undefined
      );
    } catch (err) {
      onToast("error", t("mon.freeFailed"), extractErrorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  const flowChart = (flow: MonitorFlow, list: (s: MonitorSample) => MonitorFlow[] | null, incoming: string, outgoing: string) => {
    const same = (s: MonitorSample) => list(s)?.find((f) => f.name === flow.name);
    const first = line((s) => same(s)?.incoming);
    const second = line((s) => same(s)?.outgoing);
    const top = rateTop([...first, ...second].map((p) => p.value));
    return (
      <MonitorChart
        key={flow.name}
        title={flow.name}
        top={top}
        topLabel={perSecond(top)}
        series={[
          { label: incoming, color: "var(--viz-1)", value: perSecond(flow.incoming), points: first },
          { label: outgoing, color: "var(--viz-2)", value: perSecond(flow.outgoing), points: second },
        ]}
      />
    );
  };

  if (!last) {
    return (
      <div className="space-y-4">
        <PageHeader title={t("mon.title")} subtitle={t("mon.subtitle")} />
        {error ? <ErrorBanner message={error} /> : <Busy label={t("common.loading")} />}
      </div>
    );
  }

  const ram = (s: MonitorSample) => (s.ramTotalGb > 0 ? (s.ramUsedGb / s.ramTotalGb) * 100 : 0);
  const whole = (value: number) => `${Math.round(value)}%`;

  return (
    <div className="space-y-4">
      <PageHeader title={t("mon.title")} subtitle={t("mon.subtitle")} />
      {error && <ErrorBanner message={error} />}
      <div className="grid grid-cols-2 xl:grid-cols-3 gap-4">
        <MonitorChart
          title={t("dash.cpu")}
          note={t("mon.cores")}
          top={100}
          topLabel="100%"
          series={[{ label: "CPU", color: "var(--viz-1)", value: whole(last.cpuPercent), points: line((s) => s.cpuPercent) }]}
        >
          <div className="mt-2 flex items-end gap-px h-7" role="img" aria-label={t("mon.cores")}>
            {last.cores.map((core, i) => (
              <span key={i} title={`${i + 1}: ${whole(core)}`} className="relative flex-1 h-full rounded-xs bg-slate-100 dark:bg-zinc-800">
                <span className="absolute inset-x-0 bottom-0 rounded-xs bg-[var(--viz-1)]" style={{ height: `${core}%` }} />
              </span>
            ))}
          </div>
        </MonitorChart>
        <MonitorChart
          title={t("dash.ramUsage")}
          note={t("dash.live.ram")
            .replace("{used}", fmtDecimal(last.ramUsedGb, 1))
            .replace("{total}", fmtDecimal(last.ramTotalGb, 0))}
          top={100}
          topLabel="100%"
          series={[{ label: "RAM", color: "var(--viz-7)", value: whole(ram(last)), points: line(ram) }]}
        />
        {last.gpus.map((gpu, i) => (
          <MonitorChart
            key={gpu.name + i}
            title={gpu.name || t("mon.gpu")}
            note={
              gpu.memoryTotal === null
                ? t("mon.gpuShared").replace("{used}", fmtBytes(gpu.memoryUsed))
                : t("mon.gpuMemory")
                    .replace("{used}", fmtBytes(gpu.memoryUsed))
                    .replace("{total}", fmtBytes(gpu.memoryTotal))
            }
            top={100}
            topLabel="100%"
            series={[{ label: t("mon.gpuLoad"), color: "var(--viz-3)", value: whole(gpu.percent), points: line((s) => s.gpus[i]?.percent) }]}
          />
        ))}
        {last.disks?.map((disk) => flowChart(disk, (s) => s.disks, t("mon.read"), t("mon.write")))}
        {last.networks.map((card) => flowChart(card, (s) => s.networks, t("mon.down"), t("mon.up")))}
      </div>
      {(!last.disks || last.networks.length === 0) && (
        <p className={`text-sm ${MUTED}`}>
          {[!last.disks && t("mon.noDisks"), last.networks.length === 0 && t("mon.noNetworks")].filter(Boolean).join(" ")}
        </p>
      )}
      <Section
        title={t("mon.apps")}
        hint={t("mon.appsHint")}
        actions={<Tabs<AppSort> tabs={SORTS.map((id) => ({ id, label: t(`mon.sort.${id}`) }))} active={sort} onChange={setSort} />}
      >
        {topApps(last.processes, sort).map((app) => (
          <Row key={app.name} title={app.name} titleHint={app.name} tag={app.count > 1 && t("mon.count").replace("{n}", String(app.count))}>
            {[`${fmtDecimal(app.cpuPercent, 1)}%`, fmtBytes(app.ramMb * 1024 * 1024), perSecond(app.ioBytes)].map((value, i) => (
              <span
                key={SORTS[i]}
                className={`w-24 shrink-0 text-right text-sm tabular-nums ${sort === SORTS[i] ? `font-semibold ${STRONG}` : MUTED}`}
              >
                {value}
              </span>
            ))}
          </Row>
        ))}
      </Section>
      <Section
        title={t("mon.free")}
        hint={t("mon.freeHint")}
        actions={
          <button type="button" disabled={busy} onClick={() => void free()} className={SECONDARY}>
            {busy && <Loader2 className="w-4 h-4 animate-spin" />}
            {t("mon.free")}
          </button>
        }
      />
      <Section title={t("mon.heat")} hint={t("mon.heatHint")}>
        <Row title={t("mon.heatCpu")} value={<span className={`font-normal ${MUTED}`}>{t("mon.heatNone")}</span>} />
        {last.temperatures.map((heat) => (
          <Row key={heat.name} title={heat.name} value={`${Math.round(heat.celsius)}°C`} />
        ))}
      </Section>
    </div>
  );
};

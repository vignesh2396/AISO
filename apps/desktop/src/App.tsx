import { useCallback, useEffect, useRef, useState } from "react";
import {
  formatBytes,
  formatPercent,
  formatRate,
  getHardwareProfile,
  getPowerStatus,
  memoryPercent,
  recentSamples,
  sampleNow,
  type HardwareProfile,
  type PowerStatus,
  type StoredSample,
} from "./api";
import { HardwarePanel } from "./components/HardwarePanel";
import { HistoryChart } from "./components/HistoryChart";
import { MetricCard } from "./components/MetricCard";
import { ProcessTable } from "./components/ProcessTable";

const POLL_MS = 5000;
const HISTORY_LIMIT = 120;

export default function App() {
  const [history, setHistory] = useState<StoredSample[]>([]);
  const [hardware, setHardware] = useState<HardwareProfile | null>(null);
  const [power, setPower] = useState<PowerStatus | null>(null);
  const [paused, setPaused] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const pausedRef = useRef(paused);
  pausedRef.current = paused;

  const refreshHistory = useCallback(async () => {
    const rows = await recentSamples(HISTORY_LIMIT);
    setHistory([...rows].reverse()); // oldest → newest for the chart
  }, []);

  const tick = useCallback(async () => {
    if (pausedRef.current) return;
    try {
      await sampleNow();
      await refreshHistory();
      setPower(await getPowerStatus());
      setError(null);
    } catch (err) {
      setError(String(err));
    }
  }, [refreshHistory]);

  useEffect(() => {
    getHardwareProfile()
      .then(setHardware)
      .catch((err) => setError(String(err)));
    refreshHistory().catch((err) => setError(String(err)));
    void tick();
    const timer = setInterval(() => void tick(), POLL_MS);
    return () => clearInterval(timer);
  }, [tick, refreshHistory]);

  const latest = history.length > 0 ? history[history.length - 1].snapshot : null;
  const memoryPct = latest ? memoryPercent(latest) : null;
  const powerLabel = latest?.battery_percent
    ? `${latest.battery_percent}%`
    : power?.has_battery
      ? "n/a"
      : "AC (no battery)";

  return (
    <main className="app">
      <header className="header">
        <div>
          <h1>AISO</h1>
          <p className="subtitle">Adaptive Intelligence System Optimizer · observe-only</p>
        </div>
        <div className="header-actions">
          {error && (
            <span className="error" title={error}>
              telemetry error
            </span>
          )}
          <button
            className={paused ? "button button-warn" : "button"}
            onClick={() => setPaused((value) => !value)}
          >
            {paused ? "Resume monitoring" : "Pause monitoring"}
          </button>
        </div>
      </header>

      <section className="cards">
        <MetricCard
          title="CPU"
          value={formatPercent(latest?.cpu_usage_pct ?? null)}
          hint="total utilization"
        />
        <MetricCard
          title="Memory"
          value={formatPercent(memoryPct)}
          hint={
            latest
              ? `${formatBytes(latest.memory_used_bytes)} / ${formatBytes(latest.memory_total_bytes)}`
              : undefined
          }
        />
        <MetricCard
          title="Disk I/O"
          value={formatRate(latest?.disk_read_bytes_per_sec ?? null)}
          hint={`write ${formatRate(latest?.disk_write_bytes_per_sec ?? null)}`}
        />
        <MetricCard
          title="Power"
          value={powerLabel}
          hint={latest?.power_source === "battery" ? "on battery" : "on AC"}
        />
        <MetricCard
          title="Thermal"
          value={
            latest?.thermal_celsius != null
              ? `${latest.thermal_celsius.toFixed(1)} °C`
              : "n/a"
          }
          hint="hottest sensor"
        />
      </section>

      <section className="panel">
        <h2>Performance history</h2>
        <HistoryChart
          samples={history.map((row) => ({
            ts: row.snapshot.captured_at_ms,
            cpu: row.snapshot.cpu_usage_pct,
            mem: memoryPercent(row.snapshot),
          }))}
        />
      </section>

      <div className="columns">
        <section className="panel">
          <h2>Top processes</h2>
          <ProcessTable processes={latest?.top_processes ?? []} />
        </section>
        <section className="panel">
          <h2>Hardware</h2>
          <HardwarePanel hardware={hardware} power={power} />
        </section>
      </div>

      <footer className="footer">
        Sampling every {POLL_MS / 1000} s · all data stays on this machine ·
        OBSERVE_ONLY
      </footer>
    </main>
  );
}

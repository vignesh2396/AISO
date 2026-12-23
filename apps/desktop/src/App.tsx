import { useCallback, useEffect, useState } from "react";
import {
  formatBytes,
  formatPercent,
  formatRate,
  getHardwareProfile,
  getPowerStatus,
  getStartAtLogin,
  memoryPercent,
  monitoringPaused,
  recentSamples,
  setMonitoringPaused,
  setStartAtLogin,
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
  const [startAtLogin, setStartAtLoginState] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const refreshHistory = useCallback(async () => {
    const rows = await recentSamples(HISTORY_LIMIT);
    setHistory([...rows].reverse()); // oldest → newest for the chart
  }, []);

  const tick = useCallback(async () => {
    try {
      // The Rust backend samples in the background; the UI only reads.
      await refreshHistory();
      setPower(await getPowerStatus());
      setError(null);
    } catch (err) {
      setError(String(err));
    }
  }, [refreshHistory]);

  const togglePause = useCallback(async () => {
    const next = !paused;
    try {
      await setMonitoringPaused(next);
      setPaused(next);
      setError(null);
    } catch (err) {
      setError(String(err));
    }
  }, [paused]);

  const toggleStartAtLogin = useCallback(async () => {
    const next = !startAtLogin;
    try {
      await setStartAtLogin(next);
      setStartAtLoginState(next);
      setError(null);
    } catch (err) {
      setError(String(err));
    }
  }, [startAtLogin]);

  useEffect(() => {
    getHardwareProfile()
      .then(setHardware)
      .catch((err) => setError(String(err)));
    monitoringPaused()
      .then(setPaused)
      .catch((err) => setError(String(err)));
    getStartAtLogin()
      .then(setStartAtLoginState)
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
          <label className="toggle">
            <input
              type="checkbox"
              checked={startAtLogin}
              onChange={() => void toggleStartAtLogin()}
            />
            Start at login
          </label>
          <button
            className={paused ? "button button-warn" : "button"}
            onClick={() => void togglePause()}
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
        Sampling every {POLL_MS / 1000} s in the background · closing the
        window keeps AISO in the tray · all data stays on this machine ·
        OBSERVE_ONLY
      </footer>
    </main>
  );
}

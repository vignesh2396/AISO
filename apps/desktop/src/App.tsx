import { useCallback, useEffect, useState } from "react";
import {
  automaticOptimizationStatus,
  checkForUpdate,
  formatBytes,
  formatPercent,
  formatRate,
  getHardwareProfile,
  getPowerStatus,
  getStartAtLogin,
  installPendingUpdate,
  memoryPercent,
  monitoringPaused,
  recentSamples,
  setAutomaticOptimization,
  setMonitoringPaused,
  setStartAtLogin,
  type HardwareProfile,
  type AutomaticOptimizationStatus,
  type PowerStatus,
  type StoredSample,
  type UpdateInfo,
} from "./api";
import { HardwarePanel } from "./components/HardwarePanel";
import { HistoryChart } from "./components/HistoryChart";
import { MetricCard } from "./components/MetricCard";
import { ProcessTable } from "./components/ProcessTable";
import { OperationsPanel } from "./components/OperationsPanel";

const POLL_MS = 5000;
const HISTORY_LIMIT = 120;

export default function App() {
  const [history, setHistory] = useState<StoredSample[]>([]);
  const [hardware, setHardware] = useState<HardwareProfile | null>(null);
  const [power, setPower] = useState<PowerStatus | null>(null);
  const [paused, setPaused] = useState(false);
  const [startAtLogin, setStartAtLoginState] = useState(false);
  const [automaticOptimization, setAutomaticOptimizationState] =
    useState<AutomaticOptimizationStatus | null>(null);
  const [update, setUpdate] = useState<UpdateInfo | null>(null);
  const [updateMessage, setUpdateMessage] = useState<string | null>(null);
  const [updating, setUpdating] = useState(false);
  const [updateProgress, setUpdateProgress] = useState<number | null>(null);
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
      setAutomaticOptimizationState(await automaticOptimizationStatus());
      setError(null);
    } catch (err) {
      setError(String(err));
    }
  }, [refreshHistory]);

  const toggleAutomaticOptimization = useCallback(async () => {
    const next = !(automaticOptimization?.enabled ?? false);
    if (
      next &&
      !window.confirm(
        "Enable automatic safe optimization? AISO may switch between existing Windows power plans based on battery, heat and CPU readings.",
      )
    ) {
      return;
    }
    try {
      setAutomaticOptimizationState(await setAutomaticOptimization(next));
      setError(null);
    } catch (err) {
      setError(String(err));
    }
  }, [automaticOptimization?.enabled]);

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

  const checkUpdates = useCallback(async () => {
    setUpdateMessage(null);
    try {
      const info = await checkForUpdate();
      setUpdate(info);
      if (!info) setUpdateMessage("You are on the latest version.");
    } catch (err) {
      setUpdate(null);
      setUpdateMessage(`Update check failed: ${String(err)}`);
    }
  }, []);

  const installUpdate = useCallback(async () => {
    setUpdating(true);
    setUpdateProgress(null);
    setUpdateMessage(null);
    try {
      await installPendingUpdate((downloaded, total) => {
        setUpdateProgress(total ? downloaded / total : null);
      });
    } catch (err) {
      setUpdating(false);
      setUpdateMessage(
        `Update failed: ${String(err)} - quit AISO from the tray (Quit), then run the installer again.`,
      );
    }
  }, []);

  useEffect(() => {
    void checkUpdates();
  }, [checkUpdates]);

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
    automaticOptimizationStatus()
      .then(setAutomaticOptimizationState)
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
          <p className="subtitle">Adaptive Intelligence System Optimizer · local &amp; safety-gated</p>
        </div>
        <div className="header-actions">
          {error && (
            <span className="error" title={error}>
              telemetry error
            </span>
          )}
          <button className="button" onClick={() => void checkUpdates()}>
            Check for updates
          </button>
          <label className="toggle">
            <input
              type="checkbox"
              checked={startAtLogin}
              onChange={() => void toggleStartAtLogin()}
            />
            Start at login
          </label>
          <label className="toggle">
            <input
              type="checkbox"
              checked={automaticOptimization?.enabled ?? false}
              onChange={() => void toggleAutomaticOptimization()}
            />
            Automatic safe optimization
          </label>
          <button
            className={paused ? "button button-warn" : "button"}
            onClick={() => void togglePause()}
          >
            {paused ? "Resume monitoring" : "Pause monitoring"}
          </button>
        </div>
      </header>

      {update && (
        <div className="update-banner">
          <span>
            Update available: <strong>v{update.version}</strong>
            {update.notes ? ` - ${update.notes}` : ""}
          </span>
          <button
            className="button"
            disabled={updating}
            onClick={() => void installUpdate()}
          >
            {updating
              ? updateProgress !== null
                ? `Installing ${Math.round(updateProgress * 100)}%`
                : "Installing…"
              : "Install and restart"}
          </button>
        </div>
      )}
      {updateMessage && (
        <div className="update-banner update-banner-error">
          <span>{updateMessage}</span>
          <button className="button" onClick={() => void checkUpdates()}>
            Retry check
          </button>
        </div>
      )}

      <section className="panel optimization-panel">
        <div>
          <h2>Automatic optimization</h2>
          <p className="muted">
            Disabled by default. When enabled, only the reversible power-plan
            action is allowed, at most once per minute, through the safety gate.
          </p>
        </div>
        <div className="optimization-status">
          <strong>
            {automaticOptimization?.enabled ? "Enabled" : "Disabled"}
          </strong>
          <span>
            Action: {automaticOptimization?.allowed_action ?? "power.plan.switch"}
          </span>
          <span>
            Last result:{" "}
            {automaticOptimization?.last_status
              ? automaticOptimization.last_status +
                (automaticOptimization.last_summary
                  ? " — " + automaticOptimization.last_summary
                  : "")
              : "none yet"}
          </span>
        </div>
      </section>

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

      <OperationsPanel />

      <footer className="footer">
        Sampling every {POLL_MS / 1000} s in the background · closing the
        window keeps AISO in the tray · all data stays on this machine ·
        automatic optimization opt-in · manual controls require confirmation
      </footer>
    </main>
  );
}

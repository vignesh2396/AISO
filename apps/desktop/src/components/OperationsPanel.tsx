import { useCallback, useEffect, useMemo, useState } from "react";
import {
  formatBytes,
  formatDuration,
  platformSnapshot,
  serviceAction,
  setProcessPriority,
  setServiceStartMode,
  terminateProcess,
  type PlatformSnapshot,
} from "../api";

const EMPTY: PlatformSnapshot = {
  processes: [],
  network: [],
  services: [],
  gpus: [],
  smart_disks: [],
  warnings: [],
};

type ProcessSort = "memory" | "cpu" | "pid" | "name";
type ProtocolFilter = "all" | "tcp" | "udp";
type ServiceStateFilter = "all" | "running" | "stopped";

export function OperationsPanel() {
  const [snapshot, setSnapshot] = useState<PlatformSnapshot>(EMPTY);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const [processFilter, setProcessFilter] = useState("");
  const [processSort, setProcessSort] = useState<ProcessSort>("memory");

  const [networkFilter, setNetworkFilter] = useState("");
  const [listeningOnly, setListeningOnly] = useState(false);
  const [protocolFilter, setProtocolFilter] = useState<ProtocolFilter>("all");

  const [serviceFilter, setServiceFilter] = useState("");
  const [serviceStateFilter, setServiceStateFilter] = useState<ServiceStateFilter>("all");

  const [showVirtualGpus, setShowVirtualGpus] = useState(false);

  const refresh = useCallback(async () => {
    setLoading(true);
    try {
      setSnapshot(await platformSnapshot());
      setError(null);
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const visibleProcesses = useMemo(() => {
    const needle = processFilter.trim().toLowerCase();
    const rows = needle
      ? snapshot.processes.filter(
          (proc) =>
            proc.name.toLowerCase().includes(needle) ||
            (proc.executable?.toLowerCase().includes(needle) ?? false) ||
            String(proc.pid).includes(needle),
        )
      : [...snapshot.processes];
    rows.sort((a, b) => {
      switch (processSort) {
        case "cpu":
          return b.cpu_usage_pct - a.cpu_usage_pct || b.memory_bytes - a.memory_bytes;
        case "pid":
          return a.pid - b.pid;
        case "name":
          return a.name.toLowerCase().localeCompare(b.name.toLowerCase());
        default:
          return b.memory_bytes - a.memory_bytes || a.pid - b.pid;
      }
    });
    return rows;
  }, [snapshot.processes, processFilter, processSort]);

  const visibleNetwork = useMemo(() => {
    const needle = networkFilter.trim().toLowerCase();
    return snapshot.network.filter((ep) => {
      if (listeningOnly && ep.state?.toLowerCase() !== "listen") return false;
      if (protocolFilter !== "all" && ep.protocol.toLowerCase() !== protocolFilter) return false;
      if (!needle) return true;
      return (
        ep.local_address.toLowerCase().includes(needle) ||
        String(ep.local_port).includes(needle) ||
        (ep.remote_address?.toLowerCase().includes(needle) ?? false) ||
        (ep.remote_port !== null && String(ep.remote_port).includes(needle)) ||
        (ep.process_name?.toLowerCase().includes(needle) ?? false) ||
        String(ep.pid).includes(needle)
      );
    });
  }, [snapshot.network, networkFilter, listeningOnly, protocolFilter]);

  const visibleServices = useMemo(() => {
    const needle = serviceFilter.trim().toLowerCase();
    return snapshot.services.filter((svc) => {
      if (serviceStateFilter !== "all" && svc.state.toLowerCase() !== serviceStateFilter) {
        return false;
      }
      if (!needle) return true;
      return (
        svc.name.toLowerCase().includes(needle) ||
        svc.display_name.toLowerCase().includes(needle)
      );
    });
  }, [snapshot.services, serviceFilter, serviceStateFilter]);

  const visibleGpus = useMemo(
    () => (showVirtualGpus ? snapshot.gpus : snapshot.gpus.filter((gpu) => !gpu.is_virtual)),
    [snapshot.gpus, showVirtualGpus],
  );
  const virtualGpuCount = useMemo(
    () => snapshot.gpus.filter((gpu) => gpu.is_virtual).length,
    [snapshot.gpus],
  );

  const terminate = async (pid: number, name: string) => {
    if (!window.confirm(`Terminate ${name} (PID ${pid})? Unsaved work may be lost.`)) return;
    try {
      await terminateProcess(pid);
      await refresh();
    } catch (err) {
      setError(String(err));
    }
  };

  const priority = async (pid: number, name: string, value: string) => {
    if (!window.confirm(`Change ${name} (PID ${pid}) priority to ${value}?`)) return;
    try {
      await setProcessPriority(pid, value);
      await refresh();
    } catch (err) {
      setError(String(err));
    }
  };

  const changeService = async (name: string, action: string) => {
    if (!window.confirm(`${action} Windows service ${name}?`)) return;
    try {
      await serviceAction(name, action);
      await refresh();
    } catch (err) {
      setError(String(err));
    }
  };

  const changeServiceStartMode = async (name: string, startMode: string) => {
    if (!window.confirm(`Set Windows service ${name} startup mode to ${startMode}?`)) return;
    try {
      await setServiceStartMode(name, startMode);
      await refresh();
    } catch (err) {
      setError(String(err));
    }
  };

  return (
    <section className="panel operations-panel">
      <div className="panel-heading">
        <div>
          <h2>Operations and diagnostics</h2>
          <p className="muted">
            Local system inventory (processes, network ports, services, GPU and SMART). Mutating
            actions require explicit confirmation; MCP access stays read-only.
          </p>
        </div>
        <button className="button" disabled={loading} onClick={() => void refresh()}>
          {loading ? "Refreshing…" : "Refresh"}
        </button>
      </div>
      {error && <p className="error">{error}</p>}
      {snapshot.warnings.map((warning) => (
        <p className="muted" key={warning}>
          {warning}
        </p>
      ))}

      <details open>
        <summary>
          Processes ({visibleProcesses.length} / {snapshot.processes.length})
        </summary>
        <div className="ops-toolbar">
          <input
            className="input"
            type="search"
            placeholder="Filter by name, PID or path…"
            value={processFilter}
            onChange={(event) => setProcessFilter(event.target.value)}
          />
          <select
            className="select"
            value={processSort}
            onChange={(event) => setProcessSort(event.target.value as ProcessSort)}
          >
            <option value="memory">Sort: Memory</option>
            <option value="cpu">Sort: CPU</option>
            <option value="pid">Sort: PID</option>
            <option value="name">Sort: Name</option>
          </select>
        </div>
        <div className="table-scroll">
          <table className="table">
            <thead>
              <tr>
                <th>Process</th>
                <th>PID</th>
                <th>PPID</th>
                <th>CPU</th>
                <th>Memory</th>
                <th>Disk R/W</th>
                <th>Uptime</th>
                <th>Priority</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {visibleProcesses.slice(0, 60).map((process) => (
                <tr key={process.pid}>
                  <td className="process-name" title={process.executable ?? process.name}>
                    {process.name}
                  </td>
                  <td>{process.pid}</td>
                  <td>{process.parent_pid ?? "—"}</td>
                  <td>{process.cpu_usage_pct.toFixed(1)}%</td>
                  <td>{formatBytes(process.memory_bytes)}</td>
                  <td>
                    {formatBytes(process.disk_read_bytes ?? null)} /{" "}
                    {formatBytes(process.disk_written_bytes ?? null)}
                  </td>
                  <td>{formatDuration(process.run_time_secs)}</td>
                  <td>
                    <select
                      className="select"
                      defaultValue=""
                      onChange={(event) => {
                        const value = event.target.value;
                        if (value) void priority(process.pid, process.name, value);
                        event.target.value = "";
                      }}
                    >
                      <option value="">Set…</option>
                      <option value="Idle">Idle</option>
                      <option value="BelowNormal">Below normal</option>
                      <option value="Normal">Normal</option>
                      <option value="AboveNormal">Above normal</option>
                      <option value="High">High</option>
                    </select>
                  </td>
                  <td>
                    <button
                      className="button button-small button-danger"
                      onClick={() => void terminate(process.pid, process.name)}
                    >
                      Terminate
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </details>

      <details>
        <summary>
          Network ports ({visibleNetwork.length} / {snapshot.network.length})
        </summary>
        <div className="ops-toolbar">
          <input
            className="input"
            type="search"
            placeholder="Filter by port, address, process or PID…"
            value={networkFilter}
            onChange={(event) => setNetworkFilter(event.target.value)}
          />
          <select
            className="select"
            value={protocolFilter}
            onChange={(event) => setProtocolFilter(event.target.value as ProtocolFilter)}
          >
            <option value="all">Protocol: All</option>
            <option value="tcp">TCP</option>
            <option value="udp">UDP</option>
          </select>
          <label className="toggle">
            <input
              type="checkbox"
              checked={listeningOnly}
              onChange={(event) => setListeningOnly(event.target.checked)}
            />
            Listening only
          </label>
        </div>
        <div className="table-scroll">
          <table className="table">
            <thead>
              <tr>
                <th>Protocol</th>
                <th>Local</th>
                <th>Remote</th>
                <th>State</th>
                <th>Process</th>
                <th>PID</th>
              </tr>
            </thead>
            <tbody>
              {visibleNetwork.slice(0, 120).map((endpoint, index) => (
                <tr
                  key={`${endpoint.protocol}-${endpoint.local_address}-${endpoint.local_port}-${endpoint.pid}-${index}`}
                >
                  <td>{endpoint.protocol.toUpperCase()}</td>
                  <td>
                    {endpoint.local_address}:{endpoint.local_port}
                  </td>
                  <td>
                    {endpoint.remote_address
                      ? `${endpoint.remote_address}:${endpoint.remote_port ?? ""}`
                      : "—"}
                  </td>
                  <td>{endpoint.state ?? "—"}</td>
                  <td className="process-name">{endpoint.process_name ?? "—"}</td>
                  <td>{endpoint.pid}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </details>

      <details>
        <summary>
          Windows services ({visibleServices.length} / {snapshot.services.length})
        </summary>
        <div className="ops-toolbar">
          <input
            className="input"
            type="search"
            placeholder="Filter by service or display name…"
            value={serviceFilter}
            onChange={(event) => setServiceFilter(event.target.value)}
          />
          <select
            className="select"
            value={serviceStateFilter}
            onChange={(event) => setServiceStateFilter(event.target.value as ServiceStateFilter)}
          >
            <option value="all">State: All</option>
            <option value="running">Running</option>
            <option value="stopped">Stopped</option>
          </select>
        </div>
        <div className="table-scroll">
          <table className="table">
            <thead>
              <tr>
                <th>Service</th>
                <th>State</th>
                <th>Start mode</th>
                <th>Startup</th>
                <th>Control</th>
              </tr>
            </thead>
            <tbody>
              {visibleServices.slice(0, 100).map((service) => (
                <tr key={service.name}>
                  <td title={service.path ?? service.display_name}>
                    <strong>{service.name}</strong>
                    <div className="muted">{service.display_name}</div>
                  </td>
                  <td>{service.state}</td>
                  <td>{service.start_mode}</td>
                  <td>
                    <select
                      className="select"
                      defaultValue=""
                      onChange={(event) => {
                        const value = event.target.value;
                        if (value) void changeServiceStartMode(service.name, value);
                        event.target.value = "";
                      }}
                    >
                      <option value="">Change…</option>
                      <option value="auto">Automatic</option>
                      <option value="demand">Manual</option>
                      <option value="disabled">Disabled</option>
                    </select>
                  </td>
                  <td className="button-row">
                    {service.state.toLowerCase() === "running" ? (
                      <>
                        <button
                          className="button button-small"
                          onClick={() => void changeService(service.name, "restart")}
                        >
                          Restart
                        </button>
                        <button
                          className="button button-small button-danger"
                          onClick={() => void changeService(service.name, "stop")}
                        >
                          Stop
                        </button>
                      </>
                    ) : (
                      <button
                        className="button button-small"
                        onClick={() => void changeService(service.name, "start")}
                      >
                        Start
                      </button>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </details>

      <div className="operations-grid">
        <details open>
          <summary>
            GPU ({visibleGpus.length}
            {virtualGpuCount > 0 && !showVirtualGpus ? `, ${virtualGpuCount} virtual hidden` : ""})
          </summary>
          {virtualGpuCount > 0 && (
            <div className="ops-toolbar">
              <label className="toggle">
                <input
                  type="checkbox"
                  checked={showVirtualGpus}
                  onChange={(event) => setShowVirtualGpus(event.target.checked)}
                />
                Show virtual display adapters ({virtualGpuCount})
              </label>
            </div>
          )}
          {visibleGpus.length === 0 ? (
            <p className="muted">No GPU data available.</p>
          ) : (
            visibleGpus.map((gpu, index) => (
              <div className="inventory-item" key={`${gpu.pnp_device_id ?? gpu.name}-${index}`}>
                <strong>
                  {gpu.name}
                  {gpu.is_virtual && <span className="badge">virtual</span>}
                </strong>
                <span>
                  Driver: {gpu.driver_version ?? "unknown"} · Status: {gpu.status ?? "unknown"}
                </span>
                <span>
                  VRAM:{" "}
                  {gpu.adapter_ram_bytes ? formatBytes(gpu.adapter_ram_bytes) : "n/a"}
                  {gpu.dedicated_vram_used_bytes != null
                    ? ` · Dedicated used: ${formatBytes(gpu.dedicated_vram_used_bytes)}`
                    : ""}
                  {gpu.shared_vram_used_bytes != null
                    ? ` · Shared used: ${formatBytes(gpu.shared_vram_used_bytes)}`
                    : ""}
                </span>
                <span>
                  Utilization:{" "}
                  {gpu.utilization_pct != null ? `${gpu.utilization_pct.toFixed(1)}%` : "n/a"}
                  {gpu.temperature_celsius != null
                    ? ` · Temp: ${gpu.temperature_celsius.toFixed(1)} °C`
                    : ""}
                  {gpu.power_watts != null ? ` · Power: ${gpu.power_watts.toFixed(1)} W` : ""}
                </span>
                <span className="muted">Source: {gpu.source ?? "windows-cim"}</span>
              </div>
            ))
          )}
        </details>
        <details open>
          <summary>SMART disks ({snapshot.smart_disks.length})</summary>
          {snapshot.smart_disks.length === 0 ? (
            <p className="muted">SMART data unavailable on this machine.</p>
          ) : (
            snapshot.smart_disks.map((disk) => {
              const healthy = disk.health_status?.toLowerCase() === "healthy";
              return (
                <div className="inventory-item" key={`${disk.name}-${disk.serial ?? ""}`}>
                  <strong>
                    {disk.name}
                    {disk.health_status && (
                      <span className={`badge ${healthy ? "badge-ok" : "badge-warn"}`}>
                        {disk.health_status}
                      </span>
                    )}
                  </strong>
                  <span>
                    {disk.media_type ?? "media unknown"} · {disk.bus_type ?? "bus unknown"} ·{" "}
                    {disk.size_bytes ? formatBytes(disk.size_bytes) : "size n/a"}
                  </span>
                  <span>
                    Status: {disk.operational_status ?? "unknown"}
                    {disk.firmware_version ? ` · Firmware: ${disk.firmware_version}` : ""}
                  </span>
                  <span>
                    Temp:{" "}
                    {disk.temperature_celsius != null
                      ? `${disk.temperature_celsius.toFixed(1)} °C`
                      : "n/a"}
                    {disk.temperature_max_celsius != null
                      ? ` (max ${disk.temperature_max_celsius.toFixed(1)} °C)`
                      : ""}
                    {disk.wear != null ? ` · Wear: ${disk.wear.toFixed(0)}%` : ""}
                    {disk.power_on_hours != null ? ` · Power-on: ${disk.power_on_hours} h` : ""}
                  </span>
                  {(disk.read_errors_total != null ||
                    disk.write_errors_total != null ||
                    disk.read_errors_uncorrected != null ||
                    disk.read_latency_max_ms != null ||
                    disk.write_latency_max_ms != null) && (
                    <span>
                      Errors R/W: {disk.read_errors_total ?? "n/a"} /{" "}
                      {disk.write_errors_total ?? "n/a"}
                      {disk.read_errors_uncorrected != null
                        ? ` (uncorrected: ${disk.read_errors_uncorrected})`
                        : ""}{" "}
                      · Max latency R/W: {disk.read_latency_max_ms ?? "n/a"} /{" "}
                      {disk.write_latency_max_ms ?? "n/a"} ms
                    </span>
                  )}
                  {disk.counters_note && <span className="muted">{disk.counters_note}</span>}
                </div>
              );
            })
          )}
        </details>
      </div>
    </section>
  );
}

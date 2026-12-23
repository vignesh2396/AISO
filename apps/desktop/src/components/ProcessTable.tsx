import { formatBytes, formatPercent, type ProcessInfo } from "../api";

export function ProcessTable({ processes }: { processes: ProcessInfo[] }) {
  if (processes.length === 0) {
    return <p className="muted">No process data yet.</p>;
  }
  return (
    <table className="table">
      <thead>
        <tr>
          <th>Process</th>
          <th>PID</th>
          <th>CPU</th>
          <th>Memory</th>
        </tr>
      </thead>
      <tbody>
        {processes.map((process) => (
          <tr key={process.pid}>
            <td className="process-name">{process.name}</td>
            <td>{process.pid}</td>
            <td>{formatPercent(process.cpu_usage_pct)}</td>
            <td>{formatBytes(process.memory_bytes)}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

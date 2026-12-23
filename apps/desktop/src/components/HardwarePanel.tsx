import { formatBytes, type HardwareProfile, type PowerStatus } from "../api";

interface Props {
  hardware: HardwareProfile | null;
  power: PowerStatus | null;
}

function powerLabel(power: PowerStatus | null): string {
  if (!power) return "unavailable";
  if (!power.has_battery) return "AC (no battery)";
  const source =
    power.on_ac === null ? "unknown source" : power.on_ac ? "AC" : "battery";
  const charge = power.battery_percent === null ? "n/a" : `${power.battery_percent}%`;
  const charging = power.charging === null ? "" : power.charging ? " · charging" : "";
  return `${source} · ${charge}${charging}`;
}

export function HardwarePanel({ hardware, power }: Props) {
  if (!hardware) {
    return <p className="muted">Detecting hardware…</p>;
  }
  return (
    <div className="hardware">
      <dl>
        <dt>CPU</dt>
        <dd>{hardware.cpu_brand}</dd>
        <dt>Cores</dt>
        <dd>
          {hardware.logical_cores} logical / {hardware.physical_cores ?? "?"} physical
        </dd>
        <dt>Memory</dt>
        <dd>{formatBytes(hardware.total_memory_bytes)}</dd>
        <dt>OS</dt>
        <dd>
          {hardware.os_name ?? "unknown"} {hardware.os_version ?? ""}
        </dd>
        <dt>Arch</dt>
        <dd>{hardware.architecture}</dd>
        <dt>Power</dt>
        <dd>{powerLabel(power)}</dd>
      </dl>
      <ul className="disks">
        {hardware.disks.map((disk) => (
          <li key={disk.mount_point}>
            {disk.name} · {formatBytes(disk.available_bytes)} free of{" "}
            {formatBytes(disk.total_bytes)}
            {disk.is_removable ? " · removable" : ""}
          </li>
        ))}
      </ul>
    </div>
  );
}

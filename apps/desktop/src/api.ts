import { invoke } from "@tauri-apps/api/core";
import { relaunch } from "@tauri-apps/plugin-process";
import { check, type Update } from "@tauri-apps/plugin-updater";

export interface ProcessInfo {
  pid: number;
  name: string;
  cpu_usage_pct: number | null;
  memory_bytes: number;
}

export type PowerSource = "ac" | "battery" | "unknown";

export interface Snapshot {
  captured_at_ms: number;
  cpu_usage_pct: number | null;
  memory_used_bytes: number | null;
  memory_total_bytes: number | null;
  disk_read_bytes_per_sec: number | null;
  disk_write_bytes_per_sec: number | null;
  battery_percent: number | null;
  power_source: PowerSource | null;
  thermal_celsius: number | null;
  top_processes: ProcessInfo[];
}

export interface StoredSample {
  id: number;
  snapshot: Snapshot;
}

export interface DiskInventory {
  name: string;
  mount_point: string;
  total_bytes: number;
  available_bytes: number;
  is_removable: boolean;
}

export interface HardwareProfile {
  cpu_brand: string;
  physical_cores: number | null;
  logical_cores: number;
  total_memory_bytes: number;
  os_name: string | null;
  os_version: string | null;
  architecture: string;
  disks: DiskInventory[];
}

export interface PowerStatus {
  has_battery: boolean;
  on_ac: boolean | null;
  battery_percent: number | null;
  charging: boolean | null;
}

export const monitoringPaused = () => invoke<boolean>("monitoring_paused");

export const setMonitoringPaused = (paused: boolean) =>
  invoke<void>("set_monitoring_paused", { paused });

export const getStartAtLogin = () => invoke<boolean>("get_start_at_login");

export const setStartAtLogin = (enabled: boolean) =>
  invoke<void>("set_start_at_login", { enabled });

let pendingUpdate: Update | null = null;

export interface UpdateInfo {
  version: string;
  notes: string | null;
}

/** Asks the configured update feed whether a newer version exists. */
export async function checkForUpdate(): Promise<UpdateInfo | null> {
  pendingUpdate = await check();
  if (!pendingUpdate) return null;
  return {
    version: pendingUpdate.version,
    notes: pendingUpdate.body ?? null,
  };
}

/** Downloads, installs and restarts into the checked update. */
export async function installPendingUpdate(
  onProgress?: (downloaded: number, total: number | null) => void,
): Promise<void> {
  const update = pendingUpdate;
  if (!update) throw new Error("no update has been checked");
  let downloaded = 0;
  let total: number | null = null;
  await update.downloadAndInstall((event) => {
    if (event.event === "Started") {
      total = event.data.contentLength ?? null;
    } else if (event.event === "Progress") {
      downloaded += event.data.chunkLength;
      onProgress?.(downloaded, total);
    }
  });
  await relaunch();
}

export const sampleNow = () => invoke<StoredSample>("sample_now");

export const recentSamples = (limit = 60) =>
  invoke<StoredSample[]>("recent_samples", { limit });

export const getHardwareProfile = () => invoke<HardwareProfile>("hardware_profile");

export const getPowerStatus = () => invoke<PowerStatus | null>("power_status");

export function formatBytes(bytes: number | null): string {
  if (bytes === null) return "n/a";
  const units = ["B", "KiB", "MiB", "GiB", "TiB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toFixed(1)} ${units[unit]}`;
}

export function formatPercent(value: number | null): string {
  return value === null ? "n/a" : `${value.toFixed(0)}%`;
}

export function formatRate(bytesPerSecond: number | null): string {
  return bytesPerSecond === null ? "n/a" : `${formatBytes(bytesPerSecond)}/s`;
}

export function memoryPercent(snapshot: Snapshot): number | null {
  if (snapshot.memory_used_bytes === null || !snapshot.memory_total_bytes) return null;
  return (snapshot.memory_used_bytes / snapshot.memory_total_bytes) * 100;
}

export function formatTime(ms: number): string {
  return new Date(ms).toLocaleTimeString();
}

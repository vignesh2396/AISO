import { describe, expect, it } from "vitest";
import {
  formatBytes,
  formatPercent,
  formatRate,
  memoryPercent,
  type Snapshot,
} from "./api";

function snapshot(overrides: Partial<Snapshot> = {}): Snapshot {
  return {
    captured_at_ms: 0,
    cpu_usage_pct: null,
    memory_used_bytes: null,
    memory_total_bytes: null,
    disk_read_bytes_per_sec: null,
    disk_write_bytes_per_sec: null,
    battery_percent: null,
    power_source: null,
    thermal_celsius: null,
    top_processes: [],
    ...overrides,
  };
}

describe("formatBytes", () => {
  it("reports missing values as n/a", () => {
    expect(formatBytes(null)).toBe("n/a");
  });

  it("scales through binary units", () => {
    expect(formatBytes(512)).toBe("512.0 B");
    expect(formatBytes(1024)).toBe("1.0 KiB");
    expect(formatBytes(1024 * 1024 * 3)).toBe("3.0 MiB");
    expect(formatBytes(1024 ** 4 * 2)).toBe("2.0 TiB");
  });
});

describe("formatPercent", () => {
  it("rounds and handles missing values", () => {
    expect(formatPercent(null)).toBe("n/a");
    expect(formatPercent(12.6)).toBe("13%");
  });
});

describe("formatRate", () => {
  it("appends a per-second suffix", () => {
    expect(formatRate(null)).toBe("n/a");
    expect(formatRate(1024)).toBe("1.0 KiB/s");
  });
});

describe("memoryPercent", () => {
  it("is null when data is missing", () => {
    expect(memoryPercent(snapshot())).toBeNull();
    expect(memoryPercent(snapshot({ memory_used_bytes: 10 }))).toBeNull();
    expect(
      memoryPercent(snapshot({ memory_total_bytes: 0, memory_used_bytes: 0 })),
    ).toBeNull();
  });

  it("computes used over total", () => {
    expect(
      memoryPercent(snapshot({ memory_used_bytes: 512, memory_total_bytes: 1024 })),
    ).toBe(50);
  });
});

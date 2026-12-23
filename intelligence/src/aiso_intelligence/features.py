"""Canonical workload feature contract shared by Python and Rust.

Every feature is already normalized to [0, 1] so the training code and the
Rust runtime apply the exact same transformation. The formulas are mirrored
in ``crates/workload/src/features.rs`` and documented in
``docs/architecture/WORKLOAD_FEATURES.md``.

Do not reorder or rename a feature without retraining the model and bumping
``SCHEMA_VERSION`` in the exported JSON.
"""

from __future__ import annotations

import math

FEATURE_NAMES: list[str] = [
    "cpu_usage",
    "memory_pressure",
    "process_count",
    "top_process_cpu",
    "disk_activity",
    "on_battery",
    "battery_level",
    "thermal",
]

CATEGORIES: list[str] = [
    "idle",
    "browsing",
    "development",
    "office",
    "meeting",
    "gaming",
    "media",
    "background",
    "mixed",
]

# Upper bound used to normalize a process count.
MAX_PROCESSES = 200.0
# Upper bound used to normalize aggregate disk throughput (bytes per second).
MAX_DISK_BYTES_PER_SEC = 1_000_000_000.0


def normalize_cpu(cpu_pct: float | None) -> float:
    return 0.0 if cpu_pct is None else min(max(cpu_pct, 0.0), 100.0) / 100.0


def normalize_memory(used: int | None, total: int | None) -> float:
    if not used or not total or total <= 0:
        return 0.0
    return min(max(used / total, 0.0), 1.0)


def normalize_process_count(count: int) -> float:
    return min(max(count, 0) / MAX_PROCESSES, 1.0)


def normalize_top_process_cpu(cpu_pct: float | None) -> float:
    return 0.0 if cpu_pct is None else min(max(cpu_pct, 0.0), 100.0) / 100.0


def normalize_disk(read_bps: int | None, write_bps: int | None) -> float:
    total = (read_bps or 0) + (write_bps or 0)
    if total <= 0:
        return 0.0
    return min(math.log1p(total) / math.log1p(MAX_DISK_BYTES_PER_SEC), 1.0)


def normalize_on_battery(on_battery: bool | None) -> float:
    # Unknown power source is expressed as uncertainty, not as "AC".
    return 0.5 if on_battery is None else (1.0 if on_battery else 0.0)


def normalize_battery_level(percent: int | None) -> float:
    return 0.5 if percent is None else min(max(percent, 0), 100) / 100.0


def normalize_thermal(celsius: float | None) -> float:
    if celsius is None:
        return 0.5
    return min(max((celsius - 30.0) / 70.0, 0.0), 1.0)

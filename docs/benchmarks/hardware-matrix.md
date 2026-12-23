# Hardware Compatibility Matrix

AISO targets four representative hardware classes. Functional compatibility
is checked by automated tests; physical performance is measured only where
hardware actually exists.

| Class | Representative specs | Functional checks | Physical benchmark |
|-------|----------------------|--------------------|--------------------|
| A | 4 GB RAM, older dual-core | **simulated, passing** | pending hardware |
| B | 8 GB RAM, mid-range | **simulated, passing** | pending hardware |
| C | 16 GB RAM, modern | **simulated, passing** | **measured on the dev machine** (16 GB, 4-core i5-4570, Windows 10 19045) |
| D | 32 GB+, high-performance | **simulated, passing** | pending hardware |

Storage media (HDD / SATA SSD / NVMe) are **not characterized yet**; the dev
machine's media types are unknown and no storage benchmark was run. Do not
quote storage performance until measured.

## What "simulated, passing" means

`crates/aiso/tests/hardware_classes.rs` builds each class's specifications and
asserts that:

- class mapping follows the documented thresholds;
- low-memory hardware never receives the aggressive profile;
- high-performance hardware may use the aggressive profile for gaming on AC;
- thermal limits dominate every class;
- missing sensors still produce bounded features and a finite-confidence
  classification;
- sub-second sampling is rejected;
- a 4 GB-class snapshot persists and reloads unchanged;
- process tracking stays bounded.

This proves graceful degradation of the *logic*. It is **not** a physical
measurement and says nothing about speed on those machines.

## Measured: developer machine (Class C by RAM)

Collected with `scripts/collect-hardware-report.ps1 -DurationSeconds 12` on
2026-12-23, release build:

```
CPU:      Intel(R) Core(TM) i5-4570 CPU @ 3.20GHz (4 logical, 4 physical)
Memory:   15.9 GiB
OS:       Windows 10 (19045)
Arch:     x86_64
Disk:     C:\ (31.0 GiB free of 222.9 GiB)
Disk:     D:\ (875.0 GiB free of 931.5 GiB)
Disk:     XUBUNTU 24_ at E:\ (53.2 GiB free of 57.3 GiB, removable)
Disk:     Google Drive at G:\ (831.2 GiB free of 931.5 GiB)
Power:    AC | battery n/a | charging unknown
```

| Metric | Value |
|--------|-------|
| CPU (share of total, 4 logical cores) | 0.03% |
| Working set | 16.1 MiB |
| Peak working set | 16.7 MiB |
| Window | 12 s at a 5 s sampling interval |

Targets are < 1% idle CPU and < 100 MB core RSS. The measured values are well
inside them, but the window is short (12 s) and this is one machine: treat it
as preliminary, not a compliance certificate.

## Filling the pending cells

Run on each machine:

```powershell
git clone <repo>
cd <repo>
./scripts/collect-hardware-report.ps1 -DurationSeconds 300
```

Paste the output under a heading naming the class, CPU, RAM, storage type and
OS build. For VMs, label the result **VM** and keep it separate from physical
results.

## Rules

- A VM result is never a physical-hardware result.
- No performance claim without a measurement on named hardware.
- Overhead must be re-checked after major feature additions.

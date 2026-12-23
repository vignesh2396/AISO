# Slice 1 Benchmark: Observer Overhead

Preliminary engineering measurement. Not a substitute for the full
hardware-class matrix (Milestone 9).

```
date:        2026-12-23
build:       release (cargo build --release -p aiso)
command:     aiso watch --interval 5 --duration 30
hardware:    Intel Core i5-4570 @ 3.20 GHz (4 cores / 4 threads),
             15.9 GiB RAM, Windows 10 Pro 19045, x86_64 (developer machine)
conditions:  AC power, desktop workload, no battery present
window:      20 s of steady-state sampling every 5 s
method:      PowerShell process counters: CPU = delta TotalProcessorTime /
             elapsed wall time / logical processors; memory = WorkingSet64
             after the window; peak = PeakWorkingSet64
```

## Results

| Metric | Value | Target | Verdict |
|--------|-------|--------|---------|
| CPU (share of total machine) | 0.08 % | < 1 % | pass (this window) |
| Working set | 16.7 MiB | < 100 MB | pass (this window) |
| Peak working set | 17.3 MiB | < 100 MB | pass (this window) |

## Limitations

- 20-second window on a single physical machine; a 10-minute idle run is
  still required.
- The desktop UI (WebView2 process) is not included; only the core CLI.
- Debug builds are much slower; never quote them as product numbers.
- Older 4 GB hardware classes are not tested yet.

## Verdict

Preliminary pass on this hardware. The observer is lightweight in the
measured window; longer runs and more hardware classes remain pending.

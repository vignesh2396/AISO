# Benchmark Methodology

Rules for every performance claim in this repository.

## Before measuring

1. Record the original configuration (power plan, background load, plugged in
   or battery, thermal state).
2. Establish a baseline with the same workload and conditions.
3. Identify the workload (idle, browsing, compile, file copy, sustained CPU…).
4. Record hardware: CPU, RAM, storage type, GPU, Windows build.
5. Apply the candidate only in an authorized environment.

## Measuring

- Repeat each measurement at least 5 times; report mean, variability (std or
  IQR) and the number of trials.
- Alternate baseline and candidate runs to reduce drift.
- Note power source, battery level and thermal conditions.
- Include the optimizer's own overhead (CPU time and RSS) in every report.
- Check for regressions before accepting a strategy.

## Reporting

Every result block must contain:

```
strategy:        <id>
workload:        <what was running>
hardware:        <cpu / ram / storage / gpu / windows build>
conditions:      <ac / battery %, ambient, thermal>
trials:          <n>
baseline:        <mean ± sd>
candidate:       <mean ± sd>
delta:           <absolute and relative>
uncertainty:     <confidence interval or "insufficient data">
verdict:         <accept | reject | needs more data>
```

## Honesty rules

- Simulated, VM and physical-hardware results are labeled separately. VM
  benchmarks are never presented as physical hardware performance.
- Never invent numbers, never backfill a benchmark from a spec.
- If a measurement was not taken, write `not measured`.
- Preliminary engineering targets (<1% idle CPU, <100 MB RSS, 5 s sampling)
  are goals until measured on reference hardware.

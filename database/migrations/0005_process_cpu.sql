-- 0005: busiest process CPU observed with a telemetry sample.
--
-- `process_samples` keeps only the top memory consumers, so the workload
-- classifier cannot derive the real maximum CPU from it.

ALTER TABLE telemetry_samples ADD COLUMN max_process_cpu_pct REAL;

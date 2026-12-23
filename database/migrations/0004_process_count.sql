-- 0004: total process count observed with a telemetry sample.
--
-- `process_samples` keeps only a bounded top list; the workload classifier
-- needs the real count for its normalized `process_count` feature.

ALTER TABLE telemetry_samples ADD COLUMN process_count INTEGER;

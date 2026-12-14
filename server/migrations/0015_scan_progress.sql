-- How far through the listing a scan has got. files_read only counts what had changed.
ALTER TABLE scan_runs ADD COLUMN files_checked integer NOT NULL DEFAULT 0;

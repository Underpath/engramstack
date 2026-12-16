-- When all of an artist's releases were last read. In between, only what is new is asked for.
ALTER TABLE artists ADD COLUMN full_at timestamptz;
UPDATE artists a SET full_at = a.fetched_at
WHERE a.release_count IS NOT NULL AND a.fetched_at IS NOT NULL
  AND (SELECT count(*) FROM artist_release_groups x WHERE x.artist_id = a.id) >= a.release_count;

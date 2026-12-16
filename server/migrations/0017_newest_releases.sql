-- Artists with too many releases were left with none listed. They now list the newest.
INSERT INTO jobs (kind, ref, priority)
SELECT 'artist', id::text, 40 FROM artists WHERE release_count > 50 AND mbid IS NOT NULL
ON CONFLICT DO NOTHING;

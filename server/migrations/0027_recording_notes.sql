-- MusicBrainz's note on a recording, such as "demo" or "live", shown beside an upgrade's new tracks.
ALTER TABLE mb_tracks ADD COLUMN note text;

-- Track lists already stored have none, so read the editions of owned albums again, at low priority.
INSERT INTO jobs (kind, ref, priority)
SELECT DISTINCT 'editions', g.id, 40
FROM mb_release_groups g JOIN album_matches m ON m.release_group_id = g.id
WHERE g.editions_fetched_at IS NOT NULL
ON CONFLICT DO NOTHING;

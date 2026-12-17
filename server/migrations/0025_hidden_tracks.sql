-- Hidden tracks before the first one were not stored, and without them they would be sorted as
-- extras. The releases that albums are matched to are read again.
INSERT INTO jobs (kind, ref, priority)
SELECT DISTINCT 'details', release_id, 30 FROM album_matches
WHERE state = 'matched' AND release_id IS NOT NULL
ON CONFLICT DO NOTHING;
-- Where the edition is not known, every edition of the group is read again. Their tracks are
-- dropped first, as stored tracks are otherwise left as they are.
DELETE FROM mb_tracks WHERE release_id IN (
  SELECT r.id FROM mb_releases r JOIN album_matches m ON m.release_group_id = r.release_group_id
  WHERE m.state = 'matched' AND m.release_id IS NULL);
INSERT INTO jobs (kind, ref, priority)
SELECT DISTINCT 'editions', release_group_id, 30 FROM album_matches
WHERE state = 'matched' AND release_id IS NULL AND release_group_id IS NOT NULL
ON CONFLICT DO NOTHING;

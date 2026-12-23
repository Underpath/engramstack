-- An unowned album that someone listened to and decided against. It stays on the artist's page.
ALTER TABLE release_group_state ADD COLUMN set_aside boolean NOT NULL DEFAULT false;

-- Artists a person has set aside: at least one album set aside, and nothing owned. Nobody presses
-- a button for it. What else is wished for or listened to does not matter: only the person's own
-- "Follow new releases" switch brings such an artist back.
CREATE VIEW set_aside_artists AS
SELECT DISTINCT s.user_id, x.artist_id
FROM release_group_state s
  JOIN artist_release_groups x ON x.release_group_id = s.release_group_id
WHERE s.set_aside
  AND NOT EXISTS (
    SELECT 1 FROM release_group_state t
      JOIN artist_release_groups y ON y.release_group_id = t.release_group_id
    WHERE t.user_id = s.user_id AND y.artist_id = x.artist_id AND t.held IS NOT NULL)
  AND NOT EXISTS (
    SELECT 1 FROM album_artists aa
      JOIN albums a ON a.id = aa.album_id AND a.missing_since IS NULL
      JOIN library_members lm ON lm.library_id = a.library_id AND lm.user_id = s.user_id
    WHERE aa.artist_id = x.artist_id);

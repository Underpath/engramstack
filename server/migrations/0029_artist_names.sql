-- An artist can be tagged under more than one name, after a rename or when a name is spelled
-- differently. Each album keeps the name it is tagged with, and the artist is shown under the name
-- on the newest album, unless somebody has chosen another.
ALTER TABLE albums ADD COLUMN artist_name text;
ALTER TABLE artists
    -- The name somebody chose: one on an album or one MusicBrainz knows. Empty means the newest album's.
    ADD COLUMN name_choice text,
    -- What MusicBrainz calls them, and the other names it lists.
    ADD COLUMN mb_name text,
    ADD COLUMN aliases jsonb NOT NULL DEFAULT '[]';

UPDATE albums a SET artist_name = coalesce(
    (SELECT f.album_artist FROM files f WHERE f.album_id = a.id AND f.album_artist IS NOT NULL
     GROUP BY f.album_artist ORDER BY count(*) DESC, f.album_artist LIMIT 1),
    (SELECT ar.name FROM artists ar WHERE ar.id = a.album_artist_id));

-- Names are settled when albums are grouped, which every library does again once.
UPDATE libraries SET needs_regroup = true;

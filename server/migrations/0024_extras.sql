-- Extras are files kept with an album that are not its tracks: videos beside it, and songs that
-- are not on the release it is matched to.
ALTER TABLE files
  ADD video boolean NOT NULL DEFAULT false,
  -- For a video: numbered like a track, and tagged as being of an album.
  ADD numbered boolean NOT NULL DEFAULT false,
  ADD tagged boolean NOT NULL DEFAULT true,
  -- What the app worked out, and what a person said, which wins.
  ADD extra boolean NOT NULL DEFAULT false,
  ADD moved boolean;
ALTER TABLE files ADD is_extra boolean GENERATED ALWAYS AS (coalesce(moved, extra)) STORED;
-- Albums matched before this have not had their songs sorted.
ALTER TABLE album_matches ADD extras_sorted boolean NOT NULL DEFAULT false;
-- Videos have to be read again to be known as videos.
UPDATE files SET mtime_ns = -1 WHERE lower(rel_path) LIKE '%.mp4';

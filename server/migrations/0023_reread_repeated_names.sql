-- A name written under two tag names was read as the name said twice. Files where that shows
-- are read again on the next scan.
UPDATE files SET mtime_ns = -1
WHERE EXISTS (
  SELECT 1 FROM unnest(ARRAY[artist, album_artist, composer, release_type]) v
  WHERE (SELECT count(*) > count(DISTINCT lower(part)) FROM unnest(string_to_array(v, ', ')) part));

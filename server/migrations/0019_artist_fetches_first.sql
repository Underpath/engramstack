-- Fetching the releases of an artist that has many waited behind every other lookup. Their
-- pages are empty until it is done, so it goes before the tracks and editions of albums.
UPDATE jobs SET priority = 25
WHERE kind = 'artist' AND ref IN (SELECT id::text FROM artists WHERE release_count > 50);

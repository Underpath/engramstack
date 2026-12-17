-- Without an edition there is no track list to judge a song against, so none are extras.
UPDATE files f SET extra = false
FROM album_matches m
WHERE m.album_id = f.album_id AND m.release_id IS NULL AND f.extra AND NOT f.video;
UPDATE album_matches SET extras_sorted = false WHERE state = 'matched' AND release_id IS NULL;

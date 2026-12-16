-- Tracks with their tags left out now join the album in their folder, so albums are grouped again.
UPDATE libraries SET needs_regroup = true;

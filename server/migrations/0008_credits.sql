-- An album credited to several artists belongs to each of them.
--
-- albums.album_artist_id stays what the files say, and is the line shown under the cover.
-- album_artists is who the album is filed under: that artist, or everyone MusicBrainz credits
-- once the album is matched to a release naming more than one.

-- [{"id": MusicBrainz artist ID, "name": ...}] in credit order.
ALTER TABLE mb_releases ADD COLUMN credits jsonb NOT NULL DEFAULT '[]';

CREATE TABLE album_artists (
    album_id  bigint NOT NULL REFERENCES albums ON DELETE CASCADE,
    artist_id bigint NOT NULL REFERENCES artists,
    position  integer NOT NULL,
    PRIMARY KEY (album_id, artist_id)
);
CREATE INDEX album_artists_artist ON album_artists (artist_id);

CREATE FUNCTION credit_album(album bigint) RETURNS void LANGUAGE plpgsql AS $$
DECLARE
    named  jsonb;
    credit record;
    who    bigint;
    key    text;
BEGIN
    -- "Various Artists" and "[unknown]" are not people to file anything under.
    SELECT coalesce(jsonb_agg(c.value ORDER BY c.nth), '[]') INTO named
    FROM album_matches m
      JOIN mb_releases r ON r.id = m.release_id
      CROSS JOIN jsonb_array_elements(r.credits) WITH ORDINALITY c(value, nth)
    WHERE m.album_id = album AND c.value->>'name' <> ''
      AND c.value->>'id' NOT IN ('89ad4ac3-39f7-470e-963a-56509c546377',
                                 '125ec42a-7229-4250-afc5-e057484327fe');

    DELETE FROM album_artists WHERE album_id = album;
    IF (SELECT count(DISTINCT v->>'id') FROM jsonb_array_elements(named) v) < 2 THEN
        INSERT INTO album_artists SELECT id, album_artist_id, 0 FROM albums WHERE id = album;
        RETURN;
    END IF;

    FOR credit IN
        SELECT v.value->>'id' AS mbid, v.value->>'name' AS name, v.nth
        FROM jsonb_array_elements(named) WITH ORDINALITY v(value, nth) ORDER BY v.nth
    LOOP
        -- The same rules as the scanner's: an artist known only by name gains the ID.
        key := lower(btrim(regexp_replace(credit.name, '\s+', ' ', 'g')));
        SELECT id INTO who FROM artists WHERE mbid = credit.mbid;
        IF who IS NULL THEN
            UPDATE artists SET mbid = credit.mbid
            WHERE id = (SELECT id FROM artists WHERE name_key = key AND mbid IS NULL
                        ORDER BY id LIMIT 1)
            RETURNING id INTO who;
        END IF;
        IF who IS NULL THEN
            INSERT INTO artists (name, sort_name, name_key, mbid)
            VALUES (credit.name, regexp_replace(key, '^the ', ''), key, credit.mbid)
            RETURNING id INTO who;
        END IF;
        INSERT INTO album_artists VALUES (album, who, credit.nth)
        ON CONFLICT DO NOTHING;
    END LOOP;
END $$;

CREATE FUNCTION credit_changed_album() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM credit_album(NEW.id);
    RETURN NULL;
END $$;
CREATE TRIGGER albums_credit AFTER INSERT OR UPDATE OF album_artist_id ON albums
    FOR EACH ROW EXECUTE FUNCTION credit_changed_album();

CREATE FUNCTION credit_changed_match() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM credit_album(NEW.album_id);
    RETURN NULL;
END $$;
CREATE TRIGGER album_matches_credit AFTER INSERT OR UPDATE OF release_id ON album_matches
    FOR EACH ROW EXECUTE FUNCTION credit_changed_match();

INSERT INTO album_artists SELECT id, album_artist_id, 0 FROM albums;

-- Releases stored before this do not list their credits. Albums whose artist was never
-- identified are the ones that may have several, so they are matched again.
UPDATE album_matches m SET state = 'pending',
    wanted_release = CASE WHEN m.source = 'manual' THEN m.release_id ELSE m.wanted_release END
FROM albums a JOIN artists ar ON ar.id = a.album_artist_id
WHERE a.id = m.album_id AND m.state = 'matched' AND ar.mbid IS NULL;
INSERT INTO jobs (kind, ref, priority)
SELECT 'match', album_id::text, 10 FROM album_matches WHERE state = 'pending'
ON CONFLICT DO NOTHING;

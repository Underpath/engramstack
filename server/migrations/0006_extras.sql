ALTER TABLE mb_releases ADD links jsonb NOT NULL DEFAULT '[]';

-- Owned other than as files, and whether to suggest upgrades for this one release group.
ALTER TABLE release_group_state
    ADD held     text CHECK (held IN ('vinyl', 'cd', 'cassette', 'other')),
    ADD upgrades boolean;

CREATE TABLE dismissed_editions (
    user_id    bigint NOT NULL REFERENCES users ON DELETE CASCADE,
    release_id text NOT NULL REFERENCES mb_releases ON DELETE CASCADE,
    PRIMARY KEY (user_id, release_id)
);

ALTER TABLE user_settings ADD cover_order text NOT NULL DEFAULT 'disk'
    CHECK (cover_order IN ('disk', 'online', 'largest'));

-- Other covers found for an album, and what each person picked.
ALTER TABLE album_matches ADD options_found_at timestamptz;
CREATE TABLE cover_options (
    album_id bigint NOT NULL REFERENCES albums ON DELETE CASCADE,
    image_id bigint NOT NULL REFERENCES images,
    label    text NOT NULL,
    PRIMARY KEY (album_id, image_id)
);
CREATE INDEX cover_options_image ON cover_options (image_id);
CREATE TABLE cover_choices (
    user_id  bigint NOT NULL REFERENCES users ON DELETE CASCADE,
    album_id bigint NOT NULL REFERENCES albums ON DELETE CASCADE,
    image_id bigint NOT NULL REFERENCES images,
    PRIMARY KEY (user_id, album_id)
);
CREATE INDEX cover_choices_image ON cover_choices (image_id);

-- The cover one person sees for an album: their pick, or else their preferred source.
CREATE FUNCTION cover_for(p_user bigint, p_album bigint, p_disk bigint, p_online bigint)
RETURNS bigint LANGUAGE sql STABLE AS $$
    SELECT coalesce(
        (SELECT image_id FROM cover_choices WHERE user_id = p_user AND album_id = p_album),
        CASE coalesce((SELECT cover_order FROM user_settings WHERE user_id = p_user), 'disk')
            WHEN 'online' THEN coalesce(p_online, p_disk)
            WHEN 'largest' THEN CASE
                WHEN (SELECT width::bigint * height FROM images WHERE id = p_online)
                     > coalesce((SELECT width::bigint * height FROM images WHERE id = p_disk), 0)
                THEN p_online ELSE coalesce(p_disk, p_online) END
            ELSE coalesce(p_disk, p_online)
        END)
$$;

ALTER TABLE jobs DROP CONSTRAINT jobs_kind_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_kind_check
    CHECK (kind IN ('match', 'editions', 'cover', 'artist', 'rgcover', 'options'));

-- Editions were listed without their tracks, which upgrade suggestions need.
UPDATE mb_release_groups SET editions_fetched_at = NULL;
INSERT INTO jobs (kind, ref, priority)
    SELECT DISTINCT 'editions', r.release_group_id, 30
    FROM album_matches m JOIN mb_releases r ON r.id = m.release_id
    ON CONFLICT DO NOTHING;

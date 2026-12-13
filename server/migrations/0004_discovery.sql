-- What MusicBrainz says about an artist, filled in by a background job.
ALTER TABLE artists
    ADD kind          text,
    ADD country       text,
    ADD began         text,
    ADD ended         text,
    ADD disbanded     boolean NOT NULL DEFAULT false,
    ADD links         jsonb NOT NULL DEFAULT '[]',
    ADD fetched_at    timestamptz,
    ADD release_count integer;

ALTER TABLE mb_release_groups
    ADD cover_id         bigint REFERENCES images,
    ADD cover_checked_at timestamptz;
CREATE INDEX mb_release_groups_cover ON mb_release_groups (cover_id);

CREATE TABLE artist_release_groups (
    artist_id        bigint NOT NULL REFERENCES artists ON DELETE CASCADE,
    release_group_id text NOT NULL REFERENCES mb_release_groups ON DELETE CASCADE,
    PRIMARY KEY (artist_id, release_group_id)
);
CREATE INDEX artist_release_groups_group ON artist_release_groups (release_group_id);

-- One row per person and tracked artist: when tracking began, and what they override.
CREATE TABLE user_artists (
    user_id   bigint NOT NULL REFERENCES users ON DELETE CASCADE,
    artist_id bigint NOT NULL REFERENCES artists ON DELETE CASCADE,
    since     date NOT NULL DEFAULT current_date,
    settings  jsonb NOT NULL DEFAULT '{}',
    PRIMARY KEY (user_id, artist_id)
);

CREATE TABLE user_settings (
    user_id  bigint PRIMARY KEY REFERENCES users ON DELETE CASCADE,
    settings jsonb NOT NULL DEFAULT '{}'
);

CREATE TABLE statuses (
    id      bigserial PRIMARY KEY,
    user_id bigint NOT NULL REFERENCES users ON DELETE CASCADE,
    name    text NOT NULL,
    builtin text CHECK (builtin IN ('unlistened', 'listened'))
);
CREATE UNIQUE INDEX statuses_name ON statuses (user_id, lower(name));
CREATE UNIQUE INDEX statuses_builtin ON statuses (user_id, builtin);

CREATE FUNCTION default_statuses() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO statuses (user_id, name, builtin)
    VALUES (NEW.id, 'Unlistened', 'unlistened'), (NEW.id, 'Listened', 'listened');
    RETURN NEW;
END $$;
CREATE TRIGGER users_statuses AFTER INSERT ON users
    FOR EACH ROW EXECUTE FUNCTION default_statuses();
INSERT INTO statuses (user_id, name, builtin)
    SELECT u.id, s.name, s.builtin FROM users u,
        (VALUES ('Unlistened', 'unlistened'), ('Listened', 'listened')) AS s (name, builtin);

-- What a person has said about a release group. Ownership is computed, never stored here.
CREATE TABLE release_group_state (
    user_id          bigint NOT NULL REFERENCES users ON DELETE CASCADE,
    release_group_id text NOT NULL REFERENCES mb_release_groups,
    status_id        bigint REFERENCES statuses ON DELETE SET NULL,
    wishlisted       boolean NOT NULL DEFAULT false,
    -- Wishing for something already owned is deliberate, so it is not cleared automatically.
    wished_owned     boolean NOT NULL DEFAULT false,
    PRIMARY KEY (user_id, release_group_id)
);

CREATE TABLE state_events (
    id               bigserial PRIMARY KEY,
    user_id          bigint NOT NULL REFERENCES users ON DELETE CASCADE,
    release_group_id text NOT NULL REFERENCES mb_release_groups,
    at               timestamptz NOT NULL DEFAULT now(),
    what             text NOT NULL,
    note             text
);
CREATE INDEX state_events_of ON state_events (user_id, release_group_id, id);

ALTER TABLE jobs DROP CONSTRAINT jobs_kind_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_kind_check
    CHECK (kind IN ('match', 'editions', 'cover', 'artist', 'rgcover'));

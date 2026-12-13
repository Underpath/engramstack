-- Catalogue data from MusicBrainz, shared by everyone. IDs are MusicBrainz IDs.
CREATE TABLE mb_release_groups (
    id                  text PRIMARY KEY,
    title               text NOT NULL,
    artist_credit       text NOT NULL,
    primary_type        text,
    secondary_types     text[] NOT NULL DEFAULT '{}',
    first_release_date  text,
    editions_fetched_at timestamptz
);

CREATE TABLE mb_releases (
    id               text PRIMARY KEY,
    release_group_id text NOT NULL REFERENCES mb_release_groups ON DELETE CASCADE,
    title            text NOT NULL,
    artist_credit    text NOT NULL,
    date             text,
    country          text,
    status           text,
    disambiguation   text,
    format           text,
    track_count      integer NOT NULL
);
CREATE INDEX mb_releases_group ON mb_releases (release_group_id);

CREATE TABLE mb_tracks (
    release_id   text NOT NULL REFERENCES mb_releases ON DELETE CASCADE,
    medium       integer NOT NULL,
    position     integer NOT NULL,
    recording_id text,
    title        text NOT NULL,
    length_ms    bigint,
    composers    text,
    PRIMARY KEY (release_id, medium, position)
);
CREATE INDEX mb_tracks_composers ON mb_tracks USING gin (composers gin_trgm_ops);

-- How each local album relates to MusicBrainz.
CREATE TABLE album_matches (
    album_id         bigint PRIMARY KEY REFERENCES albums ON DELETE CASCADE,
    state            text NOT NULL DEFAULT 'pending'
                     CHECK (state IN ('pending', 'matched', 'review', 'unmatched', 'rejected')),
    source           text CHECK (source IN ('tags', 'search', 'manual')),
    release_id       text REFERENCES mb_releases,
    wanted_release   text,
    candidates       jsonb NOT NULL DEFAULT '[]',
    note             text,
    track_count      integer NOT NULL DEFAULT 0,
    -- An online cover, used when the files and folder have none.
    cover_id         bigint REFERENCES images,
    cover_checked_at timestamptz,
    -- Raised by every decision a person makes, so a job already running cannot undo it.
    rev              integer NOT NULL DEFAULT 0
);
CREATE INDEX album_matches_state ON album_matches (state);
CREATE INDEX album_matches_cover ON album_matches (cover_id);

-- Work waiting for the online services. It survives restarts.
CREATE TABLE jobs (
    id         bigserial PRIMARY KEY,
    kind       text NOT NULL CHECK (kind IN ('match', 'editions', 'cover')),
    ref        text NOT NULL,
    priority   integer NOT NULL,
    run_after  timestamptz NOT NULL DEFAULT now(),
    attempts   integer NOT NULL DEFAULT 0,
    last_error text,
    rev        integer NOT NULL DEFAULT 0,
    UNIQUE (kind, ref)
);
CREATE INDEX jobs_next ON jobs (priority, run_after, id);

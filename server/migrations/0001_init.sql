CREATE EXTENSION IF NOT EXISTS pg_trgm;

CREATE TABLE users (
    id            bigserial PRIMARY KEY,
    username      text NOT NULL,
    password_hash text NOT NULL,
    is_admin      boolean NOT NULL DEFAULT false,
    created_at    timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX users_username ON users (lower(username));

CREATE TABLE sessions (
    token_hash bytea PRIMARY KEY,
    user_id    bigint NOT NULL REFERENCES users ON DELETE CASCADE,
    expires_at timestamptz NOT NULL
);

CREATE TABLE instance_settings (
    id                    boolean PRIMARY KEY DEFAULT true CHECK (id),
    max_image_side        integer NOT NULL DEFAULT 5000,
    max_image_bytes       bigint  NOT NULL DEFAULT 5242880,
    scan_interval_minutes integer NOT NULL DEFAULT 360,
    max_vanished_percent  integer NOT NULL DEFAULT 20
);
INSERT INTO instance_settings DEFAULT VALUES;

CREATE TABLE libraries (
    id         bigserial PRIMARY KEY,
    name       text NOT NULL,
    path       text NOT NULL UNIQUE,
    -- Set while files have changed but albums have not been rebuilt yet.
    needs_regroup boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE library_members (
    library_id bigint NOT NULL REFERENCES libraries ON DELETE CASCADE,
    user_id    bigint NOT NULL REFERENCES users ON DELETE CASCADE,
    PRIMARY KEY (library_id, user_id)
);

CREATE TABLE scan_runs (
    id           bigserial PRIMARY KEY,
    library_id   bigint NOT NULL REFERENCES libraries ON DELETE CASCADE,
    status       text NOT NULL DEFAULT 'queued'
                 CHECK (status IN ('queued', 'running', 'done', 'aborted', 'failed')),
    force        boolean NOT NULL DEFAULT false,
    requested_at timestamptz NOT NULL DEFAULT now(),
    started_at   timestamptz,
    finished_at  timestamptz,
    files_seen   integer NOT NULL DEFAULT 0,
    files_read   integer NOT NULL DEFAULT 0,
    files_removed integer NOT NULL DEFAULT 0,
    message      text,
    skipped      text[] NOT NULL DEFAULT '{}'
);
CREATE INDEX scan_runs_library ON scan_runs (library_id, id DESC);
CREATE UNIQUE INDEX scan_runs_one_queued ON scan_runs (library_id) WHERE status = 'queued';

CREATE TABLE images (
    id         bigserial PRIMARY KEY,
    sha256     text NOT NULL UNIQUE,
    width      integer NOT NULL,
    height     integer NOT NULL,
    color      text NOT NULL
);

CREATE TABLE artists (
    id        bigserial PRIMARY KEY,
    name      text NOT NULL,
    sort_name text NOT NULL,
    name_key  text NOT NULL,
    mbid      text UNIQUE
);
CREATE INDEX artists_name_key ON artists (name_key);
CREATE INDEX artists_name_trgm ON artists USING gin (name gin_trgm_ops);

CREATE TABLE albums (
    id                 bigserial PRIMARY KEY,
    library_id         bigint NOT NULL REFERENCES libraries ON DELETE CASCADE,
    album_key          text NOT NULL,
    title              text NOT NULL,
    album_artist_id    bigint NOT NULL REFERENCES artists,
    year               integer,
    release_mbid       text,
    release_group_mbid text,
    release_type       text,
    cover_id           bigint REFERENCES images,
    missing_since      timestamptz,
    added_at           timestamptz NOT NULL DEFAULT now(),
    UNIQUE (library_id, album_key)
);
CREATE INDEX albums_artist ON albums (album_artist_id);
CREATE INDEX albums_cover ON albums (cover_id);
CREATE INDEX albums_title_trgm ON albums USING gin (title gin_trgm_ops);

CREATE TABLE files (
    id                bigserial PRIMARY KEY,
    library_id        bigint NOT NULL REFERENCES libraries ON DELETE CASCADE,
    rel_path          text NOT NULL,
    size              bigint NOT NULL,
    mtime_ns          bigint NOT NULL,
    error             text,
    album_id          bigint REFERENCES albums ON DELETE SET NULL,
    album_key         text,
    album_title       text,
    album_artist      text,
    album_artist_mbid text,
    title             text,
    artist            text,
    composer          text,
    track_no          integer,
    disc_no           integer,
    year              integer,
    duration_ms       bigint,
    format            text,
    release_mbid      text,
    release_group_mbid text,
    recording_mbid    text,
    release_type      text,
    compilation       boolean NOT NULL DEFAULT false,
    image_id          bigint REFERENCES images,
    cover_error       text,
    UNIQUE (library_id, rel_path)
);
CREATE INDEX files_album ON files (album_id);

-- Cover images that sit next to the audio files.
CREATE TABLE cover_files (
    library_id bigint NOT NULL REFERENCES libraries ON DELETE CASCADE,
    rel_path   text NOT NULL,
    size       bigint NOT NULL,
    mtime_ns   bigint NOT NULL,
    image_id   bigint REFERENCES images,
    error      text,
    PRIMARY KEY (library_id, rel_path)
);

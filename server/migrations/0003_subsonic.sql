-- A library is a folder in the share, or one person's account on a Subsonic server.
ALTER TABLE libraries
    ADD kind     text NOT NULL DEFAULT 'folder' CHECK (kind IN ('folder', 'subsonic')),
    ADD owner_id bigint REFERENCES users ON DELETE CASCADE,
    ADD url      text,
    ADD username text,
    -- Encrypted: Subsonic needs the password itself to sign each request.
    ADD password bytea;
ALTER TABLE libraries ALTER COLUMN path DROP NOT NULL;
ALTER TABLE libraries ADD CONSTRAINT libraries_source CHECK (
    (kind = 'folder' AND path IS NOT NULL)
    OR (kind = 'subsonic' AND owner_id IS NOT NULL AND url IS NOT NULL
        AND username IS NOT NULL AND password IS NOT NULL)
);

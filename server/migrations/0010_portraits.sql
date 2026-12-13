-- A photo of each artist, from Wikimedia Commons by way of their Wikidata entry.
ALTER TABLE artists
    ADD portrait_id         bigint REFERENCES images,
    ADD portrait_checked_at timestamptz,
    -- Who to credit, and the picture's page on Commons. Its licence asks for both.
    ADD portrait_credit     text,
    ADD portrait_page       text;

ALTER TABLE jobs DROP CONSTRAINT jobs_kind_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_kind_check CHECK
    (kind IN ('match', 'editions', 'cover', 'artist', 'rgcover', 'options', 'portrait'));

-- Artists already looked up.
INSERT INTO jobs (kind, ref, priority)
SELECT 'portrait', id::text, 22 FROM artists WHERE fetched_at IS NOT NULL
ON CONFLICT DO NOTHING;

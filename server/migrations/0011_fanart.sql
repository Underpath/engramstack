-- Artist pictures now come from fanart.tv, with TheAudioDB where it has none.
ALTER TABLE instance_settings ADD COLUMN fanart_key bytea;

UPDATE artists SET portrait_id = NULL, portrait_credit = NULL, portrait_page = NULL,
                   portrait_checked_at = NULL;
INSERT INTO jobs (kind, ref, priority)
    SELECT 'portrait', id::text, 22 FROM artists
    WHERE mbid IS NOT NULL AND fetched_at IS NOT NULL
    ON CONFLICT DO NOTHING;

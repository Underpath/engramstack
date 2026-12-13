-- Albums matched in batches have their tracks and credits looked up afterwards.
ALTER TABLE jobs DROP CONSTRAINT jobs_kind_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_kind_check
    CHECK (kind IN ('match', 'details', 'editions', 'cover', 'artist', 'rgcover', 'options', 'portrait'));

-- An album is matched to a release group, and to one of its editions only when that is known.
-- A person may say an album is that of a release group when none of its editions has the same
-- tracks, so the group is kept apart from the edition.
ALTER TABLE album_matches ADD release_group_id text REFERENCES mb_release_groups;
-- Set by a decision to use the group alone, so the edition that was looked up is not kept.
ALTER TABLE album_matches ADD group_only boolean NOT NULL DEFAULT false;
UPDATE album_matches m SET release_group_id = r.release_group_id
FROM mb_releases r WHERE r.id = m.release_id;
CREATE INDEX album_matches_group ON album_matches (release_group_id);

-- Choosing an edition sets its group.
CREATE FUNCTION match_group() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.release_id IS NOT NULL THEN
        NEW.release_group_id := (SELECT release_group_id FROM mb_releases WHERE id = NEW.release_id);
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER album_matches_group BEFORE INSERT OR UPDATE OF release_id ON album_matches
    FOR EACH ROW EXECUTE FUNCTION match_group();

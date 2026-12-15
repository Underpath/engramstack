-- Set when someone stops tracking a release, so that it is not marked for them again.
ALTER TABLE release_group_state ADD COLUMN untracked boolean NOT NULL DEFAULT false;

-- Digital is a way of owning a release too, for one bought but not in any library.
ALTER TABLE release_group_state DROP CONSTRAINT release_group_state_held_check;
ALTER TABLE release_group_state ADD CONSTRAINT release_group_state_held_check
    CHECK (held IN ('digital', 'vinyl', 'cd', 'cassette', 'other'));

-- Fuller editions are no longer dismissed one by one: the check is on or off for a release.
DROP TABLE dismissed_editions;

-- An artist someone added by name stays, whether or not any album is by them.
ALTER TABLE user_artists ADD added boolean NOT NULL DEFAULT false;

-- "Follow all": everything an artist has put out counts as new for this person, not only what
-- comes out after `since`. It does not make old releases worth a notification.
ALTER TABLE user_artists ADD COLUMN backlog boolean NOT NULL DEFAULT false;

-- Releases each person has been due to hear about. This is what their feed lists, and what
-- keeps anything from being sent twice.
CREATE TABLE notifications (
    user_id          bigint NOT NULL REFERENCES users ON DELETE CASCADE,
    release_group_id text NOT NULL REFERENCES mb_release_groups,
    found_at         timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, release_group_id)
);

CREATE TABLE notification_channels (
    id           bigserial PRIMARY KEY,
    user_id      bigint NOT NULL REFERENCES users ON DELETE CASCADE,
    kind         text NOT NULL CHECK (kind IN ('ntfy', 'discord', 'webhook')),
    -- Sealed: a webhook address is itself the permission to post to it.
    url          bytea NOT NULL,
    token        bytea,
    host         text NOT NULL,
    link_base    text NOT NULL,
    created_at   timestamptz NOT NULL DEFAULT now(),
    last_sent_at timestamptz,
    failures     integer NOT NULL DEFAULT 0,
    next_attempt timestamptz NOT NULL DEFAULT now(),
    last_error   text
);

CREATE TABLE deliveries (
    channel_id       bigint NOT NULL REFERENCES notification_channels ON DELETE CASCADE,
    release_group_id text NOT NULL,
    sent_at          timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (channel_id, release_group_id)
);

CREATE TABLE feeds (
    user_id    bigint PRIMARY KEY REFERENCES users ON DELETE CASCADE,
    token_hash bytea NOT NULL UNIQUE,
    token      bytea NOT NULL,
    link_base  text NOT NULL
);

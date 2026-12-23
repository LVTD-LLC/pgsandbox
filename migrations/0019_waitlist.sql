-- People asking for access while sign-up is by invitation. One row per email.
-- An invitation stores only the SHA-256 of its token, as with sessions and API keys.
CREATE TABLE waitlist_entries (
    id          uuid        PRIMARY KEY,
    email       text        NOT NULL UNIQUE,
    -- What they plan to use the product for, in their own words. Optional.
    use_case    text        NOT NULL DEFAULT '',
    created_at  timestamptz NOT NULL DEFAULT now(),
    invite_hash bytea       UNIQUE,
    invited_at  timestamptz
);

CREATE INDEX waitlist_entries_created_at_idx ON waitlist_entries (created_at DESC);

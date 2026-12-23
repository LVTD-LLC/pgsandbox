-- Brute-force protection: fixed-window failure counters (app_core::rate_limit).
-- `bucket` is a rule name plus the SHA-256 of what it counts (an email, an
-- address); no email or address is stored. Ended windows are purged hourly.
CREATE TABLE rate_limits (
    bucket       text        NOT NULL,
    window_start timestamptz NOT NULL,
    hits         integer     NOT NULL DEFAULT 1,
    expires_at   timestamptz NOT NULL,
    PRIMARY KEY (bucket, window_start)
);

CREATE INDEX rate_limits_expires_at ON rate_limits (expires_at);

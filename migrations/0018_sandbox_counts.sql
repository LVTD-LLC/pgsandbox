CREATE TABLE sandbox_counts (day date PRIMARY KEY, created bigint NOT NULL CHECK (created > 0));

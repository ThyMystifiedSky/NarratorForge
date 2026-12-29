-- Computers that lend their GPU to this server. Only a SHA-256 of each node's token is kept;
-- the token itself is shown once, when the node is added.
CREATE TABLE gpu_nodes (
    id           TEXT PRIMARY KEY,
    name         TEXT NOT NULL UNIQUE COLLATE NOCASE,
    token_sha256 TEXT NOT NULL UNIQUE,
    created_at   INTEGER NOT NULL,
    last_seen_at INTEGER
) STRICT;

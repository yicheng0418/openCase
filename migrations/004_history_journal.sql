-- Synthetic history batches: current metadata only, not historical raw text.
CREATE TABLE history_batch (
    id TEXT PRIMARY KEY NOT NULL,
    generation TEXT NOT NULL UNIQUE CHECK(length(generation)=32),
    revision INTEGER NOT NULL CHECK(revision>=1),
    created_at INTEGER NOT NULL CHECK(created_at>=0),
    expires_at INTEGER NOT NULL CHECK(expires_at>created_at),
    payload TEXT NOT NULL CHECK(json_valid(payload))
);
PRAGMA user_version=4;

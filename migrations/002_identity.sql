-- A cursor cannot match a newly created case with a reused ID.
-- The identity is deleted with the case, not retained in a tombstone.
CREATE TABLE case_identity (
    case_id TEXT PRIMARY KEY NOT NULL REFERENCES case_state(id) ON DELETE CASCADE,
    generation TEXT NOT NULL UNIQUE CHECK(length(generation)=32)
);
INSERT INTO case_identity(case_id,generation)
SELECT id,lower(hex(randomblob(16))) FROM case_state;
PRAGMA user_version = 2;

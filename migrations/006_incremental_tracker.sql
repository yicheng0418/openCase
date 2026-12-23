-- Incremental observations retain fingerprints and source references only.
-- Raw documents, titles, statements, personal dossiers and fetch credentials are never stored.
CREATE TABLE material_tracker_meta (
    id INTEGER PRIMARY KEY CHECK(id=1),
    generation TEXT NOT NULL UNIQUE CHECK(length(generation)=32),
    revision INTEGER NOT NULL CHECK(revision>=1),
    history_floor INTEGER NOT NULL DEFAULT 1 CHECK(history_floor>=1 AND history_floor<=revision)
);
INSERT INTO material_tracker_meta(id,generation,revision,history_floor)
VALUES(1,lower(hex(randomblob(16))),1,1);

CREATE TABLE material_head (
    source_id TEXT NOT NULL,
    source_ref TEXT NOT NULL,
    digest TEXT NOT NULL CHECK(length(digest)=64),
    version INTEGER NOT NULL CHECK(version>=1),
    first_seen_at INTEGER NOT NULL CHECK(first_seen_at>=0),
    last_seen_at INTEGER NOT NULL CHECK(last_seen_at>=first_seen_at),
    last_observation_id INTEGER NOT NULL CHECK(last_observation_id>=1),
    PRIMARY KEY(source_id,source_ref)
);
CREATE TABLE material_observation (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    revision INTEGER NOT NULL UNIQUE CHECK(revision>=2),
    source_id TEXT NOT NULL,
    source_ref TEXT NOT NULL,
    digest TEXT NOT NULL CHECK(length(digest)=64),
    observed_at INTEGER NOT NULL CHECK(observed_at>=0),
    change_kind TEXT NOT NULL CHECK(change_kind IN ('first_seen','unchanged','changed')),
    version INTEGER NOT NULL CHECK(version>=1),
    previous_digest TEXT CHECK(previous_digest IS NULL OR length(previous_digest)=64),
    duplicate_source_id TEXT,
    duplicate_reference TEXT,
    CHECK((duplicate_source_id IS NULL)=(duplicate_reference IS NULL))
);
CREATE INDEX material_observation_digest ON material_observation(digest);
CREATE INDEX material_observation_revision ON material_observation(revision DESC);
CREATE INDEX material_observation_reference ON material_observation(source_id,source_ref,revision DESC);

CREATE TABLE material_correction_review (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    revision INTEGER NOT NULL UNIQUE CHECK(revision>=2),
    correction_observation_id INTEGER NOT NULL REFERENCES material_observation(id) ON DELETE CASCADE,
    superseded_observation_id INTEGER NOT NULL REFERENCES material_observation(id) ON DELETE CASCADE,
    decision TEXT NOT NULL CHECK(decision IN ('confirmed','rejected')),
    reviewed_at INTEGER NOT NULL CHECK(reviewed_at>=0),
    CHECK(correction_observation_id<>superseded_observation_id)
);
CREATE INDEX material_correction_revision ON material_correction_review(revision DESC);
PRAGMA user_version=6;

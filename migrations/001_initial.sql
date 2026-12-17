-- Schema version 1: current state only; audit rows contain no evidence or notes.
CREATE TABLE case_state (
    id TEXT PRIMARY KEY NOT NULL CHECK(length(trim(id)) > 0),
    revision INTEGER NOT NULL CHECK(revision >= 1),
    payload TEXT NOT NULL CHECK(json_valid(payload))
);
CREATE TABLE audit_event (
    case_id TEXT NOT NULL REFERENCES case_state(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL CHECK(revision >= 1),
    action TEXT NOT NULL CHECK(action IN (
        'create','add_issue','add_evidence','link','accept','verify','mark_unverified',
        'not_applicable','review','withdraw','erase_evidence','close'
    )),
    recorded_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    PRIMARY KEY(case_id,revision)
);
PRAGMA user_version = 1;

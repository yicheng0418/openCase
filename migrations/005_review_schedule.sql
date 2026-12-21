-- One periodic plan per case/issue; schedule metadata is not evidence.
CREATE TABLE review_schedule (
    id TEXT PRIMARY KEY NOT NULL,
    generation TEXT NOT NULL UNIQUE CHECK(length(generation)=32),
    revision INTEGER NOT NULL CHECK(revision>=1),
    case_id TEXT NOT NULL REFERENCES case_state(id) ON DELETE CASCADE,
    issue_id TEXT NOT NULL,
    payload TEXT NOT NULL CHECK(json_valid(payload)),
    UNIQUE(case_id,issue_id)
);
PRAGMA user_version=5;

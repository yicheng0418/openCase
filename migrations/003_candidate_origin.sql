-- Synthetic provenance only; no raw documents, no persistent staging queue.
CREATE TABLE candidate_issue (
    case_id TEXT NOT NULL REFERENCES case_state(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK(kind IN ('investigation','rectification','compensation','recall','acceptance')),
    scope_key TEXT NOT NULL,
    issue_id TEXT NOT NULL,
    PRIMARY KEY(case_id,kind,scope_key),
    UNIQUE(case_id,issue_id)
);
CREATE TABLE candidate_anchor (
    case_id TEXT NOT NULL,
    issue_id TEXT NOT NULL,
    source_ref TEXT NOT NULL,
    digest TEXT NOT NULL CHECK(length(digest)=64),
    PRIMARY KEY(case_id,issue_id,source_ref),
    FOREIGN KEY(case_id,issue_id) REFERENCES candidate_issue(case_id,issue_id) ON DELETE CASCADE
);
CREATE INDEX candidate_anchor_source ON candidate_anchor(case_id,source_ref);
PRAGMA user_version=3;

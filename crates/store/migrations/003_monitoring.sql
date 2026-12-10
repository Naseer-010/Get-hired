CREATE TABLE IF NOT EXISTS monitor_state (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE TABLE IF NOT EXISTS user_feedback (
    profile_id TEXT NOT NULL,
    subject_id TEXT NOT NULL,
    opportunity_id TEXT NOT NULL,
    company TEXT NOT NULL,
    choice TEXT NOT NULL,
    details TEXT,
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (profile_id, subject_id)
);

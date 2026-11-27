-- Core schema for get-hired
-- All tables use UUID text primary keys and ISO-8601 timestamps

-- Opportunities: job listings and startups discovered from sources
CREATE TABLE IF NOT EXISTS opportunities (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    company TEXT NOT NULL,
    url TEXT,
    description TEXT,
    location TEXT,
    remote BOOLEAN,
    source TEXT NOT NULL,
    source_id TEXT,
    stage TEXT NOT NULL DEFAULT 'discovered',
    score REAL,
    score_reasons TEXT, -- JSON array
    tags TEXT, -- JSON array
    raw_data TEXT, -- JSON blob
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_opportunities_stage ON opportunities(stage);
CREATE INDEX IF NOT EXISTS idx_opportunities_company ON opportunities(company);
CREATE INDEX IF NOT EXISTS idx_opportunities_source ON opportunities(source);
CREATE UNIQUE INDEX IF NOT EXISTS idx_opportunities_dedupe ON opportunities(source, source_id);

-- Contacts: people associated with opportunities
CREATE TABLE IF NOT EXISTS contacts (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    email TEXT,
    linkedin TEXT,
    twitter TEXT,
    role TEXT,
    company TEXT,
    notes TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_contacts_email ON contacts(email);
CREATE INDEX IF NOT EXISTS idx_contacts_company ON contacts(company);

-- Link table: opportunities <-> contacts
CREATE TABLE IF NOT EXISTS opportunity_contacts (
    opportunity_id TEXT NOT NULL REFERENCES opportunities(id),
    contact_id TEXT NOT NULL REFERENCES contacts(id),
    PRIMARY KEY (opportunity_id, contact_id)
);

-- Drafts: message drafts for outreach
CREATE TABLE IF NOT EXISTS drafts (
    id TEXT PRIMARY KEY,
    opportunity_id TEXT NOT NULL REFERENCES opportunities(id),
    contact_id TEXT NOT NULL REFERENCES contacts(id),
    channel TEXT NOT NULL, -- 'email', 'linkedin', 'twitter'
    subject TEXT,
    body TEXT NOT NULL,
    evidence_refs TEXT, -- JSON array of evidence IDs
    hook TEXT,
    status TEXT NOT NULL DEFAULT 'generated',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_drafts_status ON drafts(status);
CREATE INDEX IF NOT EXISTS idx_drafts_opportunity ON drafts(opportunity_id);

-- Applications: job application records
CREATE TABLE IF NOT EXISTS applications (
    id TEXT PRIMARY KEY,
    opportunity_id TEXT NOT NULL REFERENCES opportunities(id),
    platform TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'filling',
    form_data TEXT, -- JSON blob
    screenshot_path TEXT,
    submitted_at TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_applications_status ON applications(status);

-- Dossiers: research reports about companies
CREATE TABLE IF NOT EXISTS dossiers (
    opportunity_id TEXT PRIMARY KEY REFERENCES opportunities(id),
    company_summary TEXT,
    founder_bios TEXT, -- JSON array
    recent_news TEXT, -- JSON array
    tech_stack TEXT, -- JSON array
    hook TEXT,
    raw_sources TEXT, -- JSON array
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

-- Evidence bank: atomic verifiable facts from the user's profile
CREATE TABLE IF NOT EXISTS evidence (
    id TEXT PRIMARY KEY,
    category TEXT NOT NULL,
    claim TEXT NOT NULL,
    source TEXT NOT NULL,
    details TEXT,
    embedding BLOB, -- serialized f64 array
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_evidence_category ON evidence(category);

-- Answer bank: saved answers to common application questions
CREATE TABLE IF NOT EXISTS answer_bank (
    id TEXT PRIMARY KEY,
    question_pattern TEXT NOT NULL,
    answer TEXT NOT NULL,
    is_sensitive BOOLEAN NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_answer_bank_pattern ON answer_bank(question_pattern);

-- Audit log: append-only log of all actions
CREATE TABLE IF NOT EXISTS audit_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    event_kind TEXT NOT NULL,
    opportunity_id TEXT,
    data TEXT, -- JSON blob
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_audit_log_kind ON audit_log(event_kind);
CREATE INDEX IF NOT EXISTS idx_audit_log_time ON audit_log(created_at);

-- Follow-ups tracking
CREATE TABLE IF NOT EXISTS followups (
    id TEXT PRIMARY KEY,
    draft_id TEXT NOT NULL REFERENCES drafts(id),
    contact_id TEXT NOT NULL REFERENCES contacts(id),
    followup_number INTEGER NOT NULL DEFAULT 1,
    scheduled_at TEXT NOT NULL,
    sent_at TEXT,
    status TEXT NOT NULL DEFAULT 'scheduled', -- scheduled, sent, cancelled
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_followups_scheduled ON followups(scheduled_at);
CREATE INDEX IF NOT EXISTS idx_followups_status ON followups(status);

-- User profile (singleton row)
CREATE TABLE IF NOT EXISTS user_profile (
    id TEXT PRIMARY KEY,
    data TEXT NOT NULL, -- JSON serialized UserProfile
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

-- Daily stats for caps and reporting
CREATE TABLE IF NOT EXISTS daily_stats (
    date TEXT NOT NULL,
    metric TEXT NOT NULL,
    value INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (date, metric)
);

-- Pipeline state for crash-resume
CREATE TABLE IF NOT EXISTS pipeline_state (
    opportunity_id TEXT PRIMARY KEY REFERENCES opportunities(id),
    current_stage TEXT NOT NULL,
    retry_count INTEGER NOT NULL DEFAULT 0,
    last_error TEXT,
    next_retry_at TEXT,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

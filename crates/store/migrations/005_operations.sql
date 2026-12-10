CREATE TABLE IF NOT EXISTS discovery_observations (
    identity TEXT PRIMARY KEY,
    opportunity_id TEXT NOT NULL REFERENCES opportunities(id),
    source TEXT NOT NULL,
    last_seen_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE TABLE IF NOT EXISTS outbound_actions (
    id TEXT PRIMARY KEY,
    recipient_key TEXT,
    payload TEXT NOT NULL,
    receipt TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_cold_contact_intent ON outbound_actions(recipient_key) WHERE recipient_key IS NOT NULL;

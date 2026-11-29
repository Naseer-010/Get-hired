-- Outreach tracking: sent Gmail message IDs, thread IDs, and reply detection

CREATE TABLE IF NOT EXISTS sent_messages (
    id TEXT PRIMARY KEY,
    draft_id TEXT NOT NULL REFERENCES drafts(id),
    opportunity_id TEXT NOT NULL REFERENCES opportunities(id),
    contact_id TEXT NOT NULL REFERENCES contacts(id),
    recipient_email TEXT NOT NULL,
    gmail_message_id TEXT,
    gmail_thread_id TEXT,
    reply_detected BOOLEAN NOT NULL DEFAULT 0,
    reply_snippet TEXT,
    reply_detected_at TEXT,
    sent_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_sent_messages_recipient ON sent_messages(recipient_email);
CREATE INDEX IF NOT EXISTS idx_sent_messages_thread ON sent_messages(gmail_thread_id);
CREATE INDEX IF NOT EXISTS idx_sent_messages_reply ON sent_messages(reply_detected);

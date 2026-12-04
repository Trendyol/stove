CREATE TABLE dashboard_receipts (
    event_id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
    sequence INTEGER,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (run_id, sequence)
);
INSERT INTO dashboard_receipts (event_id, run_id, sequence, created_at)
    SELECT event_id, run_id, sequence, created_at FROM dashboard_event_inbox;
DROP TABLE dashboard_event_inbox;
ALTER TABLE dashboard_receipts RENAME TO dashboard_event_inbox;
DROP TABLE live_events;

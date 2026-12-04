-- Domain records and producer receipts remain authoritative after dashboard push is removed.
ALTER TABLE dashboard_event_inbox DROP COLUMN live_event_id;
DROP TABLE live_events;

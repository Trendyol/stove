-- Retention deletes live events one by one; each cascade needs its receipt by live_event_id.
CREATE INDEX IF NOT EXISTS idx_dashboard_event_inbox_live_event_id
    ON dashboard_event_inbox(live_event_id);

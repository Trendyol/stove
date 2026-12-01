CREATE TABLE run_application_metrics (
  run_id TEXT PRIMARY KEY REFERENCES runs(id) ON DELETE CASCADE,
  report TEXT NOT NULL
);

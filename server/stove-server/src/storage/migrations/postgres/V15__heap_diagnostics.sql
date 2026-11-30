CREATE TABLE run_heap_diagnostics (
  run_id TEXT PRIMARY KEY REFERENCES runs(id) ON DELETE CASCADE,
  report TEXT NOT NULL
);

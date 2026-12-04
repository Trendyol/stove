//! Durable mutations produced by ingestion.

use std::collections::BTreeMap;

use crate::storage::models::{NewEntry, NewMockInteraction, NewMockWarning, NewSpan};

#[derive(Clone, Debug)]
pub struct EventIdentity {
  pub event_id: String,
  pub sequence: Option<u64>,
}

#[derive(Clone, Debug)]
pub enum PersistedDashboardEvent {
  RunEnvironment {
    run_id: String,
    environment: crate::proto::RunEnvironmentEvent,
  },
  ApplicationMetrics {
    run_id: String,
    report_json: String,
  },
  HeapDiagnostics {
    run_id: String,
    report_json: String,
  },
  RunStarted {
    run_id: String,
    app_name: String,
    started_at: String,
    stove_version: Option<String>,
    systems: Vec<String>,
    metadata: BTreeMap<String, String>,
  },
  RunEnded {
    run_id: String,
    ended_at: String,
    total_tests: i32,
    passed: i32,
    failed: i32,
    duration_ms: i64,
    lifecycle_failed: bool,
  },
  TestStarted {
    run_id: String,
    test_id: String,
    test_name: String,
    spec_name: String,
    test_path: Vec<String>,
    started_at: String,
  },
  TestEnded {
    run_id: String,
    test_id: String,
    status: String,
    duration_ms: i64,
    error: Option<String>,
    ended_at: String,
  },
  EntryRecorded(NewEntry),
  SpanRecorded(NewSpan),
  Snapshot {
    run_id: String,
    test_id: String,
    system: String,
    state_json: String,
    summary: String,
    captured_at: String,
    trigger: String,
  },
  MockInteraction(NewMockInteraction),
  MockWarning(NewMockWarning),
}

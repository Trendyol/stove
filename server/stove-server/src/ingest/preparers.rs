//! Per-event preparation logic.
//!
//! Each `prepare_*` function translates one protobuf event into the durable
//! domain mutation.

use std::collections::BTreeMap;

use crate::error::{AppError, Result as AppResult};
use crate::ingest::PersistedDashboardEvent;
use crate::proto;
use crate::storage::models::NewEntry;
use crate::storage::models::NewMockInteraction;
use crate::storage::models::NewMockWarning;
use crate::storage::models::NewSpan;
use crate::storage::models::SpanStatus;
use crate::storage::models::TestStatus;
use uuid::Uuid;

use super::convert::format_timestamp;
use super::convert::non_empty;

pub(super) fn prepare_run_started(
  run_id: &str,
  event: &proto::RunStartedEvent,
) -> PersistedDashboardEvent {
  let started_at = format_timestamp(event.timestamp.as_ref());
  let stove_version = non_empty(&event.stove_version);
  let metadata = event
    .metadata
    .clone()
    .into_iter()
    .collect::<BTreeMap<_, _>>();
  PersistedDashboardEvent::RunStarted {
    run_id: run_id.to_string(),
    app_name: event.app_name.clone(),
    started_at,
    stove_version,
    systems: event.systems.clone(),
    metadata,
  }
}

pub(super) fn prepare_run_ended(
  run_id: &str,
  event: &proto::RunEndedEvent,
) -> PersistedDashboardEvent {
  let ended_at = format_timestamp(event.timestamp.as_ref());
  PersistedDashboardEvent::RunEnded {
    run_id: run_id.to_string(),
    ended_at,
    total_tests: event.total_tests,
    passed: event.passed,
    failed: event.failed,
    duration_ms: event.duration_ms,
    lifecycle_failed: event.lifecycle_failed,
  }
}

pub(super) fn prepare_test_started(
  run_id: &str,
  event: &proto::TestStartedEvent,
) -> PersistedDashboardEvent {
  let started_at = format_timestamp(event.timestamp.as_ref());
  PersistedDashboardEvent::TestStarted {
    run_id: run_id.to_string(),
    test_id: event.test_id.clone(),
    test_name: event.test_name.clone(),
    spec_name: event.spec_name.clone(),
    test_path: event.test_path.clone(),
    started_at,
  }
}

pub(super) fn prepare_test_ended(
  run_id: &str,
  event: &proto::TestEndedEvent,
) -> AppResult<PersistedDashboardEvent> {
  event
    .status
    .parse::<TestStatus>()
    .map_err(AppError::InvalidEvent)?;
  let ended_at = format_timestamp(event.timestamp.as_ref());
  Ok(PersistedDashboardEvent::TestEnded {
    run_id: run_id.to_string(),
    test_id: event.test_id.clone(),
    status: event.status.clone(),
    duration_ms: event.duration_ms,
    error: non_empty(&event.error),
    ended_at,
  })
}

pub(super) fn prepare_entry_recorded(
  run_id: &str,
  event: &proto::EntryRecordedEvent,
  correlation_key: String,
  open_assertion: Option<String>,
) -> AppResult<PersistedDashboardEvent> {
  event
    .result
    .parse::<TestStatus>()
    .map_err(AppError::InvalidEvent)?;
  let metadata = serde_json::to_string(&event.metadata)?;
  let timestamp = format_timestamp(event.timestamp.as_ref());
  let assertion_id = open_assertion.unwrap_or_else(|| Uuid::new_v4().to_string());
  let entry = NewEntry {
    run_id: run_id.to_string(),
    test_id: event.test_id.clone(),
    timestamp,
    system: event.system.clone(),
    action: event.action.clone(),
    result: event.result.clone(),
    input: event.input.clone(),
    output: event.output.clone(),
    metadata,
    expected: event.expected.clone(),
    actual: event.actual.clone(),
    error: event.error.clone(),
    trace_id: event.trace_id.clone(),
    assertion_id,
    correlation_key,
  };

  Ok(PersistedDashboardEvent::EntryRecorded(entry))
}

/// The current reporting protocol does not carry a call-site identity, so the server
/// derives a best-effort correlation signature from the assertion's semantic
/// action, input, and expectation. Result-specific fields are deliberately excluded.
pub(super) fn assertion_correlation_key(event: &proto::EntryRecordedEvent) -> AppResult<String> {
  Ok(serde_json::to_string(&[
    &event.test_id,
    &event.system,
    &event.action,
    &event.input,
    &event.expected,
  ])?)
}

pub(super) fn prepare_span_recorded(
  run_id: &str,
  event: &proto::SpanRecordedEvent,
) -> AppResult<PersistedDashboardEvent> {
  event
    .status
    .parse::<SpanStatus>()
    .map_err(AppError::InvalidEvent)?;
  let span = new_span(run_id, event)?;

  Ok(PersistedDashboardEvent::SpanRecorded(span))
}

pub(super) fn prepare_snapshot(
  run_id: &str,
  event: &proto::SnapshotEvent,
) -> PersistedDashboardEvent {
  let captured_at = format_timestamp(event.timestamp.as_ref());
  let trigger = if event.trigger.is_empty() {
    "TEST_END".to_string()
  } else {
    event.trigger.clone()
  };
  PersistedDashboardEvent::Snapshot {
    run_id: run_id.to_string(),
    test_id: event.test_id.clone(),
    system: event.system.clone(),
    state_json: event.state_json.clone(),
    summary: event.summary.clone(),
    captured_at,
    trigger,
  }
}

/// Interactions and warnings are diagnostics: unlike entries, they may reference tests the
/// CLI has never seen (fail-open evidence, cross-test warnings naming another test id), so
/// only the run is validated and the test id is carried through as-is.
pub(super) fn prepare_mock_interaction(
  run_id: &str,
  event: &proto::MockInteractionEvent,
) -> AppResult<PersistedDashboardEvent> {
  let interaction = new_mock_interaction(run_id, event)?;

  Ok(PersistedDashboardEvent::MockInteraction(interaction))
}

pub(super) fn prepare_mock_warning(
  run_id: &str,
  event: &proto::MockWarningEvent,
) -> PersistedDashboardEvent {
  let timestamp = format_timestamp(event.timestamp.as_ref());
  let warning = NewMockWarning {
    run_id: run_id.to_string(),
    test_id: non_empty(&event.test_id),
    timestamp,
    system: event.system.clone(),
    kind: event.kind.clone(),
    message: event.message.clone(),
    stub_id: non_empty(&event.stub_id),
    target: non_empty(&event.target),
  };

  PersistedDashboardEvent::MockWarning(warning)
}

fn new_span(run_id: &str, event: &proto::SpanRecordedEvent) -> AppResult<NewSpan> {
  let (exception_type, exception_message, exception_stack_trace) =
    event.exception.as_ref().map_or_default(|exception| {
      (
        exception.r#type.clone(),
        exception.message.clone(),
        exception.stack_trace.join("\n"),
      )
    });
  Ok(NewSpan {
    run_id: run_id.to_string(),
    trace_id: event.trace_id.clone(),
    span_id: event.span_id.clone(),
    parent_span_id: event.parent_span_id.clone(),
    operation_name: event.operation_name.clone(),
    service_name: event.service_name.clone(),
    start_time_nanos: event.start_time_nanos,
    end_time_nanos: event.end_time_nanos,
    status: event.status.clone(),
    attributes: serde_json::to_string(&event.attributes)?,
    exception_type,
    exception_message,
    exception_stack_trace,
  })
}

fn new_mock_interaction(
  run_id: &str,
  event: &proto::MockInteractionEvent,
) -> AppResult<NewMockInteraction> {
  Ok(NewMockInteraction {
    run_id: run_id.to_string(),
    test_id: non_empty(&event.test_id),
    timestamp: format_timestamp(event.timestamp.as_ref()),
    system: event.system.clone(),
    protocol: event.protocol.clone(),
    method: event.method.clone(),
    target: event.target.clone(),
    matched: event.matched,
    stub_id: non_empty(&event.stub_id),
    attribution: event.attribution().as_str_name().to_string(),
    request_body: event.request_body.clone(),
    request_body_truncated: event.request_body_truncated,
    response_body: event.response_body.clone(),
    response_body_truncated: event.response_body_truncated,
    status: event.status.clone(),
    latency_ms: (event.latency_ms >= 0).then_some(event.latency_ms),
    near_misses: serde_json::to_string(&event.near_misses)?,
    trace_id: non_empty(&event.trace_id),
    scenario_name: non_empty(&event.scenario_name),
    scenario_state: non_empty(&event.scenario_state),
    next_scenario_state: non_empty(&event.next_scenario_state),
    configured_delay_ms: (event.configured_delay_ms >= 0).then_some(event.configured_delay_ms),
    fault: non_empty(&event.fault),
    client_deadline_ms: (event.client_deadline_ms >= 0).then_some(event.client_deadline_ms),
  })
}

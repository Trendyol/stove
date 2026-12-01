// Diesel generates explicit field initializers in QueryableByName implementations.
#![allow(clippy::redundant_field_names)]

//! Diesel-backed `SQLite` writes. Explicit SQL supplies retention candidates
//! ordered using `SQLite`'s `rowid` as a stable tie-breaker.

use super::super::RetentionPolicy;
use super::super::retention::{Outcome, RetentionCandidate};
use diesel::prelude::*;
use diesel::sql_types::Text;

use super::super::write_models::{
  RunEnd, RunStart, SnapshotWrite, TestEnd, TestStart, WriteOperation, non_empty,
};
use super::SqliteBackend;
use crate::error::{AppError, Result};
use crate::ingest::PersistedDashboardEvent;
use crate::storage::models::{NewEntry, NewMockInteraction, NewMockWarning, NewSpan};
use crate::storage::schema::sqlite::{
  entries, mock_interactions, mock_warnings, runs, snapshots, spans, tests,
};

#[derive(QueryableByName)]
struct RetentionRow {
  #[diesel(sql_type = Text)]
  id: String,
  #[diesel(sql_type = Text)]
  status: String,
  #[diesel(sql_type = Text)]
  metadata: String,
}

impl SqliteBackend {
  pub fn save_run_start(&self, run: &RunStart<'_>) -> Result<()> {
    let mut db = self.lock_write();
    db.conn().transaction(|conn| save_run_start_on(conn, run))
  }

  pub fn save_run_end(&self, run: &RunEnd<'_>) -> Result<()> {
    let mut db = self.lock_write();
    db.conn().transaction(|conn| {
      let retention = super::admin::retention_on(conn)?;
      save_run_end_on(conn, run)?;
      prune_completed_runs_on(conn, run.run_id, &retention, None)
    })
  }

  pub fn save_test_start(&self, test: &TestStart<'_>) -> Result<()> {
    save_test_start_on(self.lock_write().conn(), test)
  }

  pub fn save_test_end(&self, test: &TestEnd<'_>) -> Result<()> {
    save_test_end_on(self.lock_write().conn(), test)
  }

  pub fn save_entry(&self, entry: &NewEntry) -> Result<()> {
    save_entry_on(self.lock_write().conn(), entry)
  }

  pub fn save_span(&self, span: &NewSpan) -> Result<()> {
    save_span_on(self.lock_write().conn(), span)
  }

  pub fn save_snapshot(&self, snapshot: &SnapshotWrite<'_>) -> Result<()> {
    save_snapshot_on(self.lock_write().conn(), snapshot)
  }

  pub fn save_mock_interaction(&self, interaction: &NewMockInteraction) -> Result<()> {
    save_mock_interaction_on(self.lock_write().conn(), interaction)
  }

  pub fn save_mock_warning(&self, warning: &NewMockWarning) -> Result<()> {
    save_mock_warning_on(self.lock_write().conn(), warning)
  }

  pub fn clear_all(&self) -> Result<()> {
    self.lock_write().conn().transaction(|conn| {
      delete_all_evidence(conn)?;
      diesel::delete(runs::table).execute(conn)?;
      diesel::delete(
        crate::storage::schema::sqlite::live_events::table
          .filter(crate::storage::schema::sqlite::live_events::run_id.is_null()),
      )
      .execute(conn)?;
      Ok(())
    })
  }
}

pub(super) fn apply_persisted_event(
  conn: &mut SqliteConnection,
  event: &PersistedDashboardEvent,
) -> Result<()> {
  match WriteOperation::from(event) {
    WriteOperation::RunEnvironment(run_id, environment) => {
      save_environment_on(conn, run_id, environment)
    }
    WriteOperation::ApplicationMetrics(run_id, report) => {
      use crate::storage::schema::sqlite::run_application_metrics as metrics;
      diesel::insert_into(metrics::table)
        .values((metrics::run_id.eq(run_id), metrics::report.eq(report)))
        .on_conflict(metrics::run_id)
        .do_nothing()
        .execute(conn)?;
      Ok(())
    }
    WriteOperation::HeapDiagnostics(run_id, report) => {
      use crate::storage::schema::sqlite::run_heap_diagnostics as heap;
      diesel::insert_into(heap::table)
        .values((heap::run_id.eq(run_id), heap::report.eq(report)))
        .on_conflict(heap::run_id)
        .do_nothing()
        .execute(conn)?;
      Ok(())
    }
    WriteOperation::RunStarted(run) => save_run_start_on(conn, &run),
    WriteOperation::RunEnded(run) => {
      let retention = super::admin::retention_on(conn)?;
      save_run_end_on(conn, &run)?;
      prune_completed_runs_on(conn, run.run_id, &retention, Some(run.run_id))
    }
    WriteOperation::TestStarted(test) => save_test_start_on(conn, &test),
    WriteOperation::TestEnded(test) => save_test_end_on(conn, &test),
    WriteOperation::Entry(entry) => save_entry_on(conn, entry),
    WriteOperation::Span(span) => save_span_on(conn, span),
    WriteOperation::Snapshot(snapshot) => save_snapshot_on(conn, &snapshot),
    WriteOperation::MockInteraction(interaction) => save_mock_interaction_on(conn, interaction),
    WriteOperation::MockWarning(warning) => save_mock_warning_on(conn, warning),
  }
}

fn save_run_start_on(conn: &mut SqliteConnection, run: &RunStart<'_>) -> Result<()> {
  let systems_json = serde_json::to_string(run.systems)?;
  let metadata_json = serde_json::to_string(run.metadata)?;
  diesel::insert_into(runs::table)
    .values((
      runs::id.eq(run.run_id),
      runs::last_activity_at.eq(super::lifecycle::database_now(conn)?),
      runs::app_name.eq(run.app_name),
      runs::started_at.eq(run.started_at),
      runs::stove_version.eq(run.stove_version),
      runs::systems.eq(&systems_json),
      runs::metadata.eq(&metadata_json),
    ))
    .on_conflict(runs::id)
    .do_update()
    .set((
      runs::app_name.eq(run.app_name),
      runs::started_at.eq(run.started_at),
      runs::stove_version.eq(run.stove_version),
      runs::systems.eq(&systems_json),
      runs::metadata.eq(&metadata_json),
    ))
    .execute(conn)?;
  Ok(())
}

fn prune_completed_runs_on(
  conn: &mut SqliteConnection,
  completed_run_id: &str,
  retention: &RetentionPolicy,
  protected_run: Option<&str>,
) -> Result<()> {
  if retention.disabled() {
    return Ok(());
  }
  let app_name = runs::table
    .find(completed_run_id)
    .select(runs::app_name)
    .first::<String>(conn)
    .optional()?;
  if let Some(app_name) = app_name {
    prune_completed_runs_for_app_on(conn, &app_name, retention, protected_run)?;
  }
  Ok(())
}

pub(super) fn prune_completed_runs_for_app_on(
  conn: &mut SqliteConnection,
  app_name: &str,
  retention: &RetentionPolicy,
  protected_run: Option<&str>,
) -> Result<()> {
  if retention.disabled() {
    return Ok(());
  }
  crate::storage::metrics::retention(|| {
    let expired = if retention.rules.is_empty() {
      expired_without_rules(conn, app_name, retention, protected_run)?
    } else {
      let candidates = diesel::sql_query(
        "SELECT id, status, metadata FROM runs WHERE app_name = ? AND status <> 'RUNNING' \
         ORDER BY started_at DESC, ended_at DESC, rowid DESC",
      )
      .bind::<Text, _>(app_name)
      .load::<RetentionRow>(conn)?
      .into_iter()
      .map(|row| {
        Ok(RetentionCandidate {
          id: row.id,
          status: row.status,
          metadata: serde_json::from_str(&row.metadata)
            .map_err(|_| AppError::InvalidStoredField("runs.metadata"))?,
        })
      })
      .collect::<Result<Vec<_>>>()?;
      retention.expired(app_name, candidates, protected_run)
    };
    delete_runs_on(conn, &expired)?;
    Ok(expired.len() as u64)
  })
}

#[derive(QueryableByName)]
struct RunId {
  #[diesel(sql_type = Text)]
  id: String,
}

fn expired_without_rules(
  conn: &mut SqliteConnection,
  app: &str,
  policy: &RetentionPolicy,
  protected: Option<&str>,
) -> Result<Vec<String>> {
  let mut expired = Vec::new();
  for outcome in [Outcome::Passed, Outcome::Failed] {
    let limit = policy.default_limit(outcome);
    if limit == 0 {
      continue;
    }
    let status = match outcome {
      Outcome::Passed => "status = 'PASSED'",
      Outcome::Failed => "status <> 'PASSED' AND status <> 'RUNNING'",
    };
    let rows = diesel::sql_query(format!(
      "SELECT id FROM runs WHERE app_name = ? AND {status} ORDER BY started_at DESC, ended_at DESC, rowid DESC LIMIT -1 OFFSET ?"
    )).bind::<Text, _>(app)
      .bind::<diesel::sql_types::BigInt, _>(i64::try_from(limit).unwrap_or(i64::MAX))
      .load::<RunId>(conn)?;
    expired.extend(rows.into_iter().map(|row| row.id));
  }
  expired.retain(|id| Some(id.as_str()) != protected);
  Ok(expired)
}

pub(super) fn delete_runs_on(conn: &mut SqliteConnection, run_ids: &[String]) -> Result<()> {
  if run_ids.is_empty() {
    return Ok(());
  }
  for run_ids in run_ids.chunks(500) {
    diesel::delete(mock_warnings::table.filter(mock_warnings::run_id.eq_any(run_ids)))
      .execute(conn)?;
    diesel::delete(mock_interactions::table.filter(mock_interactions::run_id.eq_any(run_ids)))
      .execute(conn)?;
    diesel::delete(snapshots::table.filter(snapshots::run_id.eq_any(run_ids))).execute(conn)?;
    diesel::delete(spans::table.filter(spans::run_id.eq_any(run_ids))).execute(conn)?;
    diesel::delete(entries::table.filter(entries::run_id.eq_any(run_ids))).execute(conn)?;
    diesel::delete(tests::table.filter(tests::run_id.eq_any(run_ids))).execute(conn)?;
    diesel::delete(runs::table.filter(runs::id.eq_any(run_ids))).execute(conn)?;
  }
  Ok(())
}

fn delete_all_evidence(conn: &mut SqliteConnection) -> Result<()> {
  diesel::delete(mock_warnings::table).execute(conn)?;
  diesel::delete(mock_interactions::table).execute(conn)?;
  diesel::delete(snapshots::table).execute(conn)?;
  diesel::delete(spans::table).execute(conn)?;
  diesel::delete(entries::table).execute(conn)?;
  diesel::delete(tests::table).execute(conn)?;
  Ok(())
}

fn save_run_end_on(conn: &mut SqliteConnection, run: &RunEnd<'_>) -> Result<()> {
  diesel::update(runs::table.find(run.run_id))
    .set((
      runs::ended_at.eq(run.ended_at),
      runs::status.eq(run.status().to_string()),
      runs::total_tests.eq(run.total_tests),
      runs::passed.eq(run.passed),
      runs::failed.eq(run.failed),
      runs::duration_ms.eq(run.duration_ms),
    ))
    .execute(conn)?;
  Ok(())
}

fn save_test_start_on(conn: &mut SqliteConnection, test: &TestStart<'_>) -> Result<()> {
  let test_path = serde_json::to_string(test.test_path)?;
  diesel::insert_into(tests::table)
    .values((
      tests::id.eq(test.test_id),
      tests::run_id.eq(test.run_id),
      tests::test_name.eq(test.test_name),
      tests::spec_name.eq(test.spec_name),
      tests::test_path.eq(&test_path),
      tests::started_at.eq(test.started_at),
    ))
    .on_conflict((tests::run_id, tests::id))
    .do_update()
    .set((
      tests::test_name.eq(test.test_name),
      tests::spec_name.eq(test.spec_name),
      tests::test_path.eq(&test_path),
      tests::started_at.eq(test.started_at),
    ))
    .execute(conn)?;
  Ok(())
}

fn save_test_end_on(conn: &mut SqliteConnection, test: &TestEnd<'_>) -> Result<()> {
  diesel::update(
    tests::table
      .filter(tests::run_id.eq(test.run_id))
      .filter(tests::id.eq(test.test_id)),
  )
  .set((
    tests::ended_at.eq(test.ended_at),
    tests::status.eq(test.status),
    tests::duration_ms.eq(test.duration_ms),
    tests::error.eq(non_empty(test.error)),
  ))
  .execute(conn)?;
  Ok(())
}

fn save_entry_on(conn: &mut SqliteConnection, entry: &NewEntry) -> Result<()> {
  diesel::insert_into(entries::table)
    .values((
      entries::run_id.eq(&entry.run_id),
      entries::test_id.eq(&entry.test_id),
      entries::timestamp.eq(&entry.timestamp),
      entries::system.eq(&entry.system),
      entries::action.eq(&entry.action),
      entries::result.eq(&entry.result),
      entries::input.eq(non_empty(&entry.input)),
      entries::output.eq(non_empty(&entry.output)),
      entries::metadata.eq(non_empty(&entry.metadata)),
      entries::expected.eq(non_empty(&entry.expected)),
      entries::actual.eq(non_empty(&entry.actual)),
      entries::error.eq(non_empty(&entry.error)),
      entries::trace_id.eq(non_empty(&entry.trace_id)),
      entries::assertion_id.eq(&entry.assertion_id),
      entries::correlation_key.eq(&entry.correlation_key),
    ))
    .execute(conn)?;
  Ok(())
}

fn save_span_on(conn: &mut SqliteConnection, span: &NewSpan) -> Result<()> {
  diesel::insert_into(spans::table)
    .values((
      spans::run_id.eq(&span.run_id),
      spans::trace_id.eq(&span.trace_id),
      spans::span_id.eq(&span.span_id),
      spans::parent_span_id.eq(non_empty(&span.parent_span_id)),
      spans::operation_name.eq(&span.operation_name),
      spans::service_name.eq(&span.service_name),
      spans::start_time_nanos.eq(span.start_time_nanos),
      spans::end_time_nanos.eq(span.end_time_nanos),
      spans::status.eq(&span.status),
      spans::attributes.eq(non_empty(&span.attributes)),
      spans::exception_type.eq(non_empty(&span.exception_type)),
      spans::exception_message.eq(non_empty(&span.exception_message)),
      spans::exception_stack_trace.eq(non_empty(&span.exception_stack_trace)),
    ))
    .execute(conn)?;
  Ok(())
}

fn save_snapshot_on(conn: &mut SqliteConnection, snapshot: &SnapshotWrite<'_>) -> Result<()> {
  diesel::insert_into(snapshots::table)
    .values((
      snapshots::run_id.eq(snapshot.run_id),
      snapshots::test_id.eq(snapshot.test_id),
      snapshots::system.eq(snapshot.system),
      snapshots::state_json.eq(snapshot.state_json),
      snapshots::summary.eq(snapshot.summary),
      snapshots::captured_at.eq(non_empty(snapshot.captured_at)),
      snapshots::trigger_kind.eq(snapshot.trigger),
    ))
    .execute(conn)?;
  Ok(())
}

fn save_mock_interaction_on(
  conn: &mut SqliteConnection,
  interaction: &NewMockInteraction,
) -> Result<()> {
  diesel::insert_into(mock_interactions::table)
    .values((
      mock_interactions::run_id.eq(&interaction.run_id),
      mock_interactions::test_id.eq(&interaction.test_id),
      mock_interactions::timestamp.eq(&interaction.timestamp),
      mock_interactions::system.eq(&interaction.system),
      mock_interactions::protocol.eq(&interaction.protocol),
      mock_interactions::method.eq(&interaction.method),
      mock_interactions::target.eq(&interaction.target),
      mock_interactions::matched.eq(interaction.matched),
      mock_interactions::stub_id.eq(&interaction.stub_id),
      mock_interactions::attribution.eq(&interaction.attribution),
      mock_interactions::request_body.eq(non_empty(&interaction.request_body)),
      mock_interactions::request_body_truncated.eq(interaction.request_body_truncated),
      mock_interactions::response_body.eq(non_empty(&interaction.response_body)),
      mock_interactions::response_body_truncated.eq(interaction.response_body_truncated),
      mock_interactions::status.eq(&interaction.status),
      mock_interactions::latency_ms.eq(interaction.latency_ms),
      mock_interactions::near_misses.eq(non_empty(&interaction.near_misses)),
      mock_interactions::trace_id.eq(&interaction.trace_id),
      mock_interactions::scenario_name.eq(&interaction.scenario_name),
      mock_interactions::scenario_state.eq(&interaction.scenario_state),
      mock_interactions::next_scenario_state.eq(&interaction.next_scenario_state),
      mock_interactions::configured_delay_ms.eq(interaction.configured_delay_ms),
      mock_interactions::fault.eq(&interaction.fault),
      mock_interactions::client_deadline_ms.eq(interaction.client_deadline_ms),
    ))
    .execute(conn)?;
  Ok(())
}

fn save_mock_warning_on(conn: &mut SqliteConnection, warning: &NewMockWarning) -> Result<()> {
  diesel::insert_into(mock_warnings::table)
    .values((
      mock_warnings::run_id.eq(&warning.run_id),
      mock_warnings::test_id.eq(&warning.test_id),
      mock_warnings::timestamp.eq(&warning.timestamp),
      mock_warnings::system.eq(&warning.system),
      mock_warnings::kind.eq(&warning.kind),
      mock_warnings::message.eq(&warning.message),
      mock_warnings::stub_id.eq(&warning.stub_id),
      mock_warnings::target.eq(&warning.target),
    ))
    .execute(conn)?;
  Ok(())
}

fn save_environment_on(
  conn: &mut SqliteConnection,
  run_id: &str,
  value: &crate::proto::RunEnvironmentEvent,
) -> Result<()> {
  use crate::storage::schema::sqlite::run_environments as env;
  let json = serde_json::to_string(value)?;
  diesel::insert_into(env::table)
    .values((env::run_id.eq(run_id), env::environment.eq(&json)))
    .on_conflict(env::run_id)
    .do_update()
    .set(env::environment.eq(&json))
    .execute(conn)?;
  Ok(())
}

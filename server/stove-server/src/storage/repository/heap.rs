use super::{Backend, Repository, RunFilter};
use crate::{
  error::{AppError, Result},
  heap::HeapReport,
};
use std::collections::BTreeMap;

/// A completed run with a heap capture, plus the columns needed to judge comparability.
pub(crate) struct HeapHistoryRun {
  pub run_id: String,
  pub started_at: String,
  pub status: String,
  pub report_json: String,
  pub metadata: BTreeMap<String, String>,
  pub total_tests: i32,
}

/// Run columns selected by both backends; metadata is JSON text in SQLite and JSONB in PostgreSQL.
pub(super) type HeapHistoryRow<M> = (String, String, String, String, M, i32);

const REPORT_SUBQUERY: &str = "(SELECT report FROM run_heap_diagnostics WHERE run_id = runs.id)";
pub(super) const HAS_HEAP_REPORT: &str =
  "EXISTS (SELECT 1 FROM run_heap_diagnostics WHERE run_id = runs.id)";

pub(super) fn heap_report_column() -> diesel::expression::SqlLiteral<diesel::sql_types::Text> {
  diesel::dsl::sql(REPORT_SUBQUERY)
}

impl Repository {
  pub(crate) fn get_heap_report(&self, run_id: &str) -> Result<Option<HeapReport>> {
    let json = self
      .with_backend("get_heap_report", "read", |backend| match backend {
        Backend::Sqlite(sqlite) => sqlite.get_heap_report(run_id),
        Backend::Postgres(postgres) => postgres.get_heap_report(run_id),
      })
      .map_err(|error| match error {
        AppError::Diesel(diesel::result::Error::NotFound) => {
          AppError::NotFound("Run not found".into())
        }
        other => other,
      })?;
    json
      .map(|json| serde_json::from_str(&json).map_err(Into::into))
      .transpose()
  }

  pub(crate) fn get_heap_history(
    &self,
    filter: &RunFilter,
    limit: i64,
  ) -> Result<Vec<HeapHistoryRun>> {
    self.with_backend("get_heap_history", "read", |backend| match backend {
      Backend::Sqlite(sqlite) => sqlite
        .get_heap_history(filter, limit)
        .and_then(|rows| convert_history(rows, |metadata| serde_json::from_str(&metadata))),
      Backend::Postgres(postgres) => postgres
        .get_heap_history(filter, limit)
        .and_then(|rows| convert_history(rows, serde_json::from_value)),
    })
  }
}

fn convert_history<M>(
  rows: Vec<HeapHistoryRow<M>>,
  parse_metadata: impl FnOnce(M) -> serde_json::Result<BTreeMap<String, String>> + Copy,
) -> Result<Vec<HeapHistoryRun>> {
  rows
    .into_iter()
    .map(
      |(run_id, started_at, status, report_json, metadata, total_tests)| {
        Ok(HeapHistoryRun {
          run_id,
          started_at,
          status,
          report_json,
          metadata: parse_metadata(metadata)
            .map_err(|_| AppError::InvalidStoredField("runs.metadata"))?,
          total_tests,
        })
      },
    )
    .collect()
}

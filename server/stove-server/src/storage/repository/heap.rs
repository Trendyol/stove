use super::{Backend, Repository, RunFilter};
use crate::{
  error::{AppError, Result},
  heap::HeapReport,
};

pub(super) type HeapHistoryRow = (String, String, String, String);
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
  ) -> Result<Vec<HeapHistoryRow>> {
    self.with_backend("get_heap_history", "read", |backend| match backend {
      Backend::Sqlite(sqlite) => sqlite.get_heap_history(filter, limit),
      Backend::Postgres(postgres) => postgres.get_heap_history(filter, limit),
    })
  }
}

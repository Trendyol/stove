use super::{Backend, Repository};
use crate::{
  application_metrics::MetricsCapture,
  error::{AppError, Result},
};

impl Repository {
  pub(crate) fn get_application_metrics(&self, run_id: &str) -> Result<Option<MetricsCapture>> {
    let json = self
      .with_backend("get_application_metrics", "read", |backend| match backend {
        Backend::Sqlite(sqlite) => sqlite.get_application_metrics(run_id),
        Backend::Postgres(postgres) => postgres.get_application_metrics(run_id),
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
}

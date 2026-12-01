use axum::{
  Json,
  extract::{Path, State},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
  error::{AppError, Result},
  http::server::AppState,
  ingest::{
    LiveApplicationMetricsPayload, LiveDashboardEvent, LiveDashboardPayload,
    PersistedDashboardEvent, PreparedDashboardEvent,
  },
  proto::{ApplicationMetricsEvent, application_metrics_event::Result as CaptureResult},
};

const MAX_SCRAPE_BYTES: usize = 512 * 1024;
const MAX_ERROR_BYTES: usize = 200;

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum MetricsCapture {
  Captured { captured_at: String, scrape: String },
  Failed { captured_at: String, error: String },
}

pub(crate) fn prepare(
  run_id: &str,
  event: &ApplicationMetricsEvent,
) -> Result<PreparedDashboardEvent> {
  let capture = read_capture(event)
    .ok_or_else(|| AppError::InvalidEvent("Invalid application metrics capture".into()))?;
  Ok(PreparedDashboardEvent {
    live: LiveDashboardEvent::new(
      run_id,
      LiveDashboardPayload::ApplicationMetrics(LiveApplicationMetricsPayload {}),
    ),
    persisted: PersistedDashboardEvent::ApplicationMetrics {
      run_id: run_id.into(),
      report_json: serde_json::to_string(&capture)?,
    },
  })
}

fn read_capture(event: &ApplicationMetricsEvent) -> Option<MetricsCapture> {
  let at = event.captured_at.as_ref()?;
  let captured_at =
    chrono::DateTime::from_timestamp(at.seconds, at.nanos.try_into().ok()?)?.to_rfc3339();
  match event.result.as_ref()? {
    CaptureResult::Scrape(scrape) if scrape.len() <= MAX_SCRAPE_BYTES => {
      Some(MetricsCapture::Captured {
        captured_at,
        scrape: scrape.clone(),
      })
    }
    CaptureResult::Error(error) if (1..=MAX_ERROR_BYTES).contains(&error.len()) => {
      Some(MetricsCapture::Failed {
        captured_at,
        error: error.clone(),
      })
    }
    _ => None,
  }
}

#[utoipa::path(
  get, path = "/api/v1/runs/{run_id}/application-metrics", tag = "evidence",
  params(("run_id" = String, Path, description = "Exact Stove run")),
  responses((status = 200, body = Option<MetricsCapture>), (status = 404, description = "Run not found"))
)]
pub(crate) async fn get(
  State(state): State<AppState>,
  Path(run_id): Path<String>,
) -> Result<Json<Option<MetricsCapture>>> {
  tokio::task::spawn_blocking(move || state.repository.get_application_metrics(&run_id))
    .await
    .map_err(|error| AppError::Startup(format!("Application metrics query failed: {error}")))?
    .map(Json)
}

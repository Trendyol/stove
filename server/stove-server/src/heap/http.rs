use super::{HeapDiagnostics, HeapTrendReport, HeapTrendsQuery, diagnostics, trends};
use crate::history::parse_selector;
use crate::{
  error::{AppError, Result},
  http::server::AppState,
};
use axum::{
  Json, Router,
  extract::{Path, Query, State},
  routing::get,
};
use serde::Deserialize;
use utoipa::IntoParams;

pub(crate) fn routes() -> Router<AppState> {
  Router::new()
    .route("/runs/{run_id}/heap-diagnostics", get(get_heap_diagnostics))
    .route("/apps/{app_name}/heap-trends", get(get_heap_trends))
}

#[utoipa::path(
  get, path = "/api/v1/runs/{run_id}/heap-diagnostics", tag = "evidence",
  params(("run_id" = String, Path, description = "Exact Stove run")),
  responses((status = 200, body = HeapDiagnostics), (status = 404, description = "Run not found"))
)]
pub(crate) async fn get_heap_diagnostics(
  State(state): State<AppState>,
  Path(run_id): Path<String>,
) -> Result<Json<HeapDiagnostics>> {
  tokio::task::spawn_blocking(move || diagnostics(&state.repository, run_id))
    .await
    .map_err(|error| AppError::Startup(format!("Heap diagnostics query failed: {error}")))?
    .map(Json)
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
pub(crate) struct HeapTrendsParams {
  /// JSON array of 1–10 exact run IDs within this history window.
  run_ids: Option<String>,
  /// JSON object of exact run metadata selectors, with string or string-array values.
  metadata: Option<String>,
}

#[utoipa::path(
  get, path = "/api/v1/apps/{app_name}/heap-trends", tag = "evidence",
  params(("app_name" = String, Path, description = "Exact Stove application"), HeapTrendsParams),
  responses((status = 200, body = HeapTrendReport), (status = 400, description = "Invalid selector"))
)]
pub(crate) async fn get_heap_trends(
  State(state): State<AppState>,
  Path(app_name): Path<String>,
  Query(params): Query<HeapTrendsParams>,
) -> Result<Json<HeapTrendReport>> {
  let metadata =
    parse_selector("metadata selector", params.metadata.as_deref())?.unwrap_or_default();
  let query = HeapTrendsQuery {
    app_name,
    metadata,
    run_ids: parse_selector("run_ids", params.run_ids.as_deref())?,
  };
  tokio::task::spawn_blocking(move || trends(&state.repository, query))
    .await
    .map_err(|error| AppError::Startup(format!("Heap history query failed: {error}")))?
    .map(Json)
}

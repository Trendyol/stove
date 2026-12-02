use std::sync::Arc;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{delete, get, post, put};
use tower_http::cors::CorsLayer;

use crate::ingest::EventIngestor;
use crate::sse::manager::SseManager;
use crate::storage::repository::Repository;

pub(crate) const DEFAULT_HTTP_EVENT_LIMIT_MIB: u16 = 64;

/// Shared application state passed to all HTTP handlers.
#[derive(Clone)]
pub struct AppState {
  pub public_url: Option<String>,
  pub repository: Arc<Repository>,
  pub sse_manager: Arc<SseManager>,
  pub(crate) ingestor: EventIngestor,
  pub(crate) health_probe: Arc<tokio::sync::Semaphore>,
}

/// Create the axum router with all API routes, SSE, and embedded SPA.
pub fn create_router(
  repository: Arc<Repository>,
  sse_manager: Arc<SseManager>,
  ingestor: EventIngestor,
) -> Router {
  create_router_with_public_url(repository, sse_manager, ingestor, None)
}

pub fn create_router_with_public_url(
  repository: Arc<Repository>,
  sse_manager: Arc<SseManager>,
  ingestor: EventIngestor,
  public_url: Option<String>,
) -> Router {
  create_router_with_http_event_limit(
    repository,
    sse_manager,
    ingestor,
    public_url,
    usize::from(DEFAULT_HTTP_EVENT_LIMIT_MIB) * 1024 * 1024,
  )
}

pub fn create_router_with_http_event_limit(
  repository: Arc<Repository>,
  sse_manager: Arc<SseManager>,
  ingestor: EventIngestor,
  public_url: Option<String>,
  http_event_limit_bytes: usize,
) -> Router {
  repository.start_monitoring();
  let prefix = crate::navigation::base_path(public_url.as_deref());
  let state = AppState {
    public_url,
    repository,
    sse_manager,
    ingestor,
    health_probe: Arc::new(tokio::sync::Semaphore::new(1)),
  };

  let router = Router::new()
    .route("/metrics", get(super::routes::get_metrics))
    .route(
      "/mcp",
      get(crate::mcp::handle_get).post(crate::mcp::handle_post),
    )
    .nest(
      "/api/v1",
      run_routes(http_event_limit_bytes)
        .merge(mock_routes())
        .merge(admin_routes())
        .merge(crate::heap::http::routes())
        .route(
          "/runs/{run_id}/application-metrics",
          get(crate::application_metrics::get),
        ),
    )
    .merge(crate::profiling::routes())
    .merge(super::openapi::router())
    .fallback(super::routes::static_handler)
    // Run-list reads are multi-megabyte JSON payloads and stay on the request
    // path, so compression happens on a runtime worker. The default gzip level
    // tripled the per-response CPU cost and pushed run-list reads past the
    // load-test p95 budget; the fastest level keeps the wire savings while
    // staying within noise of the uncompressed latency.
    .layer(
      tower_http::compression::CompressionLayer::new()
        .quality(tower_http::compression::CompressionLevel::Fastest),
    )
    // The compression layer can only report an unsatisfiable `Accept-Encoding`
    // after the handler has produced a response, which would apply a mutation
    // and then report it as failed. Reject those requests before routing, but
    // inside CORS so browsers can read the rejection.
    .layer(axum::middleware::from_fn(
      super::encoding::require_satisfiable_encoding,
    ))
    .layer(CorsLayer::permissive())
    .layer(axum::middleware::from_fn_with_state(
      state.repository.metrics.app.clone(),
      crate::metrics::observe_http,
    ))
    .with_state(state);
  if prefix.is_empty() {
    router
  } else {
    Router::new().nest(&prefix, router.clone()).merge(router)
  }
}

fn run_routes(http_event_limit_bytes: usize) -> Router<AppState> {
  Router::new()
    .route("/meta", get(super::routes::get_meta))
    .route("/agent-setup", get(super::routes::get_agent_setup))
    .route("/health", get(super::routes::get_health))
    .route("/apps", get(super::routes::get_apps))
    .route("/top-filter", get(super::routes::get_top_filter))
    .route("/admin/top-filter", put(super::routes::update_top_filter))
    .route(
      "/events",
      post(super::routes::post_event).layer(DefaultBodyLimit::max(http_event_limit_bytes)),
    )
    .route(
      "/events/batch",
      post(super::routes::post_event_batch).layer(DefaultBodyLimit::max(
        http_event_limit_bytes.min(crate::ingest::MAX_BATCH_BYTES),
      )),
    )
    .route("/runs", get(super::routes::get_runs))
    .route(
      "/runs/metadata",
      get(super::routes::get_run_metadata_facets),
    )
    .route("/runs/{run_id}", get(super::routes::get_run))
    .route(
      "/runs/{run_id}/environment",
      get(super::routes::get_run_environment),
    )
    .route(
      "/runs/{run_id}/tests/{test_id}",
      get(super::routes::get_test),
    )
    .route(
      "/runs/{run_id}/tests/{test_id}/evidence/{kind}/{id}",
      get(super::routes::get_focused_evidence),
    )
    .route(
      "/runs/{run_id}/evidence/{kind}/{id}",
      get(super::routes::get_run_focused_evidence),
    )
    .route("/runs/{run_id}/tests", get(super::routes::get_tests))
    .route(
      "/runs/{run_id}/tests/{test_id}/entries",
      get(super::routes::get_entries),
    )
    .route(
      "/runs/{run_id}/tests/{test_id}/entries/raw",
      get(super::routes::get_raw_entries),
    )
    .route(
      "/runs/{run_id}/tests/{test_id}/spans",
      get(super::routes::get_test_spans),
    )
    .route(
      "/runs/{run_id}/tests/{test_id}/snapshots",
      get(super::routes::get_snapshots),
    )
    .route("/traces/{trace_id}", get(super::routes::get_trace))
    .route("/events/stream", get(super::routes::sse_handler))
    .route("/data", delete(super::routes::clear_all))
}

fn mock_routes() -> Router<AppState> {
  Router::new()
    .route(
      "/runs/{run_id}/tests/{test_id}/mock-interactions",
      get(super::routes::get_test_mock_interactions),
    )
    .route(
      "/runs/{run_id}/tests/{test_id}/mock-warnings",
      get(super::routes::get_test_mock_warnings),
    )
    .route(
      "/runs/{run_id}/mock-interactions",
      get(super::routes::get_run_mock_interactions),
    )
    .route(
      "/runs/{run_id}/mock-interactions/ambient",
      get(super::routes::get_unattributed_run_mock_interactions),
    )
    .route(
      "/runs/{run_id}/mock-warnings",
      get(super::routes::get_run_mock_warnings),
    )
    .route(
      "/runs/{run_id}/mock-warnings/ambient",
      get(super::routes::get_unattributed_run_mock_warnings),
    )
}

fn admin_routes() -> Router<AppState> {
  Router::new()
    .route("/admin/status", get(super::routes::get_admin_status))
    .route(
      "/admin/database/schema",
      get(super::routes::get_database_schema),
    )
    .route(
      "/admin/database/query",
      post(super::routes::execute_database_query),
    )
    .route("/admin/retention", put(super::routes::update_retention))
    .route(
      "/admin/idle-timeout",
      put(super::routes::update_idle_timeout),
    )
    .route("/admin/purge/preview", post(super::routes::preview_purge))
    .route("/admin/purge", post(super::routes::purge_runs))
}

//! HTTP ingestion endpoint for dashboard events.
//!
//! Accepts the same `DashboardEvent` protobuf message the gRPC `SendEvent`
//! RPC consumes, encoded as raw protobuf bytes (`application/x-protobuf`),
//! and responds with the `EventAck` protobuf message.
//!
//! This transport exists for deployments where the server sits behind an
//! HTTPS-only ingress or API gateway that cannot forward plaintext gRPC —
//! the events travel as an ordinary HTTPS POST instead.

#[cfg(test)]
use crate::storage::repository::equal_retention;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use prost::Message;

use crate::error::{AppError, Result};
use crate::http::server::AppState;
use crate::proto;

fn ack_response(ack: &proto::EventAck, batch_size: usize) -> Response {
  (
    [
      ("content-type", "application/x-protobuf".to_owned()),
      ("stove-event-batch-size", batch_size.to_string()),
    ],
    ack.encode_to_vec(),
  )
    .into_response()
}

/// `POST /api/v1/events` — ingest a single protobuf-encoded `DashboardEvent`.
#[utoipa::path(
  post,
  path = "/api/v1/events",
  tag = "ingestion",
  request_body(
    content = inline(crate::http::openapi::ProtobufBody),
    content_type = "application/x-protobuf",
    description = "Binary stove.dashboard.v1.DashboardEvent generated from stove-dashboard-api"
  ),
  responses(
    (
      status = 200,
      description = "Event committed or recognized as a duplicate",
      body = inline(crate::http::openapi::ProtobufBody),
      content_type = "application/x-protobuf"
    ),
    (status = 400, description = "Malformed protobuf or invalid dashboard event"),
    (status = 500, description = "Event could not be persisted"),
    (status = 503, description = "Database connection unavailable")
  )
)]
pub async fn post_event(State(state): State<AppState>, body: Bytes) -> Result<impl IntoResponse> {
  let event = proto::DashboardEvent::decode(body.as_ref())
    .map_err(|error| AppError::InvalidEvent(format!("invalid protobuf DashboardEvent: {error}")))?;
  let ack = state.ingestor.ingest(&event)?;
  Ok(ack_response(&ack, state.ingestor.batching.http_batch_size))
}

/// Length-delimited dashboard events in queue order. A failed request may have a committed prefix.
#[utoipa::path(
  post,
  path = "/api/v1/events/batch",
  tag = "ingestion",
  request_body(content = inline(crate::http::openapi::ProtobufBody), content_type = "application/x-protobuf",
    description = "Length-delimited DashboardEvents with stable IDs and sequences, up to the advertised Stove-Event-Batch-Size"),
  responses(
    (status = 200, description = "Every event committed; acknowledgement identifies the last event",
      body = inline(crate::http::openapi::ProtobufBody), content_type = "application/x-protobuf"),
    (status = 400, description = "Invalid batch or event"),
    (status = 413, description = "Batch exceeds the request size limit"),
    (status = 500, description = "Event could not be persisted"),
    (status = 503, description = "Database connection unavailable")
  )
)]
pub async fn post_event_batch(
  State(state): State<AppState>,
  mut body: Bytes,
) -> Result<impl IntoResponse> {
  let batch_size = state.ingestor.batching.http_batch_size;
  let mut events = Vec::new();
  while !body.is_empty() {
    if events.len() == batch_size {
      return Err(AppError::InvalidEvent("too many events in batch".into()));
    }
    let event = proto::DashboardEvent::decode_length_delimited(&mut body)
      .map_err(|e| AppError::InvalidEvent(format!("invalid protobuf event in batch: {e}")))?;
    if event.event_id.is_empty() || event.sequence == 0 {
      return Err(AppError::InvalidEvent(
        "batch events require an event ID and sequence".into(),
      ));
    }
    events.push(event);
  }
  let ack = tokio::task::spawn_blocking(move || state.ingestor.ingest_batch(&events))
    .await
    .map_err(|e| AppError::Startup(format!("event batch task failed: {e}")))??;
  Ok(ack_response(&ack, batch_size))
}

#[cfg(test)]
mod tests {
  use std::sync::Arc;

  use prost::Message;

  use super::*;
  use crate::http::server::create_router;
  use crate::ingest::EventIngestor;
  use crate::sse::manager::SseManager;
  use crate::storage::repository::Repository;

  async fn spawn_server() -> (String, Arc<Repository>) {
    spawn_server_with_batching(crate::config::EventBatching::default()).await
  }

  async fn spawn_server_with_batching(
    batching: crate::config::EventBatching,
  ) -> (String, Arc<Repository>) {
    let repository = Arc::new(Repository::connect_sqlite(":memory:", &equal_retention(1)).unwrap());
    let sse_manager = Arc::new(SseManager::new());
    let ingestor =
      EventIngestor::new(repository.clone(), sse_manager.clone()).with_batching(batching);
    let router = create_router(repository.clone(), sse_manager, ingestor);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
      axum::serve(listener, router).await.unwrap();
    });
    (format!("http://{address}"), repository)
  }

  fn run_started_event(run_id: &str) -> proto::DashboardEvent {
    proto::DashboardEvent {
      run_id: run_id.to_string(),
      event_id: "event-1".to_string(),
      sequence: 1,
      event: Some(proto::dashboard_event::Event::RunStarted(
        proto::RunStartedEvent {
          timestamp: Some(prost_types::Timestamp {
            seconds: 1_704_067_200,
            nanos: 0,
          }),
          app_name: "http-ingested-app".to_string(),
          systems: vec!["HTTP".to_string()],
          stove_version: "0.27.0".to_string(),
          metadata: [("team".to_string(), "productivity".to_string())].into(),
        },
      )),
    }
  }

  #[tokio::test]
  async fn post_event_accepts_protobuf_dashboard_event() {
    let (base_url, repository) = spawn_server().await;

    let response = reqwest::Client::new()
      .post(format!("{base_url}/api/v1/events"))
      .header("content-type", "application/x-protobuf")
      .body(run_started_event("run-http-1").encode_to_vec())
      .send()
      .await
      .unwrap();

    assert_eq!(response.status(), reqwest::StatusCode::OK);
    assert_eq!(response.headers()["stove-event-batch-size"], "256");
    let ack = proto::EventAck::decode(response.bytes().await.unwrap().as_ref()).unwrap();
    assert!(ack.accepted);
    assert_eq!(ack.event_id, "event-1");
    assert_eq!(ack.sequence, 1);
    assert!(!ack.duplicate);

    let runs = repository
      .get_run_page(
        &crate::storage::repository::RunFilter {
          app: None,
          ..Default::default()
        },
        100,
        None,
      )
      .map(|page| page.runs)
      .unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].app_name, "http-ingested-app");
    assert_eq!(
      runs[0].metadata.get("team").map(String::as_str),
      Some("productivity")
    );
  }

  #[tokio::test]
  async fn batch_replays_a_committed_prefix_and_acknowledges_the_last_event() {
    let (base, repository) = spawn_server().await;
    let client = reqwest::Client::new();
    let first = run_started_event("run-batch");
    let mut second = proto::DashboardEvent {
      run_id: first.run_id.clone(),
      event_id: "event-2".into(),
      sequence: 2,
      ..Default::default()
    };
    let post = |events: &[&proto::DashboardEvent]| {
      let mut body = Vec::new();
      for event in events {
        event.encode_length_delimited(&mut body).unwrap();
      }
      client
        .post(format!("{base}/api/v1/events/batch"))
        .body(body)
        .send()
    };
    assert_eq!(post(&[&first, &second]).await.unwrap().status(), 400);
    assert_eq!(repository.latest_live_event_id().unwrap(), 1);
    second.event = Some(proto::dashboard_event::Event::TestStarted(
      proto::TestStartedEvent {
        test_id: "test".into(),
        ..Default::default()
      },
    ));
    for duplicate in [false, true] {
      let response = post(&[&first, &second]).await.unwrap();
      assert_eq!(response.status(), 200);
      let ack = proto::EventAck::decode(response.bytes().await.unwrap()).unwrap();
      assert!(ack.accepted);
      assert_eq!(ack.event_id, second.event_id);
      assert_eq!(ack.sequence, 2);
      assert_eq!(ack.duplicate, duplicate);
    }
    assert_eq!(repository.latest_live_event_id().unwrap(), 2);
  }

  #[tokio::test]
  async fn batch_rejects_empty_unidentified_and_excess_events_before_committing() {
    let (base, repository) =
      spawn_server_with_batching(crate::config::EventBatching::new(2, 1).unwrap()).await;
    let event = run_started_event("run-batch");
    let frame = event.encode_length_delimited_to_vec();
    for body in [
      vec![],
      vec![0xff],
      proto::DashboardEvent::default().encode_length_delimited_to_vec(),
      frame.repeat(3),
    ] {
      let response = reqwest::Client::new()
        .post(format!("{base}/api/v1/events/batch"))
        .body(body)
        .send()
        .await
        .unwrap();
      assert_eq!(response.status(), 400);
    }
    assert_eq!(repository.latest_live_event_id().unwrap(), 0);

    let response = reqwest::Client::new()
      .post(format!("{base}/api/v1/events"))
      .body(event.encode_to_vec())
      .send()
      .await
      .unwrap();
    assert_eq!(response.headers()["stove-event-batch-size"], "2");
    let response = reqwest::Client::new()
      .post(format!("{base}/api/v1/events/batch"))
      .body(frame.repeat(2))
      .send()
      .await
      .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["stove-event-batch-size"], "2");
  }

  #[tokio::test]
  async fn post_event_accepts_payload_larger_than_axum_default() {
    let (base_url, _) = spawn_server().await;
    let mut event = run_started_event("run-http-large");
    if let Some(proto::dashboard_event::Event::RunStarted(start)) = &mut event.event {
      start.systems.push("x".repeat(3 * 1024 * 1024));
    }

    let response = reqwest::Client::new()
      .post(format!("{base_url}/api/v1/events"))
      .body(event.encode_to_vec())
      .send()
      .await
      .unwrap();

    assert_eq!(response.status(), reqwest::StatusCode::OK);
  }

  #[tokio::test]
  async fn post_event_marks_replayed_event_as_duplicate() {
    let (base_url, repository) = spawn_server().await;
    let client = reqwest::Client::new();

    let post = || {
      let body = run_started_event("run-http-dup").encode_to_vec();
      client
        .post(format!("{base_url}/api/v1/events"))
        .body(body)
        .send()
    };

    let first = post().await.unwrap();
    let first_ack = proto::EventAck::decode(first.bytes().await.unwrap().as_ref()).unwrap();
    assert!(first_ack.accepted);
    assert!(!first_ack.duplicate);

    let second = post().await.unwrap();
    let second_ack = proto::EventAck::decode(second.bytes().await.unwrap().as_ref()).unwrap();
    assert!(second_ack.accepted);
    assert!(second_ack.duplicate);

    assert_eq!(
      repository
        .get_run_page(
          &crate::storage::repository::RunFilter {
            app: None,
            ..Default::default()
          },
          100,
          None
        )
        .map(|page| page.runs)
        .unwrap()
        .len(),
      1
    );
  }

  #[tokio::test]
  async fn post_event_rejects_malformed_body() {
    let (base_url, _) = spawn_server().await;

    let response = reqwest::Client::new()
      .post(format!("{base_url}/api/v1/events"))
      .body(vec![0xFF_u8, 0xFF, 0xFF])
      .send()
      .await
      .unwrap();

    assert_eq!(response.status(), reqwest::StatusCode::BAD_REQUEST);
  }

  #[tokio::test]
  async fn post_event_rejects_event_without_payload() {
    let (base_url, _) = spawn_server().await;
    let empty = proto::DashboardEvent {
      run_id: "run-http-empty".to_string(),
      ..Default::default()
    };

    let response = reqwest::Client::new()
      .post(format!("{base_url}/api/v1/events"))
      .body(empty.encode_to_vec())
      .send()
      .await
      .unwrap();

    assert_eq!(response.status(), reqwest::StatusCode::BAD_REQUEST);
  }

  #[tokio::test]
  async fn swagger_ui_documents_protobuf_ingestion() {
    let repository = Arc::new(Repository::connect_sqlite(":memory:", &equal_retention(1)).unwrap());
    let sse_manager = Arc::new(SseManager::new());
    let ingestor = EventIngestor::new(repository.clone(), sse_manager.clone());
    let router = axum::Router::new().nest(
      "/gateway/stove",
      create_router(repository, sse_manager, ingestor),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}/gateway/stove", listener.local_addr().unwrap());
    tokio::spawn(async move {
      axum::serve(listener, router).await.unwrap();
    });
    let client = reqwest::Client::new();

    let document: serde_json::Value = client
      .get(format!("{base_url}/api-docs/openapi.json"))
      .send()
      .await
      .unwrap()
      .json()
      .await
      .unwrap();
    assert!(
      document["paths"]["/api/v1/events"]["post"]["requestBody"]["content"]
        ["application/x-protobuf"]
        .is_object()
    );
    assert_eq!(
      document["paths"]["/api/v1/events"]["post"]["requestBody"]["content"]["application/x-protobuf"]
        ["schema"]["type"],
      "string"
    );
    assert_eq!(
      document["paths"]["/api/v1/events"]["post"]["requestBody"]["content"]["application/x-protobuf"]
        ["schema"]["format"],
      "binary"
    );
    assert!(
      document["paths"]["/api/v1/events"]["post"]["responses"]["200"]["content"]
        ["application/x-protobuf"]
        .is_object()
    );
    assert_eq!(
      document["paths"]["/api/v1/events"]["post"]["responses"]["200"]["content"]["application/x-protobuf"]
        ["schema"]["format"],
      "binary"
    );
    assert_eq!(document["servers"][0]["url"], "..");
    assert_eq!(document["paths"].as_object().unwrap().len(), 42);
    assert!(document["paths"]["/api/v1/runs/{run_id}/heap-diagnostics"]["get"].is_object());
    assert!(document["paths"]["/api/v1/apps/{app_name}/heap-trends"]["get"].is_object());
    assert!(document["paths"]["/api/v1/runs/metadata"]["get"].is_object());
    assert!(document["paths"]["/api/v1/agent-setup"]["get"].is_object());
    assert!(document["paths"]["/api/v1/top-filter"]["get"].is_object());
    assert!(document["paths"]["/api/v1/admin/top-filter"]["put"].is_object());
    assert!(document["paths"]["/api/v1/admin/idle-timeout"]["put"].is_object());
    assert!(document["paths"]["/api/v1/health"].is_object());
    assert!(document["paths"]["/metrics"]["get"].is_object());
    assert!(document["paths"]["/api/v1/runs"].is_object());
    assert!(document["paths"]["/api/v1/admin/status"].is_object());
    assert!(document["paths"]["/api/v1/events/stream"].is_object());

    let ui = client
      .get(format!("{base_url}/swagger-ui/swagger-initializer.js"))
      .send()
      .await
      .unwrap()
      .text()
      .await
      .unwrap();
    assert!(ui.contains("../api-docs/openapi.json"));
  }
}

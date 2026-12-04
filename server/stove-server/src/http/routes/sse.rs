use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::sse::{Event, KeepAlive, Sse};
use tokio::sync::mpsc::Sender;
use tokio::sync::{mpsc, watch};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::ReceiverStream;

use crate::http::server::AppState;
use crate::ingest::StoredLiveEvent;
use crate::storage::repository::Repository;

const REPLAY_PAGE_SIZE: usize = 64;

/// SSE endpoint that streams dashboard events to connected browser clients.
///
/// Sends a keep-alive comment every 15 seconds to prevent proxies and browsers
/// from closing the connection during long-running tests.
#[utoipa::path(
  get,
  path = "/api/v1/events/stream",
  tag = "events",
  params(("last-event-id" = Option<u64>, Header, description = "Resume after this event")),
  responses((status = 200, description = "Live dashboard event stream. Each data field contains a JSON LiveDashboardEvent; keep-alives are SSE comments.", content_type = "text/event-stream"))
)]
pub async fn sse_handler(
  State(state): State<AppState>,
  headers: HeaderMap,
) -> Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>> {
  // Subscribe before reading the durable tail so commits during setup are
  // covered by the initial replay or a cursor update.
  let live = state.sse_manager.subscribe();
  let latest = state
    .repository
    .latest_live_event_id()
    .unwrap_or_else(|error| {
      state
        .repository
        .metrics
        .app
        .stream_errors
        .with_label_values(&["sse"])
        .inc();
      tracing::warn!(%error, "Failed to establish the SSE cursor");
      state.sse_manager.latest_id()
    });
  let cursor = last_event_id(&headers).unwrap_or(latest);
  let repository = state.repository.clone();
  let (sender, receiver) = mpsc::channel(1);
  tokio::spawn(forward_events(repository, live, cursor, latest, sender));

  let active = state.repository.metrics.app.stream("sse");
  let stream = ReceiverStream::new(receiver).map(move |event| {
    let _ = &active;
    event
  });
  Sse::new(stream).keep_alive(
    KeepAlive::new()
      .interval(Duration::from_secs(15))
      .text("keep-alive"),
  )
}

fn last_event_id(headers: &HeaderMap) -> Option<u64> {
  headers
    .get("last-event-id")
    .and_then(|value| value.to_str().ok())
    .and_then(|value| value.parse().ok())
}

async fn forward_events(
  repository: Arc<Repository>,
  mut live: watch::Receiver<u64>,
  mut cursor: u64,
  mut latest: u64,
  sender: Sender<Result<Event, Infallible>>,
) {
  loop {
    if !replay_available(repository.as_ref(), &sender, &mut cursor, latest).await {
      return;
    }

    tokio::select! {
      () = sender.closed() => return,
      changed = live.changed() => {
        if changed.is_err() {
          return;
        }
      }
    }
    latest = *live.borrow_and_update();
  }
}

async fn replay_available(
  repository: &Repository,
  sender: &Sender<Result<Event, Infallible>>,
  cursor: &mut u64,
  latest: u64,
) -> bool {
  while *cursor < latest {
    let events = match repository.live_events_after(*cursor, REPLAY_PAGE_SIZE) {
      Ok(events) => events,
      Err(error) => {
        repository
          .metrics
          .app
          .stream_errors
          .with_label_values(&["sse"])
          .inc();
        tracing::warn!(%error, "Failed to replay durable dashboard live events");
        return false;
      }
    };
    if events.is_empty() {
      return true;
    }
    for event in events {
      *cursor = event.id;
      if sender.send(Ok(to_sse_event(event))).await.is_err() {
        return false;
      }
    }
  }
  true
}

fn to_sse_event(event: StoredLiveEvent) -> Event {
  Event::default().id(event.id.to_string()).data(event.json)
}

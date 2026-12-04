use std::sync::Arc;
use std::time::Duration;

use tokio::task::JoinHandle;
use tracing::warn;

use super::manager::SseManager;
use crate::storage::repository::Repository;

const POLL_INTERVAL: Duration = Duration::from_millis(250);

/// Publishes the durable log cursor to this pod's SSE clients.
/// Polling is the correctness mechanism; `PostgreSQL` notifications only shorten wake-up latency.
pub fn spawn(repository: Arc<Repository>, manager: Arc<SseManager>) -> JoinHandle<()> {
  // Establish the fallback cursor before the HTTP server can accept clients.
  let startup = repository.metrics.app.worker("live_event_cursor");
  let cursor_result = repository.latest_live_event_id();
  startup.finish(cursor_result.is_ok());
  let cursor = cursor_result.unwrap_or_else(|error| {
    warn!(%error, "Failed to establish initial durable live-event cursor");
    0
  });
  manager.publish(cursor);

  tokio::spawn(async move {
    let mut notifications = repository.subscribe_live_event_notifications();
    let mut interval = tokio::time::interval(POLL_INTERVAL);

    loop {
      tokio::select! {
        _ = interval.tick() => {}
        () = manager.wait_for_commit() => {}
        notification = notifications.recv() => {
          if notification.is_none() {
            // SQLite and failed PostgreSQL listeners use periodic polling only.
            interval.tick().await;
          }
        }
      }

      let attempt = repository.metrics.app.worker("live_event_relay");
      let result = repository.latest_live_event_id();
      attempt.finish(result.is_ok());
      match result {
        Ok(id) => manager.publish(id),
        Err(error) => warn!(%error, "Failed to read durable dashboard live-event cursor"),
      }
    }
  })
}

#[cfg(test)]
mod tests {
  use std::sync::Arc;
  use std::time::Duration;

  use super::spawn;
  use crate::ingest::EventIngestor;
  use crate::proto;
  use crate::sse::manager::SseManager;
  use crate::storage::repository::Repository;
  use crate::storage::repository::equal_retention;

  fn run_started(run_id: &str, event_id: &str) -> proto::DashboardEvent {
    proto::DashboardEvent {
      run_id: run_id.to_string(),
      event_id: event_id.to_string(),
      sequence: 1,
      event: Some(proto::dashboard_event::Event::RunStarted(
        proto::RunStartedEvent {
          timestamp: Some(prost_types::Timestamp {
            seconds: 1_704_067_200,
            nanos: 0,
          }),
          app_name: "relay-test".to_string(),
          ..Default::default()
        },
      )),
    }
  }

  #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
  async fn restart_initializes_the_cursor_and_publishes_later_commits() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("relay.db");
    let repository = Arc::new(
      Repository::connect_sqlite(database.to_str().unwrap(), &equal_retention(0))
        .expect("database should open"),
    );
    let old_manager = Arc::new(SseManager::new());
    EventIngestor::new(repository.clone(), old_manager)
      .ingest(&run_started("old-run", "old-event"))
      .unwrap();

    let manager = Arc::new(SseManager::new());
    let relay = spawn(repository.clone(), manager.clone());
    let mut receiver = manager.subscribe();
    assert_eq!(*receiver.borrow_and_update(), 1);

    EventIngestor::new(repository, manager)
      .ingest(&run_started("new-run", "new-event"))
      .unwrap();

    tokio::time::timeout(Duration::from_secs(1), receiver.changed())
      .await
      .expect("new event should be published")
      .unwrap();
    assert_eq!(*receiver.borrow_and_update(), 2);
    relay.abort();
  }
}

mod convert;
mod environment;
mod events;
mod preparers;

use std::sync::Arc;

use tracing::warn;
use uuid::Uuid;

use crate::config::EventBatching;
use crate::error::AppError;
use crate::error::Result as AppResult;
use crate::proto;
use crate::sse::manager::SseManager;
use crate::storage::repository::Repository;

pub use events::*;

pub(crate) const MAX_BATCH_BYTES: usize = 1024 * 1024;

pub(crate) fn push_batch_event(
  events: &mut Vec<proto::DashboardEvent>,
  event: proto::DashboardEvent,
  limit: usize,
) -> AppResult<()> {
  if events.len() >= limit {
    return Err(AppError::InvalidEvent("too many events in batch".into()));
  }
  if event.event_id.is_empty() || event.sequence == 0 {
    return Err(AppError::InvalidEvent(
      "batch events require an event ID and sequence".into(),
    ));
  }
  events.push(event);
  Ok(())
}

/// Receives dashboard events from Stove test processes, commits them
/// transactionally, then fans committed events out to the live UI.
///
/// Shared by the gRPC service and the HTTP ingestion endpoint so both
/// transports apply identical validation, deduplication, and broadcast rules.
#[derive(Clone)]
pub struct EventIngestor {
  pub(crate) batching: EventBatching,
  repository: Arc<Repository>,
  sse_manager: Arc<SseManager>,
}

impl EventIngestor {
  #[must_use]
  pub fn new(repository: Arc<Repository>, sse_manager: Arc<SseManager>) -> Self {
    Self {
      batching: EventBatching::default(),
      repository,
      sse_manager,
    }
  }

  #[must_use]
  pub fn with_batching(mut self, batching: EventBatching) -> Self {
    self.batching = batching;
    self
  }

  pub(crate) fn metrics(&self) -> &Arc<crate::metrics::AppMetrics> {
    &self.repository.metrics.app
  }

  /// Commit an event transactionally before acknowledging it to the producer.
  pub(crate) fn ingest(&self, event: &proto::DashboardEvent) -> AppResult<proto::EventAck> {
    self.ingest_batch(std::slice::from_ref(event))
  }

  pub(crate) async fn ingest_request_batch(
    &self,
    events: Vec<proto::DashboardEvent>,
  ) -> AppResult<proto::EventAck> {
    let ingestor = self.clone();
    tokio::task::spawn_blocking(move || ingestor.ingest_batch(&events))
      .await
      .map_err(|e| AppError::Startup(format!("event batch task failed: {e}")))?
  }

  pub(crate) fn ingest_batch(
    &self,
    events: &[proto::DashboardEvent],
  ) -> AppResult<proto::EventAck> {
    let last = events
      .last()
      .ok_or_else(|| AppError::InvalidEvent("empty event batch".into()))?;
    let mut ack = proto::EventAck {
      event_id: last.event_id.clone(),
      sequence: last.sequence,
      ..Self::accepted_ack()
    };
    for group in self
      .repository
      .event_groups(events, self.batching.postgres_group)
    {
      let measurements: Vec<_> = group.iter().map(|_| self.metrics().ingest()).collect();
      let duplicates = self.repository.commit_dashboard_group(group)?;
      ack.duplicate = duplicates == group.len();
      if !ack.duplicate {
        self.sse_manager.notify_commit();
      }
      for (index, measurement) in measurements.into_iter().enumerate() {
        measurement.finish(index < duplicates);
      }
    }
    Ok(ack)
  }

  pub(crate) fn accepted_ack() -> proto::EventAck {
    proto::EventAck {
      accepted: true,
      ..Default::default()
    }
  }
}

impl From<&proto::DashboardEvent> for EventIdentity {
  fn from(event: &proto::DashboardEvent) -> Self {
    Self {
      event_id: if event.event_id.is_empty() {
        Uuid::new_v4().to_string()
      } else {
        event.event_id.clone()
      },
      sequence: (event.sequence > 0).then_some(event.sequence),
    }
  }
}

pub(crate) trait EventReads {
  fn open_assertion(
    &mut self,
    run: &str,
    test: &str,
    key: &str,
  ) -> AppResult<Option<crate::storage::models::OpenAssertion>>;
  fn trace_test_id(&mut self, run: &str, trace: &str) -> AppResult<Option<String>>;

  fn prepare_event(&mut self, event: &proto::DashboardEvent) -> AppResult<PreparedDashboardEvent> {
    let Some(inner_event) = &event.event else {
      warn!("Received DashboardEvent with no event payload");
      return Err(AppError::InvalidEvent(
        "dashboard event has no payload".to_string(),
      ));
    };

    match inner_event {
      proto::dashboard_event::Event::RunEnvironment(inner) => {
        environment::prepare(&event.run_id, inner)
      }
      proto::dashboard_event::Event::ApplicationMetrics(inner) => {
        crate::application_metrics::prepare(&event.run_id, inner)
      }
      proto::dashboard_event::Event::HeapDiagnostics(inner) => {
        crate::heap::prepare(&event.run_id, inner)
      }
      proto::dashboard_event::Event::RunStarted(inner) => {
        Ok(preparers::prepare_run_started(&event.run_id, inner))
      }
      proto::dashboard_event::Event::RunEnded(inner) => {
        Ok(preparers::prepare_run_ended(&event.run_id, inner))
      }
      proto::dashboard_event::Event::TestStarted(inner) => {
        Ok(preparers::prepare_test_started(&event.run_id, inner))
      }
      proto::dashboard_event::Event::TestEnded(inner) => {
        preparers::prepare_test_ended(&event.run_id, inner)
      }
      proto::dashboard_event::Event::EntryRecorded(inner) => {
        let correlation_key = preparers::assertion_correlation_key(inner)?;
        let open_assertion =
          self.open_assertion(&event.run_id, &inner.test_id, &correlation_key)?;
        preparers::prepare_entry_recorded(&event.run_id, inner, open_assertion)
      }
      proto::dashboard_event::Event::SpanRecorded(inner) => {
        let trace_test_id = self.trace_test_id(&event.run_id, &inner.trace_id)?;
        preparers::prepare_span_recorded(&event.run_id, inner, trace_test_id)
      }
      proto::dashboard_event::Event::Snapshot(inner) => {
        Ok(preparers::prepare_snapshot(&event.run_id, inner))
      }
      proto::dashboard_event::Event::MockInteraction(inner) => {
        preparers::prepare_mock_interaction(&event.run_id, inner)
      }
      proto::dashboard_event::Event::MockWarning(inner) => {
        Ok(preparers::prepare_mock_warning(&event.run_id, inner))
      }
    }
  }
}

#[cfg(test)]
mod tests;

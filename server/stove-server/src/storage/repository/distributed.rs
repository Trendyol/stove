use super::{Backend, Repository};
use crate::error::{AppError, Result};
use crate::ingest::{CommitOutcome, StoredLiveEvent};
use crate::proto::DashboardEvent;
use tokio::sync::mpsc;

pub(super) type StoredEventIdentity = (String, Option<i64>, i64);

pub(super) fn sequence_to_i64(sequence: Option<u64>, backend: &str) -> Result<Option<i64>> {
  sequence
    .map(i64::try_from)
    .transpose()
    .map_err(|_| AppError::InvalidEvent(format!("event sequence exceeds {backend} range")))
}

pub(super) fn live_event_id_to_u64(value: i64) -> Result<u64> {
  u64::try_from(value)
    .map_err(|_| AppError::Startup(format!("invalid negative live event id {value}")))
}

pub(super) fn duplicate_outcome(
  event_id: &str,
  run_id: &str,
  sequence: Option<i64>,
  stored: Option<&StoredEventIdentity>,
) -> Result<Option<CommitOutcome>> {
  let Some((stored_run_id, stored_sequence, live_event_id)) = stored else {
    return Ok(None);
  };
  if stored_run_id != run_id || *stored_sequence != sequence {
    return Err(conflicting_event_id(event_id));
  }
  Ok(Some(CommitOutcome {
    duplicate: true,
    live_event_id: live_event_id_to_u64(*live_event_id)?,
  }))
}

pub(super) fn conflicting_event_id(event_id: &str) -> AppError {
  AppError::InvalidEvent(format!(
    "event id `{event_id}` was already used with different ordering metadata"
  ))
}

pub(super) fn verify_next_sequence(
  run_id: &str,
  event_id: &str,
  previous: i64,
  sequence: i64,
  owner: impl FnOnce() -> Result<Option<String>>,
) -> Result<()> {
  if previous.checked_add(1) == Some(sequence) {
    return Ok(());
  }
  let reason = match owner()? {
    Some(id) => {
      format!("sequence {sequence} for run `{run_id}` belongs to event `{id}`, not `{event_id}`")
    }
    None => format!(
      "expected sequence {} for run `{run_id}`, received {sequence}",
      i128::from(previous) + 1
    ),
  };
  Err(AppError::InvalidEvent(reason))
}

impl Repository {
  #[must_use]
  pub fn subscribe_live_event_notifications(&self) -> mpsc::UnboundedReceiver<()> {
    match &self.backend {
      Backend::Sqlite(_) => {
        let (_sender, receiver) = mpsc::unbounded_channel();
        receiver
      }
      Backend::Postgres(postgres) => postgres.subscribe_live_event_notifications(),
    }
  }

  pub(crate) fn event_groups<'a>(
    &self,
    events: &'a [DashboardEvent],
    postgres_group_size: usize,
  ) -> impl Iterator<Item = &'a [DashboardEvent]> {
    use crate::proto::dashboard_event::Event::{RunEnded, RunStarted};
    // Lifecycle events take different locks; legacy unsequenced events stand alone.
    let can_group =
      |e: &DashboardEvent| e.sequence > 0 && !matches!(e.event, Some(RunStarted(_) | RunEnded(_)));
    let limit = match self.backend {
      Backend::Sqlite(_) => 1,
      Backend::Postgres(_) => postgres_group_size,
    };
    events
      .chunk_by(move |a, b| {
        can_group(a)
          && can_group(b)
          && a.run_id == b.run_id
          && a.sequence.checked_add(1) == Some(b.sequence)
      })
      .flat_map(move |run| run.chunks(limit))
  }

  /// Returns the number of previously committed events at the start of the group.
  pub(crate) fn commit_dashboard_group(&self, events: &[DashboardEvent]) -> Result<usize> {
    let duplicates =
      self.with_backend("commit_dashboard_event", "write", |backend| match backend {
        Backend::Sqlite(sqlite) => Ok(usize::from(
          sqlite.commit_dashboard_event(&events[0])?.duplicate,
        )),
        Backend::Postgres(postgres) => postgres.commit_dashboard_group(events),
      })?;
    self
      .metrics
      .increment("events_duplicate", duplicates as u64);
    self
      .metrics
      .increment("events_committed", (events.len() - duplicates) as u64);
    Ok(duplicates)
  }

  pub fn latest_live_event_id(&self) -> Result<u64> {
    self.with_backend("latest_live_event_id", "read", |backend| match backend {
      Backend::Sqlite(sqlite) => sqlite.latest_live_event_id(),
      Backend::Postgres(postgres) => postgres.latest_live_event_id(),
    })
  }

  pub fn live_events_after(&self, after_id: u64, limit: usize) -> Result<Vec<StoredLiveEvent>> {
    self.with_backend("live_events_after", "read", |backend| match backend {
      Backend::Sqlite(sqlite) => sqlite.live_events_after(after_id, limit),
      Backend::Postgres(postgres) => postgres.live_events_after(after_id, limit),
    })
  }
}

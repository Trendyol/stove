use super::{Backend, Repository};
use crate::error::{AppError, Result};
use crate::proto::DashboardEvent;
pub(super) type StoredEventIdentity = (String, Option<i64>);

pub(super) fn sequence_to_i64(sequence: Option<u64>, backend: &str) -> Result<Option<i64>> {
  sequence
    .map(i64::try_from)
    .transpose()
    .map_err(|_| AppError::InvalidEvent(format!("event sequence exceeds {backend} range")))
}

pub(super) fn is_duplicate(
  event_id: &str,
  run_id: &str,
  sequence: Option<i64>,
  stored: Option<&StoredEventIdentity>,
) -> Result<bool> {
  let Some((stored_run_id, stored_sequence)) = stored else {
    return Ok(false);
  };
  if stored_run_id != run_id || *stored_sequence != sequence {
    return Err(conflicting_event_id(event_id));
  }
  Ok(true)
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
        Backend::Sqlite(sqlite) => Ok(usize::from(sqlite.commit_dashboard_event(&events[0])?)),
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
}

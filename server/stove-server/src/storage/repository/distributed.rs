use super::{Backend, Repository};
use crate::error::{AppError, Result};
use crate::ingest::{CommitOutcome, StoredLiveEvent};
use crate::proto::DashboardEvent;
use diesel::deserialize::QueryableByName;
use diesel::sql_types::{BigInt, Text};
use tokio::sync::mpsc;

pub(super) const LIVE_EVENT_PAGE_BYTES: i64 = 8 * 1024 * 1024;

#[derive(QueryableByName)]
pub(super) struct LiveEventRow {
  #[diesel(sql_type = BigInt)]
  id: i64,
  #[diesel(sql_type = Text)]
  json: String,
}

impl TryFrom<LiveEventRow> for StoredLiveEvent {
  type Error = AppError;

  fn try_from(row: LiveEventRow) -> Result<Self> {
    Ok(Self {
      id: live_event_id_to_u64(row.id)?,
      json: row.json,
    })
  }
}

// Size the prefix in the database before transferring the payloads. The first
// row always fits by itself so an oversized event cannot stall a cursor.
pub(super) fn live_event_page_sql(payload_bytes: &str) -> String {
  format!(
    "WITH candidates AS (
       SELECT id, {payload_bytes} AS bytes FROM live_events WHERE id > $1 ORDER BY id LIMIT $2
     ), sized AS (
       SELECT id, bytes, SUM(bytes) OVER (ORDER BY id) AS total FROM candidates
     )
     SELECT live_events.id, CAST(live_events.payload AS TEXT) AS json
     FROM sized JOIN live_events ON live_events.id = sized.id
     WHERE total <= $3 OR total = bytes ORDER BY live_events.id"
  )
}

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

#[cfg(test)]
pub(super) fn assert_live_event_page_byte_budget(repo: &Repository) {
  use crate::proto;
  repo
    .save_run_start("page", "app", "2026-01-01T00:00:00Z", &[])
    .unwrap();

  let write = |event_id: &str, payload: String| {
    let event = proto::DashboardEvent {
      run_id: "page".into(),
      event_id: event_id.into(),
      event: Some(proto::dashboard_event::Event::TestStarted(
        proto::TestStartedEvent {
          test_id: event_id.into(),
          test_name: payload,
          ..Default::default()
        },
      )),
      ..Default::default()
    };
    repo.commit_dashboard_group(&[event]).unwrap();
  };
  write("first", "é".repeat(2_500_000));
  write("second", "é".repeat(2_500_000));
  write("oversized", "z".repeat(9 * 1024 * 1024));
  write("last", String::new());

  let mut cursor = 0;
  for id in 1..=4 {
    let page = repo.live_events_after(cursor, 64).unwrap();
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].id, id);
    cursor = id;
  }
  assert_eq!(repo.live_events_after(cursor, 64).unwrap().len(), 0);
}

#[test]
fn sqlite_live_event_pages_respect_the_byte_budget() {
  let repo = Repository::connect_sqlite(":memory:", &super::equal_retention(1)).unwrap();
  assert_live_event_page_byte_budget(&repo);
}

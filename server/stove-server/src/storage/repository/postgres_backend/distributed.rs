use std::{
  collections::{HashMap, HashSet},
  time::Duration,
};

use diesel::dsl::max;
use diesel::prelude::*;
use diesel::sql_types::{Array, BigInt, Integer, Text};
use postgres::fallible_iterator::FallibleIterator;
use tokio::sync::mpsc;

use super::PostgresBackend;
use super::writes::{apply_event, retention_for_write_on};
use crate::error::Result;
use crate::ingest::{EventIdentity, EventReads, LiveDashboardEvent, StoredLiveEvent};
use crate::proto::{DashboardEvent, dashboard_event::Event};
use crate::storage::repository::distributed::{
  StoredEventIdentity, conflicting_event_id, duplicate_outcome, live_event_id_to_u64,
  sequence_to_i64, verify_next_sequence,
};
use crate::storage::schema::postgres::{dashboard_event_inbox as inbox, live_events, runs};

// PostgreSQL sequences allocate before commit, so two concurrent transactions can
// otherwise commit IDs out of order and make a cursor skip the lower ID forever.
// This two-key advisory lock uses a namespace separate from the per-run bigint lock
// and serializes only the small outbox-insertion tail of each transaction.
const LIVE_EVENT_ORDER_LOCK: &str = "SELECT pg_advisory_xact_lock(1937012086, 1)";

pub(super) struct PendingEvent {
  pub(super) id: String,
  pub(super) sequence: Option<i64>,
  pub(super) live: LiveDashboardEvent,
}

impl PostgresBackend {
  pub fn subscribe_live_event_notifications(&self) -> mpsc::UnboundedReceiver<()> {
    let (sender, receiver) = mpsc::unbounded_channel();
    let database_url = self.database_url().to_string();
    let metrics = self.metrics.app.clone();
    let listener = std::thread::Builder::new()
      .name("stove-postgres-live-events".to_string())
      .spawn(move || {
        while !sender.is_closed() {
          let attempt = metrics.worker("postgres_notifications");
          let result = listen_for_live_events(&database_url, &sender, &attempt);
          attempt.finish(result.is_ok());
          if let Err(error) = result {
            tracing::warn!(%error, "PostgreSQL live-event listener disconnected; reconnecting in one second, polling remains active");
            std::thread::sleep(Duration::from_secs(1));
          }
        }
      });
    if let Err(error) = listener {
      self
        .metrics
        .app
        .worker("postgres_notifications")
        .finish(false);
      tracing::warn!(%error, "Could not spawn PostgreSQL live-event listener; polling remains active");
    }
    receiver
  }

  pub fn commit_dashboard_group(&self, events: &[DashboardEvent]) -> Result<usize> {
    let run = &events[0].run_id;
    self.checkout_write()?.transaction(|conn| {
      // RunEnded is committed alone; policy changes and pruning take this lock first.
      let retention = if matches!(events[0].event, Some(Event::RunEnded(_))) {
        Some(retention_for_write_on(conn)?)
      } else {
        None
      };
      self.metrics.wait("advisory_run", "write", || {
        super::lifecycle::lock_run(conn, run)
      })?;

      let mut pending = apply_group(conn, run, events)?;
      let duplicates = events.len() - pending.len();
      let Some(first) = pending.first_mut() else {
        return Ok(duplicates);
      };
      if let Some(retention) = &retention {
        super::writes::prune_for_completed_run(conn, run, retention, Some(run))?;
      }
      super::lifecycle::touch_run(conn, run)?;
      if let crate::ingest::LiveDashboardPayload::RunStarted(payload) = &mut first.live.payload {
        payload.last_activity_at = runs::table
          .find(run)
          .select(runs::last_activity_at)
          .first(conn)?;
      }

      self.metrics.wait("advisory_live_event", "write", || {
        lock_live_event_order(conn)
      })?;
      record_receipts_and_notify(conn, run, &pending)?;
      Ok(duplicates)
    })
  }

  pub fn latest_live_event_id(&self) -> Result<u64> {
    let mut conn = self.checkout_read()?;
    let id = live_events::table
      .select(max(live_events::id))
      .first::<Option<i64>>(&mut *conn)?
      .unwrap_or_default();
    live_event_id_to_u64(id)
  }

  pub fn live_events_after(&self, after_id: u64, limit: usize) -> Result<Vec<StoredLiveEvent>> {
    let after_id = i64::try_from(after_id).unwrap_or(i64::MAX);
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let mut conn = self.checkout_read()?;
    live_events::table
      .filter(live_events::id.gt(after_id))
      .order(live_events::id)
      .limit(limit)
      .select((live_events::id, live_events::payload))
      .load::<(i64, serde_json::Value)>(&mut *conn)?
      .into_iter()
      .map(|(id, payload)| {
        Ok(StoredLiveEvent {
          id: live_event_id_to_u64(id)?,
          json: serde_json::to_string(&payload)?,
        })
      })
      .collect()
  }
}

fn apply_group(
  conn: &mut PgConnection,
  run: &str,
  events: &[DashboardEvent],
) -> Result<Vec<PendingEvent>> {
  // In a consecutive group a repeated ID necessarily names a different sequence.
  let mut ids = HashSet::with_capacity(events.len());
  for event in events {
    if !ids.insert(&event.event_id) {
      return Err(conflicting_event_id(&event.event_id));
    }
  }
  let stored = inbox::table
    .filter(inbox::event_id.eq_any(ids))
    .select((
      inbox::event_id,
      (inbox::run_id, inbox::sequence, inbox::live_event_id),
    ))
    .load::<(String, StoredEventIdentity)>(conn)?
    .into_iter()
    .collect::<HashMap<_, _>>();
  let mut pending = Vec::new();
  for event in events {
    let identity = EventIdentity::from(event);
    let sequence = sequence_to_i64(identity.sequence, "PostgreSQL")?;
    // Prepare even replays, and read earlier writes here for assertion and trace attribution.
    let prepared = conn.prepare_event(event)?;
    if duplicate_outcome(
      &identity.event_id,
      run,
      sequence,
      stored.get(&identity.event_id),
    )?
    .is_some()
    {
      continue;
    }
    // Once the first new sequence follows the stored maximum, all remaining events are new.
    if pending.is_empty() {
      verify_sequence(conn, run, sequence, &identity.event_id)?;
    }
    apply_event(conn, &prepared.persisted)?;
    pending.push(PendingEvent {
      id: identity.event_id,
      sequence,
      live: prepared.live,
    });
  }
  Ok(pending)
}

fn record_receipts_and_notify(
  conn: &mut PgConnection,
  run: &str,
  pending: &[PendingEvent],
) -> Result<()> {
  let ids = append_locked_live_events(conn, pending)?;
  let receipts = pending
    .iter()
    .zip(&ids)
    .map(|(event, id)| {
      (
        inbox::event_id.eq(&event.id),
        inbox::run_id.eq(run),
        inbox::sequence.eq(event.sequence),
        inbox::live_event_id.eq(id),
      )
    })
    .collect::<Vec<_>>();
  diesel::insert_into(inbox::table)
    .values(&receipts)
    .execute(conn)?;
  diesel::sql_query("SELECT pg_notify('stove_live_events', $1)")
    .bind::<Text, _>(ids.last().expect("nonempty group").to_string())
    .execute(conn)?;
  Ok(())
}

fn listen_for_live_events(
  database_url: &str,
  sender: &mpsc::UnboundedSender<()>,
  attempt: &crate::metrics::WorkerGuard,
) -> Result<()> {
  let mut client = super::database::connect_driver(database_url)?;
  client.batch_execute("LISTEN stove_live_events")?;
  let mut notifications = client.notifications();
  while !sender.is_closed() {
    attempt.heartbeat();
    if notifications
      .timeout_iter(Duration::from_secs(1))
      .next()?
      .is_some()
      && sender.send(()).is_err()
    {
      break;
    }
  }
  Ok(())
}

fn verify_sequence(
  conn: &mut PgConnection,
  run_id: &str,
  sequence: Option<i64>,
  event_id: &str,
) -> Result<()> {
  let Some(sequence) = sequence else {
    return Ok(());
  };
  let receipts = inbox::table.filter(inbox::run_id.eq(run_id));
  let previous = receipts
    .select(max(inbox::sequence))
    .first::<Option<i64>>(conn)?
    .unwrap_or_default();
  verify_next_sequence(run_id, event_id, previous, sequence, || {
    Ok(
      receipts
        .filter(inbox::sequence.eq(sequence))
        .select(inbox::event_id)
        .first(conn)
        .optional()?,
    )
  })
}

pub(super) fn lock_live_event_order(conn: &mut PgConnection) -> Result<()> {
  diesel::sql_query(LIVE_EVENT_ORDER_LOCK).execute(conn)?;
  Ok(())
}

pub(super) fn append_locked_live_events(
  conn: &mut PgConnection,
  pending: &[PendingEvent],
) -> Result<Vec<i64>> {
  // Reserve cursor IDs under the commit-order lock so the payload and receipt can be inserted in bulk.
  let ids: Vec<i64> = diesel::select(
    diesel::dsl::sql::<Array<BigInt>>(
      "ARRAY(SELECT nextval(pg_get_serial_sequence('live_events','id')) FROM generate_series(1,",
    )
    .bind::<Integer, _>(i32::try_from(pending.len()).expect("bounded group"))
    .sql(") ORDER BY 1)"),
  )
  .get_result(conn)?;
  let rows = pending
    .iter()
    .zip(&ids)
    .map(|(event, &id)| {
      let live = &event.live;
      Ok((
        live_events::id.eq(id),
        live_events::event_id.eq(&event.id),
        live_events::run_id.eq(live.parent_run_id()),
        live_events::event_type.eq(live.event_type()),
        live_events::payload.eq(serde_json::to_value(
          live.clone().with_seq(live_event_id_to_u64(id)?),
        )?),
      ))
    })
    .collect::<Result<Vec<_>>>()?;
  diesel::insert_into(live_events::table)
    .values(&rows)
    .execute(conn)?;
  Ok(ids)
}

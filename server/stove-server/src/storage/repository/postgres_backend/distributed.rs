use super::PostgresBackend;
use super::writes::{apply_event, retention_for_write_on};
use crate::error::Result;
use crate::ingest::{EventIdentity, EventReads};
use crate::proto::{DashboardEvent, dashboard_event::Event};
use crate::storage::repository::distributed::{
  StoredEventIdentity, conflicting_event_id, is_duplicate, sequence_to_i64, verify_next_sequence,
};
use crate::storage::schema::postgres::dashboard_event_inbox as inbox;
use diesel::dsl::max;
use diesel::prelude::*;
use std::collections::{HashMap, HashSet};

impl PostgresBackend {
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

      let pending = apply_group(conn, run, events)?;
      let duplicates = events.len() - pending.len();
      if pending.is_empty() {
        return Ok(duplicates);
      }
      if let Some(retention) = &retention {
        super::writes::prune_for_completed_run(conn, run, retention, Some(run))?;
      }
      super::lifecycle::touch_run(conn, run)?;
      let receipts = pending
        .iter()
        .map(|(id, sequence)| {
          (
            inbox::event_id.eq(id),
            inbox::run_id.eq(run),
            inbox::sequence.eq(sequence),
          )
        })
        .collect::<Vec<_>>();
      diesel::insert_into(inbox::table)
        .values(&receipts)
        .execute(conn)?;
      Ok(duplicates)
    })
  }
}

fn apply_group(
  conn: &mut PgConnection,
  run: &str,
  events: &[DashboardEvent],
) -> Result<Vec<(String, Option<i64>)>> {
  // In a consecutive group a repeated ID necessarily names a different sequence.
  let mut ids = HashSet::with_capacity(events.len());
  for event in events {
    if !ids.insert(&event.event_id) {
      return Err(conflicting_event_id(&event.event_id));
    }
  }
  let stored = inbox::table
    .filter(inbox::event_id.eq_any(ids))
    .select((inbox::event_id, (inbox::run_id, inbox::sequence)))
    .load::<(String, StoredEventIdentity)>(conn)?
    .into_iter()
    .collect::<HashMap<_, _>>();
  let mut pending = Vec::new();
  for event in events {
    let identity = EventIdentity::from(event);
    let sequence = sequence_to_i64(identity.sequence, "PostgreSQL")?;
    // Prepare even replays, and read earlier writes here for assertion attribution.
    let prepared = conn.prepare_event(event)?;
    if is_duplicate(
      &identity.event_id,
      run,
      sequence,
      stored.get(&identity.event_id),
    )? {
      continue;
    }
    // Once the first new sequence follows the stored maximum, all remaining events are new.
    if pending.is_empty() {
      verify_sequence(conn, run, sequence, &identity.event_id)?;
    }
    apply_event(conn, &prepared)?;
    pending.push((identity.event_id, sequence));
  }
  Ok(pending)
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

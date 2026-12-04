use diesel::dsl::max;
use diesel::prelude::*;

use super::SqliteBackend;
use super::writes::apply_persisted_event;
use crate::error::Result;
use crate::ingest::{EventIdentity, EventReads};
use crate::storage::repository::distributed::{
  StoredEventIdentity, is_duplicate, sequence_to_i64, verify_next_sequence,
};
use crate::storage::schema::sqlite::dashboard_event_inbox;

impl SqliteBackend {
  pub fn commit_dashboard_event(&self, event: &crate::proto::DashboardEvent) -> Result<bool> {
    let identity = EventIdentity::from(event);
    let sequence = sequence_to_i64(identity.sequence, "SQLite")?;
    let mut database = self.lock_write();
    database.conn().transaction(|conn| {
      let prepared = conn.prepare_event(event)?;
      let stored = dashboard_event_inbox::table
        .find(&identity.event_id)
        .select((
          dashboard_event_inbox::run_id,
          dashboard_event_inbox::sequence,
        ))
        .first::<StoredEventIdentity>(conn)
        .optional()?;
      if is_duplicate(&identity.event_id, &event.run_id, sequence, stored.as_ref())? {
        return Ok(true);
      }

      verify_sequence(conn, &event.run_id, sequence, &identity.event_id)?;
      apply_persisted_event(conn, &prepared)?;
      super::lifecycle::touch_run(conn, &event.run_id)?;

      diesel::insert_into(dashboard_event_inbox::table)
        .values((
          dashboard_event_inbox::event_id.eq(&identity.event_id),
          dashboard_event_inbox::run_id.eq(&event.run_id),
          dashboard_event_inbox::sequence.eq(sequence),
        ))
        .execute(conn)?;
      Ok(false)
    })
  }
}

fn verify_sequence(
  conn: &mut SqliteConnection,
  run_id: &str,
  sequence: Option<i64>,
  event_id: &str,
) -> Result<()> {
  let Some(sequence) = sequence else {
    return Ok(());
  };
  let receipts = dashboard_event_inbox::table.filter(dashboard_event_inbox::run_id.eq(run_id));
  let previous = receipts
    .select(max(dashboard_event_inbox::sequence))
    .first::<Option<i64>>(conn)?
    .unwrap_or_default();
  verify_next_sequence(run_id, event_id, previous, sequence, || {
    Ok(
      receipts
        .filter(dashboard_event_inbox::sequence.eq(sequence))
        .select(dashboard_event_inbox::event_id)
        .first(conn)
        .optional()?,
    )
  })
}

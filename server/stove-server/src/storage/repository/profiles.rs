// Diesel QueryableByName emits redundant field names.
#![allow(clippy::redundant_field_names)]

use super::{Backend, Repository};
use crate::error::Result;
use crate::profiling::{ProfileQuery, StoredChunk, limits::MAX_QUERY_CHUNKS};

pub(super) const MAX_PROFILE_CHUNKS: i64 = 256;
const MAX_PROFILE_BYTES: i64 = 64 * 1024 * 1024;

// Queries rank matching windows within each stream, then interleave streams. Only
// IDs and sizes are fetched up front so large payloads can be read individually.
pub(super) const PROFILE_IDS_SQL: &str = "
  SELECT id, byte_size FROM (
    SELECT id, byte_size, service, instance,
      ROW_NUMBER() OVER (PARTITION BY service, instance ORDER BY until_ms DESC, id DESC) AS rank
    FROM profiles WHERE run_id = $1
      AND (CAST($2 AS TEXT) IS NULL OR service = $2) AND (CAST($3 AS TEXT) IS NULL OR instance = $3)
      AND (CAST($4 AS BIGINT) IS NULL OR until_ms > $4) AND (CAST($5 AS BIGINT) IS NULL OR from_ms < $5)
  ) ranked ORDER BY rank, service, instance LIMIT $6";

#[derive(diesel::QueryableByName)]
pub(super) struct ProfileId {
  #[diesel(sql_type = diesel::sql_types::Text)]
  pub id: String,
  #[diesel(sql_type = diesel::sql_types::BigInt)]
  pub byte_size: i64,
}

fn batches(ids: impl Iterator<Item = ProfileId>) -> Vec<Vec<String>> {
  let mut batches = Vec::new();
  let mut batch = Vec::new();
  let mut bytes = 0_i64;
  for row in ids {
    let size = row.byte_size.max(0);
    if !batch.is_empty() && (batch.len() == 16 || bytes.saturating_add(size) > 1024 * 1024) {
      batches.push(std::mem::take(&mut batch));
      bytes = 0;
    }
    batch.push(row.id);
    bytes += size;
  }
  if !batch.is_empty() {
    batches.push(batch);
  }
  batches
}

/// Input is newest first. Count only eligible per-stream candidates toward the
/// shared byte budget; once that budget is exhausted, evict older candidates.
pub(super) fn expired_profile_ids(rows: Vec<(String, String, String, i64)>) -> Vec<String> {
  let mut bytes = 0i64;
  let mut counts = std::collections::HashMap::new();
  rows
    .into_iter()
    .filter_map(|(id, service, instance, size)| {
      let count = counts.entry((service, instance)).or_insert(0);
      *count += 1;
      if *count > MAX_PROFILE_CHUNKS {
        return Some(id);
      }
      bytes = bytes.saturating_add(size);
      (bytes > MAX_PROFILE_BYTES).then_some(id)
    })
    .collect()
}

impl Repository {
  pub fn save_profile(&self, chunk: &StoredChunk) -> Result<()> {
    self.with_backend("save_profile", "write", |backend| match backend {
      Backend::Sqlite(db) => db.save_profile(chunk),
      Backend::Postgres(db) => db.save_profile(chunk),
    })
  }
  pub fn profile_chunks(&self, run_id: &str) -> Result<Vec<StoredChunk>> {
    let (batches, _) = self.profile_batches(run_id, &ProfileQuery::default(), MAX_QUERY_CHUNKS)?;
    let mut chunks = Vec::new();
    for ids in batches {
      chunks.extend(self.profile_batch(run_id, &ids)?);
    }
    Ok(chunks)
  }

  pub(crate) fn profile_batches(
    &self,
    run_id: &str,
    query: &ProfileQuery,
    limit: usize,
  ) -> Result<(Vec<Vec<String>>, bool)> {
    let rows = self.with_backend("profile_chunk_ids", "read", |backend| match backend {
      Backend::Sqlite(db) => db.profile_chunk_ids(run_id, query),
      Backend::Postgres(db) => db.profile_chunk_ids(run_id, query),
    })?;
    let truncated = rows.len() > limit;
    Ok((batches(rows.into_iter().take(limit)), truncated))
  }

  pub(crate) fn profile_batch(&self, run_id: &str, ids: &[String]) -> Result<Vec<StoredChunk>> {
    let mut rows = self.with_backend("profile_chunk", "read", |backend| match backend {
      Backend::Sqlite(db) => db.profile_batch(run_id, ids),
      Backend::Postgres(db) => db.profile_batch(run_id, ids),
    })?;
    // SQL IN has no ordering guarantee. Restore interleaving before snapshot selection.
    rows.sort_by_cached_key(|row| ids.iter().position(|id| id == &row.id));
    Ok(rows)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn batches_limit_count_and_bytes_without_skipping_large_chunks() {
    let sizes = std::iter::repeat_n(1, 17).chain([1024 * 1024, 2 * 1024 * 1024, 1]);
    let groups = batches(sizes.enumerate().map(|(i, byte_size)| ProfileId {
      id: i.to_string(),
      byte_size,
    }));
    assert_eq!(
      groups.iter().map(Vec::len).collect::<Vec<_>>(),
      [16, 1, 1, 1, 1]
    );
    assert_eq!(groups[3][0], "18");
  }

  #[test]
  fn excluded_stream_history_does_not_consume_the_shared_byte_budget() {
    let mut rows: Vec<_> = (0..256)
      .map(|i| (i.to_string(), "a".into(), "one".into(), 200 * 1024))
      .collect();
    rows.push(("excluded".into(), "a".into(), "one".into(), 8 * 1024 * 1024));
    rows.push(("retained".into(), "b".into(), "one".into(), 8 * 1024 * 1024));
    assert_eq!(expired_profile_ids(rows), vec!["excluded"]);
  }
  #[test]
  fn byte_budget_remains_shared_across_streams() {
    let rows = (0..9)
      .map(|i| (i.to_string(), i.to_string(), "one".into(), 8 * 1024 * 1024))
      .collect();
    assert_eq!(expired_profile_ids(rows), vec!["8"]);
  }
}

//! Portable evidence queries used by both storage engines.
pub(super) const SPAN_ANCESTORS: &str = "WITH RECURSIVE ancestry AS (
  SELECT id, parent_span_id, 0 AS depth FROM spans
    WHERE run_id = $1 AND trace_id = $2 AND id = $3
  UNION ALL
  SELECT parent.id, parent.parent_span_id, ancestry.depth + 1
    FROM ancestry JOIN spans parent ON parent.id = (
      SELECT candidate.id FROM spans candidate
        WHERE candidate.run_id = $1 AND candidate.trace_id = $2
          AND candidate.span_id = ancestry.parent_span_id
        ORDER BY candidate.id LIMIT 1
    ) WHERE ancestry.depth < $4
)
SELECT spans.* FROM ancestry JOIN spans ON spans.id = ancestry.id ORDER BY ancestry.depth";

pub(super) const OPEN_ASSERTION: &str = "WITH latest AS (
  SELECT assertion_id, result FROM entries
   WHERE run_id = $1 AND test_id = $2 AND correlation_key = $3
   ORDER BY id DESC LIMIT 1
)
SELECT latest.assertion_id AS assertion_id, COUNT(entries.id) AS attempt_count,
       CAST(SUM(CASE WHEN entries.result IN ('FAILED', 'ERROR') THEN 1 ELSE 0 END) AS BIGINT) AS failure_count
  FROM latest JOIN entries ON entries.run_id = $1 AND entries.test_id = $2
   AND entries.assertion_id = latest.assertion_id
 WHERE latest.result IN ('FAILED', 'ERROR') GROUP BY latest.assertion_id";

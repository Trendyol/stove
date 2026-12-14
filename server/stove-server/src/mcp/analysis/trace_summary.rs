//! Shared trace selection and rendering for trace tools and failure summaries.

use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, HashSet};

use super::common::{exact_test_tool_call, is_failed_status};
use super::evidence::{clip_string, span_preview};
use crate::mcp::args::Budget;
use crate::mcp::contract::{ToolName, TraceView};
use crate::navigation::reference;
use crate::storage::models::{Entry, Span};

#[derive(Clone, Copy)]
pub(super) enum TraceDetail {
  Summary,
  Diagnosis,
  View(TraceView),
}

pub(super) fn summarize(
  spans: &[Span],
  entries: &[Entry],
  run_id: &str,
  test_id: &str,
  budget: Budget,
  detail: TraceDetail,
) -> Value {
  let mut trace_ids = ranked_trace_ids(spans, entries);
  let diagnosis = matches!(detail, TraceDetail::Diagnosis);
  let total_traces = trace_ids.len();
  if diagnosis {
    trace_ids.truncate(1);
  }
  let mut result = json!({
    "trace_ids": trace_ids,
    "total_spans": spans.len(),
    "failed_spans": spans.iter().filter(|span| is_failed_span(span)).count(),
    "exception_spans": spans.iter().filter(|span| span.exception_type.is_some()).count(),
  });
  if diagnosis {
    result["omitted_traces"] = json!(total_traces - trace_ids.len());
  }
  if spans.is_empty() {
    result["trace_status"] = json!("uncorrelated");
    result["omitted_spans"] = json!(0);
    result["message"] =
      json!("No matching spans were found. Check the test timeline and logs for more context.");
    return result;
  }

  result["trace_status"] = json!("correlated");
  if diagnosis {
    result["selection"] = json!(
      "Stove prioritizes traces with errors, then those linked to failed entries, then those with more spans. The path shows the selected span and its nearest ancestors. Missing or omitted spans can leave gaps. A match alone does not establish the cause."
    );
  }
  if !run_id.is_empty() && !test_id.is_empty() {
    result["trace_tool_call"] = exact_test_tool_call(ToolName::Trace, run_id, test_id);
  }
  let selected = select_spans(spans, &trace_ids, budget.trace_spans, detail);
  let returned: HashSet<_> = selected
    .iter()
    .flat_map(|(_, spans)| spans.iter().map(|span| span.id))
    .collect();
  for (field, spans) in selected {
    result[field] = Value::Array(
      spans
        .into_iter()
        .map(|span| match detail {
          TraceDetail::Diagnosis => json!({
            "navigation": reference(run_id, Some(test_id), Some(("span", span.id))),
            "id": span.id, "trace_id": span.trace_id, "span_id": span.span_id,
            "parent_span_id": span.parent_span_id,
            "operation_name": clip_string(&span.operation_name, budget.string_chars),
            "service_name": clip_string(&span.service_name, budget.string_chars),
            "start_time_nanos": span.start_time_nanos, "end_time_nanos": span.end_time_nanos,
            "status": span.status,
          }),
          _ => span_preview(span, budget.string_chars),
        })
        .collect(),
    );
  }
  result["omitted_spans"] = json!(spans.len().saturating_sub(returned.len()));
  result
}

fn select_spans<'a>(
  spans: &'a [Span],
  ranked_trace_ids: &[&str],
  max_spans: usize,
  detail: TraceDetail,
) -> Vec<(&'static str, Vec<&'a Span>)> {
  let path = || {
    ranked_trace_ids.first().map_or_else(Vec::new, |trace_id| {
      critical_path_for_trace(spans, trace_id, max_spans)
    })
  };
  let exceptions = || {
    spans
      .iter()
      .filter(|span| span.exception_type.is_some())
      .take(max_spans)
      .collect()
  };
  match detail {
    TraceDetail::Summary => vec![("critical_path", path()), ("exceptions", exceptions())],
    TraceDetail::Diagnosis | TraceDetail::View(TraceView::CriticalPath) => {
      vec![("critical_path", path())]
    }
    TraceDetail::View(TraceView::Exceptions) => vec![("exceptions", exceptions())],
    TraceDetail::View(TraceView::Tree) => {
      vec![("spans", tree_spans(spans, ranked_trace_ids, max_spans))]
    }
  }
}

fn tree_spans<'a>(spans: &'a [Span], ranked_trace_ids: &[&str], max_spans: usize) -> Vec<&'a Span> {
  if ranked_trace_ids.len() == 1 {
    return spans.iter().take(max_spans).collect();
  }
  // Parent IDs preserve the tree without recursive output or duplicated subtrees.
  let mut by_trace: HashMap<&str, Vec<&Span>> = HashMap::new();
  for span in spans {
    by_trace.entry(&span.trace_id).or_default().push(span);
  }
  ranked_trace_ids
    .iter()
    .flat_map(|trace_id| by_trace.remove(*trace_id).unwrap_or_default())
    .take(max_spans)
    .collect()
}

// Field order defines priority. Break ties by trace ID for deterministic output.
#[derive(Default, Eq, Ord, PartialEq, PartialOrd)]
struct TraceScore {
  failed_span: bool,
  failed_entry: bool,
  span_count: usize,
}

fn ranked_trace_ids<'a>(spans: &'a [Span], entries: &'a [Entry]) -> Vec<&'a str> {
  let Some(first) = spans.first() else {
    return entries
      .iter()
      .filter_map(|entry| entry.trace_id.as_deref())
      .filter(|id| !id.is_empty())
      .collect::<BTreeSet<_>>()
      .into_iter()
      .collect();
  };
  if spans.iter().all(|span| span.trace_id == first.trace_id) {
    return vec![&first.trace_id];
  }

  let mut scores: HashMap<&str, TraceScore> = HashMap::new();
  for span in spans {
    let score = scores.entry(&span.trace_id).or_default();
    score.failed_span |= is_failed_span(span);
    score.span_count += 1;
  }
  for entry in entries
    .iter()
    .filter(|entry| is_failed_status(&entry.result))
  {
    if let Some(id) = entry.trace_id.as_deref().filter(|id| !id.is_empty())
      && let Some(score) = scores.get_mut(id)
    {
      score.failed_entry = true;
    }
  }

  let mut ranked: Vec<_> = scores.into_iter().collect();
  ranked.sort_unstable_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(right.0)));
  ranked.into_iter().map(|(trace_id, _)| trace_id).collect()
}

fn critical_path_for_trace<'a>(
  spans: &'a [Span],
  trace_id: &str,
  max_spans: usize,
) -> Vec<&'a Span> {
  let trace_spans = spans.iter().filter(|span| span.trace_id == trace_id);
  let target = trace_spans
    .clone()
    .find(|span| is_failed_span(span))
    .or_else(|| {
      trace_spans
        .clone()
        .max_by_key(|span| i128::from(span.end_time_nanos) - i128::from(span.start_time_nanos))
    });
  let by_span_id: HashMap<_, _> = trace_spans
    .map(|span| (span.span_id.as_str(), span))
    .collect();
  let mut path = Vec::new();
  let mut current = target;
  let mut seen = HashSet::new();
  while path.len() < max_spans {
    let Some(span) = current else { break };
    if !seen.insert(span.span_id.as_str()) {
      break;
    }
    path.push(span);
    current = span
      .parent_span_id
      .as_deref()
      .and_then(|parent_id| by_span_id.get(parent_id).copied());
  }
  // Preserve the failed target when its ancestor chain exceeds the budget.
  path.reverse();
  path
}

fn is_failed_span(span: &Span) -> bool {
  span.status == crate::storage::models::SpanStatus::Error || span.exception_type.is_some()
}

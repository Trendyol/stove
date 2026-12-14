//! `stove_trace` tool — span-centric view, by trace id or test selector.

use serde_json::{Value, json};

use super::Analyzer;
use super::common::{correlated_test_for_trace, display_error, fallback_message, test_json};
use super::trace_summary::{TraceDetail, summarize};
use crate::mcp::args::{Budget, TraceArgs, parse};

impl Analyzer {
  pub(super) fn trace(&self, arguments: Value) -> Result<Value, String> {
    let args: TraceArgs = parse(arguments)?;
    let budget = Budget::from_args(args.common.budget.as_deref(), args.common.max_chars);
    let (run, test, entries, spans) = if let Some(trace_id) = args.trace_id.as_deref() {
      let spans = self.repository.get_trace(trace_id).map_err(display_error)?;
      let run = spans
        .first()
        .and_then(|span| self.repository.get_run(&span.run_id).ok().flatten());
      let test = run
        .as_ref()
        .and_then(|run| correlated_test_for_trace(&self.repository, run, trace_id));
      // Entries only rank competing traces or supply IDs when a test has no spans.
      (run, test, Vec::new(), spans)
    } else {
      let run_id = args
        .run_id
        .as_deref()
        .ok_or_else(|| "stove_trace requires run_id + test_id or trace_id".to_string())?;
      let test_id = args
        .test_id
        .as_deref()
        .ok_or_else(|| "stove_trace requires run_id + test_id or trace_id".to_string())?;
      let (run, test) = self.resolve_test(run_id, test_id)?;
      let entries = self
        .repository
        .get_entries(run_id, test_id)
        .map_err(display_error)?;
      let spans = self
        .repository
        .get_spans_for_test(run_id, test_id)
        .map_err(display_error)?;
      (Some(run), Some(test), entries, spans)
    };

    let view = args.view.unwrap_or_default();
    let run_id = run.as_ref().map(|run| run.id.as_str());
    let test_id = test.as_ref().map(|test| test.id.as_str());
    let trace = summarize(
      &spans,
      &entries,
      run_id.unwrap_or_default(),
      test_id.unwrap_or_default(),
      budget,
      TraceDetail::View(view),
    );
    Ok(json!({
      "app_name": run.as_ref().map(|run| run.app_name.as_str()),
      "run_id": run_id,
      "test": test.as_ref().map(test_json),
      "view": view.as_str(),
      "trace": trace,
      "fallback": fallback_message(),
    }))
  }
}

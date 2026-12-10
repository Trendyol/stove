use super::Analyzer;
use crate::heap;
use crate::mcp::contract::ToolName;
use serde_json::{Value, json};
use std::cmp::Reverse;

/// Largest growing classes kept in the compact diagnosis summary.
const MAX_SUMMARY_ROWS: usize = 5;

impl Analyzer {
  pub(super) fn heap_diagnostics(&self, arguments: &Value) -> Result<Value, String> {
    let run_id = arguments["run_id"].as_str().ok_or("run_id is required")?;
    let report =
      heap::diagnostics(&self.repository, run_id.to_owned()).map_err(|e| e.to_string())?;
    serde_json::to_value(report).map_err(|e| e.to_string())
  }

  pub(super) fn heap_trends(&self, arguments: Value) -> Result<Value, String> {
    let query = crate::mcp::args::parse(arguments)?;
    let report = heap::trends(&self.repository, query).map_err(|e| e.to_string())?;
    serde_json::to_value(report).map_err(|e| e.to_string())
  }

  /// What grew in one run and whether retention was analyzed, for callers that did not ask for heap detail.
  pub(super) fn heap_summary(&self, run_id: &str) -> Result<Value, String> {
    let diagnostics =
      heap::diagnostics(&self.repository, run_id.to_owned()).map_err(|e| e.to_string())?;
    let Some(report) = diagnostics.report else {
      return Ok(json!({
        "run_id": run_id,
        "captured": false,
        "note": "This run has no startup and shutdown heap capture."
      }));
    };
    let mut growth: Vec<_> = report
      .histogram
      .classes
      .iter()
      .filter(|class| class.delta_bytes > 0)
      .collect();
    growth.sort_by_key(|class| Reverse(class.delta_bytes));
    growth.truncate(MAX_SUMMARY_ROWS);
    Ok(json!({
      "run_id": run_id,
      "captured": true,
      "source": report.histogram.source,
      "heap_change_bytes": report.histogram.before_stop.total_bytes - report.histogram.baseline.total_bytes,
      "instance_change": report.histogram.before_stop.total_instances - report.histogram.baseline.total_instances,
      "classes_truncated": report.histogram.classes_truncated,
      "largest_growth": growth,
      "retention_status": report.retention.as_ref().map(|retention| retention.status),
      "holders": diagnostics.holders,
      "findings": diagnostics.findings,
      "detail_tool_call": super::common::tool_call(ToolName::HeapDiagnostics, json!({"run_id": run_id})),
    }))
  }
}

use super::Analyzer;
use crate::heap;
use serde_json::Value;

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
}

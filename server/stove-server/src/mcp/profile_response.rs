//! Performance evidence response budgeting, applied after analysis and navigation.
use super::protocol;
use serde_json::{Value, json};

pub(super) const MAX_BYTES: usize = 64 * 1024;

/// Budget the complete profile response, including baseline, navigation, escaped
/// text fallback and the JSON-RPC envelope, after all decoration is finished.
pub(super) fn tool_result(mut structured: Value, id: Option<&Value>) -> Value {
  loop {
    let result = protocol::tool_result(&structured);
    let envelope = protocol::rpc_envelope(id.cloned(), result.clone());
    if envelope.to_string().len() <= MAX_BYTES {
      return result;
    }
    let baseline_larger = structured.get("baseline").is_some_and(|baseline| {
      baseline["series"].to_string().len() > structured["series"].to_string().len()
    });
    structured["truncated"] = json!(true);
    let report = if baseline_larger {
      &mut structured["baseline"]
    } else {
      &mut structured
    };
    report["truncated"] = json!(true);
    let Some(series) = report["series"].as_array_mut().filter(|s| !s.is_empty()) else {
      return protocol::tool_error(
        "Profile report metadata exceeds the MCP response budget; narrow the selectors",
      );
    };
    let last = series.last_mut().unwrap();
    // Keep totals and source references for every series as long as possible.
    if ["hotspots", "findings", "bottlenecks"]
      .into_iter()
      .any(|key| {
        last
          .get_mut(key)
          .and_then(Value::as_array_mut)
          .is_some_and(|a| a.pop().is_some())
      })
    {
      continue;
    }
    series.pop();
  }
}

pub(super) fn heap_result(mut structured: Value, id: Option<&Value>) -> Value {
  loop {
    let result = protocol::tool_result(&structured);
    let envelope = protocol::rpc_envelope(id.cloned(), result.clone());
    if envelope.to_string().len() <= MAX_BYTES {
      return result;
    }
    structured["response_truncated"] = json!(true);
    if !trim_heap_response(&mut structured) {
      return protocol::tool_error("Heap report metadata exceeds the MCP response budget");
    }
  }
}

fn trim_heap_response(response: &mut Value) -> bool {
  let Some(report) = response
    .get_mut("report")
    .filter(|report| report.is_object())
  else {
    let Some(series) = response.get_mut("series").and_then(Value::as_array_mut) else {
      return false;
    };
    return series
      .iter_mut()
      .rev()
      .any(|group| trim_rows(group, "signals", "signals_truncated"));
  };

  // Keep the largest class change while trimming longer GC root paths.
  let class_count = report["classes"].as_array().map_or(0, Vec::len);
  if class_count > 1 {
    return trim_rows(report, "classes", "classes_truncated");
  }

  let Some(objects) = report
    .get_mut("retention")
    .and_then(|retention| retention.get_mut("objects"))
    .and_then(Value::as_array_mut)
    .filter(|objects| !objects.is_empty())
  else {
    return false;
  };
  objects.truncate(objects.len() / 2);
  true
}

fn trim_rows(report: &mut Value, rows: &str, truncated: &str) -> bool {
  let Some(rows) = report
    .get_mut(rows)
    .and_then(Value::as_array_mut)
    .filter(|a| !a.is_empty())
  else {
    return false;
  };
  rows.truncate(rows.len() / 2);
  report[truncated] = json!(true);
  true
}

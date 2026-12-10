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
  // Reading aids are derived from the recorded evidence and are the first to go.
  if clear_list(response, "findings") || clear_list(response, "holders") {
    return true;
  }
  let Some(report) = response
    .get_mut("report")
    .filter(|report| report.is_object())
  else {
    let Some(series) = response.get_mut("series").and_then(Value::as_array_mut) else {
      return false;
    };
    for group in series.iter_mut().rev() {
      if clear_list(group, "findings") {
        return true;
      }
      // Keep the recurring signals; a run's full dominator evidence is available by run ID.
      for run in group["runs"].as_array_mut().into_iter().flatten() {
        if let Some(objects) = run["largest_retainers"]
          .as_object_mut()
          .filter(|o| !o.is_empty())
        {
          objects.clear();
          return true;
        }
        if let Some(metadata) = run["metadata"].as_object_mut().filter(|m| !m.is_empty()) {
          metadata.clear();
          return true;
        }
      }
      if let Some(varying) = group["comparability"]["varying_metadata"]
        .as_object_mut()
        .filter(|keys| !keys.is_empty())
      {
        varying.clear();
        return true;
      }
      if trim_rows(group, "signals", "signals_truncated") {
        return true;
      }
    }
    return false;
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

/// Empty a non-empty list in place and report whether anything was removed.
fn clear_list(value: &mut Value, key: &str) -> bool {
  let Some(items) = value
    .get_mut(key)
    .and_then(Value::as_array_mut)
    .filter(|items| !items.is_empty())
  else {
    return false;
  };
  items.clear();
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

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn large_dominator_histories_keep_the_run_index_and_signal() {
    let runs: Vec<_> = (0..10)
      .map(|id| {
        let names: serde_json::Map<_, _> = (0..5)
          .map(|n| (format!("{n}{}", "\\".repeat(510)), json!(100)))
          .collect();
        json!({"run_id":id.to_string(),"largest_retainers":names})
      })
      .collect();
    let result = heap_result(
      json!({"series":[{"runs":runs,"signals":[{"class_name":"app.Cache"}]}]}),
      None,
    );
    let history = &result["structuredContent"];
    assert_eq!(history["response_truncated"], true);
    assert_eq!(history["series"][0]["runs"].as_array().unwrap().len(), 10);
    assert_eq!(
      history["series"][0]["signals"][0]["class_name"],
      "app.Cache"
    );
  }
}

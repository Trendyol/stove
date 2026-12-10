mod common;

use common::{TestServer, retention_support::equal_retention};
use prost::Message;
use serde_json::{Value, json};
use stove::proto::{
  DashboardEvent, HeapClassDelta, HeapDiagnosticsEvent, HeapRetainedClass, HeapRetainedObject,
  HeapRetainingReference, HeapRetention, HeapSample, dashboard_event::Event,
  heap_diagnostics_event::Source, heap_retention::Status,
};

fn capture(runtime: &str, classes: Vec<HeapClassDelta>) -> HeapDiagnosticsEvent {
  let sample = |total_bytes, total_instances| HeapSample {
    total_bytes,
    total_instances,
    capture_ms: 10,
    captured_at: Some(prost_types::Timestamp {
      seconds: 1_717_236_000,
      nanos: 0,
    }),
  };
  HeapDiagnosticsEvent {
    source: Source::TestJvm as i32,
    runtime: runtime.into(),
    baseline: Some(sample(2_000_000, 100_000)),
    before_stop: Some(sample(
      2_000_000 + classes.iter().map(|c| c.delta_bytes).sum::<i64>(),
      100_000 + classes.iter().map(|c| c.delta_instances).sum::<i64>(),
    )),
    classes,
    classes_truncated: false,
    retention: None,
  }
}

#[tokio::test]
async fn shutdown_retention_is_available_in_rest_and_mcp_without_the_dump() {
  let server = TestServer::start().await;
  server.seed_run("retained", "checkout");
  let mut capture = capture("jvm17", vec![delta("app.Cache", 98_304)]);
  let retained = HeapRetainedObject {
    class_name: "app.Cache".into(),
    shallow_bytes: 48,
    retained_bytes: 98_352,
    path_to_root: vec![HeapRetainingReference {
      class_name: "app.Caches".into(),
      field_name: Some("prices".into()),
    }],
    root_kind: Some("sticky class".into()),
    retained_classes: vec![HeapRetainedClass {
      class_name: "app.Cache".into(),
      bytes: 98_304,
      instances: 1,
      partial: false,
    }],
  };
  capture.retention = Some(HeapRetention {
    status: Status::Completed as i32,
    capture_ms: 114,
    analysis_ms: 588,
    objects: vec![retained.clone()],
  });
  let get = "/runs/retained/heap-diagnostics";
  assert_eq!(upload(&server, "retained", capture.clone()).await, 200);
  let report = server.get_json(get).await;
  assert_eq!(report["report"]["retention"]["status"], "completed");
  assert_eq!(report["report"]["retention"]["objects"][0], json!(retained));
  // The growing class is joined to the object that keeps it alive and to the field holding it.
  assert_eq!(
    report["holders"],
    json!([{
      "class_name": "app.Cache", "retained_bytes": 98_304, "retained_instances": 1, "partial": false,
      "holder_class": "app.Cache", "held_by": {"class_name": "app.Caches", "field_name": "prices"}
    }])
  );
  let holder = &report["findings"][0];
  assert_eq!(
    (
      holder["kind"].as_str().unwrap(),
      holder["evidence"].as_str().unwrap()
    ),
    (
      "growth_holder",
      "app.Cache keeps 96 KiB of app.Cache alive in 1 instance. It is held by app.Caches.prices."
    )
  );
  assert_eq!(report["findings"].as_array().unwrap().len(), 1);
  let raw = tool(
    &server,
    "stove_heap_diagnostics",
    json!({"run_id": "retained"}),
  )
  .await;
  let agent: Value = serde_json::from_str(&raw).unwrap();
  assert_eq!(agent["result"]["structuredContent"], report);

  let mut invalid = capture.clone();
  invalid.retention.as_mut().unwrap().objects[0].path_to_root = vec![
    HeapRetainingReference {
      class_name: "app.Cache".into(),
      field_name: None,
    };
    9
  ];
  assert_eq!(upload(&server, "retained", invalid).await, 400);
  assert_eq!(server.get_json(get).await, report);

  let mut too_many = capture.clone();
  too_many.retention.as_mut().unwrap().objects[0].retained_classes = (0..6)
    .map(|index| HeapRetainedClass {
      class_name: format!("app.Class{index}"),
      ..capture.retention.as_ref().unwrap().objects[0].retained_classes[0].clone()
    })
    .collect();
  assert_eq!(upload(&server, "retained", too_many).await, 400);
  let mut negative = capture.clone();
  negative.retention.as_mut().unwrap().objects[0].retained_classes[0].bytes = -1;
  assert_eq!(upload(&server, "retained", negative).await, 400);

  capture.retention = Some(HeapRetention {
    status: Status::AnalysisTimedOut as i32,
    capture_ms: 114,
    analysis_ms: 30_001,
    objects: vec![],
  });
  server.seed_run("timed-out", "checkout");
  assert_eq!(upload(&server, "timed-out", capture).await, 200);
  let after_timeout = server.get_json("/runs/timed-out/heap-diagnostics").await;
  assert_eq!(
    after_timeout["report"]["retention"]["status"],
    "analysis_timed_out"
  );
  assert_eq!(kinds(&after_timeout["findings"]), ["retention_failed"]);
  let diagnosis: Value =
    serde_json::from_str(&tool(&server, "stove_diagnose", json!({"run_id": "timed-out"})).await)
      .unwrap();
  let heap = &diagnosis["result"]["structuredContent"]["heap"];
  assert_eq!(heap["captured"], true);
  assert_eq!(heap["retention_status"], "analysis_timed_out");
  assert_eq!(
    heap["largest_growth"],
    json!([{"name": "app.Cache", "delta_bytes": 98_304, "delta_instances": 1}])
  );
  assert_eq!(
    heap["detail_tool_call"],
    json!({"tool": "stove_heap_diagnostics", "arguments": {"run_id": "timed-out"}})
  );
  assert_eq!(
    after_timeout["report"]["classes"],
    report["report"]["classes"]
  );
}

fn delta(name: impl Into<String>, delta_bytes: i64) -> HeapClassDelta {
  HeapClassDelta {
    name: name.into(),
    delta_bytes,
    delta_instances: 1,
  }
}

fn kinds(findings: &Value) -> Vec<&str> {
  findings
    .as_array()
    .unwrap()
    .iter()
    .map(|finding| finding["kind"].as_str().unwrap())
    .collect()
}

async fn upload(
  server: &TestServer,
  run_id: &str,
  capture: HeapDiagnosticsEvent,
) -> reqwest::StatusCode {
  server
    .client
    .post(server.url("/events"))
    .header("content-type", "application/x-protobuf")
    .body(
      DashboardEvent {
        run_id: run_id.into(),
        event: Some(Event::HeapDiagnostics(capture)),
        ..DashboardEvent::default()
      }
      .encode_to_vec(),
    )
    .send()
    .await
    .unwrap()
    .status()
}

async fn tool(server: &TestServer, name: &str, arguments: Value) -> String {
  server
    .client
    .post(server.mcp_url())
    .json(&json!({
      "jsonrpc": "2.0", "id": "heap-results", "method": "tools/call",
      "params": { "name": name, "arguments": arguments }
    }))
    .send()
    .await
    .unwrap()
    .error_for_status()
    .unwrap()
    .text()
    .await
    .unwrap()
}

#[tokio::test]
async fn heap_history_compares_completed_captures_from_both_outcomes_and_honors_retention() {
  let server = TestServer::start().await;
  server
    .repo
    .update_retention_policy(&equal_retention(0))
    .unwrap();
  let runs = [
    (
      "pass",
      "checkout",
      "main",
      "jvm17",
      Some(true),
      Some(65_536),
    ),
    (
      "fail",
      "checkout",
      "main",
      "jvm17",
      Some(false),
      Some(131_072),
    ),
    (
      "unchanged-class",
      "checkout",
      "main",
      "jvm17",
      Some(true),
      Some(0),
    ),
    (
      "partial-capture",
      "checkout",
      "main",
      "jvm17",
      Some(true),
      Some(0),
    ),
    (
      "other-vm",
      "checkout",
      "main",
      "jvm21",
      Some(true),
      Some(96_000),
    ),
    (
      "go-pass",
      "checkout",
      "main",
      "jvm17",
      Some(true),
      Some(96_000),
    ),
    (
      "go-fail",
      "checkout",
      "main",
      "jvm17",
      Some(false),
      Some(98_304),
    ),
    ("running", "checkout", "main", "jvm17", None, Some(96_000)),
    (
      "other-branch",
      "checkout",
      "staging",
      "jvm17",
      Some(true),
      Some(96_000),
    ),
    (
      "other-app",
      "worker",
      "main",
      "jvm17",
      Some(true),
      Some(96_000),
    ),
    ("uncaptured", "checkout", "main", "jvm17", Some(true), None),
  ];
  for (index, (id, app, branch, runtime, passed, growth)) in runs.into_iter().enumerate() {
    server
      .repo
      .save_run_start_with_metadata(
        id,
        app,
        &format!("2024-06-01T10:{index:02}:00Z"),
        None,
        &[],
        &[("branch".into(), branch.into())].into(),
      )
      .unwrap();
    if let Some(growth) = growth {
      let go = id.starts_with("go-");
      let classes = if growth > 0 {
        vec![delta(
          if go {
            "checkout.cachePrice:42"
          } else {
            "app.Cache"
          },
          growth,
        )]
      } else {
        vec![]
      };
      let mut report = capture(runtime, classes);
      if id == "pass" {
        let retainer = |bytes| HeapRetainedObject {
          class_name: "app.Index".into(),
          shallow_bytes: 48,
          retained_bytes: bytes,
          retained_classes: vec![HeapRetainedClass {
            class_name: "app.Cache".into(),
            bytes,
            instances: 1,
            partial: false,
          }],
          ..Default::default()
        };
        report.retention = Some(HeapRetention {
          status: Status::Completed as i32,
          objects: vec![retainer(1024), retainer(512)],
          ..Default::default()
        });
      }
      report.classes_truncated = id == "partial-capture";
      if go {
        report.source = Source::GoPprof as i32;
      }
      assert_eq!(upload(&server, id, report).await, 200);
    }
    if let Some(passed) = passed {
      server
        .repo
        .save_run_end(
          id,
          &format!("2024-06-01T10:{index:02}:10Z"),
          1,
          i32::from(passed),
          i32::from(!passed),
          10_000,
        )
        .unwrap();
    }
  }
  let url =
    "/apps/checkout/heap-trends?metadata=%7B%22branch%22%3A%5B%22main%22%2C%22release%22%5D%7D";
  let history = server.get_json(url).await;
  assert_eq!(history["series"].as_array().unwrap().len(), 3);
  let group = &history["series"][0];
  assert_eq!(group["runtime"], "jvm17");
  assert_eq!(group["source"], "test_jvm");
  assert_eq!(
    group["runs"]
      .as_array()
      .unwrap()
      .iter()
      .map(|run| (
        run["run_id"].as_str().unwrap(),
        run["status"].as_str().unwrap()
      ))
      .collect::<Vec<_>>(),
    [
      ("pass", "PASSED"),
      ("fail", "FAILED"),
      ("unchanged-class", "PASSED"),
      ("partial-capture", "PASSED")
    ]
  );
  // Every run reports its metadata and workload so readers can tell branches apart.
  assert_eq!(group["runs"][0]["metadata"], json!({"branch": "main"}));
  assert_eq!(group["runs"][0]["total_tests"], 1);
  let signals = group["signals"].as_array().unwrap();
  assert_eq!(signals.len(), 1);
  let signal = &signals[0];
  for (field, value) in [
    ("class_name", json!("app.Cache")),
    ("growing_runs", json!(2)),
    ("delta_bytes_by_run", json!([65_536, 131_072, 0, null])),
    ("delta_instances_by_run", json!([1, 1, 0, null])),
    ("pattern", json!("stopped")),
    ("first_growing_run", json!(0)),
    ("median_delta_bytes", json!(98_304)),
    ("max_delta_bytes", json!(131_072)),
    ("passed_median_delta_bytes", json!(65_536)),
    ("failed_median_delta_bytes", json!(131_072)),
  ] {
    assert_eq!(signal[field], value, "{field}");
  }
  // The typical share is between 65,536 of 2,065,536 and 131,072 of 2,131,072 bytes.
  let share = signal["median_growth_percent"].as_f64().unwrap();
  assert!((share - 4.66).abs() < 0.01);
  // The history leads with the recurring class, the object that kept it alive, then its larger growth in the failing run.
  assert_eq!(
    kinds(&group["findings"]),
    [
      "recurring_growth",
      "recurring_growth_holder",
      "outcome_correlated_growth"
    ]
  );
  assert_eq!(
    group["findings"][1]["evidence"],
    "In run 1, app.Index kept 1 KiB of app.Cache alive in 1 instance. The field that holds it was not reported."
  );
  let outcome = group["findings"][2]["evidence"].as_str().unwrap();
  assert!(
    outcome.contains("128 KiB in failing runs and 64 KiB in passing runs"),
    "{outcome}"
  );
  // The filtered runs share one branch and workload, so their growth is comparable.
  assert_eq!(
    group["comparability"],
    json!({"varying_metadata": {}, "test_counts": {"min": 1, "max": 1}})
  );
  // Without the branch filter the same captures are reported as differing in that key.
  let mixed = server.get_json("/apps/checkout/heap-trends").await;
  let mixed = mixed["series"]
    .as_array()
    .unwrap()
    .iter()
    .find(|series| series["source"] == "test_jvm" && series["runtime"] == "jvm17")
    .unwrap();
  assert_eq!(mixed["runs"].as_array().unwrap().len(), 5);
  assert_eq!(
    mixed["comparability"],
    json!({
      "varying_metadata": {"branch": ["main", "staging"]},
      "test_counts": {"min": 1, "max": 1}
    })
  );
  // Mixing branches is reported after the lead and its holder, as a reading aid rather than a stronger signal.
  assert_eq!(
    kinds(&mixed["findings"]),
    [
      "recurring_growth",
      "recurring_growth_holder",
      "mixed_workloads"
    ]
  );
  assert_eq!(
    group["runs"][0]["largest_retainers"],
    json!({"app.Index":1024})
  );
  assert_eq!(group["runs"][1]["largest_retainers"], Value::Null);
  let scoped = server
    .get_json(&format!(
      "{url}&run_ids=%5B%22partial-capture%22,%22pass%22%5D"
    ))
    .await;
  let scoped = &scoped["series"][0];
  assert_eq!(scoped["runs"][0]["run_id"], "pass");
  assert_eq!(scoped["runs"][1]["run_id"], "partial-capture");
  assert_eq!(scoped["signals"], json!([]));
  assert_eq!(
    server.get(&format!("{url}&run_ids=%5B%5D")).await.status(),
    400
  );
  let go_series = &history["series"][1];
  assert_eq!(go_series["runtime"], "jvm17");
  assert_eq!(go_series["source"], "go_pprof");
  assert_eq!(go_series["runs"].as_array().unwrap().len(), 2);
  assert_eq!(
    go_series["signals"][0]["class_name"],
    "checkout.cachePrice:42"
  );
  assert_eq!(history["series"][2]["signals"], json!([]));
  let agent: Value = serde_json::from_str(
    &tool(
      &server,
      "stove_heap_trends",
      json!({"app_name": "checkout", "metadata": {"branch": ["main", "release"]}}),
    )
    .await,
  )
  .unwrap();
  assert_eq!(agent["result"]["structuredContent"], history);
  let go = server.get_json("/runs/go-fail/heap-diagnostics").await;
  assert_eq!(go["report"]["source"], "go_pprof");
  assert_eq!(go["report"]["retention"], Value::Null);
  let report = server.get_json("/runs/fail/heap-diagnostics").await;
  let agent: Value =
    serde_json::from_str(&tool(&server, "stove_heap_diagnostics", json!({"run_id": "fail"})).await)
      .unwrap();
  assert_eq!(agent["result"]["structuredContent"], report);
  assert_eq!(report["report"]["classes"][0]["delta_bytes"], 131_072);
  assert_eq!(
    server.get_json("/runs/uncaptured/heap-diagnostics").await["report"],
    Value::Null
  );
  // A capture without retention analysis points out what to enable, for readers and agents alike.
  let report = server.get_json("/runs/fail/heap-diagnostics").await;
  assert_eq!(kinds(&report["findings"]), ["retention_unavailable"]);
  let diagnosis: Value =
    serde_json::from_str(&tool(&server, "stove_diagnose", json!({"run_id": "uncaptured"})).await)
      .unwrap();
  assert_eq!(
    diagnosis["result"]["structuredContent"]["heap"],
    json!({
      "run_id": "uncaptured",
      "captured": false,
      "note": "This run has no startup and shutdown heap capture."
    })
  );

  server.repo.purge_runs(&["fail".into()], false).unwrap();
  assert_eq!(
    server.get("/runs/fail/heap-diagnostics").await.status(),
    404
  );
  let after_purge = server.get_json(url).await;
  let remaining_jvm = after_purge["series"]
    .as_array()
    .unwrap()
    .iter()
    .find(|series| series["source"] == "test_jvm" && series["runtime"] == "jvm17")
    .unwrap();
  assert_eq!(remaining_jvm["signals"], json!([]));
  assert_eq!(
    server
      .get("/apps/checkout/heap-trends?metadata=%7B%22branch%22%3A%5B%5D%7D")
      .await
      .status(),
    400
  );
}

#[tokio::test]
async fn class_changes_must_fit_the_two_snapshots_before_a_report_is_replaced() {
  let server = TestServer::start().await;
  server.seed_run("totals", "checkout");
  let valid = capture("jvm17", vec![delta("grew", 90), delta("freed", -80)]);
  assert_eq!(upload(&server, "totals", valid.clone()).await, 200);
  let original = server.get_json("/runs/totals/heap-diagnostics").await;

  let mut partial = valid.clone();
  partial.classes.pop();
  assert_eq!(upload(&server, "totals", partial.clone()).await, 400);
  assert_eq!(
    server.get_json("/runs/totals/heap-diagnostics").await,
    original
  );
  partial.classes_truncated = true;
  assert_eq!(upload(&server, "totals", partial).await, 200);

  for (bytes, instances) in [
    (1_500_000, 1),
    (-1_500_000, 1),
    (1, 70_000),
    (1, -70_000),
    (i64::MAX, 1),
  ] {
    let mut over_budget = valid.clone();
    if bytes == i64::MAX {
      over_budget.before_stop.as_mut().unwrap().total_bytes = i64::MAX;
    }
    over_budget.classes_truncated = true;
    for row in &mut over_budget.classes {
      row.delta_bytes = bytes;
      row.delta_instances = instances;
    }
    assert_eq!(upload(&server, "totals", over_budget).await, 400);
  }
}

#[tokio::test]
async fn malformed_heap_reports_are_rejected_and_mcp_bounds_the_full_response() {
  let server = TestServer::start().await;
  server.seed_run("large", "checkout");
  for classes in [
    vec![delta("duplicate", 1), delta("duplicate", 1)],
    vec![delta("name\nwith-control", 1)],
    vec![delta("too-large-delta", i64::MAX)],
    (0..201).map(|i| delta(i.to_string(), 1)).collect(),
  ] {
    let mut invalid = capture("jvm17", vec![]);
    invalid.classes = classes;
    assert_eq!(upload(&server, "large", invalid).await, 400);
  }
  let mut invalid_source = capture("Go", vec![]);
  invalid_source.source = i32::MAX;
  assert_eq!(upload(&server, "large", invalid_source.clone()).await, 400);
  invalid_source.source = Source::GoPprof as i32;
  invalid_source.retention = Some(HeapRetention {
    status: Status::Completed as i32,
    ..Default::default()
  });
  assert_eq!(upload(&server, "large", invalid_source).await, 400);
  assert_eq!(
    server.get_json("/runs/large/heap-diagnostics").await["report"],
    Value::Null
  );
  let classes = (0..200)
    .map(|i| {
      delta(
        format!("{i:03}{}", "\\".repeat(509)),
        if i == 199 { 65_536 } else { 1 },
      )
    })
    .collect();
  assert_eq!(
    upload(&server, "large", capture("jvm17", classes)).await,
    200
  );
  let raw = tool(
    &server,
    "stove_heap_diagnostics",
    json!({"run_id": "large"}),
  )
  .await;
  assert!(raw.len() <= 64 * 1024);
  let response: Value = serde_json::from_str(&raw).unwrap();
  let report = &response["result"]["structuredContent"];
  assert_eq!(report["run_id"], "large");
  assert_eq!(report["report"]["before_stop"]["total_bytes"], 2_065_735);
  assert_eq!(report["report"]["classes_truncated"], true);
  assert_eq!(report["response_truncated"], true);
  assert!(!report["report"]["classes"].as_array().unwrap().is_empty());
  assert_eq!(report["report"]["classes"][0]["delta_bytes"], 65_536);

  let mut deep = capture("jvm17", vec![delta("app.Cache", 65_536)]);
  deep.retention = Some(HeapRetention {
    status: Status::Completed as i32,
    objects: vec![
      HeapRetainedObject {
        class_name: "app.Cache".into(),
        shallow_bytes: 16,
        retained_bytes: 65_536,
        retained_classes: Vec::new(),
        path_to_root: vec![
          HeapRetainingReference {
            class_name: "\\".repeat(512),
            field_name: Some("\\".repeat(512)),
          };
          8
        ],
        root_kind: None,
      };
      5
    ],
    ..HeapRetention::default()
  });
  server.seed_run("long-paths", "checkout");
  assert_eq!(upload(&server, "long-paths", deep).await, 200);
  let raw = tool(
    &server,
    "stove_heap_diagnostics",
    json!({"run_id": "long-paths"}),
  )
  .await;
  assert!(raw.len() <= 64 * 1024);
  let response: Value = serde_json::from_str(&raw).unwrap();
  let result = &response["result"]["structuredContent"];
  assert_eq!(result["response_truncated"], true);
  assert_eq!(result["report"]["classes"][0]["name"], "app.Cache");
  let objects = result["report"]["retention"]["objects"].as_array().unwrap();
  assert!((1..5).contains(&objects.len()));
}

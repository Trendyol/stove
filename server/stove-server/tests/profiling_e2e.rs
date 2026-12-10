use common::retention_support::equal_retention;
mod common;

use common::TestServer;
use serde_json::{Value, json};
use stove::profiling::{ProfileQuery, StoredChunk, report};

fn chunk(run: &str, id: &str, instance: &str, end: i64, live: i64) -> StoredChunk {
  let sample = |value| {
    json!({"frames":[
    {"name":"app.Root","file":"Root.java","line":1},
    {"name":"app.Hot","file":"Hot.java","line":42},
    {"name":"app.Hot","file":"Hot.java","line":42}
  ],"value":value,"labels":{"trace_id":"trace-1","profile_id":"span-1"}})
  };
  StoredChunk {
    id: id.into(),
    run_id: run.into(),
    service: "checkout".into(),
    instance: instance.into(),
    from_ms: end - 1000,
    until_ms: end,
    payload: serde_json::to_vec(&json!({"sample_rate":100,"profiles":[
      {"metric":"cpu:cpu","unit":"nanoseconds","samples":[sample(100)]},
      {"metric":"memory:live","unit":"count","samples":[sample(live)]}
    ]}))
    .unwrap(),
  }
}

async fn upload(server: &TestServer, run: &str, data: &[u8], labels: &[u8]) -> reqwest::Response {
  let mut body = Vec::new();
  for (name, bytes) in [("jfr", data), ("labels", labels)] {
    body.extend_from_slice(format!("--stove\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes());
    body.extend_from_slice(bytes);
    body.extend_from_slice(b"\r\n");
  }
  body.extend_from_slice(b"--stove--\r\n");
  server
    .client
    .post(format!(
      "{}/ingest?name=checkout&format=jfr&from=1710000000&until=1710000010&sampleRate=100",
      server.base_url
    ))
    .header("content-type", "multipart/form-data; boundary=stove")
    .header("x-stove-run-id", run)
    .header("x-stove-instance-id", "jvm-1")
    .body(body)
    .send()
    .await
    .unwrap()
}

#[tokio::test]
async fn actual_pyroscope_jfr_and_label_contract_is_ingested_idempotently() {
  let server = TestServer::start().await;
  server.seed_run("profiles", "checkout");
  server.seed_run("other", "other-app");
  let data = include_bytes!("fixtures/profiling/dump1.jfr.gz");
  let labels = include_bytes!("fixtures/profiling/dump1.labels.pb.gz");
  for _ in 0..2 {
    let response = upload(&server, "profiles", data, labels).await;
    let status = response.status();
    assert_eq!(status, 200, "{}", response.text().await.unwrap());
  }
  assert_eq!(server.repo.profile_chunks("profiles").unwrap().len(), 1);
  let profiles = server.get_json("/runs/profiles/profiles").await;
  let series = profiles["series"].as_array().unwrap();
  assert!(!series.is_empty(), "{profiles}");
  // Oracle: upstream dump1 expected pprof contains 21.88 seconds of sampled CPU.
  assert_eq!(series[0]["total"], 21_880_000_000i64);
  assert_eq!(series[0]["hotspots"][0]["frame"]["name"], "App.fib");
  assert_eq!(
    series[0]["stacks"][0]["frames"][0]["name"],
    "java/lang/Thread.run"
  );
  let chunks = server.repo.profile_chunks("profiles").unwrap();
  let recording: stove::profiling::Recording =
    serde_json::from_reader(flate2::read::GzDecoder::new(chunks[0].payload.as_slice())).unwrap();
  assert!(!recording.frame_table.is_empty());
  let stored_records: usize = recording.profiles.iter().map(|p| p.samples.len()).sum();
  let contributing_records: usize = recording
    .profiles
    .iter()
    .flat_map(|p| &p.samples)
    .map(|s| s.count.get())
    .sum();
  assert_eq!(stored_records, 95);
  assert_eq!(contributing_records, 2152);
  assert!(chunks[0].payload.len() < 2000);
  eprintln!(
    "JFR aggregation: {contributing_records} records -> {stored_records} groups, {} compressed bytes",
    chunks[0].payload.len()
  );
  assert!(recording.profiles.iter().flat_map(|p| &p.samples).all(|s| {
    s.frames.is_empty()
      && !s.frame_ids.is_empty()
      && s
        .frame_ids
        .iter()
        .all(|id| *id < recording.frame_table.len())
  }));
  assert!(
    recording.profiles[0]
      .samples
      .iter()
      .any(|s| s.labels.contains_key("thread_name"))
  );

  assert!(
    series
      .iter()
      .any(|s| s["metric"].as_str().unwrap().starts_with("process_cpu:"))
  );
  assert!(series.iter().all(|s| s["total"].as_i64().unwrap() > 0));
  assert!(series.iter().any(|s| {
    !s["stacks"].as_array().unwrap()[0]["frames"]
      .as_array()
      .unwrap()
      .is_empty()
  }));
  assert_eq!(
    server.get_json("/runs/other/profiles").await["series"],
    json!([])
  );
  assert_eq!(upload(&server, "unknown", data, labels).await.status(), 503);
  let invalid = upload(&server, "profiles", b"invalid JFR", b"").await;
  assert_eq!(invalid.status(), 400);
  let error = invalid.text().await.unwrap();
  assert!(error.contains("JFR conversion failed"), "{error}");
  assert!(!error.contains("Serialization error"), "{error}");
  assert_eq!(
    upload(&server, "profiles", &[0x1f, 0x8b, 0], b"")
      .await
      .status(),
    400
  );
  assert_eq!(
    upload(&server, "profiles", data, b"invalid protobuf")
      .await
      .status(),
    400
  );
}

#[tokio::test]
async fn shared_frames_preserve_deep_allocation_stacks_and_label_filters() {
  let server = TestServer::start().await;
  server.seed_run("deep", "app");
  let frame_table: Vec<_> = (0..128)
    .map(|i| {
      json!({
        "name": format!("app.{}.method{i}", "LongClassName".repeat(24)),
        "file": "Application.java", "line": i
      })
    })
    .collect();
  let frame_ids: Vec<_> = (0..128).chain(std::iter::once(127)).collect();
  let samples: Vec<_> = (0..1000)
    .map(|i| {
      json!({
        "frame_ids": frame_ids, "value": 512_000,
        "labels": {"trace_id": format!("trace-{i}")}
      })
    })
    .collect();
  // Repeating these same frames inline exceeds the old 30 MiB conversion budget.
  assert!(serde_json::to_vec(&frame_table).unwrap().len() * samples.len() > 32 * 1024 * 1024);
  let mut c = chunk("deep", "compact", "jvm", 2000, 0);
  c.payload = serde_json::to_vec(&json!({
    "frame_table": frame_table, "sample_rate": 100,
    "profiles": [{"metric": "memory:alloc_in_new_tlab_bytes", "unit": "bytes", "samples": samples}]
  }))
  .unwrap();
  assert!(c.payload.len() < 1024 * 1024);
  server.repo.save_profile(&c).unwrap();
  let result = server.get_json("/runs/deep/profiles").await;
  let series = &result["series"][0];
  assert_eq!(series["total"], 512_000_000);
  assert_eq!(series["sample_records"], 1000);
  assert_eq!(series["stacks"][0]["frames"].as_array().unwrap().len(), 129);
  assert_eq!(series["hotspots"][0]["inclusive_value"], 512_000_000);
  assert_eq!(result["truncated"], false);
  let filtered = server
    .get_json("/runs/deep/profiles?trace_id=trace-42")
    .await;
  assert_eq!(filtered["series"][0]["total"], 512_000);

  let mut malformed: Value = serde_json::from_slice(&c.payload).unwrap();
  malformed["profiles"][0]["samples"][0]["frame_ids"] = json!([128]);
  c.id = "invalid-reference".into();
  c.payload = serde_json::to_vec(&malformed).unwrap();
  server.repo.save_profile(&c).unwrap();
  let error = report(&server.repo, "deep", &ProfileQuery::default())
    .err()
    .unwrap()
    .to_string();
  assert!(error.contains("Invalid profile frame reference"), "{error}");
}

#[tokio::test]
async fn counters_sum_but_live_snapshots_use_latest_per_instance_with_exact_filters() {
  let server = TestServer::start().await;
  server.seed_run("run", "app");
  for c in [
    chunk("run", "old", "a", 2000, 500),
    chunk("run", "new", "a", 4000, 7),
    chunk("run", "other", "b", 4000, 3),
  ] {
    server.repo.save_profile(&c).unwrap();
  }
  let result = report(&server.repo, "run", &ProfileQuery::default()).unwrap();
  let data = serde_json::to_value(result).unwrap();
  let series = data["series"].as_array().unwrap();
  let cpu = series.iter().find(|s| s["metric"] == "cpu:cpu").unwrap();
  assert_eq!(cpu["total"], 300);
  assert_eq!(
    cpu["hotspots"][0]["inclusive_value"], 300,
    "recursive frame counted once"
  );
  assert_eq!(cpu["hotspots"][0]["self_percent"], 100.0);
  assert_eq!(
    series
      .iter()
      .find(|s| s["metric"] == "memory:live")
      .unwrap()["total"],
    10
  );
  let filtered=server.get_json("/runs/run/profiles?instance=a&until_ms=3000&metric=memory%3Alive&trace_id=trace-1&span_id=span-1").await;
  assert_eq!(filtered["series"][0]["total"], 500);
  assert_eq!(
    server.get_json("/runs/run/profiles?trace_id=missing").await["series"],
    json!([])
  );
  assert_eq!(
    server.get_json("/runs/run/profiles?service=missing").await["series"],
    json!([])
  );
  assert_eq!(
    server
      .get("/runs/run/profiles?from_ms=10&until_ms=1")
      .await
      .status(),
    400
  );
}

#[tokio::test]
async fn only_matching_samples_count_toward_series_limits_and_recording_windows() {
  let server = TestServer::start().await;
  server.seed_run("run", "checkout");
  let profile = |metric: &str, trace: &str| {
    json!({
      "metric": metric, "unit": "count", "samples": [{
        "frames": [{"name": "app.Work", "file": "", "line": 1}], "value": 1,
        "labels": {"trace_id": trace}
      }]
    })
  };
  let mut unrelated = vec![profile("cpu:samples", "other")];
  unrelated.extend((1..32).map(|i| profile(&format!("noise:{i}"), "other")));
  let matching = vec![
    profile("cpu:samples", "selected"),
    profile("memory:alloc", "selected"),
  ];
  for (id, end, profiles) in [("new", 4000, unrelated), ("old", 2000, matching)] {
    let mut c = chunk("run", id, "jvm", end, 0);
    c.payload = serde_json::to_vec(&json!({"sample_rate": 100, "profiles": profiles})).unwrap();
    server.repo.save_profile(&c).unwrap();
  }

  let filtered = server
    .get_json("/runs/run/profiles?trace_id=selected")
    .await;
  let series = filtered["series"].as_array().unwrap();
  assert_eq!(
    series.iter().map(|s| &s["metric"]).collect::<Vec<_>>(),
    ["cpu:samples", "memory:alloc"]
  );
  assert_eq!(filtered["truncated"], false);
  for s in series {
    assert_eq!(s["from_ms"], 1000);
    assert_eq!(s["until_ms"], 2000);
    assert_eq!(s["profile_ids"], json!(["old"]));
  }
  let all = server.get_json("/runs/run/profiles").await;
  assert_eq!(all["series"].as_array().unwrap().len(), 32);
  assert_eq!(all["truncated"], true);
}

#[tokio::test]
async fn profile_storage_bounds_persists_and_cascades() {
  let temp = tempfile::tempdir().unwrap();
  let path = temp.path().join("profiles.db");
  let repo = stove::storage::repository::Repository::connect_sqlite(
    path.to_str().unwrap(),
    &equal_retention(0),
  )
  .unwrap();
  repo
    .save_run_start("run", "app", "2024-01-01T00:00:00Z", &[])
    .unwrap();
  for i in 0..260 {
    repo
      .save_profile(&chunk("run", &format!("chunk-{i:03}"), "a", i * 1000, 1))
      .unwrap();
  }
  assert_eq!(repo.profile_chunks("run").unwrap().len(), 256);
  assert_eq!(
    repo.profile_chunks("run").unwrap().last().unwrap().id,
    "chunk-004"
  );
  drop(repo);
  let repo = stove::storage::repository::Repository::connect_sqlite(
    path.to_str().unwrap(),
    &equal_retention(0),
  )
  .unwrap();
  assert_eq!(repo.profile_chunks("run").unwrap().len(), 256);
  repo.purge_runs(&["run".into()], true).unwrap();
  assert!(repo.profile_chunks("run").unwrap().is_empty());
  assert!(
    repo
      .save_profile(&chunk("run", "late", "a", 300000, 1))
      .is_err()
  );
}

async fn tool(server: &TestServer, name: &str, args: Value) -> Value {
  server.client.post(server.mcp_url()).json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}})).send().await.unwrap().json().await.unwrap()
}
#[tokio::test]
async fn mcp_exposes_evidence_and_rejects_cross_application_baselines() {
  let server = TestServer::start().await;
  for (id, app) in [("run", "app"), ("baseline", "app"), ("unrelated", "other")] {
    server.seed_run(id, app);
    server
      .repo
      .save_profile(&chunk(id, id, "jvm", 2000, 5))
      .unwrap();
  }
  let result = tool(
    &server,
    "stove_profiles",
    json!({"run_id":"run","baseline_run_id":"baseline"}),
  )
  .await;
  let data = &result["result"]["structuredContent"];
  assert_eq!(data["app_name"], "app", "{result}");
  assert_eq!(data["baseline"]["run_id"], "baseline");
  assert_eq!(data["series"][0]["stacks"], json!([]));
  assert!(!data["series"][0]["findings"].as_array().unwrap().is_empty());
  let bad = tool(
    &server,
    "stove_profiles",
    json!({"run_id":"run","baseline_run_id":"unrelated"}),
  )
  .await;
  assert_eq!(bad["result"]["isError"], true, "{bad}");
  let diagnosis = tool(&server, "stove_diagnose", json!({"run_id":"run"})).await;
  assert_eq!(
    diagnosis["result"]["structuredContent"]["profiling"]["run_id"], "run",
    "{diagnosis}"
  );
}

#[tokio::test]
async fn profile_history_uses_all_run_outcomes_and_normalizes_each_run() {
  let server = TestServer::start().await;
  server
    .repo
    .update_retention_policy(&equal_retention(0))
    .unwrap();
  let runs = [
    ("old", "checkout", "main", Some(true), 100, 25, 30, 20),
    ("large", "checkout", "main", Some(true), 1000, 400, 0, 20),
    ("absent", "checkout", "main", Some(true), 100, 0, 30, 20),
    ("low", "checkout", "main", Some(true), 100, 10, 0, 20),
    ("new", "checkout", "main", Some(true), 100, 60, 0, 20),
    ("thin", "checkout", "main", Some(true), 100, 99, 0, 1),
    ("unprofiled", "checkout", "main", Some(true), 0, 0, 0, 0),
    ("failed", "checkout", "main", Some(false), 100, 99, 0, 20),
    ("running", "checkout", "main", None, 100, 99, 0, 20),
    (
      "different-branch",
      "checkout",
      "staging",
      Some(true),
      100,
      99,
      0,
      20,
    ),
    (
      "different-app",
      "worker",
      "main",
      Some(true),
      100,
      99,
      0,
      20,
    ),
  ];
  for (index, (id, app, branch, passed, total, hot, burst, records)) in runs.into_iter().enumerate()
  {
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
    if total > 0 {
      let sample = |name: &str, line, value, count| {
        json!({
          "frames": [{"name": "app.Caller", "file": "App.kt", "line": 1}, {"name": name, "file": "App.kt", "line": line}],
          "value": value, "count": count, "labels": {}
        })
      };
      let mut recording = chunk(id, id, "jvm", 2000, 0);
      recording.payload = serde_json::to_vec(&json!({"sample_rate": 100, "profiles": [{
        "metric": "cpu:cpu", "unit": "nanoseconds", "samples": [
          sample("app.Hot", index + 2, hot / 2, 1),
          sample("app.Hot", index + 20, hot - hot / 2, 1),
          sample("app.Burst", 2, burst, 1),
          sample(&format!("app.Background.{id}"), 3, total - hot - burst, records)
        ]
      }]}))
      .unwrap();
      server.repo.save_profile(&recording).unwrap();
      if id == "new" {
        recording.id = "new-worker".into();
        recording.service = "worker".into();
        server.repo.save_profile(&recording).unwrap();
      }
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

  let mut url = reqwest::Url::parse(&format!(
    "{}/api/v1/apps/checkout/profile-trends",
    server.base_url
  ))
  .unwrap();
  url.query_pairs_mut().extend_pairs([
    ("metadata", r#"{"branch":["main","release"]}"#),
    ("metric", "cpu:cpu"),
    ("service", "checkout"),
  ]);
  let history: Value = server
    .client
    .get(url)
    .send()
    .await
    .unwrap()
    .error_for_status()
    .unwrap()
    .json()
    .await
    .unwrap();
  assert_eq!(history["runs_considered"], 9);
  assert_eq!(history["truncated"], false);
  let groups = history["series"].as_array().unwrap();
  assert_eq!(groups.len(), 1);
  let observations = groups[0]["runs"].as_array().unwrap();
  assert_eq!(
    observations
      .iter()
      .map(|r| r["run_id"].as_str().unwrap())
      .collect::<Vec<_>>(),
    ["old", "large", "absent", "low", "new", "failed", "running"]
  );
  assert_eq!(observations[5]["status"], "FAILED");
  assert_eq!(observations[6]["status"], "RUNNING");
  assert_eq!(observations[1]["total"], 1000);
  assert_eq!(
    groups[0]["bottlenecks"],
    json!([{
      "method": "app.Hot", "file": "App.kt", "hot_runs": 5,
      "median_self_percent": 40.0, "change_percentage_points": 74.0,
      "self_percent_by_run": [25.0, 40.0, 0.0, 10.0, 60.0, 99.0, 99.0]
    }])
  );
  let agent = tool(&server, "stove_profile_trends", json!({
    "app_name":"checkout", "metadata":{"branch":["main","release"]}, "metric":"cpu:cpu", "service":"checkout"
  })).await;
  assert_eq!(agent["result"]["structuredContent"], history);

  // This method did not recur across the full history, but is hot in both endpoints.
  let mut selection = reqwest::Url::parse(&format!(
    "{}/api/v1/apps/checkout/profile-trends",
    server.base_url
  ))
  .unwrap();
  selection.query_pairs_mut().extend_pairs([
    ("metadata", r#"{"branch":"main"}"#),
    ("service", "checkout"),
    (
      "run_ids",
      r#"["absent","different-app","old","different-branch"]"#,
    ),
  ]);
  let scoped: Value = server
    .client
    .get(selection)
    .send()
    .await
    .unwrap()
    .error_for_status()
    .unwrap()
    .json()
    .await
    .unwrap();
  assert_eq!(scoped["runs_considered"], 2);
  let group = &scoped["series"][0];
  assert_eq!(group["runs"][0]["run_id"], "old");
  assert_eq!(group["runs"][1]["run_id"], "absent");
  assert_eq!(group["bottlenecks"][0]["method"], "app.Burst");
  assert_eq!(
    group["bottlenecks"][0]["self_percent_by_run"],
    json!([30.0, 30.0])
  );
  let one = server
    .get_json("/apps/checkout/profile-trends?service=worker")
    .await;
  assert_eq!(one["series"][0]["runs"].as_array().unwrap().len(), 1);
  assert_eq!(one["series"][0]["bottlenecks"], json!([]));
  let unknown = server.get_json("/apps/no-such-app/profile-trends").await;
  assert_eq!(unknown["runs_considered"], 0);
  assert_eq!(unknown["series"], json!([]));
}

#[tokio::test]
async fn newer_recording_without_live_objects_does_not_resurrect_old_survivors() {
  let server = TestServer::start().await;
  server.seed_run("run", "app");
  server
    .repo
    .save_profile(&chunk("run", "old", "a", 2000, 500))
    .unwrap();
  let mut latest = chunk("run", "new", "a", 4000, 0);
  let mut recording: Value = serde_json::from_slice(&latest.payload).unwrap();
  recording["profiles"]
    .as_array_mut()
    .unwrap()
    .retain(|p| p["metric"] != "memory:live");
  latest.payload = serde_json::to_vec(&recording).unwrap();
  server.repo.save_profile(&latest).unwrap();
  let result = server
    .get_json("/runs/run/profiles?metric=memory%3Alive")
    .await;
  assert_eq!(result["series"], json!([]));
}

#[tokio::test]
async fn mcp_bounds_large_hotspots_and_rejects_oversized_metadata() {
  let server = TestServer::start().await;
  server.seed_run("large-stacks", "app");
  let mut recording = chunk("large-stacks", "profile", "jvm", 2000, 0);
  let samples: Vec<_> = (0..24)
    .map(|index| json!({
      "frames": [{"name": format!("{index}{}", "m".repeat(4090)), "file": "f".repeat(4096), "line": 1}],
      "value": 100,
      "labels": {}
    }))
    .collect();
  recording.payload = serde_json::to_vec(&json!({
    "sample_rate": 100,
    "profiles": [{"metric": "cpu:cpu", "unit": "nanoseconds", "samples": samples}]
  }))
  .unwrap();
  server.repo.save_profile(&recording).unwrap();
  let response = tool(&server, "stove_profiles", json!({"run_id": "large-stacks"})).await;
  let data = &response["result"]["structuredContent"];
  assert_eq!(data["truncated"], true, "{response}");
  assert_eq!(data["series"][0]["total"], 2400);
  assert!(serde_json::to_vec(data).unwrap().len() < 64 * 1024);

  server.seed_run("large-metadata", &"a".repeat(70 * 1024));
  server
    .repo
    .save_profile(&chunk("large-metadata", "metadata-profile", "jvm", 2000, 1))
    .unwrap();
  let response = tool(
    &server,
    "stove_profiles",
    json!({"run_id": "large-metadata"}),
  )
  .await;
  assert_eq!(response["result"]["isError"], true, "{response}");
  assert!(
    response
      .to_string()
      .contains("metadata exceeds the MCP response budget")
  );
}

#[tokio::test]
async fn native_go_sdk_flush_reaches_drill_down_for_exact_run() {
  let server = TestServer::start().await;
  server.seed_run("go-profiles", "go-showcase");
  server.seed_run("other-go-run", "go-showcase");
  let url = server.base_url.clone();
  let output = tokio::task::spawn_blocking(move || {
    std::process::Command::new("go")
      .args(["run", "./internal/testapp"])
      .current_dir(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../go/stove-profiler"
      ))
      .env("STOVE_PROFILING_SERVER_URL", url)
      .env("STOVE_RUN_ID", "go-profiles")
      .env("STOVE_PROFILING_SERVICE_NAME", "go-showcase")
      .env("STOVE_PROFILING_INTERVAL_SECONDS", "3600")
      .env(
        "STOVE_PROFILING_TYPES",
        "cpu,alloc_space,inuse_space,goroutines",
      )
      .env_remove("PYROSCOPE_ADHOC_SERVER_ADDRESS")
      .output()
      .unwrap()
  })
  .await
  .unwrap();
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  let profiles = server.get_json("/runs/go-profiles/profiles").await;
  let series = profiles["series"].as_array().unwrap();
  for metric in [
    "go:cpu",
    "go:alloc_space",
    "go:inuse_space",
    "go:goroutines",
  ] {
    assert!(
      series
        .iter()
        .any(|s| s["metric"] == metric && s["total"].as_i64().unwrap() > 0),
      "missing {metric}: {profiles}\n{}",
      String::from_utf8_lossy(&output.stderr)
    );
  }
  for s in series {
    let rates = s["sample_rates"].as_array().unwrap();
    match s["metric"].as_str().unwrap() {
      "go:cpu" | "go:samples" => assert_eq!(rates, &[json!(100)]),
      _ => assert!(
        rates.is_empty(),
        "non-CPU metric has a synthetic frequency: {s}"
      ),
    }
  }
  assert!(
    series
      .iter()
      .flat_map(|s| s["hotspots"].as_array().unwrap())
      .any(|h| h["frame"]["name"].as_str().unwrap().contains("main.main")),
    "{profiles}"
  );
  assert!(
    server
      .repo
      .profile_chunks("other-go-run")
      .unwrap()
      .is_empty()
  );
  let mcp = tool(
    &server,
    "stove_profiles",
    json!({"run_id":"go-profiles","metric":"go:cpu"}),
  )
  .await;
  assert_eq!(
    mcp["result"]["structuredContent"]["series"][0]["metric"], "go:cpu",
    "{mcp}"
  );
  for c in server.repo.profile_chunks("go-profiles").unwrap() {
    assert_eq!(c.service, "go-showcase");
    assert!(c.until_ms >= c.from_ms);
    assert!(c.until_ms > 1_700_000_000_000 && c.until_ms < 10_000_000_000_000);
  }
}

#[tokio::test]
async fn go_snapshots_are_latest_per_metric_and_instance_including_empty_snapshots() {
  let server = TestServer::start().await;
  server.seed_run("go-snapshots", "checkout");
  let make = |id: &str, instance: &str, end: i64, metric: &str, value: i64| {
    let mut c = chunk("go-snapshots", id, instance, end, 0);
    c.payload = serde_json::to_vec(&json!({"sample_rate":0,"profiles":[{
      "metric":metric,"unit":"bytes","samples":if value == 0 {json!([])} else {json!([{
        "frames":[{"name":"main.work","file":"main.go","line":42}],"value":value,"labels":{}
      }])}
    }]}))
    .unwrap();
    c
  };
  for c in [
    make("heap-old", "a", 1000, "go:inuse_space", 100),
    make("heap-new", "a", 2000, "go:inuse_space", 20),
    make("heap-other-instance", "b", 1000, "go:inuse_space", 30),
    make("alloc-old", "a", 1000, "go:alloc_space", 10),
    make("alloc-new", "a", 2000, "go:alloc_space", 20),
    make("cpu-newer", "a", 3000, "go:cpu", 1),
  ] {
    server.repo.save_profile(&c).unwrap();
  }
  let total = |metric: &str| {
    let r = report(&server.repo, "go-snapshots", &ProfileQuery::default()).unwrap();
    r.series
      .iter()
      .find(|s| s.metric == metric)
      .map(|s| s.total)
      .unwrap_or(0)
  };
  assert_eq!(total("go:inuse_space"), 50);
  assert_eq!(total("go:alloc_space"), 30);
  server
    .repo
    .save_profile(&make("empty", "a", 4000, "go:inuse_space", 0))
    .unwrap();
  assert_eq!(total("go:inuse_space"), 30);
}

#[tokio::test]
async fn surviving_allocations_are_compared_with_allocations_that_count_the_same_unit() {
  let server = TestServer::start().await;
  server.seed_run("survival", "checkout");
  let sample = |(name, value): &(&str, i64)| json!({"frames":[{"name":name,"file":"App.java","line":7}],"value":value,"labels":{}});
  let allocations = |values: &[(&str, i64)]| json!({"metric":"memory:alloc_in_new_tlab_objects","unit":"count","samples":values.iter().map(sample).collect::<Vec<_>>()});
  let survivor_samples: Vec<_> = [("app.Cache.put", 400), ("app.Churn.allocate", 100)]
    .iter()
    .map(sample)
    .collect();
  let survivors = json!({"metric":"memory:live","unit":"count","samples":survivor_samples});
  // Like a real upload, each recording carries every metric. Only the newest recording's survivors count.
  let mut older = chunk("survival", "older", "jvm", 1000, 0);
  older.payload = serde_json::to_vec(&json!({"sample_rate":100,"profiles":[
    allocations(&[("app.Churn.allocate", 5000), ("app.Cache.put", 500)])
  ]}))
  .unwrap();
  let mut newer = chunk("survival", "newer", "jvm", 2000, 0);
  newer.payload = serde_json::to_vec(&json!({"sample_rate":100,"profiles":[
    allocations(&[("app.Churn.allocate", 4000), ("app.Cache.put", 500)]), survivors,
    {"metric":"cpu:cpu","unit":"nanoseconds","samples":[sample(&("app.Root.serve", 300))]}
  ]}))
  .unwrap();
  for chunk in [older, newer] {
    server.repo.save_profile(&chunk).unwrap();
  }
  let profiles = server.get_json("/runs/survival/profiles").await;
  let series = |metric: &str| {
    profiles["series"]
      .as_array()
      .unwrap()
      .iter()
      .find(|s| s["metric"] == metric)
      .unwrap()
      .clone()
  };
  let live = series("memory:live");
  assert_eq!(live["survival"]["surviving_metric"], "memory:live");
  assert_eq!(live["survival"]["surviving_total"], 500);
  let sites = live["survival"]["sites"].as_array().unwrap();
  assert_eq!(sites.len(), 2);
  // The cache keeps 40% of what was allocated there; the churn site keeps about 1%.
  assert_eq!(
    sites[0],
    json!({
      "frame": {"name": "app.Cache.put", "file": "App.java", "line": 7},
      "surviving_value": 400, "allocated_value": 1000, "surviving_percent": 40.0
    })
  );
  assert_eq!(sites[1]["frame"]["name"], "app.Churn.allocate");
  assert_eq!(sites[1]["allocated_value"], 9000);
  assert!((sites[1]["surviving_percent"].as_f64().unwrap() - 100.0 / 90.0).abs() < 1e-9);
  // Survival leads the reading aids; the generic hotspot finding follows it.
  assert_eq!(
    live["findings"][0],
    json!({
      "kind": "surviving_allocation",
      "evidence": "app.Cache.put is where 80.0% of the surviving objects were allocated, and 40.0% of the objects allocated there in the recorded window were still alive.",
      "suggestion": "A large surviving share points to retention at this site; a small share with large totals points to short-lived allocations. Compare it with the growing classes in this run's heap capture."
    })
  );
  assert_eq!(live["findings"][1]["kind"], "hotspot");
  // The object allocation recording carries the same survival. CPU recordings carry none.
  let allocated = series("memory:alloc_in_new_tlab_objects");
  assert_eq!(allocated["survival"], live["survival"]);
  assert_eq!(allocated["findings"][0], live["findings"][0]);
  assert!(series("cpu:cpu")["survival"].is_null());
}

#[tokio::test]
async fn mcp_preserves_correlation_selectors_in_follow_up() {
  let server = TestServer::start().await;
  server.seed_run("run", "app");
  server
    .repo
    .save_profile(&chunk("run", "recording", "jvm", 2000, 5))
    .unwrap();
  let selectors = json!({"run_id":"run", "trace_id":"trace-1", "span_id":"span-1"});
  let result = tool(&server, "stove_profiles", selectors.clone()).await;
  let data = &result["result"]["structuredContent"];
  assert!(!data["series"].as_array().unwrap().is_empty(), "{result}");
  assert_eq!(data["detail_tool_call"]["arguments"], selectors);
  let missing = tool(
    &server,
    "stove_profiles",
    json!({"run_id":"run", "trace_id":"missing"}),
  )
  .await;
  assert_eq!(missing["result"]["structuredContent"]["series"], json!([]));
}

#[tokio::test]
async fn package_focus_precedes_display_limits_and_preserves_stack_context_and_total() {
  let server = TestServer::start().await;
  server.seed_run("packages", "checkout");
  let mut recording = chunk("packages", "chunk", "jvm", 2000, 0);
  let mut data: Value = serde_json::from_slice(&recording.payload).unwrap();
  let sample = |leaf: String, value| {
    json!({
      "frames": [{"name":"runtime.Caller", "file":"", "line":0},{"name":leaf,"file":"","line":0}],
      "value":value,"labels":{}
    })
  };
  let mut samples = (0..201)
    .rev()
    .map(|i| sample(format!("com/apple/Library.method{i:03}"), 10))
    .collect::<Vec<_>>();
  samples.push(sample("com/app/Cache.insert".into(), 1));
  data["profiles"][0]["samples"] = json!(samples);
  recording.payload = serde_json::to_vec(&data).unwrap();
  server.repo.save_profile(&recording).unwrap();
  let url = "/runs/packages/profiles?metric=cpu:cpu";
  let scoped = server
    .get_json(&format!("{url}&package_prefixes=com.app"))
    .await;
  let series = &scoped["series"][0];
  assert_eq!(series["total"], 2011);
  assert_eq!(series["stacks"].as_array().unwrap().len(), 1);
  assert_eq!(series["stacks"][0]["frames"][0]["name"], "runtime.Caller");
  assert_eq!(
    series["hotspots"][0]["frame"]["name"],
    "com/app/Cache.insert"
  );
  assert_eq!(series["omitted_stack_value"], 0);
  let outside = server
    .get_json(&format!("{url}&exclude_package_prefixes=com.app"))
    .await;
  let outside = &outside["series"][0];
  let hotspots = outside["hotspots"].as_array().unwrap();
  let stacks = outside["stacks"].as_array().unwrap();
  assert_eq!(hotspots.len(), 20);
  assert_eq!(hotspots[19]["frame"]["name"], "com/apple/Library.method019");
  assert_eq!(stacks.len(), 200);
  assert_eq!(
    stacks[199]["frames"][1]["name"],
    "com/apple/Library.method199"
  );
  assert_eq!(outside["omitted_stack_value"], 10);
  assert_eq!(
    server
      .get(&format!(
        "{url}&package_prefixes=a&exclude_package_prefixes=b"
      ))
      .await
      .status(),
    400
  );
}

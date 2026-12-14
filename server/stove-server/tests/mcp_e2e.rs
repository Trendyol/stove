//! End-to-end tests for the Stove MCP endpoint.

use common::retention_support::equal_retention;
mod common;

use common::TestServer;
use reqwest::StatusCode;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use stove::grpc::service::DashboardEventServiceImpl;
use stove::proto;
use stove::proto::dashboard_event_service_server::DashboardEventService;
use tonic::Request;

async fn mcp_call(server: &TestServer, method: &str, params: Value) -> Value {
  server
    .client
    .post(server.mcp_url())
    .json(&json!({
      "jsonrpc": "2.0",
      "id": 1,
      "method": method,
      "params": params,
    }))
    .send()
    .await
    .expect("MCP request should succeed")
    .json::<Value>()
    .await
    .expect("MCP response should be valid JSON")
}

async fn mcp_tool(server: &TestServer, name: &str, arguments: Value) -> Value {
  mcp_call(
    server,
    "tools/call",
    json!({
      "name": name,
      "arguments": arguments,
    }),
  )
  .await
}

#[tokio::test]
async fn mcp_lists_tools_and_initializes() {
  let server = TestServer::start().await;

  let initialized = mcp_call(
    &server,
    "initialize",
    json!({
      "protocolVersion": "2025-06-18",
      "capabilities": {},
      "clientInfo": { "name": "test", "version": "1" }
    }),
  )
  .await;
  let tools = mcp_call(&server, "tools/list", json!({})).await;

  assert_eq!(initialized["result"]["serverInfo"]["name"], "stove");
  assert_eq!(tools["result"]["tools"][0]["name"], "stove_apps");
  assert!(
    tools["result"]["tools"]
      .as_array()
      .unwrap()
      .iter()
      .any(|tool| tool["name"] == "stove_failure_detail")
  );
  let profile_trends = tools["result"]["tools"]
    .as_array()
    .unwrap()
    .iter()
    .find(|tool| tool["name"] == "stove_profile_trends")
    .unwrap();
  assert_eq!(
    profile_trends["inputSchema"]["required"],
    json!(["app_name"])
  );
}

#[tokio::test]
async fn snapshot_previews_are_bounded_and_deep_array_items_remain_accessible() {
  let server = TestServer::start().await;
  server.seed_run("run-preview", "checkout");
  server.seed_test(
    "run-preview",
    "test-preview",
    "wide snapshot",
    "PreviewSpec",
  );
  let state = json!({"items": (0..1200).map(|id| json!({"id": id, "description": "record".repeat(40)})).collect::<Vec<_>>() });
  server.seed_snapshot(
    "run-preview",
    "test-preview",
    "Kafka",
    &state.to_string(),
    "wide snapshot",
  );

  let all = mcp_tool(
    &server,
    "stove_snapshot",
    json!({"run_id": "run-preview", "test_id": "test-preview", "budget": "tiny"}),
  )
  .await;
  let snapshot = &all["result"]["structuredContent"]["snapshots"][0];
  assert_eq!(snapshot["state"]["value"]["parse_status"], "truncated_json");
  assert!(
    all.to_string().len() < 5000,
    "wide payload escaped the preview budget"
  );

  let targeted = mcp_tool(&server, "stove_snapshot", json!({"run_id": "run-preview", "test_id": "test-preview", "budget": "tiny", "json_pointer": "/items/75/id"})).await;
  assert_eq!(
    targeted["result"]["structuredContent"]["snapshots"][0]["state"]["value"],
    75
  );
}

#[tokio::test]
async fn apps_omit_the_redundant_run_count() {
  let server = TestServer::start().await;
  server.seed_run("run-1", "checkout-api");

  let response = mcp_tool(&server, "stove_apps", json!({})).await;
  let app = &response["result"]["structuredContent"]["apps"][0];

  assert_eq!(app["app_name"], "checkout-api");
  assert!(app.get("total_runs").is_none());
}

#[tokio::test]
async fn agents_can_filter_runs_by_dynamic_metadata_pairs() {
  let server = TestServer::start().await;
  server
    .repo
    .update_retention_policy(&equal_retention(0))
    .unwrap();
  let checkout_metadata = BTreeMap::from([
    ("team".to_string(), "checkout".to_string()),
    ("tribe".to_string(), "commerce".to_string()),
    ("gitlab.pipeline_id".to_string(), "42".to_string()),
  ]);
  let catalog_metadata = BTreeMap::from([
    ("team".to_string(), "catalog".to_string()),
    ("gitlab.pipeline_id".to_string(), "84".to_string()),
  ]);
  server
    .repo
    .save_run_start_with_metadata(
      "run-checkout",
      "service-tests",
      "2024-06-01T10:00:00Z",
      Some("0.23.2"),
      &[],
      &checkout_metadata,
    )
    .unwrap();
  server
    .repo
    .save_run_start_with_metadata(
      "run-catalog",
      "service-tests",
      "2024-06-01T11:00:00Z",
      Some("0.23.2"),
      &[],
      &catalog_metadata,
    )
    .unwrap();

  let response = mcp_tool(
    &server,
    "stove_runs",
    json!({
      "metadata": {
        "team": "checkout",
        "gitlab.pipeline_id": "42"
      }
    }),
  )
  .await;
  let runs = response["result"]["structuredContent"]["runs"]
    .as_array()
    .unwrap();
  assert_eq!(runs.len(), 1);
  assert_eq!(runs[0]["run_id"], "run-checkout");
  assert_eq!(runs[0]["metadata"]["tribe"], "commerce");

  let first = mcp_tool(
    &server,
    "stove_runs",
    json!({"app_name": "service-tests", "limit": 1, "metadata": {"team": ["checkout", "catalog", "checkout"]}}),
  )
  .await;
  let content = &first["result"]["structuredContent"];
  assert_eq!(content["runs"][0]["run_id"], "run-catalog");
  let next = &content["next_tool_call"];
  let second = mcp_tool(&server, "stove_runs", next["arguments"].clone()).await;
  assert_eq!(
    second["result"]["structuredContent"]["runs"][0]["run_id"],
    "run-checkout"
  );
  assert!(second["result"]["structuredContent"]["next_cursor"].is_null());

  let invalid = mcp_tool(&server, "stove_runs", json!({"metadata": {"team": []}})).await;
  assert_eq!(invalid["result"]["isError"], true);

  let apps = mcp_tool(&server, "stove_apps", json!({})).await;
  assert_eq!(
    apps["result"]["structuredContent"]["apps"][0]["metadata"]["team"],
    "catalog"
  );
}

#[tokio::test]
async fn failures_include_only_the_latest_run_for_each_app() {
  let server = TestServer::start().await;
  seed_multi_app_failures(&server);

  let response = mcp_tool(&server, "stove_failures", json!({ "limit": 10 })).await;
  let groups = response["result"]["structuredContent"]["groups"]
    .as_array()
    .unwrap();

  assert_eq!(groups.len(), 2);
  assert_eq!(groups[0]["app_name"], "checkout-api");
  assert_eq!(groups[0]["failures"][0]["run_id"], "run-checkout-2");
  assert_eq!(
    groups[0]["failures"][0]["detail_tool_call"]["arguments"]["test_id"],
    "duplicate-name"
  );
  assert_eq!(groups[1]["app_name"], "catalog-api");
}

#[tokio::test]
async fn failure_detail_includes_timeline_trace_and_snapshot_summaries() {
  let server = TestServer::start().await;
  server.seed_run_at(
    "run-1",
    "checkout-api",
    "2024-06-01T10:00:00Z",
    &["HTTP", "Kafka"],
  );
  server.seed_test("run-1", "test-1", "declines expired card", "CheckoutSpec");
  server.seed_entry_full(
    "run-1",
    "test-1",
    "HTTP",
    "POST /checkout",
    "PASSED",
    r#"{"card":"expired","authorization":"secret"}"#,
    r#"{"status":"PENDING"}"#,
    "",
    "",
    "",
    "trace-1",
  );
  server.seed_entry_full(
    "run-1",
    "test-1",
    "Kafka",
    "should publish OrderRejected",
    "FAILED",
    r#"{"authorization":"secret"}"#,
    "",
    "OrderRejected",
    "nothing",
    "Expected rejection event",
    "trace-1",
  );
  server.seed_span_timed(
    "run-1",
    "trace-1",
    "span-1",
    "",
    "POST /checkout",
    "checkout-api",
    1_000,
    2_000,
    r#"{"x-stove-test-id":"test-1"}"#,
  );
  server.seed_span_with_exception(
    "run-1",
    "trace-1",
    "span-2",
    "span-1",
    "PaymentClient.authorize",
    "checkout-api",
    "ERROR",
    "PaymentDeclinedException",
    "expired card",
    "stack line 1\nstack line 2",
  );
  server.seed_snapshot(
    "run-1",
    "test-1",
    "Kafka",
    r#"{"published":[],"failed":[{"topic":"orders","token":"secret"}]}"#,
    "Published: 0\nFailed: 1",
  );
  server.end_test_failed("run-1", "test-1", 800, "Expected rejection event");
  server.end_run("run-1", 0, 1, 900);

  let response = mcp_tool(
    &server,
    "stove_failure_detail",
    json!({ "run_id": "run-1", "test_id": "test-1" }),
  )
  .await;
  let content = &response["result"]["structuredContent"];

  assert_eq!(content["app_name"], "checkout-api");
  assert_eq!(content["timeline_summary"]["failed_entries"], 1);
  assert_eq!(content["trace_summary"]["trace_status"], "correlated");
  assert_eq!(content["trace_summary"]["exception_spans"], 1);
  assert_eq!(content["snapshot_summaries"][0]["system"], "Kafka");
  assert_eq!(
    content["failed_entries"][0]["input"]["authorization"],
    "[REDACTED]"
  );
}

#[tokio::test]
async fn mock_interactions_and_warnings_reach_agents() {
  let server = TestServer::start().await;
  server.seed_run("run-1", "checkout-api");
  server.seed_test("run-1", "test-1", "charges the card", "CheckoutSpec");
  server.seed_entry("run-1", "test-1", "Kafka", "waitUntilConsumed", "FAILED");
  // The test's own unmatched exchange, carrying the near-miss diagnosis.
  server.seed_mock_interaction(
    "run-1",
    Some("test-1"),
    "/payments/charge",
    false,
    "404",
    "PROVEN_HEADER",
    &["closest stub differed in request body $.amount (expected 100, got 99)"],
  );
  // Unattributed evidence: run-level lane, never guessed into a test.
  server.seed_mock_interaction(
    "run-1",
    None,
    "/ambient/probe",
    false,
    "404",
    "UNATTRIBUTED",
    &[],
  );
  server.seed_mock_warning(
    "run-1",
    Some("test-1"),
    "UNUSED_STUB",
    "Stub GET /never was registered by this test but never matched.",
  );
  server.end_test_failed("run-1", "test-1", 800, "timeout");
  server.end_run("run-1", 0, 1, 900);

  // failure_detail carries the near-miss diagnosis in the compact packet.
  let detail = mcp_tool(
    &server,
    "stove_failure_detail",
    json!({ "run_id": "run-1", "test_id": "test-1" }),
  )
  .await;
  let detail_content = &detail["result"]["structuredContent"];
  assert_eq!(
    detail_content["unmatched_interactions"][0]["target"],
    "/payments/charge"
  );
  assert!(
    detail_content["unmatched_interactions"][0]["near_misses"][0]
      .as_str()
      .unwrap()
      .contains("$.amount")
  );
  assert_eq!(detail_content["mock_warnings"][0]["kind"], "UNUSED_STUB");
  assert_eq!(
    detail_content["interactions_tool_call"]["tool"],
    "stove_interactions"
  );
  // Bodies go through the same redaction as every other evidence surface.
  assert_eq!(
    detail_content["unmatched_interactions"][0]["request_body"]["authorization"],
    "[REDACTED]"
  );

  // Test scope sees only the test's own exchange; run scope adds the ambient lane.
  let test_scope = mcp_tool(
    &server,
    "stove_interactions",
    json!({ "run_id": "run-1", "test_id": "test-1" }),
  )
  .await;
  let test_content = &test_scope["result"]["structuredContent"];
  assert_eq!(test_content["scope"], "test");
  assert_eq!(test_content["total_interactions"], 1);
  assert_eq!(test_content["warnings"][0]["kind"], "UNUSED_STUB");

  let run_scope = mcp_tool(&server, "stove_interactions", json!({ "run_id": "run-1" })).await;
  let run_content = &run_scope["result"]["structuredContent"];
  assert_eq!(run_content["scope"], "run");
  assert_eq!(run_content["total_interactions"], 2);
  assert_eq!(run_content["unattributed_interactions"], 1);

  // The timeline interleaves the exchange with report entries, tagged by type.
  let timeline = mcp_tool(
    &server,
    "stove_timeline",
    json!({ "run_id": "run-1", "test_id": "test-1", "focus": "all" }),
  )
  .await;
  let events = timeline["result"]["structuredContent"]["events"]
    .as_array()
    .unwrap();
  assert!(
    events
      .iter()
      .any(|event| event["type"] == "mock_interaction" && event["target"] == "/payments/charge")
  );

  // Raw drill-down by id works through the interaction's own raw_tool_call.
  let interaction_id = test_content["interactions"][0]["id"].clone();
  let raw = mcp_tool(
    &server,
    "stove_raw_evidence",
    json!({ "kind": "interaction", "id": interaction_id, "run_id": "run-1" }),
  )
  .await;
  assert_eq!(
    raw["result"]["structuredContent"]["raw_evidence"]["evidence"]["target"],
    "/payments/charge"
  );
}

#[tokio::test]
async fn mcp_handles_no_failures_and_caps_oversized_detail() {
  let server = TestServer::start().await;

  server.seed_run("run-pass", "checkout-api");
  server.seed_test("run-pass", "test-pass", "happy path", "CheckoutSpec");
  server.end_test("run-pass", "test-pass", 100);
  server.end_run("run-pass", 1, 0, 100);

  let no_failures = mcp_tool(&server, "stove_failures", json!({ "run_id": "run-pass" })).await;
  let no_failure_content = &no_failures["result"]["structuredContent"];
  assert_eq!(no_failure_content["failure_count"], 0);
  assert_eq!(no_failure_content["groups"].as_array().unwrap().len(), 0);

  server.seed_run("run-big", "checkout-api");
  server.seed_test("run-big", "test-big", "large payload", "CheckoutSpec");
  let oversized = format!(r#"{{"payload":"{}"}}"#, "x".repeat(400));
  server.seed_entry_full(
    "run-big",
    "test-big",
    "HTTP",
    "POST /checkout",
    "FAILED",
    &oversized,
    "",
    "",
    "",
    "large failure",
    "",
  );
  for index in 0..5 {
    server.seed_snapshot(
      "run-big",
      "test-big",
      "Kafka",
      r#"{"published":[]}"#,
      &format!("snapshot {index}"),
    );
  }
  server.end_test_failed("run-big", "test-big", 200, "large failure");
  server.end_run("run-big", 0, 1, 200);

  let detail = mcp_tool(
    &server,
    "stove_failure_detail",
    json!({ "run_id": "run-big", "test_id": "test-big", "budget": "tiny", "max_chars": 120 }),
  )
  .await;
  let detail_content = &detail["result"]["structuredContent"];

  assert_eq!(
    detail_content["failed_entries"][0]["input"]["parse_status"],
    "truncated_json"
  );
  assert!(
    detail_content["failed_entries"][0]["input"]["preview"]
      .as_str()
      .unwrap()
      .contains("<truncated")
  );
  assert_eq!(
    detail_content["snapshot_summaries"]
      .as_array()
      .unwrap()
      .len(),
    3
  );
  assert_eq!(detail_content["omitted"]["snapshots"], 2);
}

#[tokio::test]
async fn mcp_reads_transactionally_committed_ingest() {
  let server = TestServer::start().await;
  let service = DashboardEventServiceImpl::new(server.ingestor.clone());

  send_event(&service, run_started("run-pending", "checkout-api")).await;
  send_event(&service, test_started("run-pending", "test-pending")).await;
  send_event(&service, test_ended_failed("run-pending", "test-pending")).await;

  let response = mcp_tool(
    &server,
    "stove_failures",
    json!({ "run_id": "run-pending" }),
  )
  .await;
  let groups = response["result"]["structuredContent"]["groups"]
    .as_array()
    .unwrap();

  assert_eq!(groups.len(), 1);
  assert_eq!(groups[0]["failures"][0]["test_id"], "test-pending");
  assert_eq!(groups[0]["run_status"], "RUNNING");
}

#[tokio::test]
async fn mcp_accepts_non_local_host_and_origin_headers() {
  let server = TestServer::start().await;

  let response = server
    .client
    .post(server.mcp_url())
    .header(reqwest::header::HOST, "example.com")
    .header(reqwest::header::ORIGIN, "https://example.com")
    .json(&json!({
      "jsonrpc": "2.0",
      "id": 1,
      "method": "tools/list"
    }))
    .send()
    .await
    .expect("request should complete");

  assert_eq!(response.status(), StatusCode::OK);
}

fn seed_multi_app_failures(server: &TestServer) {
  server.seed_run_at(
    "run-checkout-1",
    "checkout-api",
    "2024-06-01T10:00:00Z",
    &["HTTP"],
  );
  server.seed_test(
    "run-checkout-1",
    "duplicate-name",
    "same display name",
    "CheckoutSpec",
  );
  server.end_test_failed(
    "run-checkout-1",
    "duplicate-name",
    100,
    "first checkout failure",
  );
  server.end_run("run-checkout-1", 0, 1, 100);

  server.seed_run_at(
    "run-catalog-1",
    "catalog-api",
    "2024-06-01T10:01:00Z",
    &["HTTP"],
  );
  server.seed_test(
    "run-catalog-1",
    "duplicate-name",
    "same display name",
    "CatalogSpec",
  );
  server.end_test_failed("run-catalog-1", "duplicate-name", 100, "catalog failure");
  server.end_run("run-catalog-1", 0, 1, 100);

  server.seed_run_at(
    "run-checkout-2",
    "checkout-api",
    "2024-06-01T10:02:00Z",
    &["Kafka"],
  );
  server.seed_test(
    "run-checkout-2",
    "duplicate-name",
    "same display name",
    "CheckoutSpec",
  );
  server.end_test_failed(
    "run-checkout-2",
    "duplicate-name",
    100,
    "latest checkout failure",
  );
  server.end_run("run-checkout-2", 0, 1, 100);
}

async fn send_event(service: &DashboardEventServiceImpl, event: proto::DashboardEvent) {
  DashboardEventService::send_event(service, Request::new(event))
    .await
    .expect("event should be accepted");
}

fn timestamp() -> Option<prost_types::Timestamp> {
  Some(prost_types::Timestamp {
    seconds: 1_704_067_200,
    nanos: 0,
  })
}

fn run_started(run_id: &str, app_name: &str) -> proto::DashboardEvent {
  proto::DashboardEvent {
    run_id: run_id.to_string(),
    event_id: String::new(),
    sequence: 0,
    event: Some(proto::dashboard_event::Event::RunStarted(
      proto::RunStartedEvent {
        timestamp: timestamp(),
        app_name: app_name.to_string(),
        systems: vec!["HTTP".to_string()],
        stove_version: "0.23.2".to_string(),
        metadata: Default::default(),
      },
    )),
  }
}

fn test_started(run_id: &str, test_id: &str) -> proto::DashboardEvent {
  proto::DashboardEvent {
    run_id: run_id.to_string(),
    event_id: String::new(),
    sequence: 0,
    event: Some(proto::dashboard_event::Event::TestStarted(
      proto::TestStartedEvent {
        test_id: test_id.to_string(),
        test_name: "pending failure".to_string(),
        spec_name: "PendingSpec".to_string(),
        timestamp: timestamp(),
        test_path: vec!["pending".to_string()],
      },
    )),
  }
}

fn test_ended_failed(run_id: &str, test_id: &str) -> proto::DashboardEvent {
  proto::DashboardEvent {
    run_id: run_id.to_string(),
    event_id: String::new(),
    sequence: 0,
    event: Some(proto::dashboard_event::Event::TestEnded(
      proto::TestEndedEvent {
        test_id: test_id.to_string(),
        status: "FAILED".to_string(),
        duration_ms: 42,
        error: "pending failure".to_string(),
        timestamp: timestamp(),
      },
    )),
  }
}

#[tokio::test]
async fn tool_errors_are_recoverable_and_do_not_silently_drop_filters() {
  let server = TestServer::start().await;
  for (name, arguments, message) in [
    (
      "stove_failure_detail",
      json!({"run_id": "missing", "test_id": null}),
      "argument `test_id` must be a string",
    ),
    (
      "stove_runs",
      json!({"metdata": {"team": "checkout"}}),
      "unknown argument `metdata`",
    ),
    (
      "stove_runs",
      json!({"metadata": {"pipeline": 42}}),
      "string or nonempty string-array values",
    ),
    (
      "stove_failures",
      json!({"budget": "small"}),
      "tiny, compact, full",
    ),
    ("stove_failures", json!({"limit": 0}), "between 1 and 100"),
    (
      "stove_failures",
      json!({"max_chars": 20001}),
      "between 120 and 20000",
    ),
    (
      "stove_failure_detail",
      json!({"run_id": "missing"}),
      "missing required argument `test_id`",
    ),
    (
      "stove_failure_detail",
      json!({"run_id": "missing", "test_id": "missing"}),
      "was not found",
    ),
    (
      "stove_trace",
      json!({"trace_id": "missing", "view": "invalid"}),
      "critical_path, exceptions, tree",
    ),
    ("stove_apps", json!([]), "must be an object"),
  ] {
    let response = mcp_tool(&server, name, arguments).await;
    assert!(response.get("error").is_none(), "{response}");
    assert_eq!(response["result"]["isError"], true, "{response}");
    assert!(
      response["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains(message),
      "{response}"
    );
  }
  let unknown = mcp_tool(&server, "stove_typo", json!({})).await;
  assert_eq!(unknown["error"]["code"], -32602);
  let malformed = mcp_call(&server, "tools/call", json!({"arguments": {}})).await;
  assert_eq!(malformed["error"]["code"], -32602);

  let recovered = mcp_tool(
    &server,
    "stove_runs",
    json!({"metadata": {"pipeline": "42"}}),
  )
  .await;
  assert_eq!(recovered["result"]["isError"], false);
}

#[tokio::test]
async fn tools_advertise_read_only_behavior_and_return_compact_json_fallback() {
  let server = TestServer::start().await;
  seed_multi_app_failures(&server);
  let tools = mcp_call(&server, "tools/list", json!({})).await;
  for tool in tools["result"]["tools"].as_array().unwrap() {
    assert_eq!(tool["annotations"]["readOnlyHint"], true);
    assert_eq!(tool["annotations"]["openWorldHint"], false);
    assert_eq!(tool["annotations"]["destructiveHint"], false);
  }
  let response = mcp_tool(&server, "stove_failures", json!({})).await;
  let structured = &response["result"]["structuredContent"];
  let text = response["result"]["content"][0]["text"].as_str().unwrap();
  assert_eq!(serde_json::from_str::<Value>(text).unwrap(), *structured);
  let pretty = serde_json::to_string_pretty(structured).unwrap();
  assert!(text.len() < pretty.len());
  println!(
    "Failure survey JSON text: {} compact bytes vs {} indented bytes",
    text.len(),
    pretty.len()
  );
}

#[tokio::test]
async fn failure_surveys_honor_field_budgets() {
  let server = TestServer::start().await;
  server.seed_run("run-1", "checkout-api");
  server.seed_test("run-1", "test-1", "fails", "Spec");
  server.end_test_failed("run-1", "test-1", 1, &"x".repeat(1000));
  for (budget, max_chars, prefix_len) in [("tiny", 20000, 240), ("compact", 120, 120)] {
    let response = mcp_tool(
      &server,
      "stove_failures",
      json!({"run_id": "run-1", "budget": budget, "max_chars": max_chars}),
    )
    .await;
    let error =
      response["result"]["structuredContent"]["groups"][0]["failures"][0]["error_summary"]
        .as_str()
        .unwrap();
    assert_eq!(
      error,
      format!(
        "{}...<truncated {} chars>",
        "x".repeat(prefix_len),
        1000 - prefix_len
      )
    );
  }
}

#[tokio::test]
async fn trace_ranking_prefers_failed_entries_then_volume_then_id() {
  let server = TestServer::start().await;
  server.seed_run("run", "checkout");
  server.seed_test("run", "test", "payment", "CheckoutSpec");
  for id in ["b", "a", "busy", "failed"] {
    let status = if id == "failed" { "FAILED" } else { "PASSED" };
    server.seed_entry_full("run", "test", "HTTP", id, status, "", "", "", "", "", id);
  }
  let args = json!({"run_id": "run", "test_id": "test", "view": "tree"});
  let response = mcp_tool(&server, "stove_trace", args.clone()).await;
  let trace = &response["result"]["structuredContent"]["trace"];
  assert_eq!(trace["trace_status"], "uncorrelated");
  assert_eq!(trace["trace_ids"], json!(["a", "b", "busy", "failed"]));

  for id in ["b", "a", "busy", "failed"] {
    server.seed_span("run", id, "root", "", "request", "checkout");
  }
  server.seed_span("run", "busy", "child", "root", "query", "checkout");
  let response = mcp_tool(&server, "stove_trace", args).await;
  let trace = &response["result"]["structuredContent"]["trace"];
  assert_eq!(trace["trace_ids"], json!(["failed", "busy", "a", "b"]));
  assert_eq!(trace["spans"][0]["trace_id"], "failed");

  let response = mcp_tool(&server, "stove_trace", json!({"trace_id":"busy"})).await;
  let result = &response["result"]["structuredContent"];
  assert_eq!(result["test"]["test_id"], "test");
  assert_eq!(result["trace"]["trace_ids"], json!(["busy"]));
}

#[tokio::test]
async fn trace_views_select_evidence_and_keep_the_failure_when_capped() {
  let server = TestServer::start().await;
  server.seed_run("run-1", "checkout-api");
  for index in 0..11 {
    server.seed_span(
      "run-1",
      "trace-1",
      &format!("span-{index}"),
      &if index == 0 {
        String::new()
      } else {
        format!("span-{}", index - 1)
      },
      "call",
      "checkout-api",
    );
  }
  server.seed_span_with_exception(
    "run-1",
    "trace-1",
    "failed",
    "span-10",
    "authorize",
    "checkout-api",
    "ERROR",
    "PaymentException",
    &"é".repeat(1000),
    &"stack".repeat(1000),
  );
  for (view, field, expected_count) in [
    ("critical_path", "critical_path", 8),
    ("exceptions", "exceptions", 1),
    ("tree", "spans", 8),
  ] {
    let response = mcp_tool(
      &server,
      "stove_trace",
      json!({"trace_id": "trace-1", "view": view, "budget": "tiny", "max_chars": 120}),
    )
    .await;
    let trace = &response["result"]["structuredContent"]["trace"];
    assert_eq!(trace["total_spans"], 12);
    assert_eq!(trace["omitted_spans"], 12 - expected_count);
    let selected = trace[field].as_array().unwrap();
    assert_eq!(selected.len(), expected_count);
    for other in ["critical_path", "exceptions", "spans"] {
      if other != field {
        assert!(trace.get(other).is_none());
      }
    }
    // Trace-only evidence must not suggest an unusable call with empty test IDs.
    assert!(trace.get("trace_tool_call").is_none());
    if view == "critical_path" || view == "exceptions" {
      let failure = selected.last().unwrap();
      assert_eq!(failure["span_id"], "failed");
      assert_eq!(
        failure["exception_message"],
        format!("{}...<truncated 880 chars>", "é".repeat(120))
      );
    }
    if view == "tree" {
      assert_eq!(selected[1]["parent_span_id"], "span-0");
    }
  }
  let full_tree = mcp_tool(
    &server,
    "stove_trace",
    json!({"trace_id": "trace-1", "view": "tree", "budget": "full"}),
  )
  .await;
  assert_eq!(
    full_tree["result"]["structuredContent"]["trace"]["omitted_spans"],
    0
  );
  assert_eq!(
    full_tree["result"]["structuredContent"]["trace"]["spans"]
      .as_array()
      .unwrap()
      .len(),
    12
  );
}

#[tokio::test]
async fn failure_pages_continue_within_and_across_runs_and_keep_selectors() {
  let server = TestServer::start().await;
  for run_id in ["run-a", "run-b"] {
    server.seed_run(run_id, "page-app");
    for id in ["a", "b", "c"] {
      server.seed_test(run_id, id, "duplicate name", "Spec");
      server.end_test_failed(run_id, id, 1, "failed");
    }
  }
  let mut args = json!({"app_name":"page-app", "limit":2, "budget":"tiny"});
  let mut ids = std::collections::HashSet::new();
  loop {
    let response = mcp_tool(&server, "stove_failures", args.clone()).await;
    assert_eq!(response["result"]["isError"], false, "{response}");
    let page = &response["result"]["structuredContent"];
    assert_eq!(page["total_failure_count"], 6);
    assert!(page["failure_count"].as_u64().unwrap() <= 2);
    for group in page["groups"].as_array().unwrap() {
      for failure in group["failures"].as_array().unwrap() {
        assert!(ids.insert((
          group["run_id"].as_str().unwrap().to_owned(),
          failure["test_id"].as_str().unwrap().to_owned()
        )));
      }
    }
    if page["next_tool_call"].is_null() {
      break;
    }
    args = page["next_tool_call"]["arguments"].clone();
    assert_eq!(args["budget"], "tiny");
    assert_eq!(args["app_name"], "page-app");
  }
  assert_eq!(ids.len(), 6);
  let conflict = mcp_tool(
    &server,
    "stove_failures",
    json!({"run_id":"run-a","app_name":"other"}),
  )
  .await;
  assert_eq!(conflict["result"]["structuredContent"]["failure_count"], 0);
  let first = mcp_tool(
    &server,
    "stove_failures",
    json!({"run_id":"run-a","limit":1}),
  )
  .await;
  let cursor = &first["result"]["structuredContent"]["next_cursor"];
  let invalid = mcp_tool(
    &server,
    "stove_failures",
    json!({"run_id":"run-b","cursor":cursor}),
  )
  .await;
  assert_eq!(invalid["result"]["isError"], true);
}

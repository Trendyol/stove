#[path = "../tests/common/retention_contract.rs"]
mod retention_contract;
#[path = "../tests/common/retention.rs"]
mod retention_support;
use retention_support::equal_retention;
mod environment;
mod support;

use std::collections::BTreeSet;
use std::time::Duration;

use anyhow::{Context, Result};
use reqwest::Method;
use serde_json::{Value, json};
use stove::proto;
use stove::proto::dashboard_event_service_client::DashboardEventServiceClient;
use tonic::transport::Channel;

use support::{
  PostgresTestDatabase, RunningStove, failed_entry, failed_span, mock_interaction, mock_warning,
  run_ended, run_started, send_events, snapshot, test_ended, test_started,
};

#[tokio::test]
async fn real_server_exposes_grpc_rest_mcp_agent_loop_and_embedded_spa() -> Result<()> {
  let stove = RunningStove::start(Some(0)).await?;
  let mut grpc = stove.grpc_client().await?;

  send_events(
    &mut grpc,
    [
      run_started(
        "pipeline-42",
        "service-tests",
        1_704_067_200,
        &[
          ("team", "checkout"),
          ("tribe", "commerce"),
          ("gitlab.pipeline_id", "42"),
        ],
      ),
      test_started(
        "pipeline-42",
        "test-failed",
        1_704_067_201,
        "declines an invalid payment",
      ),
      failed_entry("pipeline-42", "test-failed", 1_704_067_202),
      failed_span("pipeline-42"),
      snapshot("pipeline-42", "test-failed", 1_704_067_203),
      mock_interaction("pipeline-42", "test-failed", 1_704_067_204),
      mock_warning("pipeline-42", "test-failed", 1_704_067_205),
      test_ended(
        "pipeline-42",
        "test-failed",
        1_704_067_206,
        "FAILED",
        "payment declined",
      ),
      run_ended("pipeline-42", 1_704_067_207, 1, 0, 1),
      run_started(
        "pipeline-84",
        "service-tests",
        1_704_070_800,
        &[
          ("team", "catalog"),
          ("tribe", "commerce"),
          ("gitlab.pipeline_id", "84"),
        ],
      ),
      test_started(
        "pipeline-84",
        "test-passed",
        1_704_070_801,
        "accepts a valid payment",
      ),
      test_ended("pipeline-84", "test-passed", 1_704_070_802, "PASSED", ""),
      run_ended("pipeline-84", 1_704_070_803, 1, 1, 0),
    ],
  )
  .await?;

  // A tool call flushes the asynchronous ingest queue before reading it.
  let runs_tool = stove
    .mcp_tool(
      "stove_runs",
      json!({
        "app_name": "service-tests",
        "metadata": {"team": "checkout", "gitlab.pipeline_id": "42"}
      }),
    )
    .await?;
  let runs = runs_tool["result"]["structuredContent"]["runs"]
    .as_array()
    .context("stove_runs returns an array")?;
  assert_eq!(runs.len(), 1);
  assert_eq!(runs[0]["run_id"], "pipeline-42");
  assert_eq!(runs[0]["metadata"]["tribe"], "commerce");

  assert_rest_lifecycle(&stove).await?;
  assert_mcp_and_agent_loop(&stove).await?;
  assert_remote_mcp_headers_are_accepted(&stove).await?;
  assert_embedded_spa(&stove).await?;

  if let Ok(seconds) = std::env::var("STOVE_ACCEPTANCE_BROWSER_HOLD_SECONDS") {
    let seconds = seconds.parse::<u64>().unwrap_or(120);
    eprintln!("STOVE_ACCEPTANCE_BROWSER_URL={}", stove.base_url);
    tokio::time::sleep(Duration::from_secs(seconds)).await;
  }

  Ok(())
}

#[tokio::test]
async fn real_server_admin_retention_preview_purge_and_clear_are_safe() -> Result<()> {
  let stove = RunningStove::start(Some(0)).await?;
  let mut grpc = stove.grpc_client().await?;

  send_events(
    &mut grpc,
    [
      run_started(
        "purge-old",
        "retention-app",
        1_704_067_200,
        &[("team", "checkout")],
      ),
      test_started("purge-old", "old-test", 1_704_067_201, "old evidence"),
      failed_entry("purge-old", "old-test", 1_704_067_202),
      test_ended(
        "purge-old",
        "old-test",
        1_704_067_203,
        "FAILED",
        "old failure",
      ),
      run_ended("purge-old", 1_704_067_204, 1, 0, 1),
      run_started(
        "completed-middle",
        "retention-app",
        1_707_609_600,
        &[("team", "checkout")],
      ),
      run_ended("completed-middle", 1_707_609_601, 0, 0, 0),
      run_started(
        "active-one",
        "retention-app",
        1_709_251_200,
        &[("team", "checkout")],
      ),
      run_started(
        "active-two",
        "retention-app",
        1_711_929_600,
        &[("team", "checkout")],
      ),
      run_started(
        "completed-latest",
        "retention-app",
        1_714_608_000,
        &[("team", "checkout")],
      ),
      run_ended("completed-latest", 1_714_608_001, 0, 0, 0),
    ],
  )
  .await?;
  stove.mcp_tool("stove_runs", json!({})).await?;

  let status = stove.get_json("/admin/status").await?;
  assert_eq!(status["backend"], "sqlite");
  assert_eq!(status["retention"]["passed_runs_per_app"], 0);
  assert_eq!(status["runs"], 5);
  assert_eq!(status["running_runs"], 2);

  let preview = stove
    .request_json(
      Method::POST,
      "/admin/purge/preview",
      json!({
        "app_name": "retention-app",
        "older_than": "2024-02-01T00:00:00Z"
      }),
    )
    .await?;
  assert_eq!(preview["run_ids"], json!(["purge-old"]));
  assert_eq!(preview["run_count"], 1);
  assert_eq!(preview["evidence"]["tests"], 1);
  assert_eq!(preview["evidence"]["entries"], 1);

  let purge = stove
    .request_json(
      Method::POST,
      "/admin/purge",
      json!({"run_ids": preview["run_ids"]}),
    )
    .await?;
  assert_eq!(purge["purged_run_ids"], json!(["purge-old"]));
  assert_eq!(purge["purged_runs"], 1);

  let updated = stove
    .request_json(
      Method::PUT,
      "/admin/retention",
      json!({"passed_runs_per_app": 1, "failed_runs_per_app": 1}),
    )
    .await?;
  assert_eq!(updated["retention"]["passed_runs_per_app"], 1);
  assert_eq!(updated["runs"], 3);
  assert_eq!(updated["running_runs"], 2);

  let retained_ids = run_ids(&stove.get_json("/runs?app=retention-app").await?["runs"]);
  assert_eq!(
    retained_ids,
    BTreeSet::from([
      "active-one".to_string(),
      "active-two".to_string(),
      "completed-latest".to_string(),
    ])
  );

  let completed_only = stove
    .request_json(
      Method::POST,
      "/admin/purge/preview",
      json!({"app_name": "retention-app"}),
    )
    .await?;
  assert_eq!(completed_only["run_ids"], json!(["completed-latest"]));

  let including_active = stove
    .request_json(
      Method::POST,
      "/admin/purge/preview",
      json!({"app_name": "retention-app", "include_running": true}),
    )
    .await?;
  assert_eq!(
    run_ids(&including_active["run_ids"]),
    BTreeSet::from([
      "active-one".to_string(),
      "active-two".to_string(),
      "completed-latest".to_string(),
    ])
  );

  let protected = stove
    .request_json(
      Method::POST,
      "/admin/purge",
      json!({"run_ids": ["active-one"]}),
    )
    .await?;
  assert_eq!(protected["purged_runs"], 0);
  assert_eq!(
    stove.get_json("/runs/active-one").await?["status"],
    "RUNNING"
  );

  let purged_completed = stove
    .request_json(
      Method::POST,
      "/admin/purge",
      json!({"run_ids": ["completed-latest"]}),
    )
    .await?;
  assert_eq!(
    purged_completed["purged_run_ids"],
    json!(["completed-latest"])
  );

  let cleared = stove.client.delete(stove.api_url("/data")).send().await?;
  assert!(cleared.status().is_success());
  assert_eq!(stove.get_json("/admin/status").await?["runs"], 0);

  Ok(())
}

#[tokio::test]
async fn local_server_default_retention_keeps_three_passed_five_failed_and_active_runs()
-> Result<()> {
  let stove = RunningStove::start(None).await?;
  let mut grpc = stove.grpc_client().await?;
  for i in 0..8 {
    for failed in [false, true] {
      let id = format!("{}-{i}", if failed { "failed" } else { "passed" });
      send_events(
        &mut grpc,
        [
          run_started(&id, "default-app", 1_704_067_200 + i * 10, &[]),
          run_ended(
            &id,
            1_704_067_201 + i * 10,
            1,
            i32::from(!failed),
            i32::from(failed),
          ),
        ],
      )
      .await?;
    }
  }
  send_events(
    &mut grpc,
    [run_started("active", "default-app", 1_704_000_000, &[])],
  )
  .await?;
  stove.mcp_tool("stove_runs", json!({})).await?;
  let status = stove.get_json("/admin/status").await?;
  assert_eq!(
    status["retention"],
    json!({"passed_runs_per_app": 3, "failed_runs_per_app": 5, "rules": []})
  );
  assert_eq!(status["runs"], 9);
  assert_eq!(status["running_runs"], 1);
  assert_eq!(
    run_ids(&stove.get_json("/runs?app=default-app").await?["runs"]),
    [
      "active", "passed-5", "passed-6", "passed-7", "failed-3", "failed-4", "failed-5", "failed-6",
      "failed-7"
    ]
    .map(str::to_owned)
    .into()
  );
  Ok(())
}

#[tokio::test]
async fn postgres_migrates_stored_retention_once() -> Result<()> {
  let database = PostgresTestDatabase::start().await?;
  let initial = RunningStove::start_postgres(&database.url, None).await?;
  initial
    .request_json(
      Method::POST,
      "/admin/database/query",
      json!({"sql": "UPDATE dashboard_settings SET setting_key = 'retention_runs_per_app', setting_value = '7' WHERE setting_key = 'retention_policy'"}),
    )
    .await?;
  drop(initial);
  let migrated = RunningStove::start_postgres(&database.url, None).await?;
  assert_eq!(
    migrated.get_json("/admin/status").await?["retention"],
    json!({"passed_runs_per_app": 7, "failed_runs_per_app": 7, "rules": []})
  );
  let policy = json!({"passed_runs_per_app": 3, "failed_runs_per_app": 12, "rules": []});
  migrated
    .request_json(Method::PUT, "/admin/retention", policy.clone())
    .await?;
  migrated
    .request_json(
      Method::POST,
      "/admin/database/query",
      json!({"sql": "UPDATE dashboard_settings SET setting_value = 'obsolete' WHERE setting_key = 'retention_runs_per_app'"}),
    )
    .await?;
  drop(migrated);
  let restarted = RunningStove::start_postgres(&database.url, None).await?;
  assert_eq!(
    restarted.get_json("/admin/status").await?["retention"],
    policy
  );
  Ok(())
}

#[tokio::test]
async fn metadata_retention_is_shared_by_postgres_replicas_and_survives_restart() -> Result<()> {
  let database = PostgresTestDatabase::start().await?;
  let first = RunningStove::start_postgres(&database.url, Some(0)).await?;
  let second = RunningStove::start_postgres(&database.url, Some(0)).await?;
  let policy = json!({"passed_runs_per_app": 1, "failed_runs_per_app": 2, "rules": [
    {"app_name": "app", "metadata": {"team": ["checkout", "payments"], "branch": ["main"]},
     "failed_runs_per_app": 4, "passed_runs_per_app": null}
  ]});
  first
    .request_json(Method::PUT, "/admin/retention", policy.clone())
    .await?;
  assert_eq!(second.get_json("/admin/status").await?["retention"], policy);
  let mut grpc = second.grpc_client().await?;
  for i in 0..6 {
    for team in ["checkout", "catalog"] {
      for failed in [false, true] {
        let id = format!("{team}-{}-{i}", if failed { "f" } else { "p" });
        send_events(
          &mut grpc,
          [
            run_started(
              &id,
              "app",
              1_704_067_200 + i * 10,
              &[("team", team), ("branch", "main")],
            ),
            run_ended(
              &id,
              1_704_067_201 + i * 10,
              1,
              i32::from(!failed),
              i32::from(failed),
            ),
          ],
        )
        .await?;
      }
    }
  }
  let retained = run_ids(&first.get_json("/runs?app=app").await?["runs"]);
  assert_eq!(
    retained,
    [
      "checkout-f-2",
      "checkout-f-3",
      "checkout-f-4",
      "checkout-f-5",
      "checkout-p-5",
      "catalog-f-4",
      "catalog-f-5",
      "catalog-p-5"
    ]
    .map(str::to_owned)
    .into()
  );
  for invalid in [
    json!({"passed_runs_per_app": -1, "failed_runs_per_app": 2}),
    json!({"passed_runs_per_app": 1}),
    json!({"runs_per_app": 1}),
    json!({"passed_runs_per_app": 1, "failed_runs_per_app": 2, "rules": [{"metadata": {"team": []}, "failed_runs_per_app": 1}]}),
  ] {
    let response = first
      .client
      .put(first.api_url("/admin/retention"))
      .json(&invalid)
      .send()
      .await?;
    assert!(response.status().is_client_error());
    assert_eq!(second.get_json("/admin/status").await?["retention"], policy);
    assert_eq!(
      run_ids(&second.get_json("/runs?app=app").await?["runs"]),
      retained
    );
  }
  drop(grpc);
  drop(first);
  drop(second);
  let restarted = RunningStove::start_postgres(&database.url, Some(99)).await?;
  assert_eq!(
    restarted.get_json("/admin/status").await?["retention"],
    policy
  );
  restarted
    .request_json(
      Method::PUT,
      "/admin/retention",
      json!({"passed_runs_per_app": 1, "failed_runs_per_app": 2, "rules": []}),
    )
    .await?;
  assert_eq!(restarted.get_json("/admin/status").await?["runs"], 3);
  Ok(())
}

#[tokio::test]
async fn postgres_server_runs_migrations_jsonb_filters_retention_and_admin_in_testcontainer()
-> Result<()> {
  let database = PostgresTestDatabase::start().await?;
  let stove = RunningStove::start_postgres_with_config_file(&database.url, Some(0)).await?;
  let mut grpc = stove.grpc_client().await?;
  send_events(
    &mut grpc,
    [
      run_started(
        "postgres-old",
        "postgres-app",
        1_704_067_200,
        &[("team", "checkout"), ("gitlab.pipeline_id", "40")],
      ),
      run_ended("postgres-old", 1_704_067_201, 0, 0, 0),
      run_started(
        "postgres-other",
        "postgres-app",
        1_704_153_600,
        &[("team", "catalog"), ("gitlab.pipeline_id", "42")],
      ),
      run_ended("postgres-other", 1_704_153_601, 0, 0, 0),
      run_started(
        "postgres-pipeline-42",
        "postgres-app",
        1_704_240_000,
        &[("team", "checkout"), ("gitlab.pipeline_id", "42")],
      ),
      run_ended("postgres-pipeline-42", 1_704_240_001, 0, 0, 0),
      run_started(
        "postgres-active",
        "postgres-app",
        1_704_326_400,
        &[("team", "checkout"), ("gitlab.pipeline_id", "43")],
      ),
    ],
  )
  .await?;

  let filtered = stove
    .mcp_tool(
      "stove_runs",
      json!({
        "app_name": "postgres-app",
        "metadata": {"team": "checkout", "gitlab.pipeline_id": "42"}
      }),
    )
    .await?;
  assert_eq!(
    filtered["result"]["structuredContent"]["runs"][0]["run_id"], "postgres-pipeline-42",
    "unexpected PostgreSQL MCP response: {filtered:#}"
  );

  let mut rest_url = reqwest::Url::parse(&stove.api_url("/runs"))?;
  rest_url
    .query_pairs_mut()
    .append_pair("app", "postgres-app")
    .append_pair(
      "metadata",
      r#"{"team":"checkout","gitlab.pipeline_id":"42"}"#,
    );
  let rest_filtered = stove
    .client
    .get(rest_url)
    .send()
    .await?
    .json::<Value>()
    .await?;
  assert_eq!(
    run_ids(&rest_filtered["runs"]),
    BTreeSet::from(["postgres-pipeline-42".to_string()])
  );

  let mut page_url = reqwest::Url::parse(&stove.api_url("/runs"))?;
  page_url
    .query_pairs_mut()
    .append_pair("app", "postgres-app")
    .append_pair("limit", "1")
    .append_pair("metadata", r#"{"team":["checkout","catalog"]}"#);
  let first: Value = stove
    .client
    .get(page_url.clone())
    .send()
    .await?
    .error_for_status()?
    .json()
    .await?;
  assert_eq!(first["runs"][0]["id"], "postgres-active");
  page_url
    .query_pairs_mut()
    .append_pair("cursor", first["next_cursor"].as_str().unwrap());
  let second: Value = stove
    .client
    .get(page_url)
    .send()
    .await?
    .error_for_status()?
    .json()
    .await?;
  assert_eq!(second["runs"][0]["id"], "postgres-pipeline-42");
  let facets = stove.get_json("/runs/metadata?app=postgres-app").await?;
  assert!(
    facets
      .as_array()
      .unwrap()
      .iter()
      .any(|facet| facet["key"] == "team" && facet["values"].as_array().unwrap().len() == 2)
  );

  let status = stove.get_json("/admin/status").await?;
  assert_eq!(status["backend"], "postgresql");
  assert_eq!(status["retention"]["passed_runs_per_app"], 0);
  assert_eq!(status["runs"], 4);
  assert_eq!(status["running_runs"], 1);

  let schema = stove.get_json("/admin/database/schema").await?;
  assert_eq!(schema["backend"], "postgresql");
  let runs_table = schema["tables"]
    .as_array()
    .context("database schema should contain tables")?
    .iter()
    .find(|table| table["name"] == "runs")
    .context("database schema should contain runs")?;
  assert!(runs_table["columns"].as_array().is_some_and(|columns| {
    columns
      .iter()
      .any(|column| column["name"] == "metadata" && column["data_type"] == "jsonb")
  }));

  let selected = stove
    .request_json(
      Method::POST,
      "/admin/database/query",
      json!({
        "sql": "SELECT id, metadata ->> 'team' AS team FROM runs WHERE id = 'postgres-pipeline-42'",
        "max_rows": 100
      }),
    )
    .await?;
  assert_eq!(
    selected["rows"],
    json!([["postgres-pipeline-42", "checkout"]])
  );

  let bounded = stove
    .request_json(
      Method::POST,
      "/admin/database/query",
      json!({
        "sql": "SELECT value FROM generate_series(1, 10000) AS value",
        "max_rows": 5
      }),
    )
    .await?;
  assert_eq!(bounded["rows"].as_array().map(Vec::len), Some(5));
  assert_eq!(bounded["affected_rows"], 5);
  assert_eq!(bounded["truncated"], true);

  let inserted = stove
    .request_json(
      Method::POST,
      "/admin/database/query",
      json!({
        "sql": "INSERT INTO runs (id, app_name, started_at) VALUES ('explorer-insert', 'postgres-app', '2024-01-01T00:00:00Z')"
      }),
    )
    .await?;
  assert_eq!(inserted["affected_rows"], 1);

  let updated = stove
    .request_json(
      Method::POST,
      "/admin/database/query",
      json!({
        "sql": "UPDATE runs SET app_name = 'explorer-check' WHERE id = 'postgres-other'"
      }),
    )
    .await?;
  assert_eq!(updated["affected_rows"], 1);
  let restored = stove
    .request_json(
      Method::POST,
      "/admin/database/query",
      json!({
        "sql": "UPDATE runs SET app_name = 'postgres-app' WHERE id = 'postgres-other'"
      }),
    )
    .await?;
  assert_eq!(restored["affected_rows"], 1);
  let deleted = stove
    .request_json(
      Method::POST,
      "/admin/database/query",
      json!({
        "sql": "DELETE FROM runs WHERE id = 'explorer-insert'"
      }),
    )
    .await?;
  assert_eq!(deleted["affected_rows"], 1);

  database
    .with_client(|postgres| {
      let migrations: i64 = postgres
        .query_one("SELECT COUNT(*) FROM refinery_schema_history", &[])?
        .get(0);
      assert!(migrations > 0);
      let metadata_type: String = postgres
        .query_one(
          "SELECT data_type FROM information_schema.columns
            WHERE table_schema = current_schema()
              AND table_name = 'runs'
              AND column_name = 'metadata'",
          &[],
        )?
        .get(0);
      assert_eq!(metadata_type, "jsonb");
      let index_definition: String = postgres
        .query_one(
          "SELECT indexdef FROM pg_indexes
            WHERE schemaname = current_schema()
              AND indexname = 'idx_runs_metadata'",
          &[],
        )?
        .get(0);
      let index_definition = index_definition.to_ascii_lowercase();
      assert!(index_definition.contains("using gin"));
      assert!(index_definition.contains("jsonb_path_ops"));
      let stored_team: String = postgres
        .query_one(
          "SELECT metadata ->> 'team' FROM runs WHERE id = $1",
          &[&"postgres-pipeline-42"],
        )?
        .get(0);
      assert_eq!(stored_team, "checkout");
      Ok(())
    })
    .await?;

  let retained = stove
    .request_json(
      Method::PUT,
      "/admin/retention",
      json!({"passed_runs_per_app": 1, "failed_runs_per_app": 1}),
    )
    .await?;
  assert_eq!(retained["runs"], 2);
  assert_eq!(retained["running_runs"], 1);
  assert_eq!(
    run_ids(&stove.get_json("/runs?app=postgres-app").await?["runs"]),
    BTreeSet::from([
      "postgres-active".to_string(),
      "postgres-pipeline-42".to_string(),
    ])
  );

  let preview = stove
    .request_json(
      Method::POST,
      "/admin/purge/preview",
      json!({"app_name": "postgres-app"}),
    )
    .await?;
  assert_eq!(preview["run_ids"], json!(["postgres-pipeline-42"]));
  let protected = stove
    .request_json(
      Method::POST,
      "/admin/purge",
      json!({"run_ids": ["postgres-active"]}),
    )
    .await?;
  assert_eq!(protected["purged_runs"], 0);
  let purged = stove
    .request_json(
      Method::POST,
      "/admin/purge",
      json!({"run_ids": preview["run_ids"]}),
    )
    .await?;
  assert_eq!(purged["purged_run_ids"], json!(["postgres-pipeline-42"]));
  assert_eq!(
    run_ids(&stove.get_json("/runs?app=postgres-app").await?["runs"]),
    BTreeSet::from(["postgres-active".to_string()])
  );

  drop(stove);
  drop(database);
  Ok(())
}

#[tokio::test]
async fn two_postgres_pods_share_ordered_live_events_deduplication_and_retention() -> Result<()> {
  let database = PostgresTestDatabase::start().await?;
  let (first, second) = tokio::try_join!(
    RunningStove::start_postgres(&database.url, Some(5)),
    RunningStove::start_postgres(&database.url, Some(5)),
  )?;
  let mut first_grpc = first.grpc_client().await?;
  let mut second_grpc = second.grpc_client().await?;
  let mut first_sse = SseStream::connect(&first, None).await?;
  let mut second_sse = SseStream::connect(&second, None).await?;
  let mut shared_events = Vec::new();

  let started = identified(
    run_started(
      "distributed-run",
      "distributed-app",
      1_704_067_200,
      &[("team", "checkout"), ("gitlab.pipeline_id", "9001")],
    ),
    "00000000-0000-4000-8000-000000000001",
    1,
  );
  let ack = first_grpc.send_event(started).await?.into_inner();
  assert!(ack.accepted);
  assert!(!ack.duplicate);

  let (live_id, live) = next_shared_sse_frame(&mut first_sse, &mut second_sse).await?;
  assert_eq!(live["run_id"], "distributed-run");
  assert_eq!(live["event_type"], "run_started");
  assert_eq!(live["seq"], live_id);
  shared_events.push((live_id, live));

  for sequence in [1, 3] {
    let invalid = identified(
      test_started(
        "distributed-run",
        "invalid",
        1_704_067_201,
        "invalid position",
      ),
      "out-of-order-event",
      sequence,
    );
    let error = second_grpc.send_event(invalid).await.unwrap_err();
    assert_eq!(error.code(), tonic::Code::InvalidArgument);
  }

  send_events(
    &mut second_grpc,
    [identified(
      test_started(
        "distributed-run",
        "distributed-test",
        1_704_067_201,
        "survives a pod loss",
      ),
      "00000000-0000-4000-8000-000000000002",
      2,
    )],
  )
  .await?;
  let test_started = next_shared_sse_frame(&mut first_sse, &mut second_sse).await?;
  assert_eq!(test_started.1["event_type"], "test_started");
  shared_events.push(test_started);

  let failed = identified(
    failed_entry("distributed-run", "distributed-test", 1_704_067_202),
    "00000000-0000-4000-8000-000000000003",
    3,
  );
  first_grpc.send_event(failed.clone()).await?;
  let failed_live = next_shared_sse_frame(&mut first_sse, &mut second_sse).await?;
  assert_eq!(failed_live.1["event_type"], "entry_recorded");
  assert_eq!(failed_live.1["payload"]["result"], "FAILED");
  shared_events.push(failed_live);

  let duplicate = second_grpc.send_event(failed).await?.into_inner();
  assert!(duplicate.accepted);
  assert!(duplicate.duplicate);

  let mut passing = failed_entry("distributed-run", "distributed-test", 1_704_067_203);
  if let Some(proto::dashboard_event::Event::EntryRecorded(entry)) = passing.event.as_mut() {
    entry.result = "PASSED".to_string();
    entry.error.clear();
    entry.actual = entry.expected.clone();
  }
  second_grpc
    .send_event(identified(
      passing,
      "00000000-0000-4000-8000-000000000004",
      4,
    ))
    .await?;
  let passing_live = next_shared_sse_frame(&mut first_sse, &mut second_sse).await?;
  assert_eq!(passing_live.1["event_type"], "entry_recorded");
  assert_eq!(passing_live.1["payload"]["result"], "PASSED");
  shared_events.push(passing_live);

  let mut replay = SseStream::connect(&first, Some(live_id)).await?;
  for expected in shared_events.iter().skip(1) {
    assert_eq!(&replay.next().await?, expected);
  }

  let last_live_id =
    assert_concurrent_live_delivery(&first_grpc, &second_grpc, &mut first_sse, &mut second_sse)
      .await?;

  assert_eq!(
    first.get_json("/runs/distributed-run").await?["metadata"]["team"],
    "checkout"
  );
  assert_eq!(
    second.get_json("/runs/distributed-run").await?["metadata"]["gitlab.pipeline_id"],
    "9001"
  );

  first
    .request_json(
      Method::PUT,
      "/admin/retention",
      json!({"passed_runs_per_app": 2, "failed_runs_per_app": 2}),
    )
    .await?;
  assert_eq!(
    second.get_json("/admin/status").await?["retention"]["passed_runs_per_app"],
    2
  );

  drop(first_grpc);
  drop(first_sse);
  drop(replay);
  drop(first);

  send_events(
    &mut second_grpc,
    [
      identified(
        test_ended(
          "distributed-run",
          "distributed-test",
          1_704_067_204,
          "PASSED",
          "",
        ),
        "00000000-0000-4000-8000-000000000005",
        5,
      ),
      identified(
        run_ended("distributed-run", 1_704_067_205, 1, 1, 0),
        "00000000-0000-4000-8000-000000000006",
        6,
      ),
    ],
  )
  .await?;

  let test_ended = second_sse.next().await?;
  assert_eq!(test_ended.1["event_type"], "test_ended");
  assert!(test_ended.0 > last_live_id);
  let run_ended = second_sse.next().await?;
  assert_eq!(run_ended.1["event_type"], "run_ended");
  assert!(run_ended.0 > test_ended.0);

  let run = second.get_json("/runs/distributed-run").await?;
  assert_eq!(run["status"], "PASSED");
  let entries = second
    .get_json("/runs/distributed-run/tests/distributed-test/entries")
    .await?;
  assert_eq!(entries.as_array().map(Vec::len), Some(1));
  assert_eq!(entries[0]["attempt_count"], 2);
  assert_eq!(entries[0]["failure_count"], 1);

  assert_exact_concurrent_retention(&database.url, &second).await?;
  Ok(())
}

#[tokio::test]
async fn postgres_http_and_grpc_batches_roll_back_and_replay_across_pods() -> Result<()> {
  use prost::Message;
  let database = PostgresTestDatabase::start().await?;
  let (first, second) = tokio::try_join!(
    RunningStove::start_postgres(&database.url, Some(0)),
    RunningStove::start_postgres(&database.url, Some(0)),
  )?;
  let run = "grouped";
  let test = "retried-assertion";
  let mut stream = SseStream::connect(&second, None).await?;
  let mut span = failed_span(run);
  if let Some(proto::dashboard_event::Event::SpanRecorded(s)) = &mut span.event {
    s.attributes.clear(); // Attribution must come from the entry written in this group.
  }
  let events = [
    identified(run_started(run, "app", 1, &[]), "start", 1),
    identified(test_started(run, test, 2, "retry"), "test", 2),
    identified(failed_entry(run, test, 3), "attempt-1", 3),
    identified(failed_entry(run, test, 4), "attempt-2", 4),
    identified(span, "span", 5),
  ];
  let post = |server: &RunningStove, events: &[proto::DashboardEvent]| {
    let mut body = Vec::new();
    for event in events {
      event.encode_length_delimited(&mut body).unwrap();
    }
    server
      .client
      .post(server.api_url("/events/batch"))
      .body(body)
      .send()
  };

  let mut invalid = events.clone();
  invalid[4].event = None; // Fails after the group has written the test and both entries.
  assert_eq!(post(&first, &invalid).await?.status(), 400);
  let mut grpc = second.grpc_client().await?;
  let error = grpc
    .send_event_batch(tokio_stream::iter(invalid))
    .await
    .unwrap_err();
  assert_eq!(error.code(), tonic::Code::InvalidArgument);
  let mut conflicting = events.clone();
  conflicting[4].event_id.clone_from(&events[3].event_id);
  assert_eq!(post(&first, &conflicting).await?.status(), 400);

  // Only the run start, which has its own transaction, should survive either request.
  database
    .with_client(|db| {
      let counts = db.query_one(
        "SELECT (SELECT count(*) FROM dashboard_event_inbox), (SELECT count(*) FROM entries),
              (SELECT count(*) FROM tests), (SELECT count(*) FROM live_events)",
        &[],
      )?;
      for (index, expected) in [1, 0, 0, 1].into_iter().enumerate() {
        assert_eq!(counts.get::<_, i64>(index), expected);
      }
      Ok(())
    })
    .await?;

  post(&first, &events[..2]).await?.error_for_status()?;
  // Both pods race to replay the committed prefix and append the same suffix.
  let (a, b) = tokio::join!(
    post(&first, &events),
    grpc.send_event_batch(tokio_stream::iter(events))
  );
  let a = proto::EventAck::decode(a?.error_for_status()?.bytes().await?)?;
  let b = b?.into_inner();
  assert_eq!(b.max_batch_events, 256);
  for ack in [&a, &b] {
    assert!(ack.accepted);
    assert_eq!((&*ack.event_id, ack.sequence), ("span", 5));
  }
  assert_ne!(a.duplicate, b.duplicate);
  let mut previous = 0;
  for kind in [
    "run_started",
    "test_started",
    "entry_recorded",
    "entry_recorded",
    "span_recorded",
  ] {
    let (id, event) = stream.next().await?;
    assert!(id > previous);
    assert_eq!(event["seq"], id);
    assert_eq!(event["event_type"], kind);
    if kind == "span_recorded" {
      assert_eq!(event["payload"]["test_id"], test);
    }
    previous = id;
  }
  let entries = second
    .get_json(&format!("/runs/{run}/tests/{test}/entries"))
    .await?;
  assert_eq!(entries.as_array().map(Vec::len), Some(1));
  assert_eq!(entries[0]["attempt_count"], 2);
  Ok(())
}

#[tokio::test]
async fn grpc_batch_rejects_invalid_envelopes_before_committing() -> Result<()> {
  let stove = RunningStove::start(None).await?;
  let mut grpc = stove.grpc_client().await?;
  let first = identified(run_started("bounded", "app", 1, &[]), "start", 1);
  let large = identified(
    test_started("bounded", "big", 2, &"x".repeat(550 * 1024)),
    "big",
    2,
  );
  for events in [
    vec![],
    vec![first.clone(), proto::DashboardEvent::default()],
    vec![first.clone(); 257],
    vec![first.clone(), large.clone(), large],
  ] {
    let error = grpc
      .send_event_batch(tokio_stream::iter(events))
      .await
      .unwrap_err();
    assert_eq!(error.code(), tonic::Code::InvalidArgument);
  }
  let ack = grpc.send_event(first).await?.into_inner();
  assert!(ack.accepted && !ack.duplicate);
  assert_eq!(ack.max_batch_events, 256);
  Ok(())
}

fn identified(
  mut event: proto::DashboardEvent,
  event_id: &str,
  sequence: u64,
) -> proto::DashboardEvent {
  event.event_id = event_id.to_string();
  event.sequence = sequence;
  event
}

struct SseStream {
  response: reqwest::Response,
  buffer: String,
}

impl SseStream {
  async fn connect(stove: &RunningStove, last_event_id: Option<u64>) -> Result<Self> {
    let mut request = stove.client.get(stove.api_url("/events/stream"));
    if let Some(last_event_id) = last_event_id {
      request = request.header("Last-Event-ID", last_event_id);
    }
    let response = request.send().await?;
    anyhow::ensure!(
      response.status().is_success(),
      "SSE endpoint is unavailable"
    );
    Ok(Self {
      response,
      buffer: String::new(),
    })
  }

  async fn next(&mut self) -> Result<(u64, Value)> {
    next_sse_frame(&mut self.response, &mut self.buffer).await
  }
}

async fn next_shared_sse_frame(
  first: &mut SseStream,
  second: &mut SseStream,
) -> Result<(u64, Value)> {
  let (first_event, second_event) = tokio::try_join!(first.next(), second.next())?;
  assert_eq!(first_event, second_event);
  Ok(first_event)
}

async fn assert_concurrent_live_delivery(
  first_grpc: &DashboardEventServiceClient<Channel>,
  second_grpc: &DashboardEventServiceClient<Channel>,
  first_sse: &mut SseStream,
  second_sse: &mut SseStream,
) -> Result<u64> {
  const EVENT_COUNT: usize = 32;

  let mut sends = tokio::task::JoinSet::new();
  for index in 0..EVENT_COUNT {
    let mut client = if index % 2 == 0 {
      first_grpc.clone()
    } else {
      second_grpc.clone()
    };
    sends.spawn(async move {
      let run_id = format!("live-load-{index}");
      let event_id = format!("00000000-0000-4000-9000-{index:012}");
      client
        .send_event(identified(
          run_started(
            &run_id,
            "distributed-live-load",
            1_704_068_000 + index as i64,
            &[],
          ),
          &event_id,
          1,
        ))
        .await
        .map(tonic::Response::into_inner)
    });
  }
  while let Some(result) = sends.join_next().await {
    let acknowledgement = result.context("join concurrent live-event sender")??;
    assert!(acknowledgement.accepted);
    assert!(!acknowledgement.duplicate);
  }

  let mut previous_id = 0;
  let mut run_ids = BTreeSet::new();
  for _ in 0..EVENT_COUNT {
    let (id, event) = next_shared_sse_frame(first_sse, second_sse).await?;
    assert!(id > previous_id, "live-event IDs must be strictly ordered");
    assert_eq!(event["seq"], id);
    assert_eq!(event["event_type"], "run_started");
    run_ids.insert(event["run_id"].as_str().unwrap_or_default().to_string());
    previous_id = id;
  }
  assert_eq!(run_ids.len(), EVENT_COUNT);
  Ok(previous_id)
}

async fn next_sse_frame(
  response: &mut reqwest::Response,
  buffer: &mut String,
) -> Result<(u64, Value)> {
  tokio::time::timeout(Duration::from_secs(10), async {
    loop {
      if let Some(boundary) = buffer.find("\n\n") {
        let frame = buffer[..boundary].to_string();
        buffer.drain(..boundary + 2);
        if let Some(data) = frame.lines().find_map(|line| line.strip_prefix("data: ")) {
          let id = frame
            .lines()
            .find_map(|line| line.strip_prefix("id: "))
            .context("SSE event has an id")?
            .parse()
            .context("parse SSE event id")?;
          let data = serde_json::from_str(data).context("parse SSE data")?;
          return Ok((id, data));
        }
      }
      let chunk = response.chunk().await?.context("SSE stream ended")?;
      buffer.push_str(&String::from_utf8_lossy(&chunk));
    }
  })
  .await
  .context("wait for cross-pod SSE event")?
}

async fn assert_exact_concurrent_retention(
  database_url: &str,
  reader: &RunningStove,
) -> Result<()> {
  let first = RunningStove::start_postgres(database_url, None).await?;
  let second = RunningStove::start_postgres(database_url, None).await?;
  let mut start_client = first.grpc_client().await?;
  for (index, run_id) in ["retention-a", "retention-b", "retention-c"]
    .into_iter()
    .enumerate()
  {
    send_events(
      &mut start_client,
      [run_started(
        run_id,
        "distributed-retention",
        1_704_100_000 + i64::try_from(index)?,
        &[],
      )],
    )
    .await?;
  }

  let mut client_a = first.grpc_client().await?;
  let mut client_b = second.grpc_client().await?;
  let mut client_c = second.grpc_client().await?;
  let (a, b, c) = tokio::join!(
    client_a.send_event(run_ended("retention-a", 1_704_100_010, 0, 0, 0)),
    client_b.send_event(run_ended("retention-b", 1_704_100_011, 0, 0, 0)),
    client_c.send_event(run_ended("retention-c", 1_704_100_012, 0, 0, 0)),
  );
  a?;
  b?;
  c?;

  let retained = reader.get_json("/runs?app=distributed-retention").await?;
  assert_eq!(retained["runs"].as_array().map(Vec::len), Some(2));
  Ok(())
}

async fn assert_rest_lifecycle(stove: &RunningStove) -> Result<()> {
  let apps = stove.get_json("/apps").await?;
  assert_eq!(apps.as_array().context("apps array")?.len(), 1);
  assert_eq!(apps[0]["app_name"], "service-tests");

  let all_runs = stove.get_json("/runs?app=service-tests").await?;
  assert_eq!(all_runs["runs"].as_array().context("runs array")?.len(), 2);

  let mut url = reqwest::Url::parse(&stove.api_url("/runs"))?;
  url
    .query_pairs_mut()
    .append_pair("app", "service-tests")
    .append_pair(
      "metadata",
      r#"{"team":"checkout","gitlab.pipeline_id":"42"}"#,
    );
  let matching = stove.client.get(url).send().await?.json::<Value>().await?;
  assert_eq!(
    matching["runs"]
      .as_array()
      .context("matching runs array")?
      .len(),
    1
  );
  assert_eq!(matching["runs"][0]["id"], "pipeline-42");
  assert_eq!(matching["runs"][0]["metadata"]["tribe"], "commerce");

  let mut missing_url = reqwest::Url::parse(&stove.api_url("/runs"))?;
  missing_url
    .query_pairs_mut()
    .append_pair("metadata", r#"{"team":"unknown"}"#);
  assert_eq!(
    stove
      .client
      .get(missing_url)
      .send()
      .await?
      .json::<Value>()
      .await?["runs"]
      .as_array()
      .context("missing runs array")?
      .len(),
    0
  );

  let run = stove.get_json("/runs/pipeline-42").await?;
  assert_eq!(run["status"], "FAILED");
  assert_eq!(run["metadata"]["team"], "checkout");

  let tests = stove.get_json("/runs/pipeline-42/tests").await?["tests"].clone();
  assert_eq!(tests[0]["id"], "test-failed");
  assert_eq!(tests[0]["status"], "FAILED");

  let entries = stove
    .get_json("/runs/pipeline-42/tests/test-failed/entries")
    .await?;
  assert_eq!(entries[0]["action"], "POST /orders");
  let spans = stove
    .get_json("/runs/pipeline-42/tests/test-failed/spans")
    .await?;
  assert_eq!(spans[0]["trace_id"], "trace-42");
  assert_eq!(spans[0]["exception_type"], "PaymentDeclinedException");
  let snapshots = stove
    .get_json("/runs/pipeline-42/tests/test-failed/snapshots")
    .await?;
  assert_eq!(snapshots[0]["system"], "Kafka");
  let interactions = stove
    .get_json("/runs/pipeline-42/tests/test-failed/mock-interactions")
    .await?;
  assert_eq!(interactions[0]["target"], "/payments");
  let warnings = stove
    .get_json("/runs/pipeline-42/tests/test-failed/mock-warnings")
    .await?;
  assert_eq!(warnings[0]["kind"], "UNUSED_STUB");

  Ok(())
}

async fn assert_mcp_and_agent_loop(stove: &RunningStove) -> Result<()> {
  let initialized = stove
    .mcp_call(
      "initialize",
      json!({
        "protocolVersion": "2025-06-18",
        "capabilities": {},
        "clientInfo": {"name": "acceptance-test", "version": "1"}
      }),
    )
    .await?;
  assert_eq!(initialized["result"]["serverInfo"]["name"], "stove");

  let listed = stove.mcp_call("tools/list", json!({})).await?;
  let tool_names: BTreeSet<&str> = listed["result"]["tools"]
    .as_array()
    .context("tools list")?
    .iter()
    .filter_map(|tool| tool["name"].as_str())
    .collect();
  for expected in [
    "stove_apps",
    "stove_runs",
    "stove_failures",
    "stove_failure_detail",
    "stove_diagnose",
    "stove_trace",
    "stove_snapshot",
    "stove_raw_evidence",
  ] {
    assert!(tool_names.contains(expected), "missing MCP tool {expected}");
  }

  let apps = stove.mcp_tool("stove_apps", json!({})).await?;
  let diagnosis = stove
    .mcp_tool(
      "stove_diagnose",
      json!({"run_id":"pipeline-42", "test_id":"test-failed"}),
    )
    .await?;
  assert_eq!(diagnosis["result"]["isError"], false);
  let diagnostic_content = &diagnosis["result"]["structuredContent"];
  assert_eq!(diagnostic_content["run_id"], "pipeline-42");
  assert_eq!(
    diagnostic_content["diagnoses"][0]["test"]["test_id"],
    "test-failed"
  );
  assert!(
    !diagnostic_content["diagnoses"][0]["findings"]
      .as_array()
      .unwrap()
      .is_empty()
  );
  assert_eq!(
    apps["result"]["structuredContent"]["apps"][0]["app_name"],
    "service-tests"
  );

  let failures = stove
    .mcp_tool("stove_failures", json!({"run_id": "pipeline-42"}))
    .await?;
  let failure = &failures["result"]["structuredContent"]["groups"][0]["failures"][0];
  assert_eq!(failure["run_id"], "pipeline-42");
  assert_eq!(failure["test_id"], "test-failed");

  let detail_call = &failure["detail_tool_call"];
  assert_exact_selector(detail_call);
  let detail = stove.follow_tool_call(detail_call).await?;
  let detail_content = &detail["result"]["structuredContent"];
  assert_eq!(detail_content["run_id"], "pipeline-42");
  assert_eq!(detail_content["test"]["test_id"], "test-failed");
  assert_eq!(
    detail_content["trace_summary"]["trace_status"],
    "correlated"
  );
  assert_eq!(detail_content["snapshot_summaries"][0]["system"], "Kafka");
  assert_eq!(
    detail_content["failed_entries"][0]["input"]["authorization"],
    "[REDACTED]"
  );

  let trace_call = &detail_content["trace_tool_call"];
  assert_exact_selector(trace_call);
  let trace = stove.follow_tool_call(trace_call).await?;
  assert_eq!(
    trace["result"]["structuredContent"]["run_id"],
    "pipeline-42"
  );
  assert_eq!(
    trace["result"]["structuredContent"]["test"]["test_id"],
    "test-failed"
  );

  let snapshot_call = &detail_content["snapshot_tool_call"];
  assert_exact_selector(snapshot_call);
  let snapshot_detail = stove.follow_tool_call(snapshot_call).await?;
  assert_eq!(
    snapshot_detail["result"]["structuredContent"]["snapshots"][0]["state"]["parse_status"],
    "ok"
  );

  let raw_call = &detail_content["failed_entries"][0]["raw_tool_call"];
  assert_exact_selector(raw_call);
  let raw = stove.follow_tool_call(raw_call).await?;
  assert_eq!(
    raw["result"]["structuredContent"]["raw_evidence"]["kind"],
    "entry"
  );
  assert_eq!(
    raw["result"]["structuredContent"]["raw_evidence"]["evidence"]["action"],
    "POST /orders"
  );

  Ok(())
}

async fn assert_remote_mcp_headers_are_accepted(stove: &RunningStove) -> Result<()> {
  let response = stove
    .client
    .post(stove.mcp_url())
    .header(reqwest::header::HOST, "stove.internal.example")
    .header(reqwest::header::ORIGIN, "https://agents.internal.example")
    .header(
      reqwest::header::ACCEPT,
      "application/json, text/event-stream",
    )
    .json(&json!({
      "jsonrpc": "2.0",
      "id": 10,
      "method": "tools/list",
      "params": {}
    }))
    .send()
    .await?;
  assert!(response.status().is_success());
  Ok(())
}

async fn assert_embedded_spa(stove: &RunningStove) -> Result<()> {
  let response = stove.client.get(&stove.base_url).send().await?;
  assert!(response.status().is_success());
  assert!(
    response
      .headers()
      .get(reqwest::header::CONTENT_TYPE)
      .and_then(|value| value.to_str().ok())
      .is_some_and(|value| value.starts_with("text/html"))
  );
  let html = response.text().await?;
  assert!(html.contains("<div id=\"root\"></div>"));
  let asset_path = html
    .split("src=\"")
    .nth(1)
    .and_then(|rest| rest.split('\"').next())
    .context("embedded SPA script path")?;
  let asset = stove
    .client
    .get(format!("{}{asset_path}", stove.base_url))
    .send()
    .await?;
  assert!(asset.status().is_success());
  let javascript = asset.text().await?;
  assert!(javascript.contains("Filter runs by metadata"));
  assert!(javascript.contains("Active metadata filters"));
  assert!(javascript.contains("Pick several values"));
  assert!(javascript.contains("Dashboard administration"));
  Ok(())
}

fn assert_exact_selector(call: &Value) {
  assert_eq!(call["arguments"]["run_id"], "pipeline-42");
  assert_eq!(call["arguments"]["test_id"], "test-failed");
}

fn run_ids(value: &Value) -> BTreeSet<String> {
  value
    .as_array()
    .expect("runs should be an array")
    .iter()
    .filter_map(|run| {
      run
        .as_str()
        .or_else(|| run["id"].as_str())
        .map(ToString::to_string)
    })
    .collect()
}

#[tokio::test]
async fn postgres_focused_evidence_preserves_exact_scope_and_context() -> Result<()> {
  let database = PostgresTestDatabase::start().await?;
  let stove = RunningStove::start_postgres(&database.url, Some(0)).await?;
  let mut grpc = stove.grpc_client().await?;
  let related_warning = |test: &str| {
    let mut event = mock_warning("focus-run", test, 1_704_067_205);
    if let Some(proto::dashboard_event::Event::MockWarning(warning)) = &mut event.event {
      warning.stub_id = "payment-stub".into();
    }
    event
  };
  send_events(
    &mut grpc,
    [
      run_started("focus-run", "focused", 1_704_067_200, &[]),
      test_started("focus-run", "test-failed", 1_704_067_201, "same name"),
      test_started("focus-run", "test-other", 1_704_067_201, "same name"),
      failed_entry("focus-run", "test-failed", 1_704_067_202),
      failed_entry("focus-run", "test-failed", 1_704_067_202),
      failed_entry("focus-run", "test-failed", 1_704_067_202),
      failed_span("focus-run"),
      snapshot("focus-run", "test-failed", 1_704_067_203),
      mock_interaction("focus-run", "test-failed", 1_704_067_204),
      related_warning("test-failed"),
      mock_interaction("focus-run", "", 1_704_067_204),
      related_warning(""),
    ],
  )
  .await?;
  stove.mcp_tool("stove_runs", json!({})).await?;
  let root = "/runs/focus-run/tests/test-failed";
  let raw = stove.get_json(&format!("{root}/entries/raw")).await?;
  let id = raw[1]["id"].as_i64().context("entry id")?;
  let focused = stove
    .get_json(&format!("{root}/evidence/entry/{id}?context=1"))
    .await?;
  assert_eq!(focused["entries"], raw);
  assert_eq!(focused["target"]["value"]["id"], id);
  assert_eq!(focused["has_more_before"], false);
  assert_eq!(focused["has_more_after"], false);
  for (kind, list) in [
    ("entry", "entries/raw"),
    ("span", "spans"),
    ("snapshot", "snapshots"),
    ("interaction", "mock-interactions"),
    ("warning", "mock-warnings"),
  ] {
    let items = stove.get_json(&format!("{root}/{list}")).await?;
    let id = items[0]["id"].as_i64().context("evidence id")?;
    let result = stove
      .get_json(&format!("{root}/evidence/{kind}/{id}"))
      .await?;
    assert_eq!(result["target"]["value"]["id"], id, "{result}");
    assert_eq!(
      stove
        .get(&format!(
          "/runs/focus-run/tests/test-other/evidence/{kind}/{id}"
        ))
        .await?
        .status(),
      404
    );
    if kind == "interaction" {
      assert_eq!(result["warnings"].as_array().unwrap().len(), 1);
    }
    if kind == "warning" {
      assert_eq!(result["interactions"].as_array().unwrap().len(), 1);
    }
  }
  for (kind, list) in [
    ("interaction", "mock-interactions"),
    ("warning", "mock-warnings"),
  ] {
    let items = stove
      .get_json(&format!("/runs/focus-run/{list}/ambient"))
      .await?;
    let id = items[0]["id"].as_i64().context("ambient id")?;
    let result = stove
      .get_json(&format!("/runs/focus-run/evidence/{kind}/{id}"))
      .await?;
    assert_eq!(result["target"]["value"]["id"], id);
    assert_eq!(
      stove
        .get(&format!("{root}/evidence/{kind}/{id}"))
        .await?
        .status(),
      404
    );
  }
  Ok(())
}

#[tokio::test]
async fn public_citations_open_embedded_spa_under_a_gateway_prefix() -> Result<()> {
  let stove = RunningStove::start_with_public_path("/observe").await?;
  let mut grpc = stove.grpc_client().await?;
  send_events(
    &mut grpc,
    [
      run_started(
        "pipeline-42",
        "checkout",
        1_704_067_200,
        &[("pipeline", "42")],
      ),
      test_started(
        "pipeline-42",
        "test-failed",
        1_704_067_201,
        "declines an invalid payment",
      ),
      failed_entry("pipeline-42", "test-failed", 1_704_067_202),
      failed_span("pipeline-42"),
      snapshot("pipeline-42", "test-failed", 1_704_067_203),
      mock_interaction("pipeline-42", "test-failed", 1_704_067_204),
      mock_warning("pipeline-42", "test-failed", 1_704_067_205),
      test_ended(
        "pipeline-42",
        "test-failed",
        1_704_067_206,
        "FAILED",
        "payment declined",
      ),
      run_ended("pipeline-42", 1_704_067_207, 1, 0, 1),
    ],
  )
  .await?;
  let result = stove
    .mcp_tool(
      "stove_failure_detail",
      json!({"run_id":"pipeline-42","test_id":"test-failed"}),
    )
    .await?;
  let url = result["result"]["structuredContent"]["failed_entries"][0]["navigation"]["url"]
    .as_str()
    .context("public citation")?;
  let html = stove
    .client
    .get(url)
    .send()
    .await?
    .error_for_status()?
    .text()
    .await?;
  assert!(html.contains("name=\"stove-base\" content=\"/observe\""));
  let mut assets = Vec::new();
  for part in html.split('"') {
    if part.starts_with("/observe/assets/") {
      let response = stove
        .client
        .get(format!("{}{part}", stove.base_url))
        .send()
        .await?;
      assert!(response.status().is_success(), "missing asset {part}");
      assets.push(part.to_string());
    }
  }
  assert!(!assets.is_empty());
  for path in [
    "/observe/index.html",
    "/observe/runs/pipeline-42/tests/test-failed",
    "/observe/api/v1/runs/pipeline-42/tests/test-failed",
  ] {
    assert!(
      stove
        .client
        .get(format!("{}{path}", stove.base_url))
        .send()
        .await?
        .status()
        .is_success(),
      "{path}"
    );
  }
  if let Ok(seconds) = std::env::var("STOVE_ACCEPTANCE_BROWSER_HOLD_SECONDS") {
    eprintln!("STOVE_ACCEPTANCE_BROWSER_URL={url}");
    tokio::time::sleep(Duration::from_secs(seconds.parse().unwrap_or(120))).await;
  }
  Ok(())
}

#[tokio::test]
async fn real_server_expires_idle_runs_without_further_ingestion() -> Result<()> {
  let stove = RunningStove::start(Some(0)).await?;
  assert_eq!(
    stove.get_json("/admin/status").await?["run_idle_timeout_seconds"],
    3600
  );
  let mut grpc = stove.grpc_client().await?;
  send_events(
    &mut grpc,
    [
      run_started("cancelled-ci", "expiry-app", 1_704_067_200, &[]),
      test_started(
        "cancelled-ci",
        "unfinished",
        1_704_067_201,
        "interrupted test",
      ),
    ],
  )
  .await?;
  stove
    .request_json(
      Method::PUT,
      "/admin/idle-timeout",
      json!({"run_idle_timeout_seconds": 1}),
    )
    .await?;
  // Simulate a cancelled producer. Only reads follow; the background worker must act.
  tokio::time::timeout(Duration::from_secs(70), async {
    loop {
      if stove.get_json("/runs/cancelled-ci").await?.is_null() {
        break Ok::<(), anyhow::Error>(());
      }
      tokio::time::sleep(Duration::from_millis(250)).await;
    }
  })
  .await
  .context("background expiry did not run")??;
  assert_eq!(stove.get_json("/admin/status").await?["runs"], 0);
  assert_eq!(
    stove.get_json("/admin/status").await?["evidence"]["tests"],
    0
  );
  Ok(())
}

#[tokio::test]
async fn two_pods_delete_once_and_share_notifications_and_idle_settings() -> Result<()> {
  let database = PostgresTestDatabase::start().await?;
  let (first, second) = tokio::try_join!(
    RunningStove::start_postgres(&database.url, Some(0)),
    RunningStove::start_postgres(&database.url, Some(0)),
  )?;
  let mut first_sse = SseStream::connect(&first, None).await?;
  let mut second_sse = SseStream::connect(&second, None).await?;
  first
    .request_json(
      Method::PUT,
      "/admin/idle-timeout",
      json!({"run_idle_timeout_seconds": 1}),
    )
    .await?;
  assert_eq!(
    second.get_json("/admin/status").await?["run_idle_timeout_seconds"],
    1
  );
  let mut grpc = first.grpc_client().await?;
  send_events(
    &mut grpc,
    [run_started("cancelled-ci", "app", 1_704_067_200, &[])],
  )
  .await?;
  let (_, start) = next_shared_sse_frame(&mut first_sse, &mut second_sse).await?;
  assert_eq!(start["event_type"], "run_started");
  tokio::time::timeout(Duration::from_secs(70), async {
    loop {
      if second.get_json("/runs/cancelled-ci").await?.is_null() {
        break Ok::<(), anyhow::Error>(());
      }
      tokio::time::sleep(Duration::from_millis(250)).await;
    }
  })
  .await
  .context("pods did not expire the idle run")??;
  let (_, expired) = next_shared_sse_frame(&mut first_sse, &mut second_sse).await?;
  assert_eq!(expired["event_type"], "run_deleted");
  assert_eq!(expired["run_id"], "cancelled-ci");
  let database_url = database.url.clone();
  tokio::task::spawn_blocking(move || -> Result<()> {
    let mut client = postgres::Client::connect(&database_url, postgres::NoTls)?;
    assert_eq!(
      client
        .query_one(
          "SELECT count(*) FROM live_events WHERE event_type = 'run_deleted'",
          &[]
        )?
        .get::<_, i64>(0),
      1
    );
    Ok(())
  })
  .await??;
  first
    .request_json(
      Method::PUT,
      "/admin/idle-timeout",
      json!({"run_idle_timeout_seconds": 3600}),
    )
    .await?;
  assert_eq!(
    first.get_json("/admin/status").await?["run_idle_timeout_seconds"],
    3600
  );
  Ok(())
}

#[tokio::test]
async fn postgres_profiles_are_idempotent_bounded_shared_and_purged_with_runs() -> Result<()> {
  let database = PostgresTestDatabase::start().await?;
  let url = database.url.clone();
  tokio::task::spawn_blocking(move || -> Result<()> {
    let repo = stove::storage::repository::Repository::connect_postgres(&url, &equal_retention(0))?;
    repo.save_run_start("profile-run", "checkout", "2026-01-01T00:00:00Z", &[])?;
    let mut chunk = stove::profiling::StoredChunk {
      id: "initial".into(),
      run_id: "profile-run".into(),
      service: "checkout".into(),
      instance: "jvm".into(),
      from_ms: 0,
      until_ms: 1000,
      payload: vec![0; 512 * 1024],
    };
    repo.save_profile(&chunk)?;
    repo.save_profile(&chunk)?;
    assert_eq!(repo.profile_chunks("profile-run")?.len(), 1);
    for index in 1..130 {
      chunk.id = format!("chunk-{index}");
      chunk.until_ms = index * 1000;
      repo.save_profile(&chunk)?;
    }
    let second =
      stove::storage::repository::Repository::connect_postgres(&url, &equal_retention(0))?;
    let chunks = second.profile_chunks("profile-run")?;
    assert_eq!(chunks.len(), 128, "64 MiB byte budget is enforced");
    assert!(chunks.iter().all(|c| c.until_ms >= 2000));
    second.purge_runs(&["profile-run".into()], true)?;
    assert!(repo.profile_chunks("profile-run")?.is_empty());
    assert!(repo.save_profile(&chunk).is_err());
    Ok(())
  })
  .await??;
  Ok(())
}

#[tokio::test]
async fn postgres_pruning_matches_shared_contract() -> Result<()> {
  let database = PostgresTestDatabase::start().await?;
  let url = database.url.clone();
  tokio::task::spawn_blocking(move || -> Result<()> {
    let repo = stove::storage::repository::Repository::connect_postgres(&url, &equal_retention(0))?;
    retention_contract::assert_pruning_contract(&repo);
    Ok(())
  })
  .await??;
  Ok(())
}

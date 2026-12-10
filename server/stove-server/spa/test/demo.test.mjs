import assert from "node:assert/strict";
import test from "node:test";
import { readFile } from "node:fs/promises";
import initSqlJs from "sql.js";
import createJiti from "jiti";

const jiti = createJiti(import.meta.url);
const { createDemoBackend } = await jiti.import("../src/demo/backend.ts");
const schema = await jiti.import("../src/api/response-schemas.ts");
const SQL = await initSqlJs();
function setup(t) {
  const backend = createDemoBackend(SQL, "1.0.0-demo");
  t.after(() => backend.reset());
  const request = (path, method = "GET", body) => backend.request(`/stove/dashboard-demo/api/v1${path}`, { method, body: body && JSON.stringify(body) });
  const get = async (path, validate, method, body) => {
    const response = await request(path, method, body);
    assert.equal(response.status, 200, path);
    const data = await response.json();
    assert.equal(validate(data), true, `API contract for ${path}: ${JSON.stringify(data).slice(0, 200)}`);
    return data;
  };
  const list = (check) => (data) => Array.isArray(data) && data.every(check);
  return { backend, request, get, list };
}

test("demo provides valid, linked evidence for every sample application and run", async (t) => {
  const { get, list } = setup(t);
  await get("/meta", schema.isMetaResponse);
  const apps = await get("/apps", list(schema.isAppSummary));
  assert.equal(apps.length, 3);
  for (const app of apps) {
    const runs = (await get(`/runs?app=${app.app_name}`, schema.isRunPage)).runs;
    assert.equal(runs.length, 3);
    assert.ok(runs.every((run) => run.app_name === app.app_name));
    for (const run of runs) {
      await get(`/runs/${run.id}`, schema.isRun);
      const tests = (await get(`/runs/${run.id}/tests`, schema.isTestPage)).tests;
      assert.equal(tests.length, 6);
      for (const test of tests) {
        const root = `/runs/${run.id}/tests/${encodeURIComponent(test.id)}`;
        await get(root, schema.isTest);
        const entries = await get(`${root}/entries`, list(schema.isEntry));
        const spans = await get(`${root}/spans`, list(schema.isSpan));
        assert.equal(entries.length, 6);
        assert.equal(spans.length, 8);
        assert.ok(entries.every((item) => item.run_id === run.id && item.test_id === test.id));
        const trace = await get(`/traces/${spans[0].trace_id}`, list(schema.isSpan));
        assert.deepEqual(trace, spans);
        await get(`${root}/snapshots`, list(schema.isSnapshot));
        await get(`${root}/mock-interactions`, list(schema.isMockInteraction));
        await get(`${root}/mock-warnings`, list(schema.isMockWarning));
      }
      const ambient = await get(`/runs/${run.id}/mock-interactions/ambient`, list(schema.isMockInteraction));
      assert.equal(ambient.length, 1);
      assert.equal(ambient[0].test_id, null);
      await get(`/runs/${run.id}/mock-warnings/ambient`, list(schema.isMockWarning));
    }
  }
});

test("focused links keep the exact record, bound context, and reject other scopes", async (t) => {
  const { get, request, list } = setup(t);
  const [run] = (await get("/runs", schema.isRunPage)).runs;
  const [first, second] = (await get(`/runs/${run.id}/tests`, schema.isTestPage)).tests;
  const root = `/runs/${run.id}/tests/${encodeURIComponent(first.id)}`;
  const entries = await get(`${root}/entries`, list(schema.isEntry));
  const focus = await get(`${root}/evidence/entry/${entries[3].id}?context=1`, schema.isFocusedEvidence);
  assert.deepEqual(focus.entries.map((entry) => entry.id), entries.slice(2, 5).map((entry) => entry.id));
  assert.equal(focus.has_more_before, true);
  assert.equal(focus.has_more_after, true);
  const exact = await get(`${root}/evidence/entry/${entries[3].id}?context=0`, schema.isFocusedEvidence);
  assert.deepEqual(exact.entries, [entries[3]]);
  for (const [path, kind, check] of [["spans", "span", schema.isSpan], ["snapshots", "snapshot", schema.isSnapshot], ["mock-interactions", "interaction", schema.isMockInteraction], ["mock-warnings", "warning", schema.isMockWarning]]) {
    const records = await get(`${root}/${path}`, list(check));
    const record = records[records.length - 1];
    const data = await get(`${root}/evidence/${kind}/${record.id}?context=0`, schema.isFocusedEvidence);
    assert.deepEqual(data.target, { kind, value: record });
    if (kind === "span") assert.equal(data.spans.length, 1);
    assert.equal((await request(`/runs/${run.id}/tests/${encodeURIComponent(second.id)}/evidence/${kind}/${record.id}`)).status, 404);
  }
  assert.equal((await request(`/runs/${run.id}/evidence/entry/${entries[0].id}`)).status, 404);
  assert.equal((await request(`/runs/missing/tests/${encodeURIComponent(first.id)}`)).status, 404);
});

test("SQL edits, retention, metadata purge, and reset operate on the same database", async (t) => {
  const { backend, get, list } = setup(t);
  const schemaData = await get("/admin/database/schema", schema.isDatabaseSchema);
  assert.equal(schemaData.tables.length, 7);
  const query = (sql, max_rows = 100) => get("/admin/database/query", schema.isDatabaseQueryResult, "POST", { sql, max_rows });
  const result = await query("SELECT app_name, status FROM runs ORDER BY started_at DESC", 2);
  assert.equal(result.rows.length, 2);
  assert.equal(result.truncated, true);
  const update = await query("UPDATE runs SET app_name = 'renamed-api' WHERE app_name = 'partner-orders-api'");
  assert.equal(update.affected_rows, 3);
  const apps = await get("/apps", list(schema.isAppSummary));
  assert.ok(apps.some((app) => app.app_name === "renamed-api"));
  const preview = await get("/admin/purge/preview", schema.isPurgePreview, "POST", { metadata: { branch: ["feature/payment-retry"] }, include_running: false });
  assert.equal(preview.run_count, 3);
  const purged = await get("/admin/purge", schema.isPurgeResult, "POST", { run_ids: preview.run_ids, include_running: false });
  assert.equal(purged.purged_runs, 3);
  const retained = await get("/admin/retention", schema.isAdminStatus, "PUT", { passed_runs_per_app: 1, failed_runs_per_app: 1, rules: [] });
  assert.equal(retained.runs, 3);
  backend.reset();
  const restored = await get("/admin/status", schema.isAdminStatus);
  assert.equal(restored.runs, 9);
  assert.equal(restored.retention.passed_runs_per_app, 0);
  assert.equal(restored.evidence.tests, 54);
});

test("replay persists evidence, finishes, and gives each replay a distinct trace", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const { backend, get, list } = setup(t);
  const replay = backend.replay();
  assert.equal(backend.replay(), null);
  assert.equal(backend.replaying, true);
  assert.equal((await get(`/runs/${replay.runId}`, schema.isRun)).status, "RUNNING");
  for (let i = 0; i < 40; i++) t.mock.timers.tick(450);
  assert.equal(backend.replaying, false);
  const run = await get(`/runs/${replay.runId}`, schema.isRun);
  assert.equal(run.status, "FAILED");
  const root = `/runs/${replay.runId}/tests/${encodeURIComponent(replay.testId)}`;
  const spans = await get(`${root}/spans`, list(schema.isSpan));
  assert.equal(spans.length, 8);
  assert.equal((await get(`/traces/${spans[0].trace_id}`, list(schema.isSpan))).length, 8);
  backend.replay();
  for (let i = 0; i < 40; i++) t.mock.timers.tick(450);
  assert.equal((await get(`/traces/${spans[0].trace_id}`, list(schema.isSpan))).length, 8);
  backend.replay();
  backend.reset();
  t.mock.timers.tick(20_000);
  assert.equal(backend.replaying, false);
  assert.equal(((await get("/runs", schema.isRunPage)).runs).length, 9);
});

test("errors and aborted requests do not silently fall through to a real server", async (t) => {
  const { backend, request, get } = setup(t);
  assert.equal((await request("/admin/database/query", "POST", { sql: "invalid SQL" })).status, 400);
  assert.equal((await request("/admin/retention", "PUT", { passed_runs_per_app: -1, failed_runs_per_app: -1, rules: [] })).status, 400);
  assert.equal((await request("/unknown")).status, 404);
  await assert.rejects(backend.request("/api/v1/runs", { signal: AbortSignal.abort() }), { name: "AbortError" });
  backend.replay();
  assert.equal((await request("/data", "DELETE")).status, 204);
  assert.equal(backend.replaying, false);
  assert.equal((await get("/admin/status", schema.isAdminStatus)).runs, 0);
});

test("demo top filter follows admin metadata selection and returns scoped app summaries", async (t) => {
  const { get } = setup(t);
  const initial = await get("/top-filter", schema.isTopFilterCatalog);
  assert.equal(initial.settings.metadata_key, null);
  const key = initial.available_keys[0];
  assert.ok(key);
  await get("/admin/top-filter", schema.isTopFilterSettings, "PUT", { metadata_key: key });
  const catalog = await get("/top-filter", schema.isTopFilterCatalog);
  assert.equal(catalog.settings.metadata_key, key);
  assert.ok(catalog.values.length);
  for (const group of catalog.values) {
    assert.ok(group.apps.length);
    assert.ok(group.apps.every(app => app.metadata[key] === group.value));
  }
});

test("Drill Down provides consistent CPU/allocation totals and honest scope filtering", async (t) => {
  const { get, request, list } = setup(t);
  const runs = (await get("/runs", schema.isRunPage)).runs;
  for (const run of runs) {
    const root = `/runs/${run.id}`;
    const whole = await get(`${root}/profiles`, schema.isProfileReport);
    assert.equal(whole.run_id, run.id);
    assert.equal(whole.series.length, 8);
    assert.match(whole.interpretation, /Fictional/);
    for (const series of whole.series) {
      assert.equal(series.profile_ids.length, 6);
      assert.equal(series.total, series.stacks.reduce((n, s) => n + s.value, 0));
      assert.equal(series.total, series.hotspots.reduce((n, h) => n + h.self_value, 0));
      assert.ok(series.hotspots.some(h => h.inclusive_value > h.self_value));
      assert.ok(series.stacks.every(s => s.frames.length >= 2));
    }
    const [first] = (await get(`${root}/tests`, schema.isTestPage)).tests;
    const spans = await get(`${root}/tests/${encodeURIComponent(first.id)}/spans`, list(schema.isSpan));
    const localRoot = spans.find(s => s.service_name === run.app_name && JSON.parse(s.attributes)["pyroscope.profile.id"]);
    const profileId = JSON.parse(localRoot.attributes)["pyroscope.profile.id"];
    const window = await get(`${root}/profiles?from_ms=${Date.parse(first.started_at)}&until_ms=${Date.parse(first.ended_at)}`, schema.isProfileReport);
    assert.equal(window.series.length, 8);
    assert.ok(window.series.every(s => s.profile_ids.length === 1 && s.until_ms > Date.parse(first.ended_at)));
    const trace = await get(`${root}/profiles?trace_id=${localRoot.trace_id}`, schema.isProfileReport);
    assert.equal(trace.series.length, 8);
    assert.ok(trace.series.every(s => s.profile_ids.length === 1));
    assert.ok(trace.series.every(s => s.total < window.series.find(w => w.metric === s.metric && w.service === s.service).total));
    const span = await get(`${root}/profiles?trace_id=${localRoot.trace_id}&span_id=${profileId}`, schema.isProfileReport);
    assert.equal(span.series.length, 4);
    assert.ok(span.series.every(s => s.service === run.app_name));
    assert.ok(span.series.every(s => !s.hotspots.some(h => h.frame.name.includes("evictExpired"))));
    const selected = await get(`${root}/profiles?service=${run.app_name}&instance=demo-jvm&metric=process_cpu:cpu`, schema.isProfileReport);
    assert.deepEqual(selected.series, whole.series.filter(s => s.service === run.app_name && s.metric === "process_cpu:cpu"));
    for (const query of ["trace_id=missing", "span_id=missing", "service=missing", "instance=missing", "metric=missing", "until_ms=1", `from_ms=${Date.parse(run.ended_at)}`, `trace_id=${localRoot.trace_id}&span_id=${spans[2].span_id}`]) {
      assert.deepEqual((await get(`${root}/profiles?${query}`, schema.isProfileReport)).series, []);
    }
    // Surviving objects are compared with the object counts allocated at the same sites.
    const live = whole.series.find((s) => s.metric === "memory:live" && s.service === run.app_name);
    const sites = live.survival.sites;
    assert.deepEqual(
      sites.map((site) => [site.frame.name, site.surviving_value]),
      [
        ["demo.checkout.cache.PriceCache.put", 4 * 512 * 6],
        ["com.fasterxml.jackson.core.json.UTF8JsonGenerator.writeString", 1 * 512 * 6],
        ["java.util.Arrays.copyOf", 1 * 512 * 6],
      ],
    );
    // The cache allocated one recording weight per test; the serializer allocated twelve.
    assert.equal(sites[0].allocated_value, 1 * 4096 * 6);
    assert.equal(sites[1].allocated_value, 12 * 4096 * 6);
    assert.ok(sites[2].allocated_value > sites[2].surviving_value);
    assert.equal(sites[0].surviving_percent, 50);
    assert.ok(sites[1].surviving_percent < 2);
    assert.equal(live.findings[0].kind, "surviving_allocation");
    assert.equal(
      live.findings[0].evidence,
      "demo.checkout.cache.PriceCache.put is where 66.7% of the surviving objects were allocated, and 50.0% of the objects allocated there in the recorded window were still alive.",
    );
    const objects = whole.series.find((s) => s.metric === "memory:alloc_in_new_tlab_objects" && s.service === run.app_name);
    assert.deepEqual(objects.survival, live.survival);
    assert.deepEqual(objects.findings[0], live.findings[0]);
    // JVM byte allocations have no surviving counterpart.
    assert.ok(whole.series.filter((s) => s.unit !== "count").every((s) => s.survival === null));
  }
  for (const query of ["from_ms=x", "until_ms=1.5", "from_ms=", "from_ms=2&until_ms=1", "from_ms=1&until_ms=1", "unknown=x"]) {
    assert.equal((await request(`/runs/${runs[0].id}/profiles?${query}`)).status, 400);
  }
  assert.equal((await request("/runs/missing/profiles")).status, 404);
});

test("demo history shows profile trends from all run outcomes under the active metadata filter", async (t) => {
  const { get } = setup(t);
  const url = "/apps/checkout-api/profile-trends?" + new URLSearchParams({
    service: "checkout-api", metric: "process_cpu:cpu", metadata: JSON.stringify({ branch: ["main", "feature/payment-retry"] }),
  });
  const history = await get(url, schema.isProfileTrendReport);
  assert.equal(history.runs_considered, 3);
  assert.equal(history.series.length, 1);
  assert.deepEqual(history.series[0].runs.map(r => r.run_id), ["checkout-api-ci-1840", "checkout-api-ci-1841", "checkout-api-ci-1842"]);
  assert.equal(history.series[0].runs[2].status, "FAILED");
  assert.ok(history.series[0].bottlenecks.some(b => b.change_percentage_points > 0));
});

test("demo memory history tells a story a reader can discover", async (t) => {
  const { get, request } = setup(t);
  const history = await get("/apps/checkout-api/heap-trends", schema.isHeapTrendReport);
  const [series] = history.series;
  assert.deepEqual(series.runs.map((run) => run.run_id), [
    "checkout-api-ci-1840", "checkout-api-ci-1841", "checkout-api-ci-1842",
  ]);
  assert.ok(series.runs.every((run) => run.metadata.branch && run.total_tests === 6));
  const [signal] = series.signals;
  assert.equal(signal.class_name, "demo.checkout.cache.PriceCacheEntry");
  // The oldest run grew less than the signal threshold; growth starts with the second commit.
  assert.deepEqual(signal.delta_bytes_by_run, [40 * 1024, 144 * 1024, 320 * 1024]);
  assert.deepEqual(signal.delta_instances_by_run, [160, 576, 1280]);
  assert.equal(signal.pattern, "sustained");
  assert.equal(signal.first_growing_run, 1);
  assert.equal(signal.growing_runs, 2);
  assert.equal(signal.median_delta_bytes, 232 * 1024);
  assert.equal(signal.max_delta_bytes, 320 * 1024);
  // 144 KiB and 320 KiB of a roughly 18 MiB shutdown heap.
  assert.ok(signal.median_growth_percent > 1 && signal.median_growth_percent < 1.5);
  assert.deepEqual(
    [signal.passed_median_delta_bytes, signal.failed_median_delta_bytes],
    [144 * 1024, 320 * 1024],
  );
  // Only the keys that differ between the compared runs are reported.
  assert.deepEqual(series.comparability, {
    varying_metadata: {
      branch: ["feature/payment-retry", "main"],
      commit: ["2b1f6d4", "8e7c9a1", "9a0d3e2"],
      pipeline: ["1840", "1841", "1842"],
    },
    test_counts: { min: 6, max: 6 },
  });
  // Reading aids lead with the recurring class, the object that keeps it alive, then its outcome, dominator and workload.
  assert.deepEqual(
    series.findings.map((finding) => finding.kind),
    ["recurring_growth", "recurring_growth_holder", "outcome_correlated_growth", "dominator_growth", "mixed_workloads"],
  );
  assert.equal(
    series.findings[0].evidence,
    "demo.checkout.cache.PriceCacheEntry grew by at least 64 KiB in 2 of 3 runs, and in every run since run 2. The median growth was 232 KiB (1.2% of the shutdown heap).",
  );
  assert.equal(
    series.findings[1].evidence,
    "In run 3, java.util.concurrent.ConcurrentHashMap kept 320 KiB of demo.checkout.cache.PriceCacheEntry alive in 1280 instances. It is held by demo.checkout.cache.PriceCache.entries.",
  );
  assert.match(series.findings[3].evidence, /retained 408 KiB in run 1 and 688 KiB in run 3, an increase of 280 KiB\.$/);
  const one = await get("/apps/checkout-api/heap-trends?run_ids=" + JSON.stringify(["checkout-api-ci-1842"]), schema.isHeapTrendReport);
  assert.deepEqual(one.series[0].runs.map((run) => run.run_id), ["checkout-api-ci-1842"]);
  assert.deepEqual(one.series[0].signals, []);
  assert.equal((await request("/apps/checkout-api/heap-trends?run_ids=%5B%5D")).status, 400);
  const capture = await get("/runs/checkout-api-ci-1842/heap-diagnostics", schema.isHeapDiagnostics);
  assert.equal(capture.report.classes[0].delta_bytes, 320 * 1024);
  assert.equal(capture.report.before_stop.total_instances - capture.report.baseline.total_instances, capture.report.classes[0].delta_instances);
  // The growing class is joined to the object that keeps it alive and to the field holding it.
  assert.deepEqual(capture.holders, [
    {
      class_name: "demo.checkout.cache.PriceCacheEntry",
      retained_bytes: 320 * 1024,
      retained_instances: 1280,
      partial: false,
      holder_class: "java.util.concurrent.ConcurrentHashMap",
      held_by: { class_name: "demo.checkout.cache.PriceCache", field_name: "entries" },
    },
  ]);
  assert.deepEqual(
    capture.findings.map((finding) => finding.evidence),
    ["java.util.concurrent.ConcurrentHashMap keeps 320 KiB of demo.checkout.cache.PriceCacheEntry alive in 1280 instances. It is held by demo.checkout.cache.PriceCache.entries."],
  );

  // A partial capture leaves the change unknown, and a timed-out analysis leaves no dominator evidence.
  const mobile = (await get("/apps/mobile-checkout-api/heap-trends", schema.isHeapTrendReport)).series[0];
  assert.deepEqual(mobile.signals[0].delta_bytes_by_run, [144 * 1024, null, 288 * 1024]);
  assert.equal(mobile.signals[0].pattern, "intermittent");
  assert.deepEqual(mobile.runs.map((run) => run.largest_retainers === null), [false, true, true]);
  const kinds = async (runId) => {
    const capture = await get(`/runs/${runId}/heap-diagnostics`, schema.isHeapDiagnostics);
    return capture.findings.map((finding) => finding.kind);
  };
  assert.deepEqual(await kinds(mobile.runs[1].run_id), ["partial_capture"]);
  assert.deepEqual(await kinds(mobile.runs[2].run_id), ["retention_failed"]);

  // Runs without a capture are left out of the history and missing retention analysis is pointed out.
  const partner = (await get("/apps/partner-orders-api/heap-trends", schema.isHeapTrendReport)).series[0];
  assert.deepEqual(partner.runs.map((run) => run.run_id), [
    "partner-orders-api-ci-1841", "partner-orders-api-ci-1842",
  ]);
  assert.deepEqual(partner.findings.map((finding) => finding.kind), [
    "recurring_growth", "retention_unavailable", "mixed_workloads",
  ]);
  assert.equal(
    (await get("/runs/partner-orders-api-ci-1840/heap-diagnostics", schema.isHeapDiagnostics)).report,
    null,
  );
});

test("demo replay adds its capture to the memory history once it finishes", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const { backend, get } = setup(t);
  const replay = backend.replay();
  const running = await get(`/runs/${replay.runId}/heap-diagnostics`, schema.isHeapDiagnostics);
  assert.equal(running.report, null);
  for (let i = 0; i < 40; i++) t.mock.timers.tick(450);
  const series = (await get("/apps/checkout-api/heap-trends", schema.isHeapTrendReport)).series[0];
  assert.deepEqual(series.runs.map((run) => run.run_id), [
    "checkout-api-ci-1840", "checkout-api-ci-1841", "checkout-api-ci-1842", replay.runId,
  ]);
  const replayed = series.runs[3];
  assert.equal(replayed.before_stop_bytes - replayed.baseline_bytes, 320 * 1024);
});

test("demo reading aids follow the server's finding rules", async () => {
  const { captureFindings, formatBytes } = await jiti.import("../src/demo/heap.ts");
  const capture = (classes, overrides = {}) => ({
    source: "test_jvm", runtime: "jvm", classes_truncated: false, classes, retention: null,
    baseline: { captured_at: "", capture_ms: 1, total_bytes: 1_000_000, total_instances: 10 },
    before_stop: { captured_at: "", capture_ms: 1, total_bytes: 2_000_000, total_instances: 20 },
    ...overrides,
  });
  const row = (name, delta_bytes) => ({ name, delta_bytes, delta_instances: 1 });
  const kinds = (findings) => findings.map((finding) => finding.kind);
  // The same examples are asserted against the Rust rules in src/heap/findings.rs.
  for (const [bytes, text] of [[0, "0 B"], [1, "1 B"], [1536, "1.5 KiB"], [65536, "64 KiB"], [1572864, "1.5 MiB"], [-65536, "-64 KiB"]]) {
    assert.equal(formatBytes(bytes), text, String(bytes));
  }
  const findings = captureFindings(capture([row("app.A", 900), row("app.B", 100)], { classes_truncated: true }), []);
  assert.deepEqual(kinds(findings), ["partial_capture", "growth_concentrated"]);
  assert.equal(findings[1].evidence, "app.A accounts for 90% of the growth in this capture: 900 B of the 1000 B that 2 growing classes added.");
  assert.deepEqual(kinds(captureFindings(capture([row("app.A", 64 * 1024)]), [])), ["retention_unavailable"]);
  assert.deepEqual(kinds(captureFindings(capture([row("app.A", 63 * 1024)]), [])), []);
  assert.deepEqual(kinds(captureFindings(capture([row("checkout.cachePrice:42", 64 * 1024)], { source: "go_pprof" }), [])), []);
  const timedOut = captureFindings(capture([row("app.A", 64 * 1024)], { retention: { status: "analysis_timed_out", capture_ms: 10, analysis_ms: 30_001, objects: [] } }), []);
  assert.deepEqual(kinds(timedOut), ["retention_failed"]);
  assert.equal(timedOut[0].evidence, "Analysis of the shutdown heap dump timed out, so retained objects are unknown. The attempt took 30001 ms.");
});

test("demo profiling follows replay, SQL deletion, purge, and reset", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const { backend, get, request, list } = setup(t);
  const replay = backend.replay();
  const path = `/runs/${replay.runId}/profiles`;
  assert.deepEqual((await get(path, schema.isProfileReport)).series, []);
  for (let i = 0; i < 40; i++) t.mock.timers.tick(450);
  const profile = await get(path, schema.isProfileReport);
  assert.equal(profile.series.length, 8);
  assert.ok(profile.series.every(s => s.profile_ids.length === 1 && s.profile_ids[0].includes(replay.runId)));
  const spans = await get(`/runs/${replay.runId}/tests/${encodeURIComponent(replay.testId)}/spans`, list(schema.isSpan));
  const correlated = await get(`${path}?trace_id=${spans[0].trace_id}`, schema.isProfileReport);
  assert.equal(correlated.series.length, 8);
  await get("/admin/purge", schema.isPurgeResult, "POST", { run_ids: [replay.runId], include_running: false });
  assert.equal((await request(path)).status, 404);
  const [run] = (await get("/runs", schema.isRunPage)).runs;
  await get("/admin/database/query", schema.isDatabaseQueryResult, "POST", { sql: "DELETE FROM spans", max_rows: 100 });
  assert.deepEqual((await get(`/runs/${run.id}/profiles`, schema.isProfileReport)).series, []);
  backend.reset();
  assert.equal((await get(`/runs/${run.id}/profiles`, schema.isProfileReport)).series.length, 8);
  await request("/data", "DELETE");
  assert.equal((await request(`/runs/${run.id}/profiles`)).status, 404);
});

const retentionFixtures = JSON.parse(await readFile(new URL("../../tests/fixtures/retention.json", import.meta.url), "utf8"));
for (const fixture of retentionFixtures.valid) {
  if (fixture.protected_run) continue; // Admin updates have no in-flight ingestion receipt.
  test(`demo retention endpoint: ${fixture.name}`, async (t) => {
    const { request, get } = setup(t);
    assert.equal((await request("/data", "DELETE")).status, 204);
    const literal = value => "'" + String(value).replaceAll("'", "''") + "'";
    for (const [index, run] of fixture.runs.entries()) {
      const values = [run.id, run.app_name, new Date(Date.UTC(2024, 0, 1, 0, 0, fixture.runs.length - index)).toISOString(), run.status, JSON.stringify(run.metadata)].map(literal).join(",");
      await get("/admin/database/query", schema.isDatabaseQueryResult, "POST", {
        sql: `INSERT INTO runs (id, app_name, started_at, status, metadata) VALUES (${values})`,
      });
    }
    await get("/admin/retention", schema.isAdminStatus, "PUT", fixture.policy);
    const result = await get("/admin/database/query", schema.isDatabaseQueryResult, "POST", {sql: "SELECT id FROM runs"});
    assert.deepEqual(result.rows.map(row => row[0]).sort(), fixture.runs.filter(run => !fixture.expired.includes(run.id)).map(run => run.id).sort());
  });
}

test("demo rejects shared invalid retention policies without changing saved settings", async (t) => {
  const { request, get } = setup(t);
  const original = (await get("/admin/status", schema.isAdminStatus)).retention;
  for (const fixture of retentionFixtures.invalid) {
    const policy = structuredClone(fixture.policy);
    if (fixture.repeat_rules) policy.rules = Array(fixture.repeat_rules).fill(policy.rules[0]);
    assert.equal((await request("/admin/retention", "PUT", policy)).status, 400, fixture.name);
    assert.deepEqual((await get("/admin/status", schema.isAdminStatus)).retention, original);
  }
});

test("demo environment includes AUT, keyed PostgreSQL and components without activity", async (t) => {
  const { get } = setup(t);
  const { isRunEnvironment } = await jiti.import("../src/api/environment.ts");
  const [run] = (await get("/runs", schema.isRunPage)).runs;
  const environment = await get(`/runs/${run.id}/environment`, isRunEnvironment);
  assert.ok(environment.components.some((component) => component.role === "APPLICATION"));
  assert.ok(environment.components.some((component) => component.name === "Kafka"));
  assert.ok(environment.components.some((component) => component.name === "OIDC"));
  assert.ok(environment.components.some((component) => component.key === "analytics" && component.phases.length === 0));
});

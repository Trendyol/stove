import assert from "node:assert/strict";
import { test, afterEach } from "node:test";
import { JSDOM } from "jsdom";
import { chooseOption, setupCombobox } from "./helpers/combobox.mjs";
import createJiti from "jiti";
import { run, testRecord, span } from "./helpers/fixtures.mjs";

const dom = new JSDOM("<html><body></body></html>", { url: "http://localhost", pretendToBeVisual: true });
Object.assign(globalThis, { window: dom.window, document: dom.window.document,
  HTMLElement: dom.window.HTMLElement, localStorage: dom.window.localStorage, IS_REACT_ACT_ENVIRONMENT: true });
setupCombobox(dom.window);
const jiti = createJiti(import.meta.url, { jsx: { runtime: "automatic" }, fsCache: false });
const { createElement: h, useState } = await jiti.import("react");
const { act, render, fireEvent, waitFor, cleanup, within } = await jiti.import("@testing-library/react");
const { QueryClient, QueryClientProvider } = await jiti.import("@tanstack/react-query");
const { api } = await jiti.import("../src/api/client.ts");
const { DrillDownPanel } = await jiti.import("../src/components/DrillDownPanel.tsx");
const { RefreshControls } = await jiti.import("../src/layout/RefreshControls.tsx");
const { RunHeapPanel } = await jiti.import("../src/components/heap/RunHeapPanel.tsx");
const { isHeapDiagnostics } = await jiti.import("../src/api/response-schemas.ts");
const clients = [];
afterEach(() => { cleanup(); clients.splice(0).forEach(c => c.clear()); });
const frame = name => ({ name, file: "App.java", line: 1 });
function report(value) {
  return { run_id: run.id, app_name: run.app_name, truncated: false, interpretation: "Sampled evidence",
    series: [{ service: "checkout", metric: "process_cpu:cpu", unit: "nanoseconds", total: value,
      sample_records: 50, from_ms: 0, until_ms: 1000, sample_rates: [100], profile_ids: ["profile-1"],
      hotspots: [{frame:frame("Leaf"),self_value:value,inclusive_value:value,self_percent:100}],
      stacks: [{ frames:[frame("Root"),frame("Leaf")],value }], omitted_stack_value:0, findings:[], survival:null }] };
}
function mount(props = {}) {
  const client = new QueryClient({ defaultOptions: {queries:{retry:false,gcTime:Infinity}} });
  clients.push(client);
  function Panel() {
    const [view, onViewChange] = useState({ kind: "run" });
    return h(DrillDownPanel, { appName: run.app_name, run, tests: [testRecord],
      view, onViewChange, onClose: () => {}, ...props });
  }
  const scope = props.run?.status === "RUNNING" ? "running" : "complete";
  return render(h(QueryClientProvider, { client }, h(RefreshControls, { scope }), h(Panel)));
}
test("profile zoom refreshes with new evidence and test selection requests an overlapping window",async()=>{
  let value=10;
  const calls=[];
  api.profiles=async(id,params)=>{calls.push([id,params.toString()]);return report(value);};
  const screen=mount();
  await waitFor(()=>assert.ok(screen.getByRole("button",{name:"Leaf",exact:true})));
  fireEvent.click(screen.getByRole("button",{name:"Leaf",exact:true}));
  assert.equal(screen.getByRole("button",{name:"Reset zoom"}).disabled,false);
  value=30;
  fireEvent.click(screen.getByRole("button",{name:/refresh/i}));
  await waitFor(()=>assert.equal(screen.getByRole("button",{name:"Leaf",exact:true}).title,"Leaf: 30 nanoseconds"));
  assert.equal(screen.getByRole("button",{name:"Reset zoom"}).disabled,false);
  fireEvent.click(screen.getByRole("button",{name:"Zoom out"}));
  assert.ok(screen.getByRole("button",{name:"Root",exact:true}));
  fireEvent.click(screen.getByRole("button",{name:"Reset zoom"}));
  chooseOption(screen, screen.getByLabelText("Recording window"), testRecord.test_name, fireEvent);
  await waitFor(()=>assert.ok(calls.at(-1)[1].includes("from_ms=")));
  assert.equal(calls.at(-1)[0],run.id);
});
test("surviving allocations name the sites that keep what they allocate", async () => {
  const survival = {
    surviving_metric: "memory:live", unit: "count", surviving_total: 500,
    sites: [
      { frame: frame("app.Cache.put"), surviving_value: 400, allocated_value: 1000, surviving_percent: 40 },
      { frame: frame("app.Churn.allocate"), surviving_value: 100, allocated_value: 0, surviving_percent: null },
    ],
  };
  api.profiles = async () => ({
    ...report(1000),
    series: [{ ...report(1000).series[0], metric: "memory:alloc_in_new_tlab_objects", unit: "count", survival,
      findings: [{ kind: "surviving_allocation", evidence: "app.Cache.put keeps what it allocates.", suggestion: "Compare with the heap capture." }] }],
  });
  const screen = mount();
  await screen.findByRole("heading", { name: /Surviving allocations/ });
  // Surviving and allocated counts share a row, and an unallocated site says so instead of showing a share.
  assert.match(screen.getByText("app.Cache.put").closest("tr").textContent, /4001,?00040\.0%/);
  assert.match(
    screen.getByText("app.Churn.allocate").closest("tr").textContent,
    /1000Not allocated in this window/,
  );
  // The finding explains the same evidence in words.
  assert.equal(screen.getByText("Surviving allocations", { selector: "strong" }).closest("article").textContent.includes("app.Cache.put keeps what it allocates."), true);
});

test("failed profiling query is visible and refresh can recover",async()=>{
  api.profiles=async()=>{throw new Error("Profiles unavailable");};
  const screen=mount();
  await waitFor(()=>assert.equal(screen.getByRole("alert").textContent,"Profiles unavailable"));
  api.profiles=async()=>report(10);
  fireEvent.click(screen.getByRole("button",{name:"Refresh now"}));
  await waitFor(()=>assert.ok(screen.getByRole("button",{name:"Leaf",exact:true})));
  assert.equal(screen.queryByRole("alert"),null);
});

const heapSample = { capture_ms: 12, captured_at: run.started_at, total_bytes: 6 * 1024 ** 2, total_instances: 1500 };
const heapCapture = {
  source: "test_jvm",
  baseline: heapSample, before_stop: { ...heapSample, total_bytes: 8 * 1024 ** 2 },
  runtime: "Test JVM 17", classes_truncated: true,
  classes: [
    { name: "app.Cache", delta_bytes: 72 * 1024, delta_instances: 500 },
    { name: "app.Released", delta_bytes: -32 * 1024, delta_instances: -2 },
  ],
  retention: {
    status: "completed", capture_ms: 156, analysis_ms: 826,
    objects: [{
      class_name: "app.Buffers", shallow_bytes: 24, retained_bytes: 128 * 1024,
      root_kind: "sticky class", retained_classes: [{ class_name: "app.Cache", bytes: 72 * 1024, instances: 500, partial: false }], path_to_root: [{ class_name: "app.Root", field_name: "buffers" }],
    }],
  },
};

test("memory stays inside Drill Down, refreshes on capture, and inspects a failed historical run", async () => {
  const metadata = { branch: ["main"] };
  const capture = heapCapture;
  const { runtime, baseline: sample } = capture;
  assert.ok(isHeapDiagnostics({ run_id: run.id, report: capture, interpretation: "Synthetic capture", holders: [], findings: [] }));
  let available = false;
  const historyCalls = [];
  api.profiles = async () => ({
    ...report(10),
    series: [{ ...report(10).series[0], hotspots: [
      { frame: frame("Leaf"), self_value: 7, inclusive_value: 10, self_percent: 70 },
      { frame: frame("app.Root.compute"), self_value: 3, inclusive_value: 10, self_percent: 30 },
    ] }],
  });
  const captureFindings = [{ kind: "growth_concentrated", evidence: "app.Cache accounts for 90% of the growth in this capture.", suggestion: "Follow this class." }];
  api.heapDiagnostics = async (id) => ({
    run_id: id, interpretation: "Synthetic capture",
    holders: !available || id === "go-run" ? [] : [{ class_name: "app.Cache", retained_bytes: 72 * 1024, retained_instances: 500, partial: false, holder_class: "app.Buffers", held_by: { class_name: "app.Root", field_name: "buffers" } }],
    findings: !available || id === "go-run" ? [] : captureFindings,
    report: !available ? null : id === "go-run" ? {
      ...capture, source: "go_pprof", retention: null,
      classes: [{ name: "checkout.cachePrice:42", delta_bytes: 72 * 1024, delta_instances: 500 }],
    } : id === "recent-failure" ? {
      ...capture, retention: { status: "analysis_timed_out", capture_ms: 156, analysis_ms: 30_001, objects: [] },
    } : capture,
  });
  api.heapTrends = async (app_name, filter) => {
    historyCalls.push([app_name, filter]);
    const runs = [["earlier-pass", "PASSED"], ["recent-failure", "FAILED"], ["no-change", "PASSED"], ["partial", "PASSED"]]
      .map(([run_id, status]) => ({ run_id, status, started_at: run.started_at,
        metadata: { branch: status === "FAILED" ? "release" : "main" }, total_tests: 6,
        baseline_bytes: sample.total_bytes, before_stop_bytes: capture.before_stop.total_bytes, classes_truncated: run_id === "partial" }));
    return { app_name, run_limit: 10, min_growth_bytes: 65536, more_runs: false, interpretation: "Synthetic history",
      series: [{ source: "test_jvm", runtime, runs,
        comparability: { varying_metadata: { branch: ["main", "release"] }, test_counts: { min: 6, max: 8 } },
        findings: [{ kind: "mixed_workloads", evidence: "These runs are not an identical workload. They differ in branch (main, release). They ran 6 to 8 tests.", suggestion: "Narrow the history." }],
        signals_truncated: false,
        signals: [{ class_name: "app.Cache", growing_runs: 2, delta_bytes_by_run: [65536, 73728, 0, null],
          delta_instances_by_run: [512, 1024, 0, null], pattern: "stopped", first_growing_run: 0,
          median_delta_bytes: 69632, max_delta_bytes: 73728, median_growth_percent: 0.84,
          passed_median_delta_bytes: 65536, failed_median_delta_bytes: 73728 }] },
        { source: "go_pprof", runtime, runs: [{ ...runs[0], run_id: "go-run" }],
          comparability: { varying_metadata: {}, test_counts: { min: 6, max: 6 } }, signals: [], signals_truncated: false, findings: [] }] };
  };
  const screen = mount({ metadata, run: { ...run, status: "PASSED" } });
  await screen.findByText("Flame graph");
  assert.equal(screen.queryByRole("region", { name: "Run memory" }), null);
  fireEvent.click(screen.getByRole("button", { name: "Memory", exact: true }));
  await screen.findByText(/No memory capture for this run/);
  assert.deepEqual(historyCalls, []);
  available = true;
  fireEvent.click(screen.getByRole("button", { name: "Refresh now" }));
  await screen.findByText("+2 MiB");
  assert.ok(screen.getByText("-32 KiB"));
  // Reading aids appear between the totals and the class table.
  const captureReading = screen.getByRole("heading", { name: "Reading this capture" }).closest("div");
  assert.equal(within(captureReading).getByText("Concentrated growth").tagName, "STRONG");
  assert.match(captureReading.textContent, /app\.Cache accounts for 90% of the growth/);
  const retention = within(screen.getByRole("region", { name: "Retained objects at shutdown" }));
  fireEvent.click(screen.getByRole("button", {name:"View shutdown dominators"}));
  assert.equal(document.activeElement, retention.getByRole("heading", {name:"Heap dominators at shutdown"}));
  const owner = retention.getByText("app.Buffers").closest("summary");
  assert.match(owner.textContent, /128 KiB retained.*Held by app.Root.buffers/);
  fireEvent.click(owner);
  assert.ok(within(retention.getAllByRole("list")[0]).getByText("app.Root.buffers"));
  assert.ok(retention.getByText("GC root: sticky class"));
  // The growing class names the object that keeps it alive and the field that holds that object.
  const keptAlive = screen.getByRole("cell", { name: "app.Buffers, held by app.Root.buffers" });
  assert.equal(keptAlive.textContent, "app.Buffers, held by app.Root.buffers");
  assert.match(retention.getByText("app.Cache", { selector: "code" }).closest("li").textContent, /72 KiB in 500 instances/);
  // The class that holds the object is joined to the methods this run's profiles sampled.
  const sampled = within(retention.getByText(/Methods of these classes/).closest("div"));
  assert.match(sampled.getByText("app.Root.compute").closest("li").textContent, /app\.Root\.compute · CPU time · 30\.0% of self/);

  fireEvent.click(screen.getByRole("button", { name: "Run history" }));
  const history = within(await screen.findByRole("region", { name: "Memory history" }));
  const signal = await history.findByText(/Grew in 2 of 4 runs/);
  // The summary states the typical growth, its share of the heap and where growth ended.
  const summary = signal.closest("summary");
  assert.match(summary.textContent, /Median \+68 KiB · 0\.8% of the shutdown heap · Last grew in run 2 · \+64 KiB in passing runs and \+72 KiB in failing runs/);
  // Differences between runs are stated as facts before the signals.
  const reading = history.getByRole("heading", { name: "Reading this history" }).closest("div");
  assert.equal(within(reading).getByText("Runs are not an identical workload").tagName, "STRONG");
  assert.match(reading.textContent, /They differ in branch \(main, release\)\. They ran 6 to 8 tests\./);
  fireEvent.click(signal);
  // A partial capture leaves both the byte and the instance change unknown.
  assert.equal(history.getAllByText("Not reported").length, 2);
  assert.ok(history.getByText("0 B"));
  assert.ok(history.getByText("+1,024"));
  const failedRun = history.getAllByText("recent-failure")[0].closest("details");
  // Each run shows the values that differ, so a row can be matched to its branch.
  assert.match(failedRun.querySelector("summary").textContent, /Run 2.*failed · release$/);
  assert.deepEqual(historyCalls, [[run.app_name, metadata]]);
  const inspect = history.getByRole("button", { name: "Inspect memory for run recent-failure" });
  fireEvent.click(inspect);
  assert.equal(document.activeElement, screen.getByRole("heading", { name: "Historical run memory" }));
  const historic = within(screen.getByRole("region", { name: "Run memory" }));
  await historic.findByText("app.Cache");
  assert.ok(historic.getByText("Analysis of the shutdown heap dump timed out."));
  fireEvent.click(screen.getByRole("button", { name: "Back to run history" }));
  assert.equal(document.activeElement, inspect);
  const source = screen.getByRole("combobox", { name: "Capture source and runtime" });
  chooseOption(screen, source, /Go heap profile/, fireEvent);
  fireEvent.click(screen.getByRole("button", { name: "Inspect memory for run go-run" }));
  const go = within(screen.getByRole("region", { name: "Run memory" }));
  await go.findByRole("heading", { name: "Go heap profile" });
  assert.ok(go.getByRole("columnheader", { name: "Allocation site" }));
  assert.ok(go.getByRole("columnheader", { name: "Estimated live bytes change" }));
  assert.equal(go.queryByRole("region", { name: "Retained objects at shutdown" }), null);
});

test("run history follows the header interval, opens the exact profile, and restores focus", async (t) => {
  let tick;
  t.mock.method(window, "setInterval", fn => { tick = fn; return 1; });
  t.mock.method(window, "clearInterval", () => { tick = undefined; });
  const metadata = { branch: ["main"], environment: ["ci"] };
  const calls = [];
  const profileCalls = [];
  const cpu = report(100).series[0];
  api.profiles = async (id, params) => {
    profileCalls.push([id, Object.fromEntries(params)]);
    return id === run.id ? report(10) : {
      ...report(0), run_id: id,
      series: [{ ...cpu, service: "worker", unit: "count" }, { ...cpu, service: "worker" }],
    };
  };
  const worker = { service: "worker", metric: cpu.metric, unit: cpu.unit };
  api.profileTrends = async (appName, filter) => {
    calls.push([appName, filter]);
    const runs = ["older-run", "newer-pass"].map((run_id, i) => ({
      run_id, started_at: `2024-06-0${i + 1}T10:00:00Z`, status: i === 0 ? "RUNNING" : "PASSED", total: 100, sample_records: 50,
    }));
    return {
      app_name: appName, runs_considered: 3, min_sample_records: 20,
      hotspot_threshold_percent: 20, run_limit: 10, interpretation: "Sampled evidence",
      truncated: false,
      series: [
        { ...worker, service: "checkout", runs, bottlenecks: [] },
        { ...worker, runs, bottlenecks: [{
          method: "app.Worker.process", file: "Worker.kt", hot_runs: 2, median_self_percent: 35,
          change_percentage_points: 20, self_percent_by_run: [25, 45],
        }] },
      ],
    };
  };
  const screen = mount({ metadata, run: { ...run, status: "RUNNING" } });
  await screen.findByRole("button", { name: "Leaf", exact: true });
  const refresh = screen.getByRole("button", { name: "Refresh now" });
  act(() => tick());
  await waitFor(() => assert.equal(refresh.disabled, false));
  assert.deepEqual(profileCalls, [[run.id, {}], [run.id, {}]]);
  assert.deepEqual(calls, []);
  fireEvent.click(screen.getByRole("button", { name: "Run history" }));
  const selector = await screen.findByLabelText("Service and profile metric");
  chooseOption(screen, selector, /^worker ·/, fireEvent);
  const workerLabel = selector.value;
  const summary = screen.getByText("app.Worker.process");
  const hotspot = summary.closest("details");
  assert.deepEqual(calls, [[run.app_name, metadata]]);
  assert.equal(screen.getByRole("button", { name: /refresh/i }), refresh);
  act(() => tick());
  await waitFor(() => assert.equal(refresh.disabled, false));
  assert.deepEqual(calls, [[run.app_name, metadata], [run.app_name, metadata]]);
  assert.equal(profileCalls.length, 2);
  assert.match(screen.getByText(/of 3 recent runs/).textContent, /2 of 3/);
  assert.ok(screen.getByText("25.0% → 45.0% of sampled CPU"));
  assert.ok(screen.getByText(/Hot in 2 of 2 runs/));
  fireEvent.click(summary.closest("summary"));
  assert.equal(hotspot.open, true);
  assert.match(screen.getByRole("row", { name: /older-run/ }).textContent, /25\.0%/);
  assert.match(screen.getByRole("row", { name: /newer-pass/ }).textContent, /45\.0%/);
  const inspect = within(screen.getByRole("row", { name: /older-run/ }))
    .getByRole("button", { name: /Inspect profile/ });
  inspect.focus();
  fireEvent.click(inspect);
  assert.ok(document.activeElement === screen.getByRole("heading", { name: "Historical run profile" }));
  const metric = await screen.findByRole("combobox", { name: "Profile type" });
  await waitFor(() => assert.equal(metric.value, "CPU time · 100 ns"));
  fireEvent.keyDown(metric, { key: "ArrowDown" });
  assert.equal(screen.queryByRole("option", { name: "CPU time · 100" }), null);
  fireEvent.keyDown(metric, { key: "Escape" });
  const inspected = ["older-run", { service: "worker", metric: cpu.metric }];
  assert.deepEqual(profileCalls.at(-1), inspected);
  act(() => tick());
  await waitFor(() => assert.equal(refresh.disabled, false));
  assert.deepEqual(profileCalls.slice(-2), [inspected, inspected]);
  assert.equal(calls.length, 2);

  fireEvent.click(screen.getByRole("button", { name: "Back to run history" }));
  assert.ok(document.activeElement === inspect);
  assert.equal(selector.value, workerLabel);
  assert.equal(hotspot.open, true);
  fireEvent.click(screen.getByRole("button", { name: "This run" }));
  await screen.findByRole("button", { name: "Leaf", exact: true });
  fireEvent.click(screen.getByRole("button", { name: "Run history" }));
  assert.equal(selector.value, workerLabel);
  assert.equal(hotspot.open, true);
  assert.ok(screen.getByRole("button", { name: "Inspect profile for run older-run" }));
});

test("CPU is selected first and metric selection falls back when the service changes", async () => {
  const cpu = report(100).series[0];
  const allocation = { ...cpu, metric: "memory:alloc_in_new_tlab_bytes", unit: "bytes", total: 2048 };
  api.profiles = async () => ({ ...report(100), series: [allocation, cpu, { ...cpu, service: "worker" }] });
  const screen = mount();
  await waitFor(() => assert.equal(screen.getByLabelText("Profile type").value, "CPU time · 100 ns"));
  assert.equal(screen.getByLabelText("Service").value, "checkout");
  chooseOption(screen, screen.getByLabelText("Profile type"), "Allocated bytes · TLAB · 2 KiB", fireEvent);
  assert.equal(screen.getByLabelText("Profile type").value, "Allocated bytes · TLAB · 2 KiB");
  chooseOption(screen, screen.getByLabelText("Service"), "worker", fireEvent);
  assert.equal(screen.getByLabelText("Profile type").value, "CPU time · 100 ns");
  fireEvent.keyDown(screen.getByLabelText("Profile type"), { key: "ArrowDown" });
  assert.equal(screen.queryByRole("option", { name: /Allocated bytes/ }), null);
});

test("search connects methods and frames, ranking and selection preserve exact method identity", async () => {
  const data = report(100);
  data.series[0].hotspots = [
    { frame: frame("Root"), self_value: 10, inclusive_value: 100, self_percent: 10 },
    { frame: frame("Leaf"), self_value: 90, inclusive_value: 90, self_percent: 90 },
  ];
  api.profiles = async () => data;
  const screen = mount();
  await waitFor(() => assert.ok(screen.getByRole("table")));
  const methods = () => [...screen.container.querySelectorAll(".profile-method")];
  assert.equal(methods()[0].title, "Leaf");
  chooseOption(screen, screen.getByLabelText("Rank by"), "Including callees", fireEvent);
  assert.equal(methods()[0].title, "Root");
  fireEvent.change(screen.getByRole("searchbox"), { target: { value: "leaf" } });
  assert.equal(methods().length, 1);
  assert.match(screen.getByRole("status").textContent, /1 matching frames/);
  assert.equal(screen.getByRole("button", { name: "Root", exact: true }).dataset.dimmed, "true");
  fireEvent.click(screen.getByRole("button", { name: "Clear selection" }));
  fireEvent.click(methods()[0]);
  assert.equal(methods()[0].getAttribute("aria-pressed"), "true");
  assert.equal(screen.getByRole("button", { name: "Root", exact: true }).dataset.match, "true");
  fireEvent.change(screen.getByRole("searchbox"), { target: { value: "missing" } });
  assert.equal(methods().length, 0);
  assert.match(screen.getByRole("status").textContent, /0 matching frames/);
  fireEvent.click(screen.getByRole("button", { name: "Clear selection" }));
  assert.equal(methods().length, 2);
});

test("an empty test window offers a return to the entire run", async () => {
  api.profiles = async (_id, params) => params.has("from_ms") ? { ...report(10), series: [] } : report(10);
  const screen = mount();
  await waitFor(() => assert.ok(screen.getByRole("button", { name: "Leaf", exact: true })));
  chooseOption(screen, screen.getByLabelText("Recording window"), testRecord.test_name, fireEvent);
  await waitFor(() => assert.ok(screen.getByRole("heading", { name: "No recordings overlap this test" })));
  fireEvent.click(screen.getByRole("button", { name: "Show entire run" }));
  await waitFor(() => assert.ok(screen.getByRole("button", { name: "Leaf", exact: true })));
  assert.equal(screen.getByLabelText("Recording window").value, "Entire run");
});

test("zoom returns to all stacks when a refreshed recording no longer contains the selected path", async () => {
  api.profiles = async () => report(10);
  const screen = mount();
  await waitFor(() => assert.ok(screen.getByRole("button", { name: "Leaf", exact: true })));
  fireEvent.click(screen.getByRole("button", { name: "Leaf", exact: true }));
  const updated = report(20);
  updated.series[0].stacks = [{ frames: [frame("Other")], value: 20 }];
  api.profiles = async () => updated;
  fireEvent.click(screen.getByRole("button", { name: "Refresh now" }));
  await waitFor(() => assert.ok(screen.getByRole("button", { name: "Other", exact: true })));
  assert.equal(screen.getByRole("button", { name: "Reset zoom" }).disabled, true);
});

test("span correlation sends exact selectors and empty results can return to the entire run", async () => {
  const calls = [];
  api.profiles = async (id, params) => { calls.push([id, new URLSearchParams(params)]); return {...report(0), series: []}; };
  let cleared = false;
  const screen = mount({correlation: {traceId: "trace-1", spanId: "span-1", name: "checkout"}, onClearCorrelation: () => {cleared = true;}});
  await waitFor(() => assert.ok(screen.getByText("No correlated samples found")));
  assert.equal(calls[0][0], run.id);
  assert.equal(calls[0][1].get("trace_id"), "trace-1");
  assert.equal(calls[0][1].get("span_id"), "span-1");
  assert.equal(calls[0][1].has("from_ms"), false);
  assert.equal(screen.queryByLabelText("Recording window"), null);
  fireEvent.click(screen.getByRole("button", {name: "Show entire run"}));
  assert.equal(cleared, true);
});

test("trace selection does not invent a profile id for uncorrelated child spans", async () => {
  const calls = [];
  api.profiles = async (id, params) => { calls.push(new URLSearchParams(params)); return report(10); };
  const screen = mount({correlation: {traceId: "trace-2", name: "child"}});
  await waitFor(() => assert.ok(screen.getByRole("button", {name: "Leaf", exact: true})));
  assert.equal(calls[0].get("trace_id"), "trace-2");
  assert.equal(calls[0].has("span_id"), false);
});

test("span inspector opens the exact run and profile id and falls back to trace scope", async () => {
  const { SpanInspector } = await jiti.import("../src/components/span-tree/SpanInspector.tsx");
  const { DrillDownNavigationProvider } = await jiti.import("../src/hooks/useDrillDownNavigation.tsx");
  const calls = [];
  let closed = 0;
  const view = value => h(DrillDownNavigationProvider, {value: (...args) => calls.push(args)},
    h(SpanInspector, {span: value, onClose: () => closed++}));
  const screen = render(view({...span, attributes: JSON.stringify({"pyroscope.profile.id": "profile-root"})}));
  fireEvent.click(screen.getByRole("button", {name: "Drill Down · this span"}));
  assert.deepEqual(calls[0], [span.run_id, {traceId: span.trace_id, spanId: "profile-root", name: span.operation_name}]);
  assert.equal(closed, 1);
  screen.rerender(view({...span, attributes: null}));
  fireEvent.click(screen.getByRole("button", {name: "Drill Down · this trace"}));
  assert.equal(calls[1][1].spanId, undefined);
  assert.equal(calls[1][1].traceId, span.trace_id);
});

test("application metrics can be searched and narrowed to a labeled series", async () => {
  const original = api.applicationMetrics;
  api.applicationMetrics = async () => ({
    status: "captured",
    captured_at: "2026-12-01T12:00:00Z",
    scrape: '# TYPE requests_total counter\nrequests_total{status="200"} 42\nrequests_total{status="500"} 2\n# TYPE pool gauge\npool 8\n',
  });
  try {
    const screen = mount();
    fireEvent.click(await screen.findByRole("button", { name: "Application Metrics" }));
    fireEvent.change(screen.getByRole("searchbox", { name: "Search metrics" }), { target: { value: "requests" } });
    assert.equal(screen.queryByText("pool"), null);
    const summary = screen.getByText("requests_total").closest("summary");
    fireEvent.click(summary);
    const labels = await screen.findByRole("searchbox", { name: "Filter series labels" });
    fireEvent.change(labels, { target: { value: 'status="500"' } });
    assert.match(screen.getByRole("table").textContent, /status="500"/);
    assert.doesNotMatch(screen.getByRole("table").textContent, /status="200"/);
  } finally {
    api.applicationMetrics = original;
  }
});

test("package scope follows the investigation from sampled CPU into heap owners", async () => {
  const requests = [];
  api.profiles = async (_, params) => { requests.push(Object.fromEntries(params)); return report(10); };
  api.heapDiagnostics = async () => ({
    run_id: run.id, interpretation: "", holders: [], findings: [], report: {
      ...heapCapture,
      classes: ["[Lapp/cache/Entry;", "apple.Cache", "github.com/vendor/codec.Buffer:42"].map(name =>
        ({name, delta_bytes: 1024, delta_instances: 1})),
      retention: { ...heapCapture.retention, objects: [{
        class_name: "java.util.HashMap", retained_bytes: 1048, shallow_bytes: 24, retained_classes: [],
        path_to_root: [{class_name: "app.cache.Owner", field_name:"entries"}], root_kind: null,
      }] },
    },
  });
  const screen = mount();
  await screen.findByText("Flame graph");
  const setGroup = label => chooseOption(screen, screen.getByLabelText("Code scope"), label, fireEvent);
  const apply = () => fireEvent.click(screen.getByRole("button", { name: "Apply scope" }));
  setGroup("Application packages");
  fireEvent.change(screen.getByLabelText("Application package prefixes"), {target:{value:"app.cache"}});
  apply();
  await waitFor(() => assert.equal(requests.at(-1).package_prefixes, "app.cache"));
  fireEvent.click(screen.getByRole("button", {name:"Memory", exact:true}));
  await screen.findByText("[Lapp/cache/Entry;");
  assert.equal(screen.queryByText("apple.Cache"), null);
  const object = screen.getByText("java.util.HashMap");
  fireEvent.click(object);
  assert.ok(screen.getByText(/1 KiB in other objects kept alive exclusively through it/));
  assert.ok(within(object.closest("details").querySelector("ol")).getByText("app.cache.Owner.entries"));
  setGroup("Outside application (includes runtime)");
  apply();
  assert.ok(screen.getByText("apple.Cache"));
  assert.equal(screen.queryByText("java.util.HashMap"), null);
  setGroup("Dependency packages");
  fireEvent.change(screen.getByLabelText("Dependency package prefixes"), {target:{value:"github.com/vendor/codec"}});
  apply();
  assert.ok(screen.getByText("github.com/vendor/codec.Buffer:42"));
  assert.equal(screen.queryByText("apple.Cache"),null);
});

test("history compares runs 3 through 5 or only 3 and 5 and keeps missing dominators unknown", async () => {
  const runs = [1,2,3,4,5].map(n => ({run_id: "run-"+n, started_at: run.started_at, status:"PASSED",
    before_stop_bytes:n*2048, baseline_bytes:1024, classes_truncated:false, metadata:{}, total_tests:6,
    largest_retainers:n === 4 ? {} : {"app.Cache":n*1024}}));
  const queries = [];
  api.profiles = async () => report(10);
  api.heapDiagnostics = async () => ({run_id:run.id,report:heapCapture,interpretation:"",holders:[],findings:[]});
  api.heapTrends = async (_app, _filter, _signal, ids) => {
    queries.push(ids);
    return {app_name:run.app_name, interpretation:"", run_limit:10, min_growth_bytes:65536, more_runs:false,
      series:[{source:"test_jvm",runtime:"JVM",signals:[],signals_truncated:false,
        comparability:{varying_metadata:{},test_counts:{min:6,max:6}},findings:[],runs:runs.filter(r => !ids || ids.includes(r.run_id))}]};
  };
  const screen = mount();
  fireEvent.click(screen.getByRole("button", {name:"Memory",exact:true}));
  fireEvent.click(screen.getByRole("button", {name:"Run history"}));
  const baseline = await screen.findByLabelText("Baseline run");
  chooseOption(screen, baseline, /^Run 3 ·/, fireEvent);
  await screen.findByText("Shutdown heap vs. baseline run: +4 KiB");
  assert.deepEqual(queries.at(-1), ["run-3","run-4","run-5"]);
  const doms = within(screen.getByRole("region", {name:"Heap dominator history"}));
  assert.ok(screen.getByText("Runs 3–5"));
  assert.match(doms.getByRole("row",{name:/Run 5/}).textContent,/5 KiB\+2 KiB/);
  assert.ok(doms.getByText("Outside reported objects"));
  const intermediate = screen.getByRole("switch", {name:"Include intermediate runs", checked:true});
  fireEvent.click(intermediate);
  await screen.findByRole("button",{name:"Inspect memory for run run-3"});
  assert.equal(screen.queryByRole("button",{name:"Inspect memory for run run-4"}),null);
  assert.deepEqual(queries.at(-1), ["run-3","run-5"]);
  const beforeRefresh = queries.length;
  fireEvent.click(screen.getByRole("button", {name:"Refresh now"}));
  await waitFor(() => assert.deepEqual(queries.slice(beforeRefresh), [undefined, ["run-3","run-5"]]));
  assert.ok(screen.getByText("Run 3 vs 5"));
  assert.ok(doms.getByText("Run 5"));
  assert.ok(screen.getByRole("button",{name:"Inspect memory for run run-5"}));
  fireEvent.click(screen.getByRole("switch", {name:"Include intermediate runs", checked:false}));
  await screen.findByRole("button",{name:"Inspect memory for run run-4"});
  assert.ok(screen.getByText("Runs 3–5"));
});

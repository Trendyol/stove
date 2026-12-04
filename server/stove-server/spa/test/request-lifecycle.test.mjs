import { testPage, entry } from "./helpers/fixtures.mjs";
import assert from "node:assert/strict";
import { test, afterEach } from "node:test";
import { JSDOM } from "jsdom";
import { chooseOption, setupCombobox } from "./helpers/combobox.mjs";
import createJiti from "jiti";
import {
  app,
  run,
  testRecord,
  meta,
  adminStatus,
  schema,
  databaseResult,
  counts,
  deferred,
} from "./helpers/fixtures.mjs";

const dom = new JSDOM("<!doctype html><html><body></body></html>", {
  url: "http://localhost",
  pretendToBeVisual: true,
});
globalThis.window = dom.window;
globalThis.document = dom.window.document;
globalThis.localStorage = dom.window.localStorage;
globalThis.HTMLElement = dom.window.HTMLElement;
globalThis.IS_REACT_ACT_ENVIRONMENT = true;
globalThis.confirm = () => true;
setupCombobox(dom.window);
const jiti = createJiti(import.meta.url, { jsx: { runtime: "automatic" }, fsCache: false });
const { createElement, StrictMode, useState } = await jiti.import("react");
const { render, fireEvent, renderHook, act, waitFor, cleanup, within } = await jiti.import("@testing-library/react");
const { QueryClient, QueryClientProvider } = await jiti.import("@tanstack/react-query");
const { api } = await jiti.import("../src/api/client.ts");
const { useAppData } = await jiti.import("../src/hooks/useAppData.ts");
const { createRetentionDraft, retentionPolicyFromDraft, createRuleDraft } = await jiti.import("../src/pages/admin/retention-draft.ts");
const { useAdminController } = await jiti.import("../src/pages/admin/useAdminController.ts");
const { useDatabaseExplorer } = await jiti.import("../src/pages/admin/useDatabaseExplorer.ts");
const { MetadataFilters } = await jiti.import("../src/pages/admin/MetadataFilters.tsx");
const clients = [];
afterEach(() => {
  cleanup();
  localStorage.clear();
  clients.splice(0).forEach((client) => client.clear());
});

function mount(hook) {
  const client = new QueryClient({
    defaultOptions: {
      queries: { retry: false, gcTime: Infinity },
      mutations: { retry: false, gcTime: 0 },
    },
  });
  clients.push(client);
  const wrapper = ({ children }) =>
    createElement(StrictMode, null, createElement(QueryClientProvider, { client }, children));
  return { ...renderHook(hook, { wrapper }), client };
}

function dashboardApi(t) {
  t.mock.method(api, "getTopFilter", async () => ({ settings: { metadata_key: null }, available_keys: [], values: [] }));
  t.mock.method(api, "getApps", async () => [app]);
  t.mock.method(api, "getMeta", async () => meta);
  t.mock.method(api, "getRuns", async () => ({ runs: [run, { ...run, id: "run-2" }], next_cursor: null }));
  t.mock.method(api, "getRunMetadata", async () => []);
  t.mock.method(api, "getRun", async id => ({ ...run, id }));
  t.mock.method(api, "getTest", async (runId, id) => ({...testRecord, run_id: runId, id}));
  t.mock.method(api, "getTests", async (runId) => testPage([
    { ...testRecord, run_id: runId },
    { ...testRecord, id: "test-2", run_id: runId },
  ]));
}

test("dashboard selections survive pending and failed requests and recover after retry", async (t) => {
  dashboardApi(t);
  const { result, client } = mount(useAppData);
  await waitFor(() => assert.equal(result.current.tests.length, 2));
  act(() => result.current.selectRun("run-2"));
  await waitFor(() => assert.equal(result.current.latestRun.id, "run-2"));
  await waitFor(() => assert.equal(result.current.tests[0]?.run_id, "run-2"));
  act(() => result.current.selectTest("test-2"));
  const pending = deferred();
  api.getRuns.mock.mockImplementation(() => pending.promise);
  act(() => {
    void client.resetQueries({ queryKey: ["runs"] });
  });
  assert.equal(result.current.selectedRunId, "run-2");
  await act(async () => pending.reject(new Error("offline")));
  await waitFor(() => assert.equal(result.current.error?.message, "offline"));
  assert.equal(result.current.selectedRunId, "run-2");
  api.getRuns.mock.mockImplementation(async () => ({ runs: [run, { ...run, id: "run-2" }], next_cursor: null }));
  await act(async () => {
    await result.current.retry();
  });
  await waitFor(() => assert.equal(result.current.selectedTest?.id, "test-2"));
  assert.equal(result.current.latestRun.id, "run-2");
});

test("dashboard loads older pages and applies metadata filters before paging", async (t) => {
  dashboardApi(t);
  api.getRunMetadata.mock.mockImplementation(async () => [{ key: "team", values: [{ value: "older", count: 1 }] }]);
  api.getRuns.mock.mockImplementation(async ({ metadata, cursor }) => {
    if (metadata.team) return { runs: [{ ...run, id: "older", metadata: { team: "older" } }], next_cursor: null };
    return cursor
      ? { runs: [{ ...run, id: "older", metadata: { team: "older" } }], next_cursor: null }
      : { runs: [run], next_cursor: "older-page" };
  });
  api.getRun.mock.mockImplementation(async id => ({ ...run, id, metadata: { team: "older" } }));
  const { result } = mount(useAppData);
  await waitFor(() => assert.equal(result.current.hasOlderRuns, true));
  assert.equal(result.current.metadataOptions[0].values[0].value, "older");
  act(() => result.current.loadOlderRuns());
  await waitFor(() => assert.equal(result.current.runs.length, 2));
  act(() => result.current.selectRun("older"));
  await waitFor(() => assert.equal(result.current.latestRun.id, "older"));
  act(() => result.current.filterRunsByMetadata({ team: ["older"] }));
  await waitFor(() => assert.deepEqual(result.current.runs.map((item) => item.id), ["older"]));
  assert.equal(result.current.latestRun.id, "older");
  assert.equal(result.current.hasOlderRuns, false);
});

test("an explicit app survives an unsuccessful refresh, but a successful empty list clears it", async (t) => {
  dashboardApi(t);
  const { result, client } = mount(useAppData);
  await waitFor(() => assert.equal(result.current.apps.length, 1));
  act(() => result.current.selectApp("demo"));
  const pending = deferred();
  api.getApps.mock.mockImplementation(() => pending.promise);
  act(() => {
    void client.resetQueries({ queryKey: ["apps"] });
  });
  await act(async () => pending.reject(new Error("unavailable")));
  await waitFor(() => assert.equal(result.current.error?.message, "unavailable"));
  assert.equal(result.current.activeApp, "demo");
  api.getApps.mock.mockImplementation(async () => []);
  await act(async () => {
    await result.current.retry();
  });
  await waitFor(() => assert.equal(result.current.activeApp, undefined));
});

test("admin preserves a retention draft during refetch and discards late purge previews", async (t) => {
  t.mock.method(api, "getAdminStatus", async () => adminStatus);
  t.mock.method(api, "getRunMetadata", async () => []);
  const preview = deferred();
  t.mock.method(api, "previewPurge", () => preview.promise);
  const { result, client } = mount(useAdminController);
  await waitFor(() => assert.equal(result.current.retention.passed_runs_per_app, "5"));
  act(() => result.current.setRetention(createRetentionDraft({ ...adminStatus.retention, passed_runs_per_app: 8 })));
  await act(async () => {
    await client.invalidateQueries({ queryKey: ["admin", "status"] });
  });
  assert.equal(result.current.retention.passed_runs_per_app, "8");
  act(() => result.current.previewPurge());
  await waitFor(() => assert.equal(result.current.busy, true));
  act(() => result.current.setAppName("another-app"));
  await act(async () => preview.resolve({ run_ids: ["run-1"], run_count: 1, evidence: counts }));
  assert.equal(result.current.preview, null);
});

test("metadata purge filters scope requests to the app and invalidate obsolete previews", async (t) => {
  t.mock.method(api, "getAdminStatus", async () => adminStatus);
  t.mock.method(api, "getRunMetadata", async (appName) => [{ key: appName, values: [{ value: "main", count: 1 }] }]);
  const latePreview = deferred();
  t.mock.method(api, "previewPurge", () => latePreview.promise);
  t.mock.method(api, "purgeRuns", async () => ({}));
  const { result } = mount(useAdminController);
  await waitFor(() => assert.equal(result.current.busy, false));
  assert.equal(api.getRunMetadata.mock.callCount(), 0);
  act(() => result.current.setAppName("checkout"));
  await waitFor(() => assert.equal(result.current.metadataLoading, false));
  assert.equal(result.current.metadataFacets[0].key, "checkout");
  act(() => result.current.setMetadata({ branch: ["main", "release"], pipeline: ["42"] }));
  act(() => result.current.previewPurge());
  await waitFor(() => assert.equal(api.previewPurge.mock.callCount(), 1));
  assert.deepEqual(api.previewPurge.mock.calls[0].arguments[0], {
    app_name: "checkout", include_running: false,
    metadata: { branch: ["main", "release"], pipeline: ["42"] },
  });
  act(() => result.current.setMetadata({ branch: ["feature"] }));
  await act(async () => latePreview.resolve({ run_ids: ["obsolete"], run_count: 1, evidence: counts }));
  assert.equal(result.current.preview, null);
  act(() => result.current.purge());
  assert.equal(api.purgeRuns.mock.callCount(), 0);

  api.previewPurge.mock.mockImplementation(async () => ({ run_ids: ["selected-run"], run_count: 1, evidence: counts }));
  act(() => result.current.previewPurge());
  await waitFor(() => assert.deepEqual(result.current.preview?.run_ids, ["selected-run"]));
  act(() => result.current.purge());
  await waitFor(() => assert.equal(api.purgeRuns.mock.callCount(), 1));
  assert.deepEqual(api.purgeRuns.mock.calls[0].arguments, [["selected-run"], false]);
  await waitFor(() => assert.equal(result.current.busy, false));
  act(() => result.current.setAppName("catalog"));
  assert.deepEqual(result.current.metadata, {});
  assert.equal(result.current.preview, null);
  await waitFor(() => assert.equal(result.current.metadataFacets[0]?.key, "catalog"));
  act(() => result.current.setAppName(""));
  assert.deepEqual(result.current.metadataFacets, []);
});

test("switching the purge app ignores metadata that arrives late for the old app", async (t) => {
  t.mock.method(api, "getAdminStatus", async () => adminStatus);
  const oldRuns = deferred();
  t.mock.method(api, "getRunMetadata", (appName) => appName === "old-app"
    ? oldRuns.promise : Promise.resolve([{ key: "team", values: [{ value: "new", count: 1 }] }]));
  const { result } = mount(useAdminController);
  act(() => result.current.setAppName("old-app"));
  await waitFor(() => assert.equal(api.getRunMetadata.mock.callCount(), 1));
  act(() => result.current.setAppName("new-app"));
  await waitFor(() => assert.equal(result.current.metadataFacets[0]?.values[0].value, "new"));
  await act(async () => oldRuns.resolve([{ key: "team", values: [{ value: "old", count: 1 }] }]));
  assert.equal(result.current.metadataFacets[0].values[0].value, "new");
});

test("retention saves keep the submitted value visible during refresh and preserve later edits", async (t) => {
  t.mock.method(api, "getAdminStatus", async () => adminStatus);
  t.mock.method(api, "updateRetention", async () => ({
    ...adminStatus, retention: { ...adminStatus.retention, passed_runs_per_app: 8 },
  }));
  const { result } = mount(useAdminController);
  await waitFor(() => assert.equal(result.current.retention.passed_runs_per_app, "5"));
  act(() => result.current.setRetention(createRetentionDraft({ ...adminStatus.retention, passed_runs_per_app: 8 })));
  const refresh = deferred();
  api.getAdminStatus.mock.mockImplementation(() => refresh.promise);
  act(() => result.current.updateRetention());
  await waitFor(() => assert.equal(api.getAdminStatus.mock.callCount(), 2));
  assert.equal(result.current.retention.passed_runs_per_app, "8");
  assert.equal(result.current.busy, true);
  act(() => result.current.setRetention(createRetentionDraft({ ...adminStatus.retention, passed_runs_per_app: 9 })));
  await act(async () => refresh.resolve({ ...adminStatus, retention: { ...adminStatus.retention, passed_runs_per_app: 8 } }));
  await waitFor(() => assert.equal(result.current.busy, false));
  assert.equal(result.current.status.retention.passed_runs_per_app, 8);
  assert.equal(result.current.retention.passed_runs_per_app, "9");
});

test("admin command errors are visible and a successful retry clears stale dashboard data", async (t) => {
  t.mock.method(api, "getAdminStatus", async () => adminStatus);
  t.mock.method(api, "clearAll", async () => {
    throw new Error("write failed");
  });
  const { result, client } = mount(useAdminController);
  await waitFor(() => assert.ok(result.current.status));
  client.setQueryData(["tests", "run-1"], [testRecord]);
  act(() => result.current.clearAll());
  await waitFor(() => assert.equal(result.current.error, "write failed"));
  assert.deepEqual(client.getQueryData(["tests", "run-1"]), [testRecord]);
  api.clearAll.mock.mockImplementation(async () => undefined);
  act(() => result.current.clearAll());
  await waitFor(() => assert.equal(result.current.error, null));
  await waitFor(() => assert.equal(result.current.busy, false));
  assert.equal(client.getQueryData(["tests", "run-1"]), undefined);
});

test("database schema refetch preserves SQL drafts and late results cannot replace another table", async (t) => {
  t.mock.method(api, "getDatabaseSchema", async () => schema);
  const response = deferred();
  t.mock.method(api, "executeDatabaseQuery", () => response.promise);
  const { result, client } = mount(() => useDatabaseExplorer(async () => undefined));
  await waitFor(() => assert.equal(result.current.selectedTable?.name, "runs"));
  act(() => result.current.setSql("SELECT id FROM runs"));
  await act(async () => {
    await client.invalidateQueries({ queryKey: ["admin", "schema"] });
  });
  assert.equal(result.current.sql, "SELECT id FROM runs");
  act(() => result.current.execute());
  await waitFor(() => assert.equal(result.current.busy, true));
  act(() => result.current.selectTable(schema.tables[1]));
  assert.equal(result.current.busy, true);
  await act(async () => response.resolve(databaseResult));
  await waitFor(() => assert.equal(result.current.busy, false));
  assert.equal(result.current.result, null);
  assert.match(result.current.sql, /"tests"/);
});

test("database failures can be retried and changing statements refresh the dashboard", async (t) => {
  t.mock.method(api, "getDatabaseSchema", async () => schema);
  t.mock.method(api, "executeDatabaseQuery", async () => {
    throw new Error("invalid SQL");
  });
  let refreshed = 0;
  const { result } = mount(() =>
    useDatabaseExplorer(async () => {
      refreshed += 1;
    }),
  );
  await waitFor(() => assert.ok(result.current.selectedTable));
  act(() => result.current.execute("DELETE FROM runs"));
  await waitFor(() => assert.equal(result.current.error, "invalid SQL"));
  api.executeDatabaseQuery.mock.mockImplementation(async () => databaseResult);
  act(() => result.current.execute());
  await waitFor(() => assert.ok(result.current.result));
  assert.equal(result.current.error, null);
  assert.equal(refreshed, 1);
});


test("searching a long metadata list preserves selections across values and fields", () => {
  let selection = {};
  function Filters() {
    const [value, setValue] = useState({});
    return createElement(MetadataFilters, {
      appName: "demo",
      options: [{ key: "branch", values: Array.from({ length: 8 }, (_, index) => ({ value: `release-${index}`, count: 1 })) }, { key: "team", values: [{ value: "checkout", count: 8 }] }],
      value,
      loading: false,
      error: null,
      onRetry: () => {},
      onChange: (next) => { selection = next; setValue(next); },
    });
  }
  const view = render(createElement(Filters));
  fireEvent.click(view.getByRole("button", { name: "team: checkout" }));
  fireEvent.click(view.getByLabelText("branch: Any value"));
  const search = view.getByRole("searchbox", { name: "Find branch values" });
  fireEvent.change(search, { target: { value: "release-1" } });
  fireEvent.click(view.getByRole("checkbox", { name: "branch: release-1" }));
  fireEvent.change(search, { target: { value: "release-7" } });
  fireEvent.click(view.getByRole("checkbox", { name: "branch: release-7" }));
  fireEvent.change(search, { target: { value: "missing" } });
  assert.ok(view.getByText("No values found."));
  assert.deepEqual(selection, { branch: ["release-1", "release-7"], team: ["checkout"] });
  fireEvent.change(search, { target: { value: "" } });
  assert.equal(view.getByRole("checkbox", { name: "branch: release-1" }).checked, true);
  assert.equal(view.getByRole("checkbox", { name: "branch: release-7" }).checked, true);
  fireEvent.click(view.getByRole("checkbox", { name: "branch: release-1" }));
  assert.deepEqual(selection, { branch: ["release-7"], team: ["checkout"] });
  fireEvent.click(view.getByRole("button", { name: "Clear metadata filters" }));
  assert.deepEqual(selection, {});
});

test("top filter scopes applications, runs and tests, persists across apps, and resets for a new admin key", async (t) => {
  dashboardApi(t);
  const secondApp = { ...app, app_name: "second" };
  const otherApp = { ...app, app_name: "payments" };
  const catalog = {
    settings: { metadata_key: "gitlab.team" }, available_keys: ["gitlab.team", "region"],
    values: [ { value: "checkout", apps: [app, secondApp] }, { value: "payments", apps: [otherApp, app] } ],
  };
  api.getTopFilter.mock.mockImplementation(async () => catalog);
  api.getApps.mock.mockImplementation(async () => [app, secondApp, otherApp]);
  api.getRuns.mock.mockImplementation(async ({ app: name, metadata }) => ({ runs: [
    { ...run, id: `${name}-payments`, app_name: name, metadata: { "gitlab.team": "payments", region: "eu" } },
    { ...run, id: `${name}-checkout`, app_name: name, metadata: { "gitlab.team": "checkout", region: "eu" } },
  ].filter(r => Object.entries(metadata ?? {}).every(([k, values]) => values.includes(r.metadata[k]))), next_cursor: null }));
  const { result, client } = mount(useAppData);
  await waitFor(() => assert.equal(result.current.apps.length, 3));
  act(() => result.current.topFilter.onChange("checkout"));
  await waitFor(() => assert.equal(result.current.selectedTest?.run_id, "demo-checkout"));
  assert.deepEqual(result.current.apps.map(a => a.app_name), ["demo", "second"]);
  assert.deepEqual(result.current.runs.map(r => r.id), ["demo-checkout"]);
  assert.equal(JSON.parse(localStorage.getItem("stove-top-filter")).value, "checkout");
  act(() => result.current.selectApp("second"));
  await waitFor(() => assert.equal(result.current.selectedTest?.run_id, "second-checkout"));
  assert.equal(result.current.topFilter.value, "checkout");
  act(() => result.current.topFilter.onChange("payments"));
  await waitFor(() => assert.equal(result.current.selectedTest?.run_id, "payments-payments"));
  assert.deepEqual(result.current.apps.map(a => a.app_name), ["payments", "demo"]);
  act(() => result.current.filterRunsByMetadata({ region: ["us"] }));
  await waitFor(() => assert.equal(result.current.runs.length, 0));
  assert.equal(result.current.selectedTest, undefined);
  await act(async () => {
    client.setQueryData(["top-filter"], { settings: { metadata_key: "region" }, available_keys: ["region"], values: [] });
  });
  await waitFor(() => assert.equal(result.current.topFilter.value, null));
  assert.equal(result.current.apps.length, 3);
  assert.deepEqual(result.current.metadataFilter, {});
  assert.equal(localStorage.getItem("stove-top-filter"), null);
});

test("a remembered top filter stays scoped when its value disappears and can be cleared", async (t) => {
  dashboardApi(t);
  localStorage.setItem("stove-top-filter", JSON.stringify({ key: "gitlab.team", value: "retired" }));
  api.getTopFilter.mock.mockImplementation(async () => ({ settings: { metadata_key: "gitlab.team" }, available_keys: [], values: [] }));
  const { result } = mount(useAppData);
  await waitFor(() => assert.equal(result.current.loading, false));
  assert.equal(result.current.topFilter.value, "retired");
  assert.deepEqual(result.current.apps, []);
  assert.equal(result.current.latestRun, undefined);
  assert.equal(result.current.selectedTest, undefined);
  assert.equal(api.getRuns.mock.callCount(), 0);
  act(() => result.current.topFilter.onChange(null));
  await waitFor(() => assert.equal(result.current.apps.length, 1));
});

test("admin saves Browse by and the dashboard uses friendly labels without losing exact values", async (t) => {
  const { TopFilterCard } = await jiti.import("../src/pages/admin/TopFilterCard.tsx");
  const { TopFilterPicker } = await jiti.import("../src/components/TopFilterPicker.tsx");
  let saved = null;
  const catalog = () => ({ settings: { metadata_key: saved }, available_keys: ["gitlab.team", "environment"], values: [] });
  t.mock.method(api, "getTopFilter", async () => catalog());
  t.mock.method(api, "updateTopFilter", async (settings) => { saved = settings.metadata_key; return settings; });
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, gcTime: Infinity }, mutations: { gcTime: 0 } } });
  clients.push(client);
  const view = render(createElement(QueryClientProvider, { client }, createElement(TopFilterCard)));
  await waitFor(() => assert.equal(view.getByRole("combobox", {name: "Metadata field"}).disabled, false));
  chooseOption(view, view.getByRole("combobox", {name: "Metadata field"}), "gitlab.team", fireEvent);
  assert.ok(view.getByText("Team"));
  fireEvent.click(view.getByRole("button", {name: "Save browsing field"}));
  await waitFor(() => assert.equal(saved, "gitlab.team"));
  await waitFor(() => assert.ok(view.getByText("Browsing field saved for everyone.")));
  assert.equal(client.getQueryData(["top-filter"]).settings.metadata_key, "gitlab.team");
  view.unmount();
  const selections = [];
  const picker = render(createElement(TopFilterPicker, {
    metadataKey: "gitlab.team", value: null,
    values: [{ value: "", apps: [app] }, { value: "all", apps: [app] }],
    onChange: value => selections.push(value),
  }));
  const select = picker.getByRole("combobox", {name: "Team"});
  assert.equal(picker.getByText("Team").title, "gitlab.team");
  chooseOption(picker, select, "(empty value) · 1 application", fireEvent);
  chooseOption(picker, select, "all · 1 application", fireEvent);
  chooseOption(picker, select, "All values", fireEvent);
  assert.deepEqual(selections, ["", "all", null]);
});

test("browsing settings keep failed drafts and retain successful saves when refresh fails", async (t) => {
  const { useTopFilterSettings } = await jiti.import("../src/pages/admin/useTopFilterSettings.ts");
  let saved = null;
  t.mock.method(api, "getTopFilter", async () => ({ settings: { metadata_key: saved }, available_keys: ["team"], values: [] }));
  t.mock.method(api, "updateTopFilter", async () => { throw new Error("Save failed"); });
  const { result, client } = mount(useTopFilterSettings);
  await waitFor(() => assert.equal(result.current.disabled, false));
  act(() => result.current.select("team"));
  act(() => result.current.save());
  await waitFor(() => assert.equal(result.current.error?.message, "Save failed"));
  assert.equal(result.current.value, "team");
  assert.equal(result.current.savedKey, "");
  api.updateTopFilter.mock.mockImplementation(async (settings) => {
    saved = settings.metadata_key;
    return settings;
  });
  api.getTopFilter.mock.mockImplementation(async () => { throw new Error("Refresh failed"); });
  act(() => result.current.save());
  await waitFor(() => assert.equal(result.current.saved, true));
  assert.equal(result.current.value, "team");
  assert.equal(result.current.savedKey, "team");
  assert.equal(client.getQueryData(["top-filter"]).settings.metadata_key, "team");
  assert.equal(result.current.error.message, "Refresh failed");
  api.getTopFilter.mock.mockImplementation(async () => ({ settings: { metadata_key: saved }, available_keys: ["team"], values: [] }));
  act(() => result.current.retry());
  await waitFor(() => assert.equal(result.current.error, null));
  assert.equal(result.current.value, "team");
});

test("invalid persisted selections and blocked browser storage do not break filtering", async (t) => {
  const { useTopFilter } = await jiti.import("../src/hooks/useTopFilter.ts");
  t.mock.method(api, "getTopFilter", async () => ({ settings: { metadata_key: "team" }, available_keys: ["team"], values: [] }));
  for (const stored of ["broken json", "[]", "false", '{"key":"team","value":7}']) {
    localStorage.setItem("stove-top-filter", stored);
    const view = mount(useTopFilter);
    await waitFor(() => assert.equal(view.result.current.key, "team"));
    assert.equal(view.result.current.value, null);
    view.unmount();
  }
  t.mock.method(dom.window.Storage.prototype, "getItem", () => { throw new Error("Storage blocked"); });
  t.mock.method(dom.window.Storage.prototype, "setItem", () => { throw new Error("Storage blocked"); });
  const { result } = mount(useTopFilter);
  await waitFor(() => assert.equal(result.current.key, "team"));
  act(() => result.current.select("commerce"));
  assert.equal(result.current.value, "commerce");
});

test("admin and schema load failures can be retried without losing drafts", async (t) => {
  t.mock.method(api, "getAdminStatus", async () => { throw new Error("Status unavailable"); });
  t.mock.method(api, "getDatabaseSchema", async () => { throw new Error("Schema unavailable"); });
  const admin = mount(useAdminController);
  const explorer = mount(() => useDatabaseExplorer(async () => undefined));
  await waitFor(() => assert.equal(admin.result.current.error, "Status unavailable"));
  await waitFor(() => assert.equal(explorer.result.current.error, "Schema unavailable"));
  act(() => {
    admin.result.current.setRetention(createRetentionDraft({ ...adminStatus.retention, passed_runs_per_app: 8 }));
    explorer.result.current.setSql("SELECT 1");
  });
  api.getAdminStatus.mock.mockImplementation(async () => adminStatus);
  api.getDatabaseSchema.mock.mockImplementation(async () => schema);
  act(() => {
    admin.result.current.retry();
    explorer.result.current.retry();
  });
  await waitFor(() => assert.equal(admin.result.current.error, null));
  await waitFor(() => assert.equal(explorer.result.current.error, null));
  assert.equal(admin.result.current.retention.passed_runs_per_app, "8");
  assert.equal(explorer.result.current.sql, "SELECT 1");
});

test("failed evidence lists expose a retry that recovers the same query", async (t) => {
  const { useDashboardListQuery } = await jiti.import("../src/hooks/useDashboardListQuery.ts");
  const { dashboardQueries } = await jiti.import("../src/api/dashboard-queries.ts");
  t.mock.method(api, "getEntries", async () => { throw new Error("Evidence unavailable"); });
  const { result } = mount(() => useDashboardListQuery({
    query: dashboardQueries.entries("run-1", "test-1"), running: false,
  }));
  await waitFor(() => assert.equal(result.current.kind, "error"));
  api.getEntries.mock.mockImplementation(async () => [entry]);
  act(() => result.current.retry());
  await waitFor(() => assert.equal(result.current.kind, "ready"));
  assert.deepEqual(result.current.data, [entry]);
});

test("database changes refresh catalog membership without clearing the browsing scope", async (t) => {
  dashboardApi(t);
  const { refreshDatabaseQueries } = await jiti.import("../src/pages/admin/admin-queries.ts");
  localStorage.setItem("stove-top-filter", JSON.stringify({ key: "team", value: "commerce" }));
  const catalog = { settings: { metadata_key: "team" }, available_keys: ["team"], values: [{ value: "commerce", apps: [app] }] };
  api.getTopFilter.mock.mockImplementation(async () => catalog);
  const { result, client } = mount(useAppData);
  await waitFor(() => assert.equal(result.current.apps.length, 1));
  const pending = deferred();
  api.getTopFilter.mock.mockImplementation(() => pending.promise);
  let refresh;
  act(() => { refresh = refreshDatabaseQueries(client); });
  await waitFor(() => assert.equal(api.getTopFilter.mock.callCount(), 2));
  assert.equal(result.current.topFilter.value, "commerce");
  await act(async () => {
    pending.resolve({ ...catalog, values: [] });
    await refresh;
  });
  await waitFor(() => assert.deepEqual(result.current.apps, []));
  assert.equal(result.current.topFilter.value, "commerce");
});

test("Browse by displays an accessible load error and Retry restores its labelled control", async (t) => {
  const { TopFilterCard } = await jiti.import("../src/pages/admin/TopFilterCard.tsx");
  t.mock.method(api, "getTopFilter", async () => { throw new Error("Catalog unavailable"); });
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, gcTime: Infinity }, mutations: { gcTime: 0 } } });
  clients.push(client);
  const view = render(createElement(QueryClientProvider, { client }, createElement(TopFilterCard)));
  await waitFor(() => assert.match(view.getByRole("alert").textContent, /Catalog unavailable/));
  assert.equal(view.getByRole("combobox", { name: "Metadata field" }).disabled, true);
  assert.equal(view.getByRole("button", { name: "Save browsing field" }).disabled, true);
  api.getTopFilter.mock.mockImplementation(async () => ({ settings: { metadata_key: null }, available_keys: ["team"], values: [] }));
  fireEvent.click(view.getByRole("button", { name: "Retry" }));
  await waitFor(() => assert.ok(!view.queryByRole("alert")));
  chooseOption(view, view.getByRole("combobox", { name: "Metadata field" }), "team", fireEvent);
  assert.equal(view.getByRole("button", { name: "Save browsing field" }).disabled, false);
});


test("sidebar width tolerates invalid and unavailable browser storage", async (t) => {
  const { useSidebarWidth } = await jiti.import("../src/layout/sidebar/SidebarResizer.tsx");
  for (const [stored, expected] of [["invalid", 280], ["Infinity", 280], ["100", 240], ["900", 600], ["320", 320]]) {
    localStorage.setItem("stove-sidebar-width", stored);
    const view = renderHook(useSidebarWidth);
    assert.equal(view.result.current[0], expected);
    view.unmount();
  }
  t.mock.method(dom.window.Storage.prototype, "getItem", () => { throw new Error("Storage blocked"); });
  t.mock.method(dom.window.Storage.prototype, "setItem", () => { throw new Error("Storage blocked"); });
  const view = renderHook(useSidebarWidth);
  assert.equal(view.result.current[0], 280);
  act(() => view.result.current[1](360));
  assert.equal(view.result.current[0], 360);
});

test("sidebar dragging uses the navigator offset and stops on release or lost capture", async () => {
  const { SidebarResizer, useSidebarWidth } = await jiti.import("../src/layout/sidebar/SidebarResizer.tsx");
  function ResizableNavigator() {
    const [width, resize] = useSidebarWidth();
    return createElement("aside", null, createElement(SidebarResizer, { width, onResize: resize }));
  }
  const view = render(createElement(ResizableNavigator));
  const separator = view.getByRole("separator", { name: "Test navigator width" });
  separator.parentElement.getBoundingClientRect = () => ({ left: 50 });
  let captured;
  separator.setPointerCapture = (id) => { captured = id; };
  function pointer(type, clientX = 0) {
    const event = new dom.window.MouseEvent(type, { bubbles: true, clientX, cancelable: true });
    Object.defineProperty(event, "pointerId", { value: 7 });
    fireEvent(separator, event);
  }
  pointer("pointermove", 500);
  assert.equal(separator.getAttribute("aria-valuenow"), "280");
  pointer("pointerdown");
  assert.equal(captured, 7);
  assert.ok(document.activeElement === separator);
  pointer("pointermove", 400);
  assert.equal(separator.getAttribute("aria-valuenow"), "350");
  pointer("pointermove", 1000);
  assert.equal(separator.getAttribute("aria-valuenow"), "600");
  pointer("pointerup");
  pointer("pointermove", 450);
  assert.equal(separator.getAttribute("aria-valuenow"), "600");
  pointer("pointerdown");
  pointer("pointermove", 350);
  pointer("lostpointercapture");
  pointer("pointermove", 500);
  assert.equal(separator.getAttribute("aria-valuenow"), "300");
});

test("admin idle timeout defaults to one hour, preserves drafts and saves zero", async (t) => {
  let saved = { ...adminStatus, run_idle_timeout_seconds: 3600 };
  t.mock.method(api, "getAdminStatus", async () => saved);
  t.mock.method(api, "updateIdleTimeout", async (seconds) => { saved = { ...saved, run_idle_timeout_seconds: seconds }; return saved; });
  const { result, client } = mount(useAdminController);
  assert.equal(result.current.idleTimeout, 3600);
  await waitFor(() => assert.equal(result.current.busy, false));
  act(() => result.current.setIdleTimeout(7200));
  await act(async () => client.invalidateQueries({ queryKey: ["admin"] }));
  assert.equal(result.current.idleTimeout, 7200);
  act(() => result.current.setIdleTimeout(0));
  act(() => result.current.updateIdleTimeout());
  await waitFor(() => assert.equal(api.updateIdleTimeout.mock.callCount(), 1));
  await waitFor(() => assert.equal(result.current.busy, false));
  assert.equal(saved.run_idle_timeout_seconds, 0);
  assert.equal(result.current.idleTimeout, 0);
  act(() => result.current.setIdleTimeout(-1));
  assert.equal(result.current.idleTimeoutValid, false);
  act(() => result.current.updateIdleTimeout());
  assert.equal(api.updateIdleTimeout.mock.callCount(), 1);
});

test("refreshed first page restores pagination after previously reaching the end", async (t) => {
  dashboardApi(t);
  const { result, client } = mount(useAppData);
  await waitFor(() => assert.equal(result.current.runs.length, 2));
  assert.equal(result.current.hasOlderRuns, false);
  api.getRuns.mock.mockImplementation(async () => ({ runs: [{ ...run, id: "newest" }], next_cursor: "more-runs" }));
  await act(async () => { await client.invalidateQueries({ queryKey: ["runs"] }); });
  await waitFor(() => assert.equal(result.current.hasOlderRuns, true));
});

test("loading more tests keeps previous rows and selection even when the next page needs a retry", async (t) => {
  dashboardApi(t);
  const cursors = [];
  api.getTests.mock.mockImplementation(async (_, { cursor }) => {
    cursors.push(cursor);
    if (!cursor) return testPage([testRecord], "more", 2);
    if (cursors.length === 2) throw new Error("page unavailable");
    return testPage([{ ...testRecord, id: "next" }], null, 2);
  });
  const { result } = mount(useAppData);
  await waitFor(() => assert.equal(result.current.testBrowser.hasMore, true));
  act(() => result.current.testBrowser.loadMore());
  await waitFor(() => assert.equal(result.current.testBrowser.error?.message, "page unavailable"));
  assert.deepEqual(result.current.tests.map(t => t.id), [testRecord.id]);
  assert.equal(result.current.selectedTest?.id, testRecord.id);
  assert.equal(result.current.testBrowser.total, 2);
  act(() => result.current.testBrowser.retry());
  await waitFor(() => assert.deepEqual(result.current.tests.map(t => t.id), [testRecord.id, "next"]));
  assert.deepEqual(cursors, [undefined, "more", "more"]);
  assert.equal(result.current.testBrowser.hasMore, false);
  assert.equal(result.current.selectedTest?.id, testRecord.id);
});

test("a selected running test on an earlier page reaches completion without fetching that page again", async (t) => {
  dashboardApi(t);
  const running = { ...testRecord, status: "RUNNING", ended_at: null, duration_ms: null };
  api.getTests.mock.mockImplementation(async (_, { cursor }) => cursor
    ? testPage([{ ...testRecord, id: "next" }], null, 2)
    : testPage([running], "more", 2));
  api.getTest.mock.mockImplementation(async () => running);
  const { result, client } = mount(useAppData);
  await waitFor(() => assert.equal(result.current.selectedTest?.status, "RUNNING"));
  assert.equal(api.getTest.mock.callCount(), 0);
  act(() => result.current.testBrowser.loadMore());
  await waitFor(() => assert.equal(result.current.tests.length, 2));
  assert.equal(api.getTest.mock.callCount(), 1);
  api.getTest.mock.mockImplementation(async () => testRecord);
  await act(async () => { await client.refetchQueries({ type: "active" }); });
  await waitFor(() => assert.equal(result.current.selectedTest?.status, "PASSED"));
  assert.equal(result.current.selectedTest.id, testRecord.id);
  assert.deepEqual(api.getTests.mock.calls.map(c => c.arguments[1].cursor), [undefined, "more", "more"]);
});

test("older-page errors recover locally and do not poison another filter", async (t) => {
  dashboardApi(t);
  api.getRuns.mock.mockImplementation(async ({ cursor }) => {
    if (cursor) throw new Error("older page offline");
    return { runs: [run], next_cursor: "older" };
  });
  const { result } = mount(useAppData);
  await waitFor(() => assert.equal(result.current.hasOlderRuns, true));
  act(() => result.current.loadOlderRuns());
  await waitFor(() => assert.equal(result.current.runPickerFeedback.pageError?.message, "older page offline"));
  assert.equal(result.current.error, null);
  api.getRuns.mock.mockImplementation(async ({ cursor }) => ({ runs: [{ ...run, id: cursor ? "older-run" : run.id }], next_cursor: cursor ? null : "older" }));
  act(() => result.current.loadOlderRuns());
  await waitFor(() => assert.equal(result.current.runs.length, 2));
  assert.equal(result.current.runPickerFeedback.pageError, null);
  act(() => result.current.filterRunsByMetadata({ team: ["other"] }));
  assert.equal(result.current.runPickerFeedback.pageError, null);
});

test("metadata errors recover independently of run pages", async (t) => {
  dashboardApi(t);
  api.getRunMetadata.mock.mockImplementation(async () => { throw new Error("facets offline"); });
  const { result } = mount(useAppData);
  await waitFor(() => assert.equal(result.current.runPickerFeedback.metadataError?.message, "facets offline"));
  assert.equal(result.current.error, null);
  api.getRunMetadata.mock.mockImplementation(async () => []);
  act(() => result.current.runPickerFeedback.retryMetadata());
  await waitFor(() => assert.equal(result.current.runPickerFeedback.metadataError, null));
});

test("clearing a filter preserves a selected run outside the first page", async (t) => {
  dashboardApi(t);
  const old = { ...run, id: "selected-old-run", metadata: { team: "older" } };
  api.getRun.mock.mockImplementation(async () => old);
  api.getRuns.mock.mockImplementation(async ({ metadata }) => metadata.team ? { runs: [old], next_cursor: null } : { runs: [run], next_cursor: "older-page" });
  const { result } = mount(useAppData);
  await waitFor(() => assert.equal(result.current.runs.length, 1));
  act(() => result.current.filterRunsByMetadata({ team: ["older"] }));
  await waitFor(() => assert.equal(result.current.latestRun.id, old.id));
  act(() => result.current.selectRun(old.id));
  act(() => result.current.filterRunsByMetadata({}));
  await waitFor(() => assert.equal(result.current.runs.length, 2));
  assert.equal(result.current.selectedRunId, old.id);
  assert.equal(result.current.latestRun.id, old.id);
});

test("refetch updates older pages after missed completion and deletion events", async (t) => {
  dashboardApi(t);
  let refreshed = false;
  api.getRuns.mock.mockImplementation(async ({ cursor }) => cursor ? {
    runs: refreshed ? [{ ...run, id: "old-running", status: "PASSED" }] : [
      { ...run, id: "old-running", status: "RUNNING" }, { ...run, id: "deleted" }
    ], next_cursor: null,
  } : { runs: [run], next_cursor: "older" });
  const { result, client } = mount(useAppData);
  await waitFor(() => assert.equal(result.current.hasOlderRuns, true));
  act(() => result.current.loadOlderRuns());
  await waitFor(() => assert.equal(result.current.runs.length, 3));
  refreshed = true;
  await act(async () => { await client.invalidateQueries(); });
  await waitFor(() => assert.equal(result.current.runs.find(r => r.id === "old-running").status, "PASSED"));
  assert.equal(result.current.runs.some(r => r.id === "deleted"), false);
});


test("five appended test pages cost one list request per refresh and reset when the run or filters change", async (t) => {
  const { useTestPages } = await jiti.import("../src/hooks/useTestPages.ts");
  const { useDashboardRefresh } = await jiti.import("../src/hooks/useDashboardRefresh.ts");
  let tick;
  localStorage.setItem("stove-refresh-seconds", "1");
  t.mock.method(window, "setInterval", fn => { tick = fn; return 1; });
  t.mock.method(window, "clearInterval", () => {});
  const requests = [];
  let status = "RUNNING";
  t.mock.method(api, "getTests", async (runId, {cursor, outcome, search}) => {
    const page = Number(cursor ?? 1);
    requests.push([runId, outcome, search, cursor]);
    return testPage([{...testRecord, id: String(page), status}], page < 5 ? String(page + 1) : null, 5);
  });
  const {result} = mount(() => {
    const [scope, setScope] = useState(["run-1", "all", ""]);
    const [runId, outcome, search] = scope;
    return {...useTestPages(runId, {outcome, search}), refresh: useDashboardRefresh("running"), setScope};
  });
  const ids = () => result.current.tests.map(t => t.id);
  await waitFor(() => assert.deepEqual(ids(), ["1"]));
  for (let page = 2; page <= 5; page++) {
    act(() => result.current.loadMore());
    await waitFor(() => assert.equal(result.current.tests.length, page));
  }
  assert.deepEqual(ids(), ["1", "2", "3", "4", "5"]);
  assert.deepEqual(requests.map(r => r[3]), [undefined, "2", "3", "4", "5"]);
  status = "PASSED";
  act(() => tick());
  await waitFor(() => assert.equal(result.current.tests.at(-1).status, "PASSED"));
  act(() => result.current.refresh.refreshNow());
  await waitFor(() => assert.equal(result.current.refresh.refreshing, false));
  assert.deepEqual(requests.slice(5).map(r => r[3]), ["5", "5"]);
  assert.deepEqual(ids(), ["1", "2", "3", "4", "5"]);
  for (const scope of [["run-1", "all", "other"], ["run-1", "fail", "other"], ["run-2", "fail", "other"]]) {
    act(() => result.current.setScope(scope));
    await waitFor(() => assert.deepEqual(ids(), ["1"]));
    assert.deepEqual(requests.at(-1), [...scope, undefined]);
    act(() => result.current.loadMore());
    await waitFor(() => assert.deepEqual(ids(), ["1", "2"]));
  }
});

test("selected tests remain available outside the loaded page", async (t) => {
  dashboardApi(t);
  const {result} = mount(useAppData);
  await waitFor(() => assert.equal(result.current.tests.length, 2));
  act(() => result.current.selectTest("test-1999"));
  await waitFor(() => assert.equal(result.current.selectedTest?.id, "test-1999"));
  assert.equal(result.current.tests.length, 2);
  assert.equal(api.getTest.mock.calls.at(-1).arguments[1], "test-1999");
});

test("retention editor saves independent limits and metadata rules and rejects invalid drafts", async (t) => {
  const { RetentionCard } = await jiti.import("../src/pages/admin/RetentionCard.tsx");
  const { isRetentionPolicy } = await jiti.import("../src/utils/retention.ts");
  const submitted = [];
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  clients.push(client);
  function Editor() {
    const [retention, setRetention] = useState(() => createRetentionDraft({ passed_runs_per_app: 3, failed_runs_per_app: 5, rules: [] }));
    return createElement(RetentionCard, {
      apps: [], retention, valid: retentionPolicyFromDraft(retention) !== null, busy: false,
      onRetentionChange: setRetention, onApply: () => submitted.push(retentionPolicyFromDraft(retention)),
    });
  }
  const view = render(createElement(QueryClientProvider, { client }, createElement(Editor)));
  fireEvent.click(view.getByRole("button", { name: "Add metadata rule" }));
  assert.equal(view.getByRole("button", { name: "Apply retention" }).disabled, true);
  fireEvent.change(view.getByLabelText("Metadata key"), { target: { value: "team" } });
  fireEvent.change(view.getByLabelText("Metadata value"), { target: { value: "checkout" } });
  fireEvent.click(view.getByRole("button", { name: "Add value" }));
  fireEvent.change(view.getByLabelText("Failed runs override"), { target: { value: "12" } });
  fireEvent.click(view.getByRole("button", { name: "Apply retention" }));
  assert.deepEqual(submitted[0], {
    passed_runs_per_app: 3, failed_runs_per_app: 5,
    rules: [{ app_name: null, metadata: { team: ["checkout"] }, passed_runs_per_app: null, failed_runs_per_app: 12 }],
  });
  fireEvent.change(view.getByLabelText("Passed runs per app"), { target: { value: "1.5" } });
  assert.equal(view.getByRole("button", { name: "Apply retention" }).disabled, true);
  fireEvent.change(view.getByLabelText("Passed runs per app"), { target: { value: "0" } });
  assert.equal(view.getByRole("button", { name: "Apply retention" }).disabled, false);
  fireEvent.click(view.getByRole("button", { name: "Remove rule" }));
  fireEvent.click(view.getByRole("button", { name: "Apply retention" }));
  assert.deepEqual(submitted[1], { passed_runs_per_app: 0, failed_runs_per_app: 5, rules: [] });
});

test("reordering and removing retention rules preserves unfinished input on the correct rule", async () => {
  const { RetentionCard } = await jiti.import("../src/pages/admin/RetentionCard.tsx");
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  clients.push(client);
  const submitted = [];
  function Editor() {
    const [draft, setDraft] = useState(() => createRetentionDraft({
      passed_runs_per_app: 3, failed_runs_per_app: 5,
      rules: ["checkout", "payments"].map(team => ({metadata: {team: [team]}, failed_runs_per_app: 12})),
    }));
    return createElement(RetentionCard, {
      apps: [], retention: draft, valid: retentionPolicyFromDraft(draft) !== null, busy: false,
      onRetentionChange: setDraft, onApply: () => submitted.push(retentionPolicyFromDraft(draft)),
    });
  }
  const view = render(createElement(QueryClientProvider, {client}, createElement(Editor)));
  const first = within(view.getByRole("group", {name: "Rule 1"}));
  fireEvent.change(first.getByLabelText("Metadata key"), {target: {value: "branch"}});
  fireEvent.change(first.getByLabelText("Metadata value"), {target: {value: "main"}});
  fireEvent.change(first.getByLabelText("Failed runs override"), {target: {value: "1."}});
  fireEvent.click(first.getByRole("button", {name: "Move down"}));
  const moved = within(view.getByRole("group", {name: "Rule 2"}));
  assert.equal(moved.getByLabelText("Metadata key").value, "branch");
  assert.equal(moved.getByLabelText("Metadata value").value, "main");
  assert.equal(moved.getByLabelText("Failed runs override").value, "1.");
  assert.equal(view.getByRole("button", {name: "Apply retention"}).disabled, true);
  fireEvent.click(within(view.getByRole("group", {name: "Rule 1"})).getByRole("button", {name: "Remove rule"}));
  const remaining = within(view.getByRole("group", {name: "Rule 1"}));
  assert.equal(remaining.getByLabelText("Metadata key").value, "branch");
  fireEvent.change(remaining.getByLabelText("Failed runs override"), {target: {value: "12"}});
  fireEvent.click(remaining.getByRole("button", {name: "Add value"}));
  fireEvent.click(view.getByRole("button", {name: "Apply retention"}));
  assert.deepEqual(submitted[0].rules, [{app_name: null, metadata: {team: ["checkout"], branch: ["main"]}, passed_runs_per_app: null, failed_runs_per_app: 12}]);
});

test("unfinished metadata typed during retention save survives the response", async (t) => {
  t.mock.method(api, "getAdminStatus", async () => adminStatus);
  const pending = deferred();
  t.mock.method(api, "updateRetention", () => pending.promise);
  const { result } = mount(useAdminController);
  await waitFor(() => assert.equal(result.current.busy, false));
  const draft = createRetentionDraft({ passed_runs_per_app: 3, failed_runs_per_app: 5,
    rules: [{metadata: {team: ["checkout"]}, failed_runs_per_app: 12}],
  });
  act(() => result.current.setRetention(draft));
  act(() => result.current.updateRetention());
  await waitFor(() => assert.equal(result.current.busy, true));
  act(() => result.current.setRetention({...draft, rules: [{...draft.rules[0], metadataKey: "branch", metadataValue: "main"}]}));
  await act(async () => pending.resolve({...adminStatus, retention: retentionPolicyFromDraft(draft)}));
  await waitFor(() => assert.equal(result.current.busy, false));
  assert.equal(result.current.retention.rules[0].metadataKey, "branch");
  assert.equal(result.current.retention.rules[0].metadataValue, "main");
  assert.equal(result.current.retention.rules[0].id, draft.rules[0].id);
});

test("a dropdown filters without changing the selection until a match is chosen", async () => {
  const { SelectField } = await jiti.import("../src/components/SelectField.tsx");
  const options = [
    { value: "", label: "All applications" },
    { value: "shop", label: "Shop checkout" },
    { value: "old", label: "Archived checkout", disabled: true },
  ];
  const changes = [];
  function Picker() {
    const [value, select] = useState("");
    return createElement(SelectField, {label: "Application", options, value,
      onChange: next => { changes.push(next); select(next); }});
  }
  const view = render(createElement(Picker));
  const input = view.getByRole("combobox", {name: "Application"});
  act(() => input.focus());
  fireEvent.mouseDown(input, {button: 0});
  fireEvent.click(input);
  assert.equal(view.getAllByRole("option").length, 3);
  fireEvent.input(input, {inputType: "insertText", target: {value: "ChEcK"}});
  assert.equal(view.getAllByRole("option").length, 2);
  const archived = view.getByRole("option", {name: "Archived checkout"});
  assert.equal(archived.getAttribute("aria-disabled"), "true");
  fireEvent.click(archived);
  fireEvent.input(input, {inputType: "insertText", target: {value: "no such app"}});
  assert.ok(view.getByText("No matching options"));
  fireEvent.keyDown(input, {key: "Escape"});
  await waitFor(() => assert.equal(input.value, "All applications"));
  assert.deepEqual(changes, []);
  fireEvent.input(input, {inputType: "insertText", target: {value: "sHoP"}});
  await view.findByRole("option", {name: "Shop checkout"});
  fireEvent.keyDown(input, {key: "Enter"});
  assert.deepEqual(changes, ["shop"]);
  chooseOption(view, input, "All applications", fireEvent);
  assert.deepEqual(changes, ["shop", ""]);
});

import assert from "node:assert/strict";
import { afterEach, test } from "node:test";
import { JSDOM } from "jsdom";
import createJiti from "jiti";

const dom = new JSDOM("<!doctype html><html><body></body></html>", { url: "http://localhost/observe/", pretendToBeVisual: true });
Object.assign(globalThis, {
  window: dom.window, document: dom.window.document,
  HTMLElement: dom.window.HTMLElement, localStorage: dom.window.localStorage, IS_REACT_ACT_ENVIRONMENT: true,
});
const jiti = createJiti(import.meta.url, { jsx: { runtime: "automatic" }, fsCache: false });
const { createElement: h } = await jiti.import("react");
const { act, render, fireEvent, waitFor, cleanup } = await jiti.import("@testing-library/react");
const { QueryClient, QueryClientProvider } = await jiti.import("@tanstack/react-query");
const { ServerHealth } = await jiti.import("../src/components/ServerHealth.tsx");
const { RefreshControls } = await jiti.import("../src/layout/RefreshControls.tsx");
// JSDOM does not implement native popover opening; interaction is also checked in Chrome.
const originalFetch = globalThis.fetch;
let client;
afterEach(() => { cleanup(); client?.clear(); globalThis.fetch = originalFetch; localStorage.clear(); });

const report = (healthy = true) => ({
  healthy, stove_server_version: "1.0.0", backend: "sqlite", checked_at: "2026-10-19T10:00:00Z",
  checks: [
    { name: "HTTP API", healthy: true, message: "Server is responding." },
    { name: "Storage", healthy, message: healthy ? "Database is responding." : "Database check failed." },
  ],
});
function mount(scope = "complete") {
  client = new QueryClient({ defaultOptions: { queries: { retry: false, gcTime: 0 } } });
  return render(h(QueryClientProvider, { client }, h(RefreshControls, { scope }), h(ServerHealth)));
}

test("unhealthy storage is reported and can recover after refresh", async () => {
  let healthy = false;
  globalThis.fetch = async (url, init) => {
    assert.match(url, /\/api\/v1\/health$/);
    assert.equal(init.cache, "no-store");
    return new Response(JSON.stringify(report(healthy)), { status: healthy ? 200 : 503 });
  };
  const view = mount();
  await waitFor(() => assert.ok(view.getByRole("button", { name: "Needs attention" })));
  assert.ok(view.getByText("Database check failed."));
  const trigger = view.getByRole("button", { name: "Needs attention" });
  const popover = document.getElementById(trigger.getAttribute("popovertarget"));
  assert.equal(popover.getAttribute("popover"), "auto");
  healthy = true;
  fireEvent.click(view.getByRole("button", { name: "Refresh now" }));
  await waitFor(() => assert.ok(view.getByRole("button", { name: "Healthy" })));
  assert.ok(view.getByText("All checks passed."));
});

test("failed refresh removes stale healthy checks, and can recover", async () => {
  let failing = false;
  globalThis.fetch = async () => {
    if (failing) throw new TypeError("Failed to fetch");
    return new Response(JSON.stringify(report()));
  };
  const view = mount();
  await waitFor(() => assert.ok(view.getByRole("button", { name: "Healthy" })));
  failing = true;
  fireEvent.click(view.getByRole("button", { name: "Refresh now" }));
  await waitFor(() => assert.ok(view.getByRole("button", { name: "Health unavailable" })));
  assert.equal(view.queryByText("Database is responding."), null);
  assert.equal(view.queryByText("All checks passed."), null);
  failing = false;
  fireEvent.click(view.getByRole("button", { name: "Refresh now" }));
  await waitFor(() => assert.ok(view.getByRole("button", { name: "Healthy" })));
});

test("invalid health responses never become a green status", async () => {
  globalThis.fetch = async () => new Response(JSON.stringify({ healthy: true }));
  const view = mount();
  await waitFor(() => assert.ok(view.getByRole("button", { name: "Health unavailable" })));
  assert.equal(view.queryByText("All checks passed."), null);
});

test("only an open health popover participates in scheduled dashboard refreshes", async (t) => {
  t.mock.timers.enable({ apis: ["setInterval"] });
  t.mock.method(window, "setInterval", setInterval);
  t.mock.method(window, "clearInterval", clearInterval);
  const fetch = t.mock.fn(async () => new Response(JSON.stringify(report())));
  globalThis.fetch = fetch;
  const view = mount("running");
  const trigger = await view.findByRole("button", { name: "Healthy" });
  const popover = document.getElementById(trigger.getAttribute("popovertarget"));
  const refresh = view.getByRole("button", { name: "Refresh now" });
  const toggle = newState => fireEvent(popover, Object.assign(new window.Event("toggle"), { newState }));
  const advance = ms => act(async () => t.mock.timers.tick(ms));
  await advance(5000);
  assert.equal(fetch.mock.callCount(), 1);
  toggle("open");
  await waitFor(() => assert.equal(fetch.mock.callCount(), 2));
  await advance(5000);
  assert.equal(fetch.mock.callCount(), 3);
  toggle("closed");
  await advance(5000);
  assert.equal(fetch.mock.callCount(), 3);
  fireEvent.change(view.getByRole("combobox", { name: "Auto-refresh interval" }), { target: { value: "0" } });
  await advance(30_000);
  assert.equal(fetch.mock.callCount(), 3);
  fireEvent.click(refresh);
  await waitFor(() => assert.equal(fetch.mock.callCount(), 4));
});

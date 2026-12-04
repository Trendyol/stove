import type { Query, QueryClient } from "@tanstack/react-query";
import type { Run } from "./types";
import { isRecord } from "./validation";

type RefreshGroup = "catalog" | "run" | "test" | "tests" | "live" | "manual" | "onFinish";
interface DashboardMeta extends Record<string, unknown> {
  refresh?: RefreshGroup;
  serverHealth?: boolean;
}
declare module "@tanstack/react-query" {
  interface Register {
    queryMeta: DashboardMeta;
  }
}

export type RefreshScope = "discover" | "running" | "complete";
export type RefreshTrigger = "scheduled" | "manual";

export function scopeForRun(run: Run | null | undefined, missing: RefreshScope): RefreshScope {
  if (!run) return missing;
  return run.status === "RUNNING" ? "running" : "complete";
}

async function readActive(client: QueryClient, queries: Query[]) {
  if (!queries.length) return;
  // An initial request may predate the run/test completion we just observed.
  const pending = queries.filter((q) => q.state.fetchStatus === "fetching");
  if (pending.length) await Promise.allSettled(pending.map((q) => q.promise));
  await client.refetchQueries(
    { type: "active", predicate: (q) => queries.includes(q) },
    { cancelRefetch: false },
  );
}

export function refreshCatalog(client: QueryClient) {
  return client.refetchQueries(
    { type: "active", predicate: (q) => q.meta?.refresh === "catalog" },
    { cancelRefetch: false },
  );
}

type RefreshAction = (client: QueryClient, active: Query[]) => Promise<void>;

const healthOnly: RefreshAction = (client, active) =>
  readActive(
    client,
    active.filter((q) => q.meta?.serverHealth),
  );

function hasFinished(query: Query) {
  const data = query.state.data;
  return isRecord(data) && data.status !== "RUNNING";
}

function refreshView({ includeManual = false, includeCatalog = false } = {}): RefreshAction {
  return async (client, active) => {
    const group = (name: RefreshGroup) => active.filter((q) => q.meta?.refresh === name);
    const runs = group("run");
    const tests = [
      ...group("tests"),
      ...group("test").filter((q) => includeManual || !hasFinished(q)),
    ];
    const details = includeManual ? [...group("live"), ...group("manual")] : group("live");
    const onFinish = group("onFinish");
    if (includeCatalog) await refreshCatalog(client);
    await readActive(client, runs);
    await readActive(client, tests);
    const finished = runs.some(hasFinished);
    await readActive(client, includeManual || finished ? [...details, ...onFinish] : details);
  };
}

const manual = refreshView({ includeManual: true });
const policies = {
  discover: {
    scheduled: refreshView({ includeCatalog: true }),
    manual: refreshView({ includeCatalog: true, includeManual: true }),
  },
  running: { scheduled: refreshView(), manual },
  complete: { scheduled: healthOnly, manual },
} satisfies Record<RefreshScope, Record<RefreshTrigger, RefreshAction>>;

export function refreshDashboard(
  client: QueryClient,
  scope: RefreshScope,
  trigger: RefreshTrigger,
) {
  // Capture the view before refreshing status: a newly finished run needs one final evidence read.
  return policies[scope][trigger](client, client.getQueryCache().findAll({ type: "active" }));
}

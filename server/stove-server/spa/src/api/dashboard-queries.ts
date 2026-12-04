import { type QueryKey, queryOptions } from "@tanstack/react-query";
import { api } from "./client";
import { dashboardKeys } from "./query-keys";

export const topFilterQueryOptions = queryOptions({
  queryKey: dashboardKeys.topFilter,
  meta: { refresh: "catalog" },
  queryFn: ({ signal }) => api.getTopFilter(signal),
});

export type DashboardQuery<T> = ReturnType<typeof dashboardQuery<T>>;

function dashboardQuery<T>(queryKey: QueryKey, load: (signal?: AbortSignal) => Promise<T[]>) {
  return queryOptions({ queryKey, queryFn: ({ signal }) => load(signal) });
}

export const dashboardQueries = {
  apps: () =>
    queryOptions({
      queryKey: dashboardKeys.apps,
      queryFn: ({ signal }) => api.getApps(signal),
      meta: { refresh: "catalog" },
    }),
  entries: (runId: string, testId: string) =>
    dashboardQuery(dashboardKeys.entries(runId, testId), (signal) =>
      api.getEntries(runId, testId, signal),
    ),
  spans: (runId: string, testId: string) =>
    dashboardQuery(dashboardKeys.spans(runId, testId), (signal) =>
      api.getSpans(runId, testId, signal),
    ),
  snapshots: (runId: string, testId: string) =>
    dashboardQuery(dashboardKeys.snapshots(runId, testId), (signal) =>
      api.getSnapshots(runId, testId, signal),
    ),
  testMockInteractions: (runId: string, testId: string) =>
    dashboardQuery(dashboardKeys.testMockInteractions(runId, testId), (signal) =>
      api.getTestMockInteractions(runId, testId, signal),
    ),
  ambientMockInteractions: (runId: string) =>
    dashboardQuery(dashboardKeys.ambientMockInteractions(runId), (signal) =>
      api.getAmbientMockInteractions(runId, signal),
    ),
  testMockWarnings: (runId: string, testId: string) =>
    dashboardQuery(dashboardKeys.testMockWarnings(runId, testId), (signal) =>
      api.getTestMockWarnings(runId, testId, signal),
    ),
  ambientMockWarnings: (runId: string) =>
    dashboardQuery(dashboardKeys.ambientMockWarnings(runId), (signal) =>
      api.getAmbientMockWarnings(runId, signal),
    ),
};

import { QueryClient } from "@tanstack/react-query";
import { dashboardQueries, type DashboardQuery } from "../src/api/dashboard-queries";
import type { Entry, Run } from "../src/api/types";

declare const client: QueryClient;
declare const runs: Run[];
const query = dashboardQueries.entries("run-1", "test-1");
// @ts-expect-error The tagged key rejects records of another type.
client.setQueryData(query.queryKey, runs);
const invalid: DashboardQuery<Entry> = {
  ...dashboardQueries.entries("run-1", "test-1"),
  // @ts-expect-error A loader cannot change the descriptor's record type.
  queryFn: async () => runs,
};
void invalid;

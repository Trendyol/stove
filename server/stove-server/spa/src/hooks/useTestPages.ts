import { skipToken, useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { api } from "../api/client";
import type { TestListFilter } from "../api/test-queries";

export function useTestPages(runId: string | undefined, filter: TestListFilter) {
  const { outcome = "all", search = "" } = filter;
  const scope = JSON.stringify([runId, outcome, search]);
  const [page, setPage] = useState({ scope, cursors: [] as string[] });
  if (page.scope !== scope) setPage({ scope, cursors: [] });
  const cursors = page.scope === scope ? page.cursors : [];
  const cursor = cursors[cursors.length - 1];
  const query = useQuery({
    queryKey: ["tests", runId, outcome, search, cursor],
    queryFn: runId
      ? ({ signal }) => api.getTests(runId, { outcome, search, cursor }, signal)
      : skipToken,
    meta: { refresh: "tests" },
  });
  return {
    ...query,
    tests: query.data?.tests ?? [],
    total: query.data?.total ?? 0,
    summary: query.data?.summary,
    hasNextPage: Boolean(query.data?.next_cursor),
    hasPreviousPage: cursors.length > 0,
    nextPage: () => {
      const next = query.data?.next_cursor;
      if (next) setPage({ scope, cursors: [...cursors, next] });
    },
    previousPage: () => setPage({ scope, cursors: cursors.slice(0, -1) }),
    retry: () => void query.refetch(),
  };
}

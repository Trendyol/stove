import { skipToken, useQuery } from "@tanstack/react-query";
import { useMemo, useState } from "react";
import { api } from "../api/client";
import type { TestListFilter } from "../api/test-queries";
import type { TestPage } from "../api/types";

export function useTestPages(runId: string | undefined, filter: TestListFilter) {
  const { outcome = "all", search = "" } = filter;
  const scope = JSON.stringify([runId, outcome, search]);
  const [loaded, setLoaded] = useState<{ scope: string; earlier?: TestPage }>({ scope });
  if (loaded.scope !== scope) setLoaded({ scope });
  const earlier = loaded.scope === scope ? loaded.earlier : undefined;
  const cursor = earlier?.next_cursor ?? undefined;
  const query = useQuery({
    queryKey: ["tests", runId, outcome, search, cursor],
    queryFn: runId
      ? ({ signal }) => api.getTests(runId, { outcome, search, cursor }, signal)
      : skipToken,
    meta: { refresh: "tests" },
  });
  const currentTests = query.data?.tests;
  const tests = useMemo(() => {
    if (!earlier || !currentTests) return currentTests ?? earlier?.tests ?? [];
    // A test can move across the cursor if ingestion corrects its start time.
    const currentIds = new Set(currentTests.map((test) => test.id));
    return [...earlier.tests.filter((test) => !currentIds.has(test.id)), ...currentTests];
  }, [earlier, currentTests]);
  const latest = query.data ?? earlier;
  return {
    tests,
    currentTests,
    total: latest?.total ?? 0,
    summary: latest?.summary,
    hasMore: Boolean(latest?.next_cursor),
    isPending: !earlier && query.isPending,
    loading: query.isFetching && (!query.data || Boolean(query.error)),
    error: query.error,
    loadMore: () => {
      if (query.data?.next_cursor) setLoaded({ scope, earlier: { ...query.data, tests } });
    },
    retry: () => void query.refetch(),
  };
}

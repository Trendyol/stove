import { skipToken, useQuery } from "@tanstack/react-query";
import { api } from "../api/client";
import { evidenceKeys } from "../api/evidence-queries";
import type { EvidenceLocation } from "../utils/location";
import { useTestPages } from "./useTestPages";

export function useLinkedWorkspace(location: EvidenceLocation) {
  const { runId, testId } = location;
  const run = useQuery({
    queryKey: evidenceKeys.run(runId),
    queryFn: ({ signal }) => api.getRun(runId, signal),
    retry: false,
    meta: { refresh: "run" },
  });
  const test = useQuery({
    queryKey: evidenceKeys.test(runId, testId),
    queryFn: testId ? ({ signal }) => api.getTest(runId, testId, signal) : skipToken,
    retry: false,
    meta: { refresh: "test" },
  });
  const tests = useTestPages(
    !testId && !location.focus && !location.metrics && !location.traceId ? runId : undefined,
    {},
  );
  return { run, test, tests };
}

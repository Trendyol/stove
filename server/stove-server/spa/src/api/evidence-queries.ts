import type { EvidenceFocus } from "../utils/location";

export const evidenceKeys = {
  run: (runId: string) => ["linked", runId, "run"] as const,
  test: (runId: string, testId?: string) => ["linked", runId, "test", testId] as const,
  focus: (
    runId: string,
    testId: string | undefined,
    focus: EvidenceFocus | undefined,
    context: number,
  ) => ["focus", runId, testId, focus?.kind, focus?.id, context] as const,
};

import type { HeapGrowthSignal, HeapReport } from "../../api/types";
import { formatProfileValue } from "../../utils/profiles";

export const bytes = (value: number) => formatProfileValue(value, "bytes");
export const change = (value: number, format = bytes) => (value > 0 ? "+" : "") + format(value);

/** Where a class grew, in the run numbering the history table shows. */
export function growthPatternLabel(
  signal: HeapGrowthSignal,
  runNumbers: number[],
  firstRunContext?: string,
): string {
  const first = runNumbers[signal.first_growing_run];
  const context = firstRunContext && ` (${firstRunContext})`;
  switch (signal.pattern) {
    case "sustained":
      return signal.growing_runs === runNumbers.length
        ? "Grew in every run"
        : `Growing in every run since run ${first}${context}`;
    case "stopped":
      return `Last grew in run ${runNumbers[signal.first_growing_run + signal.growing_runs - 1]}`;
    case "inconclusive":
      return "Growth pattern inconclusive: some changes were not reported";
    case "intermittent":
      return "Intermittent growth";
  }
}
export const heapSourceLabels: Record<HeapReport["source"], string> = {
  test_jvm: "Test JVM heap",
  application_hprof: "Application heap (HPROF)",
  go_pprof: "Go heap profile",
};

import type { HeapReport } from "../../api/types";
import { formatProfileValue } from "../../utils/profiles";

export const bytes = (value: number) => formatProfileValue(value, "bytes");
export const change = (value: number, format = bytes) => (value > 0 ? "+" : "") + format(value);
export const heapSourceLabels: Record<HeapReport["source"], string> = {
  test_jvm: "Test JVM heap",
  application_hprof: "Application heap (HPROF)",
  go_pprof: "Go heap profile",
};

import assert from "node:assert/strict";
import { test } from "node:test";
import createJiti from "jiti";

const { parseApplicationMetrics } = await createJiti(import.meta.url, { fsCache: false }).import("../src/utils/application-metrics.ts");

test("groups histogram and counter samples and preserves escaped labels and exact values", () => {
  const report = parseApplicationMetrics(String.raw`# TYPE latency_seconds histogram
# HELP latency_seconds Request latency
latency_seconds_bucket{route="/{id}",le="+Inf"} 10
latency_seconds_sum{route="/{id}"} 1.5e-2
latency_seconds_count{route="/{id}"} 10
# TYPE requests counter
requests_total{route="/a\"b"} 9007199254740993
`);
  assert.equal(report.seriesCount, 4);
  assert.deepEqual(report.families.map(({ name, type, series }) => [name, type, series.length]), [
    ["latency_seconds", "histogram", 3],
    ["requests", "counter", 1],
  ]);
  assert.equal(report.families[1].series[0].value, "9007199254740993");
  assert.equal(parseApplicationMetrics("# nothing yet\n").seriesCount, 0);
  assert.equal(parseApplicationMetrics("<html>wrong endpoint</html>"), null);
});

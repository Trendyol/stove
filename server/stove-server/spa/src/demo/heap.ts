import type { HeapDiagnostics, HeapTrendReport, Run } from "../api/types";

const runtime = "OpenJDK 17 · demo";
const interpretation =
  "Fictional live heap captures for exploring Drill Down. Growth alone does not prove a leak.";
const className = "demo.checkout.cache.PriceCacheEntry";
const runLimit = 10;

export function demoHeapDiagnostics(run: Run): HeapDiagnostics {
  const baseline = {
    captured_at: run.started_at,
    capture_ms: 28,
    total_bytes: 18 * 1024 ** 2,
    total_instances: 137_000,
  };
  const deltaBytes = (run.status === "FAILED" ? 320 : 144) * 1024;
  return {
    run_id: run.id,
    interpretation,
    report: run.ended_at
      ? {
          source: "test_jvm",
          runtime,
          baseline,
          classes_truncated: false,
          before_stop: {
            captured_at: run.ended_at,
            capture_ms: 39,
            total_bytes: baseline.total_bytes + deltaBytes,
            total_instances: 137_512,
          },
          classes: [{ name: className, delta_bytes: deltaBytes, delta_instances: 512 }],
          retention: {
            status: "completed",
            capture_ms: 122,
            analysis_ms: 540,
            objects: [
              {
                class_name: "java.util.concurrent.ConcurrentHashMap",
                shallow_bytes: 64,
                retained_bytes: 368 * 1024 + deltaBytes,
                root_kind: "sticky class",
                path_to_root: [
                  { class_name: "demo.checkout.cache.PriceCache", field_name: "entries" },
                ],
              },
            ],
          },
        }
      : null,
  };
}

export function demoHeapTrends(appName: string, runs: Run[], runIds?: string[]): HeapTrendReport {
  const completed = runs.filter((run) => run.ended_at);
  const captures = completed
    .slice(0, runLimit)
    .filter((run) => !runIds || runIds.includes(run.id))
    .reverse()
    .map((run) => ({
      run,
      report: demoHeapDiagnostics(run).report!,
    }));
  return {
    app_name: appName,
    interpretation,
    run_limit: runLimit,
    min_growth_bytes: 64 * 1024,
    more_runs: completed.length > runLimit,
    series: captures.length
      ? [
          {
            source: "test_jvm",
            runtime,
            runs: captures.map(({ run, report }) => ({
              run_id: run.id,
              started_at: run.started_at,
              status: run.status,
              baseline_bytes: report.baseline.total_bytes,
              before_stop_bytes: report.before_stop.total_bytes,
              largest_retainers: Object.fromEntries(
                report.retention!.objects.map((o) => [o.class_name, o.retained_bytes]),
              ),
              classes_truncated: false,
            })),
            signals:
              captures.length > 1
                ? [
                    {
                      class_name: className,
                      growing_runs: captures.length,
                      delta_bytes_by_run: captures.map(
                        ({ report }) => report.classes[0].delta_bytes,
                      ),
                    },
                  ]
                : [],
            signals_truncated: false,
          },
        ]
      : [],
  };
}

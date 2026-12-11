import type {
  HeapDiagnostics,
  HeapGrowthPattern,
  HeapGrowthSignal,
  HeapHolder,
  HeapReport,
  HeapTrendReport,
  HeapTrendSeries,
  Run,
} from "../api/types";

const runtime = "OpenJDK 17 · demo";
const interpretation =
  "Fictional live heap captures for exploring Drill Down. Growth alone does not prove a leak.";
const className = "demo.checkout.cache.PriceCacheEntry";
const runLimit = 10;
// Mirrors the server's recurring growth rule.
const minGrowthBytes = 64 * 1024;
const signalLimit = 8;

type HeapTrendRun = HeapTrendSeries["runs"][number];
type ClassRow = HeapReport["classes"][number];
type Retention = NonNullable<HeapReport["retention"]>;

/** One run's fictional capture. A missing entry means the run had no heap diagnostics. */
interface CaptureStory {
  /** Bytes kept by the price cache, or "partial" when the capture could not report the class. */
  growth: number | "partial";
  /** Shutdown heap analysis; omitted when it was not requested. */
  retention?: Retention["status"];
}

const KIB = 1024;
/** Oldest run first, keyed by application name and pipeline number offset. */
const stories: Record<string, (CaptureStory | null)[]> = {
  // A quiet run, the commit that starts the growth, and a failing branch where it grows further.
  "checkout-api": [
    { growth: 40 * KIB, retention: "completed" },
    { growth: 144 * KIB, retention: "completed" },
    { growth: 320 * KIB, retention: "completed" },
  ],
  // A partial capture hides one run, and a later retention analysis times out.
  "mobile-checkout-api": [
    { growth: 144 * KIB, retention: "completed" },
    { growth: "partial" },
    { growth: 288 * KIB, retention: "analysis_timed_out" },
  ],
  // The first run predates heap diagnostics; later runs did not request retained objects.
  "partner-orders-api": [null, { growth: 96 * KIB }, { growth: 192 * KIB }],
};
const firstPipeline = 1840;

function story(run: Run): CaptureStory | null {
  const history = stories[run.app_name];
  const index = Number(run.metadata.pipeline) - firstPipeline;
  // Replayed tests reuse the failing branch capture.
  if (!history || !Number.isInteger(index) || index < 0 || index >= history.length)
    return { growth: (run.status === "FAILED" ? 320 : 144) * KIB, retention: "completed" };
  return history[index];
}

export function demoHeapDiagnostics(run: Run): HeapDiagnostics {
  const endedAt = run.ended_at;
  const captureStory = endedAt ? story(run) : null;
  const report = endedAt && captureStory ? capture(run, endedAt, captureStory) : null;
  return {
    run_id: run.id,
    interpretation,
    holders: report ? captureHolders(report) : [],
    report,
  };
}

/** Shutdown heap analysis for a story; absent when it was not requested. */
function retentionFor(
  status: CaptureStory["retention"],
  deltaBytes: number,
): HeapReport["retention"] {
  if (status === "analysis_timed_out")
    return { status: "analysis_timed_out", capture_ms: 122, analysis_ms: 30_001, objects: [] };
  if (status !== "completed") return null;
  return {
    status: "completed",
    capture_ms: 122,
    analysis_ms: 540,
    objects: [
      {
        class_name: "java.util.concurrent.ConcurrentHashMap",
        shallow_bytes: 64,
        retained_bytes: 368 * KIB + deltaBytes,
        root_kind: "sticky class",
        path_to_root: [{ class_name: "demo.checkout.cache.PriceCache", field_name: "entries" }],
        // Each fictional cache entry keeps 256 bytes.
        retained_classes: [
          {
            class_name: className,
            bytes: deltaBytes,
            instances: deltaBytes / 256,
            partial: false,
          },
        ],
      },
    ],
  };
}

function capture(run: Run, endedAt: string, captureStory: CaptureStory): HeapReport {
  const baseline = {
    captured_at: run.started_at,
    capture_ms: 28,
    total_bytes: 18 * KIB ** 2,
    total_instances: 137_000,
  };
  const growth = captureStory.growth;
  const partial = growth === "partial";
  const deltaBytes = partial ? 144 * KIB : growth;
  const retention = retentionFor(captureStory.retention, deltaBytes);
  return {
    source: "test_jvm",
    runtime,
    baseline,
    classes_truncated: partial,
    before_stop: {
      captured_at: endedAt,
      capture_ms: 39,
      total_bytes: baseline.total_bytes + deltaBytes,
      total_instances: baseline.total_instances + deltaBytes / 256,
    },
    classes: partial
      ? [
          {
            name: "demo.checkout.cart.CartLine",
            delta_bytes: 8 * KIB,
            delta_instances: 64,
          },
        ]
      : [
          {
            name: className,
            delta_bytes: deltaBytes,
            // Each fictional cache entry keeps 256 bytes.
            delta_instances: deltaBytes / 256,
          },
        ],
    retention,
  };
}

export function demoHeapTrends(appName: string, runs: Run[], runIds?: string[]): HeapTrendReport {
  const completed = runs.filter((run) => run.ended_at);
  const captures = completed
    .slice(0, runLimit)
    .filter((run) => !runIds || runIds.includes(run.id))
    .reverse()
    .map((run) => ({ run, report: demoHeapDiagnostics(run).report }))
    .filter((capture): capture is { run: Run; report: HeapReport } => capture.report !== null);
  const comparable = captures.map(({ run, report }) => ({
    largest_retainers:
      report.retention?.status === "completed"
        ? Object.fromEntries(
            report.retention.objects.map((object) => [object.class_name, object.retained_bytes]),
          )
        : null,
    run_id: run.id,
    started_at: run.started_at,
    status: run.status,
    baseline_bytes: report.baseline.total_bytes,
    before_stop_bytes: report.before_stop.total_bytes,
    classes_truncated: report.classes_truncated,
    metadata: run.metadata,
    total_tests: run.total_tests,
  }));
  return {
    app_name: appName,
    interpretation,
    run_limit: runLimit,
    min_growth_bytes: minGrowthBytes,
    more_runs: completed.length > runLimit,
    series: captures.length
      ? [
          {
            source: "test_jvm",
            runtime,
            runs: comparable,
            comparability: comparability(comparable),
            signals: recurringGrowth(
              comparable,
              captures.map(({ report }) => report),
            ),
            signals_truncated: false,
          },
        ]
      : [],
  };
}

/** Matches the classes that grew to the retained objects that report keeping them alive. */
function captureHolders(report: HeapReport): HeapHolder[] {
  const retention = report.retention?.status === "completed" ? report.retention : null;
  if (!retention) return [];
  return retention.objects
    .flatMap((object) =>
      object.retained_classes
        .filter((kept) =>
          report.classes.some((row) => row.name === kept.class_name && row.delta_bytes > 0),
        )
        .map((kept) => ({
          class_name: kept.class_name,
          retained_bytes: kept.bytes,
          retained_instances: kept.instances,
          partial: kept.partial,
          holder_class: object.class_name,
          held_by: object.path_to_root[0] ?? null,
        })),
    )
    .sort(
      (a, b) => b.retained_bytes - a.retained_bytes || b.retained_instances - a.retained_instances,
    );
}

function recurringGrowth(runs: HeapTrendRun[], reports: HeapReport[]): HeapGrowthSignal[] {
  const minRuns = Math.max(Math.ceil(runs.length / 2), 2);
  const names = [...new Set(reports.flatMap((report) => report.classes.map((row) => row.name)))];
  const signals = names.flatMap((name): HeapGrowthSignal[] => {
    // A class missing from a complete capture did not change; a partial capture leaves it unknown.
    const rows = reports.map((report): ClassRow | null => {
      const row = report.classes.find((candidate) => candidate.name === name);
      return (
        row ?? (report.classes_truncated ? null : { name, delta_bytes: 0, delta_instances: 0 })
      );
    });
    const growing = rows.flatMap((row, index) =>
      row && row.delta_bytes >= minGrowthBytes ? [index] : [],
    );
    if (growing.length < minRuns) return [];
    const bytes = growing.map((index) => rows[index]!.delta_bytes);
    const shares = growing.map(
      (index) => (100 * rows[index]!.delta_bytes) / runs[index].before_stop_bytes,
    );
    return [
      {
        class_name: name,
        growing_runs: growing.length,
        delta_bytes_by_run: rows.map((row) => row?.delta_bytes ?? null),
        delta_instances_by_run: rows.map((row) => row?.delta_instances ?? null),
        pattern: growthPattern(growing, rows),
        first_growing_run: growing[0],
        median_delta_bytes: median(bytes),
        max_delta_bytes: Math.max(...bytes),
        median_growth_percent: median(shares),
      },
    ];
  });
  // Frequency first; sustained growth outranks intermittent growth, then the typical size decides.
  return signals
    .sort(
      (a, b) =>
        b.growing_runs - a.growing_runs ||
        Number(b.pattern === "sustained") - Number(a.pattern === "sustained") ||
        b.median_delta_bytes - a.median_delta_bytes,
    )
    .slice(0, signalLimit);
}

/** How the compared runs differ; differences can change heap growth without a leak. */
function comparability(runs: HeapTrendRun[]): HeapTrendSeries["comparability"] {
  const keys = [...new Set(runs.flatMap((run) => Object.keys(run.metadata)))].sort();
  const varying_metadata: Record<string, string[]> = {};
  for (const key of keys) {
    const values = [
      ...new Set(runs.map((run) => run.metadata[key]).filter((value) => typeof value === "string")),
    ].sort();
    if (values.length > 1) varying_metadata[key] = values;
  }
  const counts = runs.map((run) => run.total_tests);
  return {
    varying_metadata,
    test_counts: { min: Math.min(...counts), max: Math.max(...counts) },
  };
}

function growthPattern(growing: number[], rows: (ClassRow | null)[]): HeapGrowthPattern {
  const first = growing[0];
  const last = growing[growing.length - 1];
  if (rows.slice(first, last + 1).some((row) => row && row.delta_bytes < minGrowthBytes))
    return "intermittent";
  if (rows.includes(null)) return "inconclusive";
  return last === rows.length - 1 ? "sustained" : "stopped";
}

/** Middle value; an even count averages its two middle values. */
function median(values: number[]): number {
  const sorted = [...values].sort((a, b) => a - b);
  const middle = sorted.length / 2;
  return (sorted[Math.floor(middle)] + sorted[Math.floor((sorted.length - 1) / 2)]) / 2;
}

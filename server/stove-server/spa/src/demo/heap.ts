import type {
  Finding,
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
// Mirrors the server's recurring growth rule and reading aids in server/stove-server/src/heap.
const minGrowthBytes = 64 * 1024;
const signalLimit = 8;
const outcomeRatio = 2;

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
    findings: report ? captureFindings(report, captureHolders(report)) : [],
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
          history(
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
              findings: [],
            },
            captures.flatMap(({ report }, index) =>
              captureHolders(report).map((holder) => [index, holder] as const),
            ),
          ),
        ]
      : [],
  };
}

/** Completes a series with the reading aids derived from its evidence. */
function history(
  series: HeapTrendSeries,
  holders: readonly [number, HeapHolder][],
): HeapTrendSeries {
  return { ...series, findings: historyFindings(series, holders) };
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

/** A holding object named by the shutdown analysis, for this run or for a run of the history. */
function holderFinding(holder: HeapHolder, run: number | null, kind: string): Finding {
  const bound = (value: number | string) => (holder.partial ? `at least ${value}` : `${value}`);
  const held = holder.held_by
    ? ` It is held by ${[holder.held_by.class_name, holder.held_by.field_name].filter(Boolean).join(".")}.`
    : " The field that holds it was not reported.";
  const kept = run === null ? "keeps" : "kept";
  return finding(
    kind,
    `${run === null ? "" : `In run ${run}, `}${holder.holder_class} ${kept} ${bound(formatBytes(holder.retained_bytes))} of ${holder.class_name} alive in ${bound(holder.retained_instances)} ${holder.retained_instances === 1 ? "instance" : "instances"}.${held}`,
    "Inspect this field. A class that this object keeps alive in several runs points to retention here.",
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
        pattern: growthPattern(growing, rows.length),
        first_growing_run: growing[0],
        median_delta_bytes: median(bytes),
        max_delta_bytes: Math.max(...bytes),
        median_growth_percent: median(shares),
        ...outcomeMedians(runs, rows, growing),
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

/** Failure paths such as retries can retain more of a class than a passing run. */
function outcomeMedians(
  runs: HeapTrendRun[],
  rows: (ClassRow | null)[],
  growing: number[],
): Pick<HeapGrowthSignal, "passed_median_delta_bytes" | "failed_median_delta_bytes"> {
  const medianFor = (status: HeapTrendRun["status"]) => {
    const values = growing
      .filter((index) => runs[index].status === status)
      .map((index) => rows[index]!.delta_bytes);
    return values.length ? median(values) : null;
  };
  return {
    passed_median_delta_bytes: medianFor("PASSED"),
    failed_median_delta_bytes: medianFor("FAILED"),
  };
}

/** How the compared runs differ; differences can change heap growth without a leak. */
function comparability(runs: HeapTrendRun[]): HeapTrendSeries["comparability"] {
  const keys = [...new Set(runs.flatMap((run) => Object.keys(run.metadata)))].sort();
  const varying_metadata: Record<string, string[]> = {};
  for (const key of keys) {
    const values = [...new Set(runs.map((run) => run.metadata[key]))].sort();
    if (values.length > 1) varying_metadata[key] = values;
  }
  const counts = runs.map((run) => run.total_tests);
  return {
    varying_metadata,
    test_counts: { min: Math.min(...counts), max: Math.max(...counts) },
  };
}

function growthPattern(growing: number[], runCount: number): HeapGrowthPattern {
  const first = growing[0];
  const last = growing[growing.length - 1];
  if (last - first + 1 !== growing.length) return "intermittent";
  return last === runCount - 1 ? "sustained" : "stopped";
}

/** Middle value; an even count averages its two middle values. */
function median(values: number[]): number {
  const sorted = [...values].sort((a, b) => a - b);
  const middle = sorted.length / 2;
  return (sorted[Math.floor(middle)] + sorted[Math.floor((sorted.length - 1) / 2)]) / 2;
}

/** Mirrors the reading-aid rules in server/stove-server/src/heap/findings.rs. */
export function captureFindings(report: HeapReport, holders: HeapHolder[]): Finding[] {
  const findings: Finding[] = [];
  if (report.classes_truncated) {
    findings.push(
      finding(
        "partial_capture",
        "Some changes could not be attributed or did not fit in this capture. Changes in classes that are not listed are unknown.",
        "Compare the capture totals with the listed changes. Treat unlisted growth as unknown, not as zero.",
      ),
    );
  }
  const rows = report.source === "go_pprof" ? "allocation sites" : "classes";
  const growing = report.classes.filter((row) => row.delta_bytes > 0);
  const largest = growing.reduce<ClassRow | undefined>(
    (lead, row) => (lead && lead.delta_bytes >= row.delta_bytes ? lead : row),
    undefined,
  );
  const total = growing.reduce((sum, row) => sum + row.delta_bytes, 0);
  if (largest && growing.length > 1 && largest.delta_bytes * 2 >= total) {
    findings.push(
      finding(
        "growth_concentrated",
        `${largest.name} accounts for ${Math.round((largest.delta_bytes * 100) / total)}% of the growth in this capture: ${formatBytes(largest.delta_bytes)} of the ${formatBytes(total)} that ${growing.length} growing ${rows} added.`,
        "Follow this class in the shutdown dominators to learn which object keeps it alive.",
      ),
    );
  }
  findings.push(
    ...holders.slice(0, 2).map((holder) => holderFinding(holder, null, "growth_holder")),
  );
  if (report.source === "go_pprof") return findings;
  if (!report.retention) {
    const notable = report.classes.filter((row) => row.delta_bytes >= minGrowthBytes).length;
    if (notable > 0) {
      findings.push(
        finding(
          "retention_unavailable",
          `${notable} classes grew by at least ${formatBytes(minGrowthBytes)} in this run, but the shutdown heap was not analyzed.`,
          "Enable retainedObjects = true in heapDiagnostics and rerun to record the largest retained objects and their paths toward GC roots.",
        ),
      );
    }
  } else if (report.retention.status !== "completed") {
    const evidence = {
      capture_failed:
        "The JVM could not write the shutdown heap dump, so retained objects are unknown.",
      analysis_failed:
        "The shutdown heap dump could not be analyzed, so retained objects are unknown.",
      analysis_timed_out:
        "Analysis of the shutdown heap dump timed out, so retained objects are unknown.",
    }[report.retention.status];
    findings.push(
      finding(
        "retention_failed",
        `${evidence} The attempt took ${report.retention.analysis_ms} ms.`,
        "Class changes are still available. Rerun to retry the analysis.",
      ),
    );
  }
  return findings;
}

export function historyFindings(
  series: HeapTrendSeries,
  holders: readonly [number, HeapHolder][],
): Finding[] {
  const findings: Finding[] = [];
  const runs = series.runs.length;
  const [lead] = series.signals;
  if (lead) {
    findings.push(
      finding(
        "recurring_growth",
        `${lead.class_name} grew by at least ${formatBytes(minGrowthBytes)} in ${lead.growing_runs} of ${runs} runs, ${patternText(lead, runs)}. The median growth was ${formatBytes(lead.median_delta_bytes)} (${lead.median_growth_percent.toFixed(1)}% of the shutdown heap).`,
        "Inspect a growing run and follow its shutdown dominators to learn which object keeps this class alive.",
      ),
    );
  }
  // The latest run that names an object keeping the recurring class alive follows the lead.
  const recurring = series.signals[0];
  let holder: readonly [number, HeapHolder] | undefined;
  for (const entry of holders)
    if (entry[1].class_name === recurring?.class_name && (!holder || entry[0] > holder[0]))
      holder = entry;
  if (holder) findings.push(holderFinding(holder[1], holder[0] + 1, "recurring_growth_holder"));
  findings.push(...series.signals.flatMap(outcomeGrowth).slice(0, 2));
  findings.push(...dominatorGrowth(series).slice(0, 2));
  if (
    series.source !== "go_pprof" &&
    series.signals.length > 0 &&
    series.runs.every((run) => !run.largest_retainers)
  ) {
    findings.push(
      finding(
        "retention_unavailable",
        `None of these runs analyzed the shutdown heap, so the objects that hold ${series.signals[0].class_name} are unknown.`,
        "Enable retainedObjects = true in heapDiagnostics and rerun, then inspect a growing run.",
      ),
    );
  }
  const mixed = mixedWorkloads(series.comparability);
  if (mixed) findings.push(mixed);
  return findings;
}

function finding(kind: string, evidence: string, suggestion: string): Finding {
  return { kind, evidence, suggestion };
}

function patternText(signal: HeapGrowthSignal, runs: number): string {
  const first = signal.first_growing_run + 1;
  switch (signal.pattern) {
    case "sustained":
      return signal.growing_runs === runs ? "in every run" : `and in every run since run ${first}`;
    case "stopped":
      return `in consecutive runs, most recently in run ${first + signal.growing_runs - 1}`;
    default:
      return "in runs that are not consecutive";
  }
}

function outcomeGrowth(signal: HeapGrowthSignal): Finding[] {
  const passed = signal.passed_median_delta_bytes;
  const failed = signal.failed_median_delta_bytes;
  if (passed == null || failed == null) return [];
  const larger = Math.max(passed, failed);
  const smaller = Math.min(passed, failed);
  const ratio = larger / smaller;
  if (smaller <= 0 || ratio < outcomeRatio) return [];
  const outcome = failed >= passed ? "failing" : "passing";
  return [
    finding(
      "outcome_correlated_growth",
      `${signal.class_name} grew by a median of ${formatBytes(failed)} in failing runs and ${formatBytes(passed)} in passing runs, ${ratio.toFixed(1)} times more in ${outcome} runs.`,
      "Failure paths such as retries can retain more objects without a larger leak. Compare passing runs to learn the expected growth, then check what the failing tests retain.",
    ),
  ];
}

function dominatorGrowth(series: HeapTrendSeries): Finding[] {
  const reported = new Map<string, [number, number][]>();
  series.runs.forEach((run, index) => {
    for (const [name, bytes] of Object.entries(run.largest_retainers ?? {})) {
      reported.set(name, [...(reported.get(name) ?? []), [index, bytes]]);
    }
  });
  return [...reported]
    .flatMap(([name, sizes]) => {
      const [firstRun, first] = sizes[0];
      const [lastRun, last] = sizes[sizes.length - 1];
      return last - first >= minGrowthBytes
        ? [{ name, firstRun, first, lastRun, last, growth: last - first }]
        : [];
    })
    .sort((a, b) => b.growth - a.growth)
    .map(({ name, firstRun, first, lastRun, last, growth }) =>
      finding(
        "dominator_growth",
        `The largest reported ${name} object retained ${formatBytes(first)} in run ${firstRun + 1} and ${formatBytes(last)} in run ${lastRun + 1}, an increase of ${formatBytes(growth)}.`,
        "Compare the shutdown dominators of these runs. The sizes come from separate processes and can overlap.",
      ),
    );
}

function mixedWorkloads(comparability: HeapTrendSeries["comparability"]): Finding | null {
  const entries = Object.entries(comparability.varying_metadata);
  const { min, max } = comparability.test_counts;
  if (!entries.length && min === max) return null;
  const differences: string[] = [];
  if (entries.length) {
    const listed = entries.slice(0, 4).map(([key, values]) => `${key} (${values.join(", ")})`);
    const hidden = entries.length - listed.length;
    differences.push(
      `They differ in ${listed.join("; ")}${hidden ? ` and ${hidden} more keys` : ""}.`,
    );
  }
  if (min !== max) differences.push(`They ran ${min} to ${max} tests.`);
  return finding(
    "mixed_workloads",
    `These runs are not an identical workload. ${differences.join(" ")}`,
    "Narrow the history with metadata filters so the compared runs do similar work, then check whether the growth remains.",
  );
}

/** Bytes with a binary unit and at most one decimal, for example `64 KiB` or `1.5 MiB`. */
export function formatBytes(bytes: number): string {
  const units: [string, number][] = [
    ["GiB", 1024 ** 3],
    ["MiB", 1024 ** 2],
    ["KiB", 1024],
    ["B", 1],
  ];
  const absolute = Math.abs(bytes);
  const [unit, scale] = units.find(([, size]) => absolute >= size) ?? units[3];
  const sign = bytes < 0 ? "-" : "";
  const tenths = Math.floor(((absolute % scale) * 10) / scale);
  return `${sign}${Math.floor(absolute / scale)}${tenths ? `.${tenths}` : ""} ${unit}`;
}

import { skipToken, useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { api } from "../api/client";
import { heapKeys } from "../api/query-keys";
import type { HeapReport, HeapTrendReport, HeapTrendSeries } from "../api/types";
import type { MetadataFilter } from "../utils/metadata-filter";
import { formatProfileValue } from "../utils/profiles";

const bytes = (value: number) => formatProfileValue(value, "bytes");
const change = (value: number, format = bytes) => (value > 0 ? "+" : "") + format(value);
type HeapTrendRun = HeapTrendSeries["runs"][number];
type InspectHeapRun = (run: HeapTrendRun, trigger: HTMLButtonElement) => void;
const heapSourceLabels: Record<HeapReport["source"], string> = {
  test_jvm: "Test JVM heap",
  application_hprof: "Application heap (HPROF)",
  go_pprof: "Go heap profile",
};
const heapSeriesKey = (series: HeapTrendSeries) => `${series.source}:${series.runtime}`;

export function RunHeapPanel({ runId, live = false }: { runId: string; live?: boolean }) {
  const query = useQuery({
    // Run completion is also observed by polling when the event stream is disconnected.
    queryKey: [...heapKeys.detail(runId), live],
    queryFn: ({ signal }) => api.heapDiagnostics(runId, signal),
  });
  const data = query.data;
  const report = data?.report;
  const missingCapture = query.isSuccess && !report;
  return (
    <section className="profile-hotspots" aria-label="Run memory">
      <div className="profile-explorer-heading">
        <div>
          <h2>{report ? heapSourceLabels[report.source] : "Heap diagnostics"}</h2>
          <p>Captured at startup and just before application shutdown.</p>
        </div>
      </div>
      <div className="profile-trend-body">
        {query.isPending && <p role="status">Loading memory capture…</p>}
        {query.isError && (
          <p className="profile-notice is-error" role="alert">
            {query.error.message}
          </p>
        )}
        {missingCapture && live && <p>If enabled, the comparison will appear when Stove stops.</p>}
        {missingCapture && !live && (
          <p>
            No memory capture for this run. Add <code>heapDiagnostics()</code> to your Stove setup
            and rerun the tests.
          </p>
        )}
        {data && report && <HeapComparison report={report} interpretation={data.interpretation} />}
      </div>
    </section>
  );
}

function HeapComparison({
  report,
  interpretation,
}: {
  report: HeapReport;
  interpretation: string;
}) {
  const { baseline, before_stop: beforeStop } = report;
  const delta = beforeStop.total_bytes - baseline.total_bytes;
  return (
    <>
      <div className="profile-summary">
        <div>
          <span>At startup</span>
          <strong>{bytes(baseline.total_bytes)}</strong>
        </div>
        <div>
          <span>Before shutdown</span>
          <strong>{bytes(beforeStop.total_bytes)}</strong>
        </div>
        <div>
          <span>Change</span>
          <strong>{change(delta)}</strong>
        </div>
      </div>
      <p className="profile-trend-rule">
        {report.runtime} · Captures took {baseline.capture_ms.toLocaleString()} ms and{" "}
        {beforeStop.capture_ms.toLocaleString()} ms.
      </p>
      <p>{interpretation}</p>
      <HeapChangesTable report={report} />
      {report.classes_truncated && (
        <p className="profile-trend-rule">
          Some changes could not be attributed or did not fit in the report.
        </p>
      )}
      {report.retention && <HeapRetentionEvidence retention={report.retention} />}
    </>
  );
}

function HeapChangesTable({ report }: { report: HeapReport }) {
  const sampled = report.source === "go_pprof";
  const rowLabel = sampled ? "Allocation site" : "Class";
  if (report.classes.length === 0) return <p>No {rowLabel.toLowerCase()} changes reported.</p>;

  return (
    <section
      className="profile-table profile-memory-table"
      // biome-ignore lint/a11y/noNoninteractiveTabindex: Allow keyboard scrolling of this table.
      tabIndex={0}
      aria-label={`${rowLabel} changes`}
    >
      <table>
        <thead>
          <tr>
            <th scope="col">{rowLabel}</th>
            <th scope="col">{sampled ? "Estimated live bytes change" : "Shallow heap change"}</th>
            <th scope="col">{sampled ? "Estimated object change" : "Instance change"}</th>
          </tr>
        </thead>
        <tbody>
          {report.classes.map((row) => (
            <tr key={row.name}>
              <td>
                <code>{row.name}</code>
              </td>
              <td>{change(row.delta_bytes)}</td>
              <td>{change(row.delta_instances, (value) => value.toLocaleString())}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}

type HeapRetention = NonNullable<HeapReport["retention"]>;
const retentionFailure: Record<Exclude<HeapRetention["status"], "completed">, string> = {
  capture_failed: "The JVM could not write the shutdown heap dump.",
  analysis_failed: "The shutdown heap dump could not be analyzed.",
  analysis_timed_out: "Analysis of the shutdown heap dump timed out.",
};

function HeapRetentionEvidence({ retention }: { retention: HeapRetention }) {
  return (
    <section className="profile-memory-retention" aria-label="Retained objects at shutdown">
      <h3>Retained objects at shutdown</h3>
      <p className="profile-trend-rule">
        Dump capture: {retention.capture_ms.toLocaleString()} ms
        {retention.status !== "capture_failed" &&
          ` · Analysis: ${retention.analysis_ms.toLocaleString()} ms`}
      </p>
      {retention.status === "completed" ? (
        <>
          <p>
            Retained size estimates how much memory would be freed if an object became unreachable.
            Sizes can overlap.
          </p>
          {retention.objects.map((object, rank) => (
            <RetainedObjectDetails key={rank} object={object} />
          ))}
          {retention.objects.length === 0 && <p>No retained objects reported.</p>}
        </>
      ) : (
        <p>{retentionFailure[retention.status]}</p>
      )}
    </section>
  );
}

function RetainedObjectDetails({ object }: { object: HeapRetention["objects"][number] }) {
  const path = object.path_to_root;
  return (
    <details className="profile-memory-details">
      <summary>
        <code>{object.class_name}</code> · <strong>{bytes(object.retained_bytes)}</strong> retained
      </summary>
      <div className="profile-memory-root-path">
        <p>{bytes(object.shallow_bytes)} shallow size</p>
        {path.length > 0 && <p>References toward the GC root:</p>}
        {path.length > 0 && (
          <ol>
            {path.map((step, index) => (
              <li key={index}>
                <code>
                  {step.class_name}
                  {step.field_name && `.${step.field_name}`}
                </code>
              </li>
            ))}
          </ol>
        )}
        <p>GC root: {object.root_kind ?? "Not reached in the displayed path"}</p>
      </div>
    </details>
  );
}

export function HeapTrendsPanel({
  appName,
  liveConnected,
  metadata,
  enabled,
  onInspect,
}: {
  appName: string;
  liveConnected: boolean;
  metadata: MetadataFilter | null;
  enabled: boolean;
  onInspect: InspectHeapRun;
}) {
  const [seriesKey, setSeriesKey] = useState("");
  const query = useQuery({
    queryKey: heapKeys.history(appName, metadata),
    queryFn:
      metadata === null ? skipToken : ({ signal }) => api.heapTrends(appName, metadata, signal),
    enabled: enabled && metadata !== null,
    refetchInterval: liveConnected ? false : 5000,
  });
  const report = query.data;
  const selected =
    report?.series.find((series) => heapSeriesKey(series) === seriesKey) ?? report?.series[0];
  return (
    <section className="profile-hotspots" aria-label="Memory history">
      <div className="profile-explorer-heading">
        <div>
          <h2>Recurring heap growth</h2>
          <p>Compare passing and failing runs of {appName} that match the dashboard filters.</p>
        </div>
      </div>
      <div className="profile-trend-body">
        {metadata === null && <p>No runs match the current filters.</p>}
        {metadata !== null && query.isPending && <p role="status">Loading memory history…</p>}
        {query.isError && (
          <p className="profile-notice is-error" role="alert">
            {query.error.message}
          </p>
        )}
        {report && !selected && <p>No completed runs with memory captures match these filters.</p>}
        {report && selected && (
          <HeapTrendHistory
            report={report}
            selected={selected}
            onSelect={setSeriesKey}
            onInspect={onInspect}
          />
        )}
      </div>
    </section>
  );
}

function HeapTrendHistory({
  report,
  selected,
  onSelect,
  onInspect,
}: {
  report: HeapTrendReport;
  selected: HeapTrendSeries;
  onSelect: (key: string) => void;
  onInspect: InspectHeapRun;
}) {
  const { runs, signals } = selected;
  const runCount = runs.length;
  const sampled = selected.source === "go_pprof";
  const rowLabel = sampled ? "allocation site" : "class";
  return (
    <>
      {report.series.length > 1 && (
        <div className="profile-trend-scope">
          <label>
            Capture source and runtime
            <select
              value={heapSeriesKey(selected)}
              onChange={(event) => onSelect(event.target.value)}
            >
              {report.series.map((series) => (
                <option key={heapSeriesKey(series)} value={heapSeriesKey(series)}>
                  {heapSourceLabels[series.source]} · {series.runtime}
                </option>
              ))}
            </select>
          </label>
        </div>
      )}
      <p className="profile-trend-rule">
        {report.series.length === 1 &&
          `${heapSourceLabels[selected.source]} · ${selected.runtime}. `}
        {runCount} comparable {runCount === 1 ? "run" : "runs"}. Runs without captures are excluded.
        {report.more_runs &&
          ` Showing up to the latest ${report.run_limit} captures across sources.`}
      </p>
      {runCount < 2 ? (
        <p>At least two comparable runs are needed for a trend.</p>
      ) : (
        <p>
          {signals.length === 0 && `No recurring ${rowLabel} growth found. `}A signal needs at least{" "}
          {bytes(report.min_growth_bytes)} of growth in two or more runs and in at least half of
          this group.
        </p>
      )}
      {signals.map((signal) => (
        <details key={signal.class_name} className="profile-memory-details">
          <summary>
            <code>{signal.class_name}</code> · Grew in {signal.growing_runs} of {runCount} runs
          </summary>
          <HeapHistoryTable runs={runs} deltas={signal.delta_bytes_by_run} />
        </details>
      ))}
      {selected.signals_truncated && <p>Showing the strongest recurring signals.</p>}
      <HeapHistoryTable runs={runs} onInspect={onInspect} />
      <p className="profile-trend-rule">
        {sampled && "Go heap changes are estimates from sampled allocations. "}
        {report.interpretation}
      </p>
    </>
  );
}

function HeapHistoryTable({
  runs,
  deltas,
  onInspect,
}: {
  runs: HeapTrendRun[];
  deltas?: (number | null)[];
  onInspect?: InspectHeapRun;
}) {
  const showCaptureTotals = deltas === undefined;
  return (
    <div className="profile-table profile-history-table profile-memory-table">
      <table>
        <thead>
          <tr>
            <th scope="col">Run (oldest first)</th>
            {showCaptureTotals && <th scope="col">Startup → Shutdown</th>}
            <th scope="col">{showCaptureTotals ? "Heap change" : "Reported change"}</th>
          </tr>
        </thead>
        <tbody>
          {runs.map((run, index) => {
            const delta = showCaptureTotals
              ? run.before_stop_bytes - run.baseline_bytes
              : deltas[index];
            return (
              <tr key={run.run_id}>
                <th scope="row">
                  <time dateTime={run.started_at}>{new Date(run.started_at).toLocaleString()}</time>
                  <small className="profile-source">
                    {run.run_id} · {run.status.toLowerCase()}
                  </small>
                  {onInspect && (
                    <button
                      type="button"
                      className="profile-button"
                      aria-label={`Inspect memory for run ${run.run_id}`}
                      onClick={(event) => onInspect(run, event.currentTarget)}
                    >
                      Inspect memory
                    </button>
                  )}
                </th>
                {showCaptureTotals && (
                  <td>
                    {bytes(run.baseline_bytes)} → {bytes(run.before_stop_bytes)}
                  </td>
                )}
                <td>{delta == null ? "Not reported" : change(delta)}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

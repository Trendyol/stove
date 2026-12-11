import { skipToken, useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { api } from "../../api/client";
import { heapKeys } from "../../api/query-keys";
import type { HeapGrowthSignal, HeapTrendReport, HeapTrendSeries } from "../../api/types";
import type { MetadataFilter } from "../../utils/metadata-filter";
import { HistoryComparison, HistoryRunLabel, historyRunNumber } from "../HistoryComparison";
import { SelectField } from "../SelectField";
import { DominatorHistory } from "./DominatorHistory";
import { bytes, change, growthPatternLabel, heapSourceLabels } from "./format";

type HeapTrendRun = HeapTrendSeries["runs"][number];
type InspectHeapRun = (run: HeapTrendRun, trigger: HTMLButtonElement) => void;
const heapSeriesKey = (series: HeapTrendSeries) => `${series.source}:${series.runtime}`;

export function HeapTrendsPanel({
  appName,
  metadata,
  enabled,
  onInspect,
}: {
  appName: string;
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
    meta: { refresh: "live" },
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
        {report && selected && metadata !== null && (
          <HeapTrendHistory
            appName={appName}
            metadata={metadata}
            enabled={enabled}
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
  appName,
  metadata,
  enabled,
  report,
  selected,
  onSelect,
  onInspect,
}: {
  appName: string;
  metadata: MetadataFilter;
  enabled: boolean;
  report: HeapTrendReport;
  selected: HeapTrendSeries;
  onSelect: (key: string) => void;
  onInspect: InspectHeapRun;
}) {
  const sampled = selected.source === "go_pprof";
  const rowLabel = sampled ? "allocation site" : "class";
  return (
    <>
      {report.series.length > 1 && (
        <div className="profile-trend-scope">
          <SelectField
            label="Capture source and runtime"
            value={heapSeriesKey(selected)}
            options={report.series.map((s) => ({
              value: heapSeriesKey(s),
              label: `${heapSourceLabels[s.source]} · ${s.runtime}`,
            }))}
            onChange={onSelect}
          />
        </div>
      )}
      <p className="profile-trend-rule">
        {report.series.length === 1 &&
          `${heapSourceLabels[selected.source]} · ${selected.runtime}. `}
        {selected.runs.length} {selected.runs.length === 1 ? "run" : "runs"}. Runs without captures
        are excluded.
        {report.more_runs &&
          ` Showing up to the latest ${report.run_limit} captures across sources.`}
      </p>
      <HistoryComparison
        key={heapSeriesKey(selected)}
        series={selected}
        seriesKey={heapSeriesKey}
        enabled={enabled}
        queryKey={heapKeys.history(appName, metadata)}
        load={(ids, signal) => api.heapTrends(appName, metadata, signal, ids)}
      >
        {({ runs, comparability, signals, signals_truncated }) => {
          const runCount = runs.length;
          const varying = Object.keys(comparability.varying_metadata);
          // Two differing values are enough to recognise a run; the notice lists every key.
          const contextOf = (run: HeapTrendRun) =>
            varying
              .slice(0, 2)
              .map((key) => run.metadata[key])
              .filter(Boolean)
              .join(" · ");
          return (
            <>
              {runCount >= 2 && (
                <p>
                  <strong>
                    Shutdown heap vs. baseline run:{" "}
                    {change(runs[runCount - 1].before_stop_bytes - runs[0].before_stop_bytes)}
                  </strong>
                </p>
              )}
              {runCount < 2 ? (
                <p>
                  At least two runs from the same capture source and runtime are needed for a trend.
                </p>
              ) : (
                <p>
                  {signals.length === 0 && `No recurring ${rowLabel} growth found. `}A signal needs
                  at least {bytes(report.min_growth_bytes)} of growth in two or more runs and in at
                  least half of this group.
                </p>
              )}
              {(varying.length > 0 ||
                comparability.test_counts.min !== comparability.test_counts.max) && (
                <p className="profile-trend-rule">
                  Run context differs:{" "}
                  {[
                    ...Object.entries(comparability.varying_metadata).map(
                      ([key, values]) => `${key} (${values.join(", ")})`,
                    ),
                    ...(comparability.test_counts.min !== comparability.test_counts.max
                      ? [
                          `${comparability.test_counts.min} to ${comparability.test_counts.max} tests`,
                        ]
                      : []),
                  ].join(" · ")}
                  .
                </p>
              )}
              {signals.map((signal) => (
                <details key={signal.class_name} className="profile-memory-details">
                  <summary>
                    <code>{signal.class_name}</code> · Grew in {signal.growing_runs} of {runCount}{" "}
                    runs
                    <small className="profile-memory-signal">
                      <strong>Median {change(signal.median_delta_bytes)}</strong> ·{" "}
                      {signal.median_growth_percent.toFixed(1)}% of the shutdown heap ·{" "}
                      {growthPatternLabel(
                        signal,
                        runs.map((run) => historyRunNumber(selected.runs, run.run_id)),
                        contextOf(runs[signal.first_growing_run]),
                      )}
                    </small>
                  </summary>
                  <HeapHistoryTable
                    runs={runs}
                    signal={signal}
                    instanceLabel={sampled ? "Estimated object change" : "Instance change"}
                    contextOf={contextOf}
                  />
                </details>
              ))}
              {signals_truncated && <p>Showing the strongest recurring signals.</p>}
              <HeapHistoryTable runs={runs} onInspect={onInspect} contextOf={contextOf} />
              <DominatorHistory runs={runs} />
            </>
          );
        }}
      </HistoryComparison>
      <p className="profile-trend-rule">
        {sampled && "Go heap changes are estimates from sampled allocations. "}
        {report.interpretation}
      </p>
    </>
  );
}

function HeapHistoryTable({
  runs,
  signal,
  instanceLabel,
  contextOf,
  onInspect,
}: {
  runs: HeapTrendRun[];
  signal?: HeapGrowthSignal;
  instanceLabel?: string;
  contextOf: (run: HeapTrendRun) => string;
  onInspect?: InspectHeapRun;
}) {
  const showCaptureTotals = signal === undefined;
  const reported = (value: number | null, format = bytes) =>
    value == null ? "Not reported" : change(value, format);
  return (
    <div className="profile-table profile-history-table profile-memory-table">
      <table>
        <thead>
          <tr>
            <th scope="col">Run (oldest first)</th>
            {showCaptureTotals && <th scope="col">Startup → Shutdown</th>}
            <th scope="col">{showCaptureTotals ? "Heap change" : "Reported change"}</th>
            {signal && <th scope="col">{instanceLabel}</th>}
          </tr>
        </thead>
        <tbody>
          {runs.map((run, index) => {
            const delta = showCaptureTotals
              ? run.before_stop_bytes - run.baseline_bytes
              : signal?.delta_bytes_by_run[index];
            return (
              <tr key={run.run_id}>
                <th scope="row">
                  <HistoryRunLabel run={run} context={contextOf(run)} />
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
                <td>{reported(delta)}</td>
                {signal && (
                  <td>
                    {reported(signal.delta_instances_by_run[index], (value) =>
                      value.toLocaleString(),
                    )}
                  </td>
                )}
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

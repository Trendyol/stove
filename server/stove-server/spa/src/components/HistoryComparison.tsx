import { useQuery } from "@tanstack/react-query";
import { createContext, type ReactNode, useContext, useState } from "react";
import { SelectField } from "./SelectField";

type HistoryRun = { run_id: string; started_at: string };

export const historyRunNumber = (runs: HistoryRun[], runId: string) =>
  runs.findIndex((run) => run.run_id === runId) + 1;

const HistoryRuns = createContext<HistoryRun[]>([]);
const date = new Intl.DateTimeFormat(undefined, {
  month: "short",
  day: "numeric",
  hour: "numeric",
  minute: "2-digit",
});

export function HistoryRunLabel({
  run,
  context,
}: {
  run: HistoryRun & { status: string };
  /** Values that tell this run apart from the others, such as a branch or commit. */
  context?: string;
}) {
  const number = historyRunNumber(useContext(HistoryRuns), run.run_id);
  return (
    <details className="history-run-label">
      <summary title="Show run ID">
        <strong>Run {number}</strong> ·{" "}
        <time dateTime={run.started_at}>{date.format(new Date(run.started_at))}</time> ·{" "}
        {run.status.toLowerCase()}
        {context && (
          <span className="history-run-context">
            {" · "}
            {context}
          </span>
        )}
      </summary>
      <small className="profile-source">{run.run_id}</small>
    </details>
  );
}

export function HistoryComparison<S extends { runs: HistoryRun[] }>({
  series,
  seriesKey,
  queryKey,
  load,
  enabled,
  children,
}: {
  series: S;
  seriesKey: (series: S) => string;
  queryKey: readonly unknown[];
  load: (ids: string[], signal: AbortSignal) => Promise<{ series: S[] }>;
  enabled: boolean;
  children: (series: S) => ReactNode;
}) {
  const { runs } = series;
  const key = seriesKey(series);
  const [baseline, setBaseline] = useState("");
  const [target, setTarget] = useState("");
  const [includeIntermediate, setIncludeIntermediate] = useState(true);
  const first = baseline ? runs.findIndex((r) => r.run_id === baseline) : 0;
  const last = target ? runs.findIndex((r) => r.run_id === target) : runs.length - 1;
  const missing = first < 0 || last < first;
  const ids = runs
    .slice(first, last + 1)
    .filter((_, i) => includeIntermediate || i === 0 || i === last - first)
    .map((r) => r.run_id);
  const narrowed = ids.length !== runs.length;
  const query = useQuery({
    meta: { refresh: "live" },
    queryKey: [...queryKey, key, ids],
    queryFn: async ({ signal }) =>
      (await load(ids, signal)).series.find((candidate) => seriesKey(candidate) === key) ?? null,
    enabled: enabled && narrowed && !missing,
  });
  if (missing)
    return (
      <p role="status">
        A selected run is no longer in this history.{" "}
        <button
          type="button"
          className="profile-button"
          onClick={() => {
            setBaseline("");
            setTarget("");
          }}
        >
          Use available runs
        </button>
      </p>
    );
  const comparison = narrowed ? query.data : series;
  const options = runs.map((run, i) => ({
    value: run.run_id,
    label: `Run ${i + 1} · ${date.format(new Date(run.started_at))}`,
  }));
  let content: ReactNode;
  if (narrowed && query.isPending) content = <p role="status">Loading comparison…</p>;
  else if (narrowed && query.isError) content = <p role="alert">{query.error.message}</p>;
  else if (
    comparison &&
    (!narrowed ||
      (comparison.runs.length === ids.length &&
        comparison.runs.every((r, i) => ids[i] === r.run_id)))
  )
    content = children(comparison);
  else
    content = (
      <p>
        The selected runs are no longer available together. Use Refresh now to see the available
        runs.
      </p>
    );
  return (
    <HistoryRuns.Provider value={runs}>
      {runs.length >= 2 && (
        <div className="history-controls">
          <p className="history-selection" aria-live="polite">
            {includeIntermediate
              ? `Runs ${first + 1}–${last + 1}`
              : `Run ${first + 1} vs ${last + 1}`}
            <span> · {ids.length} runs</span>
          </p>
          <SelectField
            label="Baseline run"
            value={runs[first].run_id}
            options={options.map((o, i) => ({ ...o, disabled: i >= last }))}
            onChange={setBaseline}
          />
          <SelectField
            label="Target run"
            value={runs[last].run_id}
            options={options.map((o, i) => ({ ...o, disabled: i <= first }))}
            onChange={setTarget}
          />
          <label className="history-range-toggle">
            <input
              className="stove-switch"
              type="checkbox"
              role="switch"
              aria-checked={includeIntermediate}
              checked={includeIntermediate}
              onChange={(event) => setIncludeIntermediate(event.target.checked)}
            />
            Include intermediate runs
          </label>
        </div>
      )}
      {content}
    </HistoryRuns.Provider>
  );
}

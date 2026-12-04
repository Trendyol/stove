import { skipToken, useQuery } from "@tanstack/react-query";
import { useMemo, useState } from "react";
import { api } from "../api/client";
import type { components } from "../api/generated/schema";
import { applicationMetricsKeys } from "../api/query-keys";
import { type MetricFamily, parseApplicationMetrics } from "../utils/application-metrics";
import type { EvidenceLocation } from "../utils/location";
import { MetricDetails } from "./metrics/MetricDetails";
import { METRIC_PAGE_SIZE, MetricPageButton } from "./metrics/MetricPageButton";
import { SelectField } from "./SelectField";

type MetricFocus = NonNullable<EvidenceLocation["metrics"]>;

export function useApplicationMetrics(runId?: string) {
  return useQuery({
    meta: { refresh: "onFinish" },
    queryKey: applicationMetricsKeys.detail(runId),
    queryFn:
      runId === undefined ? skipToken : ({ signal }) => api.applicationMetrics(runId, signal),
  });
}

export function ApplicationMetricsPanel({
  capture,
  runId,
  focus,
}: {
  capture: components["schemas"]["MetricsCapture"];
  runId: string;
  focus?: MetricFocus;
}) {
  const scrape = capture.status === "captured" ? capture.scrape : null;
  const metrics = useMemo(
    () => (scrape === null ? null : parseApplicationMetrics(scrape)),
    [scrape],
  );

  return (
    <section className="application-metrics" aria-label="Application Metrics">
      <header>
        <h2>Application Metrics</h2>
        <p>
          {capture.status === "captured" ? "Captured before shutdown" : "Scrape failed"} ·{" "}
          <time dateTime={capture.captured_at}>
            {new Date(capture.captured_at).toLocaleString()}
          </time>
          {metrics && ` · ${metrics.families.length} families · ${metrics.seriesCount} series`}
        </p>
        {scrape !== null && (
          <button type="button" className="profile-button" onClick={() => downloadScrape(scrape)}>
            Download scrape
          </button>
        )}
      </header>
      {capture.status === "failed" && <p>{capture.error} Your test results are unchanged.</p>}
      {scrape !== null && !metrics && (
        <p>
          Stove couldn’t read this as Prometheus text. Download the scrape to see what the endpoint
          returned.
        </p>
      )}
      {metrics?.seriesCount === 0 && <p>The endpoint returned no metric samples.</p>}
      {metrics && metrics.families.length > 0 && (
        <MetricsBrowser families={metrics.families} runId={runId} focus={focus} />
      )}
    </section>
  );
}

function MetricsBrowser({
  families,
  runId,
  focus,
}: {
  families: MetricFamily[];
  runId: string;
  focus?: MetricFocus;
}) {
  const [search, setSearch] = useState("");
  const [type, setType] = useState("");
  const [limit, setLimit] = useState(METRIC_PAGE_SIZE);
  const [expanded, setExpanded] = useState(focus);

  const needle = search.trim().toLowerCase();
  const types = [...new Set(families.map((family) => family.type))].sort();
  const matching = families.filter(
    (family) => (!type || family.type === type) && matchesSearch(family, needle),
  );
  const visible = matching.filter(
    (family, index) => index < limit || family.name === expanded?.name,
  );

  function toggleFamily(name: string, open: boolean) {
    setExpanded((current) => {
      if (open) return current?.name === name ? current : { name, labels: "" };
      return current?.name === name ? undefined : current;
    });
  }

  return (
    <>
      <div className="application-metrics-filters">
        <label>
          Search metrics
          <input
            type="search"
            value={search}
            onChange={(event) => {
              setSearch(event.target.value);
              setLimit(METRIC_PAGE_SIZE);
            }}
            placeholder="Name, description, or label"
          />
        </label>
        <SelectField
          label="Metric type"
          value={type}
          options={[
            { value: "", label: "All types" },
            ...types.map((value) => ({ value, label: value })),
          ]}
          onChange={(value) => {
            setType(value);
            setLimit(METRIC_PAGE_SIZE);
          }}
        />
      </div>
      {!matching.length && <p>No metrics match your filters.</p>}
      {visible.map((family) => (
        <details
          key={family.name}
          open={expanded?.name === family.name}
          onToggle={(event) => toggleFamily(family.name, event.currentTarget.open)}
        >
          <summary>
            <strong>{family.name}</strong>{" "}
            <span>
              {family.type} · {family.series.length} series
            </span>
          </summary>
          {expanded?.name === family.name && (
            <MetricDetails
              family={family}
              runId={runId}
              labelFilter={expanded.labels}
              onLabelFilterChange={(labels) => setExpanded({ name: family.name, labels })}
            />
          )}
        </details>
      ))}
      <MetricPageButton
        unit="metrics"
        remaining={matching.length - visible.length}
        onClick={() => setLimit(limit + METRIC_PAGE_SIZE)}
      />
    </>
  );
}

function matchesSearch(family: MetricFamily, needle: string) {
  return (
    !needle ||
    family.name.toLowerCase().includes(needle) ||
    family.help.toLowerCase().includes(needle) ||
    family.series.some(({ labels }) => labels.toLowerCase().includes(needle))
  );
}

function downloadScrape(scrape: string) {
  const url = URL.createObjectURL(new Blob([scrape], { type: "text/plain;charset=utf-8" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = "application-metrics.prom";
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

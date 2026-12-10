import { useQuery } from "@tanstack/react-query";
import { useRef } from "react";
import { api } from "../../api/client";
import { heapKeys } from "../../api/query-keys";
import type { Finding, HeapHolder, HeapReport, ProfileReport } from "../../api/types";
import { matchesPackage, type PackageFilter } from "../../utils/package-focus";
import { Findings } from "../Findings";
import { ProfileStat } from "../profiles/ProfileStat";
import { bytes, change, heapSourceLabels } from "./format";
import { HeapRetentionEvidence } from "./HeapRetentionEvidence";

export function RunHeapPanel({
  runId,
  live = false,
  filter = { prefixes: [], exclude: false },
}: {
  runId: string;
  live?: boolean;
  filter?: PackageFilter;
}) {
  const query = useQuery({
    meta: { refresh: live ? "live" : "manual" },
    queryKey: heapKeys.detail(runId),
    queryFn: ({ signal }) => api.heapDiagnostics(runId, signal),
  });
  const data = query.data;
  const report = data?.report;
  const missingCapture = query.isSuccess && !report;
  // Retained objects are joined to the methods their holding classes show in this run's profiles.
  // The query shares its cache with the run's profile view and runs only once a capture exists.
  const profiles = useQuery({
    queryKey: ["profiles", runId, ""],
    queryFn: ({ signal }) => api.profiles(runId, new URLSearchParams(), signal),
    enabled: (report?.retention?.objects.length ?? 0) > 0,
  });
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
        {data && report && (
          <HeapComparison
            filter={filter}
            findings={data.findings}
            holders={data.holders}
            profiles={profiles.data}
            report={report}
            interpretation={data.interpretation}
          />
        )}
      </div>
    </section>
  );
}

function HeapComparison({
  filter,
  findings,
  holders,
  profiles,
  report,
  interpretation,
}: {
  report: HeapReport;
  filter: PackageFilter;
  findings: Finding[];
  holders: HeapHolder[];
  profiles: ProfileReport | undefined;
  interpretation: string;
}) {
  const retainers = useRef<HTMLHeadingElement>(null);
  const { baseline, before_stop: beforeStop } = report;
  const objects = report.source === "go_pprof" ? "estimated objects" : "objects";
  const delta = beforeStop.total_bytes - baseline.total_bytes;
  return (
    <>
      <div className="profile-summary">
        <ProfileStat label="At startup" value={bytes(baseline.total_bytes)}>
          {baseline.total_instances.toLocaleString()} {objects}
        </ProfileStat>
        <ProfileStat label="Before shutdown" value={bytes(beforeStop.total_bytes)}>
          {beforeStop.total_instances.toLocaleString()} {objects}
        </ProfileStat>
        <ProfileStat label="Change" value={change(delta)}>
          {change(beforeStop.total_instances - baseline.total_instances, (n) => n.toLocaleString())}{" "}
          {objects}
        </ProfileStat>
      </div>
      {report.retention?.status === "completed" && (
        <button
          type="button"
          className="profile-button"
          onClick={() => {
            retainers.current?.focus({ preventScroll: true });
            retainers.current?.scrollIntoView?.({ block: "start" });
          }}
        >
          View shutdown dominators
        </button>
      )}
      <details className="profile-capture-notes">
        <summary>Capture details</summary>
        <p className="profile-trend-rule">
          {report.runtime} · Captures took {baseline.capture_ms.toLocaleString()} ms and{" "}
          {beforeStop.capture_ms.toLocaleString()} ms.
        </p>
        <p>{interpretation}</p>
      </details>
      <Findings findings={findings} title="Reading this capture" />
      {filter.prefixes.length > 0 && (
        <p>
          Filtering reported classes and allocation sites by package. Heap totals above cover the
          entire process.
        </p>
      )}
      <HeapChangesTable filter={filter} holders={holders} report={report} />
      {report.classes_truncated && (
        <p className="profile-trend-rule">
          Some changes could not be attributed or did not fit in the report.
        </p>
      )}
      {report.retention ? (
        <HeapRetentionEvidence
          retention={report.retention}
          filter={filter}
          profiles={profiles}
          headingRef={retainers}
        />
      ) : (
        report.source !== "go_pprof" && (
          <p>
            To see heap dominators and paths to GC roots, enable <code>retainedObjects = true</code>{" "}
            and rerun.
          </p>
        )
      )}
    </>
  );
}

/** The reported object that keeps a growing class alive, and the field that holds that object. */
function keptAliveBy(holders: HeapHolder[], className: string): string {
  return (
    holders
      .filter((holder) => holder.class_name === className)
      .map((holder) =>
        holder.held_by
          ? `${holder.holder_class}, held by ${[
              holder.held_by.class_name,
              holder.held_by.field_name,
            ]
              .filter(Boolean)
              .join(".")}`
          : holder.holder_class,
      )
      .join("; ") || "Not reported"
  );
}

function HeapChangesTable({
  filter,
  holders,
  report,
}: {
  filter: PackageFilter;
  holders: HeapHolder[];
  report: HeapReport;
}) {
  const sampled = report.source === "go_pprof";
  const rowLabel = sampled ? "Allocation site" : "Class";
  const rows = report.classes.filter((row) => matchesPackage(filter, row.name));
  if (!rows.length && filter.prefixes.length)
    return <p>No reported {rowLabel.toLowerCase()} changes match this scope.</p>;
  if (rows.length === 0) return <p>No {rowLabel.toLowerCase()} changes reported.</p>;
  const linked = holders.length > 0;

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
            {linked && <th scope="col">Kept alive by</th>}
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => (
            <tr key={row.name}>
              <td>
                <code>{row.name}</code>
              </td>
              <td>{change(row.delta_bytes)}</td>
              <td>{change(row.delta_instances, (value) => value.toLocaleString())}</td>
              {linked && <td>{keptAliveBy(holders, row.name)}</td>}
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}

import type { Ref } from "react";
import type { HeapReport, ProfileReport } from "../../api/types";
import { matchesPackage, type PackageFilter } from "../../utils/package-focus";
import { bytes } from "./format";
import { type RelatedFrame, relatedFrames } from "./related";

type HeapRetention = NonNullable<HeapReport["retention"]>;
const retentionFailure: Record<Exclude<HeapRetention["status"], "completed">, string> = {
  capture_failed: "The JVM could not write the shutdown heap dump.",
  analysis_failed: "The shutdown heap dump could not be analyzed.",
  analysis_timed_out: "Analysis of the shutdown heap dump timed out.",
};

export function HeapRetentionEvidence({
  headingRef,
  retention,
  filter,
  profiles,
}: {
  headingRef: Ref<HTMLHeadingElement>;
  retention: HeapRetention;
  filter: PackageFilter;
  /** The run's whole profile report, used to name sampled methods of the classes on root paths. */
  profiles?: ProfileReport;
}) {
  const objects = retention.objects
    .filter((o) =>
      matchesPackage(filter, o.class_name, ...o.path_to_root.map((hop) => hop.class_name)),
    )
    .sort((a, b) => b.retained_bytes - a.retained_bytes);
  return (
    <section className="profile-memory-retention" aria-label="Retained objects at shutdown">
      <h3 tabIndex={-1} ref={headingRef}>
        Heap dominators at shutdown
      </h3>
      <p className="profile-trend-rule">
        Dump capture: {retention.capture_ms.toLocaleString()} ms
        {retention.status !== "capture_failed" &&
          ` · Analysis: ${retention.analysis_ms.toLocaleString()} ms`}
      </p>
      {retention.status === "completed" ? (
        <>
          <p>
            These objects have the largest retained heaps. An object dominates another when every
            path from a GC root to the second object passes through the first. Retained sizes can
            overlap; do not add them.
            {!filter.exclude &&
              filter.prefixes.length > 0 &&
              " Showing objects whose class or displayed path to a GC root matches your packages."}
            {filter.exclude &&
              " Showing objects with no application class in the object or its displayed path."}
          </p>
          {objects.map((object, rank) => (
            <RetainedObjectDetails
              key={rank}
              object={object}
              related={
                profiles
                  ? relatedFrames(
                      object.path_to_root.map((hop) => hop.class_name),
                      profiles,
                    )
                  : []
              }
            />
          ))}
          {objects.length === 0 && (
            <p>
              {filter.prefixes.length
                ? "No reported objects or root paths match this scope."
                : "No retained objects reported."}
            </p>
          )}
        </>
      ) : (
        <p>{retentionFailure[retention.status]}</p>
      )}
    </section>
  );
}

function RetainedObjectDetails({
  object,
  related,
}: {
  object: HeapRetention["objects"][number];
  related: RelatedFrame[];
}) {
  const path = object.path_to_root;
  const owner = path[0];
  return (
    <details className="profile-memory-details">
      <summary>
        <span className="retained-object">
          <code>{object.class_name}</code>
          <span>
            <strong>{bytes(object.retained_bytes)}</strong> retained
          </span>
        </span>
        {owner && (
          <small className="retaining-field">
            Held by{" "}
            <code>
              {owner.class_name}
              {owner.field_name && `.${owner.field_name}`}
            </code>
          </small>
        )}
      </summary>
      <div className="profile-memory-root-path">
        <p>
          {bytes(object.shallow_bytes)} in this object ·{" "}
          <strong>
            {bytes(object.retained_bytes - object.shallow_bytes)} in other objects kept alive
            exclusively through it
          </strong>
        </p>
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
        {related.length > 0 && (
          <>
            <p>
              Methods of these classes that this run&apos;s profiles sampled. A hot method shows
              where time or allocations went, not that it caused the retention:
            </p>
            <ul>
              {related.map((sample) => (
                <li key={`${sample.metric}:${sample.frame.name}:${sample.frame.line}`}>
                  <code>{sample.frame.name}</code> · {sample.label} ·{" "}
                  {sample.self_percent.toFixed(1)}% of self
                </li>
              ))}
            </ul>
          </>
        )}
        {object.retained_classes.length > 0 && (
          <>
            <p>Growing classes it keeps alive:</p>
            <ul>
              {object.retained_classes.map((kept) => (
                <li key={kept.class_name}>
                  <code>{kept.class_name}</code> · {bytes(kept.bytes)}
                  {kept.partial ? " at least" : ""} in {kept.instances.toLocaleString()}{" "}
                  {kept.instances === 1 ? "instance" : "instances"}
                </li>
              ))}
            </ul>
          </>
        )}
        <p>GC root: {object.root_kind ?? "Not reached in the displayed path"}</p>
      </div>
    </details>
  );
}

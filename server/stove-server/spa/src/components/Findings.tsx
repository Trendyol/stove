import type { Finding } from "../api/types";
import { findingTitle, isCaution } from "../utils/findings";
import { Icon } from "./Icon";

/** Evidence-based observations with a next step. They are leads; none declares a cause. */
export function Findings({ title, findings }: { title: string; findings: Finding[] }) {
  if (findings.length === 0) return null;
  return (
    <div className="profile-insights">
      <h2>{title}</h2>
      {findings.map((finding, index) => (
        <article key={`${finding.kind}:${index}`}>
          <Icon name={isCaution(finding.kind) ? "warning" : "activity"} />
          <div>
            <strong>{findingTitle(finding.kind)}</strong>
            <p>{finding.evidence}</p>
            <p className="profile-muted">{finding.suggestion}</p>
          </div>
        </article>
      ))}
    </div>
  );
}

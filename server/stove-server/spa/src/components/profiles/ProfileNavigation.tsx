import type { ReactNode } from "react";

export type ProfileEvidence = "profiles" | "memory" | "metrics";

export function ProfileNavigation({
  scope,
  evidence,
  showMetrics,
  onScopeChange,
  onEvidenceChange,
}: {
  scope: "run" | "history";
  evidence: ProfileEvidence;
  showMetrics: boolean;
  onScopeChange: (scope: "run" | "history") => void;
  onEvidenceChange: (evidence: ProfileEvidence) => void;
}) {
  return (
    <div className="profile-navigation">
      <fieldset className="profile-view-switch">
        <legend className="sr-only">Run scope</legend>
        <ProfileViewButton active={scope === "run"} onClick={() => onScopeChange("run")}>
          This run
        </ProfileViewButton>
        <ProfileViewButton
          active={scope === "history"}
          onClick={() => {
            if (evidence === "metrics") onEvidenceChange("profiles");
            onScopeChange("history");
          }}
        >
          Run history
        </ProfileViewButton>
      </fieldset>
      <fieldset className="profile-view-switch profile-evidence-switch">
        <legend className="sr-only">Evidence type</legend>
        <ProfileViewButton
          active={evidence === "profiles"}
          onClick={() => onEvidenceChange("profiles")}
        >
          Profiles
        </ProfileViewButton>
        <ProfileViewButton
          active={evidence === "memory"}
          onClick={() => onEvidenceChange("memory")}
        >
          Memory
        </ProfileViewButton>
        {showMetrics && (
          <ProfileViewButton
            active={evidence === "metrics"}
            onClick={() => onEvidenceChange("metrics")}
          >
            Application Metrics
          </ProfileViewButton>
        )}
      </fieldset>
    </div>
  );
}

function ProfileViewButton({
  active,
  onClick,
  children,
}: {
  active: boolean;
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <button type="button" className="profile-button" aria-pressed={active} onClick={onClick}>
      {children}
    </button>
  );
}

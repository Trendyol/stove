import type { AppSummary } from "../../api/types";
import { SelectField } from "../../components/SelectField";

interface AppPickerProps {
  onOpen?: () => void;
  apps: AppSummary[];
  mismatchedApps: string[];
  selectedApp: string | undefined;
  onSelectApp: (name: string) => void;
}

export function AppPicker({
  apps,
  mismatchedApps,
  selectedApp,
  onSelectApp,
  onOpen,
}: AppPickerProps) {
  const mismatchedAppSet = new Set(mismatchedApps);
  const selectedAppSummary = apps.find((app) => app.app_name === selectedApp);

  return (
    <div className="stove-app-picker">
      <SelectField
        onOpen={onOpen}
        label="Application"
        value={selectedApp ?? ""}
        options={apps.map((app) => ({
          value: app.app_name,
          label: app.app_name + (mismatchedAppSet.has(app.app_name) ? " [mismatch]" : ""),
        }))}
        disabled={!apps.length}
        placeholder={apps.length ? undefined : "No applications"}
        onChange={onSelectApp}
      />
      {selectedAppSummary ? (
        <p
          className="stove-app-version"
          title="Exact Stove version that produced this app's latest run"
        >
          Stove {selectedAppSummary.stove_version ?? "version not reported"}
        </p>
      ) : null}
    </div>
  );
}

import { useId, useState } from "react";
import { SelectField } from "./SelectField";

type Group = "all" | "application" | "outside" | "dependency";
const prefixField = (group: Group) => (group === "dependency" ? "dependency" : "application");
type PackageSettings = { group: Group; application: string; dependency: string };
const empty: PackageSettings = { group: "all", application: "", dependency: "" };
const packageList = (value: string) =>
  value
    .split(",")
    .map((p) => p.trim())
    .filter(Boolean);
const key = (app: string) => `stove-profile-packages:${app}`;

export function usePackageFocus(app: string) {
  const [settings, setSettings] = useState<PackageSettings>(() => {
    try {
      const s = JSON.parse(localStorage.getItem(key(app)) ?? "null");
      if (
        s &&
        ["all", "application", "outside", "dependency"].includes(s.group) &&
        typeof s.application === "string" &&
        typeof s.dependency === "string"
      )
        return s;
    } catch {
      /* Storage can be unavailable in private browsing. */
    }
    return empty;
  });
  const apply = (next: PackageSettings) => {
    setSettings(next);
    try {
      localStorage.setItem(key(app), JSON.stringify(next));
    } catch {
      /* Session state still works. */
    }
  };
  return {
    settings,
    apply,
    filter: {
      prefixes: settings.group === "all" ? [] : packageList(settings[prefixField(settings.group)]),
      exclude: settings.group === "outside",
    },
  };
}

export function PackageFocus({
  settings,
  apply,
}: Pick<ReturnType<typeof usePackageFocus>, "settings" | "apply">) {
  const [draft, setDraft] = useState(settings);
  const [error, setError] = useState("");
  const errorId = useId();
  const group = draft.group;
  const dirty =
    group !== settings.group ||
    (group !== "all" && draft[prefixField(group)] !== settings[prefixField(group)]);
  return (
    <form
      className="package-focus"
      data-has-prefix={group !== "all"}
      onSubmit={(e) => {
        e.preventDefault();
        if (group !== "all") {
          const prefixes = packageList(draft[prefixField(group)]);
          if (
            prefixes.length === 0 ||
            prefixes.length > 16 ||
            new TextEncoder().encode(prefixes.join(",")).length > 2048
          ) {
            setError("Enter 1 to 16 comma-separated prefixes, up to 2048 bytes in total.");
            return;
          }
        }
        setError("");
        apply(draft);
      }}
    >
      <SelectField
        label="Code scope"
        value={group}
        options={[
          { value: "all", label: "All code" },
          { value: "application", label: "Application packages" },
          { value: "outside", label: "Outside application (includes runtime)" },
          { value: "dependency", label: "Dependency packages" },
        ]}
        onChange={(value) => {
          const next = { ...draft, group: value as Group };
          setDraft(next);
          if (next.group === "all") apply(next);
          setError("");
        }}
      />
      {group !== "all" && (
        <label>
          {group !== "dependency" ? "Application" : "Dependency"} package prefixes
          <input
            type="text"
            aria-invalid={!!error}
            aria-describedby={error ? errorId : undefined}
            placeholder={
              group !== "dependency"
                ? "com.example.app, github.com/org/app"
                : "org.hibernate, github.com/org/library"
            }
            value={draft[prefixField(group)]}
            onChange={(e) => {
              setDraft({ ...draft, [prefixField(group)]: e.target.value });
              setError("");
            }}
          />
        </label>
      )}
      {group !== "all" && (
        <button className="profile-button" type="submit">
          Apply scope
        </button>
      )}
      {error && (
        <span id={errorId} role="alert">
          {error}
        </span>
      )}
      <small className={dirty ? undefined : "sr-only"} aria-live="polite">
        Showing {settings.group === "outside" && "code outside "}
        {settings.group === "all" ? "all code" : settings[prefixField(settings.group)]}
      </small>
    </form>
  );
}

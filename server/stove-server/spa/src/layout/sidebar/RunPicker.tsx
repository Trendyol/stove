import type { Run, RunMetadataFacet } from "../../api/types";
import { LoadMoreButton } from "../../components/LoadMoreButton";
import { SelectField } from "../../components/SelectField";
import { formatTimestamp } from "../../utils/format";
import type { MetadataFilter } from "../../utils/metadata-filter";
import { MetadataFilters } from "./MetadataFilters";

export interface RunPickerFeedback {
  pageError: Error | null;
  metadataError: Error | null;
  metadataLoading: boolean;
  retryMetadata: () => void;
}

interface RunPickerProps {
  onOpen?: () => void;
  feedback?: RunPickerFeedback;
  runs: Run[];
  metadataOptions: RunMetadataFacet[];
  hasOlderRuns: boolean;
  loadingOlderRuns: boolean;
  onLoadOlderRuns: () => void;
  selectedRunId: string | undefined;
  onSelectRun: (runId: string) => void;
  metadataFilter: MetadataFilter;
  onMetadataFilterChange: (metadata: MetadataFilter) => void;
}

export function RunPicker({
  runs,
  feedback,
  metadataOptions,
  hasOlderRuns,
  loadingOlderRuns,
  onLoadOlderRuns,
  selectedRunId,
  onSelectRun,
  onOpen,
  metadataFilter,
  onMetadataFilterChange,
}: RunPickerProps) {
  const loadLabel = feedback?.pageError ? "Retry older runs" : "Load older runs";
  return (
    <section className="stove-run-picker" aria-label="Run selection">
      <RunSelect
        onOpen={onOpen}
        runs={runs}
        selectedRunId={selectedRunId}
        onSelectRun={onSelectRun}
      />
      {feedback?.pageError && (
        <p role="alert">Could not load older runs: {feedback.pageError.message}</p>
      )}
      {hasOlderRuns && (
        <LoadMoreButton
          label={loadLabel}
          loadingLabel="Loading runs…"
          busy={loadingOlderRuns}
          onClick={onLoadOlderRuns}
        />
      )}
      {feedback?.metadataError && (
        <div role="alert">
          Could not load metadata: {feedback.metadataError.message}
          <button
            type="button"
            disabled={feedback.metadataLoading}
            onClick={feedback.retryMetadata}
          >
            Retry metadata
          </button>
        </div>
      )}
      <MetadataFilters
        options={metadataOptions}
        visibleRunCount={runs.length}
        value={metadataFilter}
        onChange={onMetadataFilterChange}
      />
    </section>
  );
}

function RunSelect({
  runs,
  selectedRunId,
  onSelectRun,
  onOpen,
}: Pick<RunPickerProps, "runs" | "selectedRunId" | "onSelectRun" | "onOpen">) {
  return (
    <>
      <div className="stove-sidebar-section-label">
        <span>Runs</span>
        <span>{runs.length}</span>
      </div>
      <SelectField
        onOpen={onOpen}
        label="Run"
        hideLabel
        value={selectedRunId ?? ""}
        disabled={!runs.length}
        placeholder={runs.length ? undefined : "No matching runs"}
        onChange={onSelectRun}
        options={runs.map((run, index) => ({
          value: run.id,
          label: `${index === 0 ? "Latest · " : ""}${new Date(run.started_at).toLocaleDateString(undefined, { month: "short", day: "numeric" })} · ${formatTimestamp(run.started_at).slice(0, 5)} · ${run.status.toLowerCase()}`,
        }))}
      />
    </>
  );
}

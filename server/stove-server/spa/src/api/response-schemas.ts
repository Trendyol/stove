import { isRetentionPolicy } from "../utils/retention";
import { payloadSchemas } from "./live-schemas";
import type {
  AdminStatus,
  AgentSetupProvider,
  AgentSetupResponse,
  AgentSetupScope,
  AppSummary,
  DatabaseColumn,
  DatabaseQueryResult,
  DatabaseSchema,
  DatabaseTable,
  Entry,
  EvidenceCounts,
  EvidenceTarget,
  FocusedEvidence,
  HealthCheck,
  HealthResponse,
  HeapDiagnostics,
  HeapReport,
  HeapTrendReport,
  HeapTrendSeries,
  McpMeta,
  MetaResponse,
  MockInteraction,
  MockWarning,
  ProfileReport,
  ProfileSeries,
  ProfileTrendReport,
  ProfileTrendSeries,
  PurgePreview,
  PurgeResult,
  RunMetadataFacet,
  RunPage,
  Snapshot,
  Span,
  TestPage,
  TopFilterCatalog,
  TopFilterSettings,
  TopFilterValue,
} from "./types";
import {
  arrayOf,
  isBoolean,
  isNullableString,
  isNumber,
  isRecord,
  isRunStatus,
  isString,
  isStringArray,
  isStringRecord,
  nullable,
  object,
} from "./validation";

export const isAppSummary = object<AppSummary>({
  app_name: isString,
  latest_run_id: isString,
  latest_run_started_at: isString,
  latest_status: isRunStatus,
  stove_version: isNullableString,
  metadata: isStringRecord,
});

export const isRunMetadataFacet = object<RunMetadataFacet>({
  key: isString,
  values: arrayOf(object({ value: isString, count: isNumber })),
});

export const isTopFilterSettings = object<TopFilterSettings>({ metadata_key: isNullableString });
export const isTopFilterCatalog = object<TopFilterCatalog>({
  settings: isTopFilterSettings,
  available_keys: isStringArray,
  values: arrayOf(object<TopFilterValue>({ value: isString, apps: arrayOf(isAppSummary) })),
});

const isMcpMeta = object<McpMeta>({
  enabled: isBoolean,
  endpoint: isString,
  scope: isString,
  transport: isString,
});

export const isMetaResponse = object<MetaResponse>({
  stove_server_version: isString,
  mcp: isMcpMeta,
});

const isHealthCheck = object<HealthCheck>({
  name: isString,
  healthy: isBoolean,
  message: isString,
});

export const isHealthResponse = object<HealthResponse>({
  healthy: isBoolean,
  stove_server_version: isString,
  backend: isString,
  checked_at: isString,
  checks: arrayOf(isHealthCheck),
});

import { isRun, isTest } from "./run-schemas";

export { isRun, isTest } from "./run-schemas";
export const isRunPage = object<RunPage>({ runs: arrayOf(isRun), next_cursor: isNullableString });

const isEvidenceCounts = object<EvidenceCounts>({
  tests: isNumber,
  entries: isNumber,
  spans: isNumber,
  snapshots: isNumber,
  mock_interactions: isNumber,
  mock_warnings: isNumber,
});

export const isAdminStatus = object<AdminStatus>({
  backend: isString,
  retention: isRetentionPolicy,
  run_idle_timeout_seconds: isNumber,
  runs: isNumber,
  running_runs: isNumber,
  evidence: isEvidenceCounts,
});

export const isPurgePreview = object<PurgePreview>({
  run_ids: isStringArray,
  run_count: isNumber,
  evidence: isEvidenceCounts,
});

export const isPurgeResult = object<PurgeResult>({
  purged_run_ids: isStringArray,
  purged_runs: isNumber,
  evidence: isEvidenceCounts,
});

const isDatabaseColumn = object<DatabaseColumn>({
  name: isString,
  data_type: isString,
  nullable: isBoolean,
  primary_key: isBoolean,
});

const isDatabaseTable = object<DatabaseTable>({
  name: isString,
  columns: arrayOf(isDatabaseColumn),
});

export const isDatabaseSchema = object<DatabaseSchema>({
  backend: isString,
  tables: arrayOf(isDatabaseTable),
});

export const isDatabaseQueryResult = object<DatabaseQueryResult>({
  columns: isStringArray,
  rows: arrayOf(arrayOf(isNullableString)),
  affected_rows: isNumber,
  truncated: isBoolean,
});

export const isEntry = object<Entry>({ ...payloadSchemas.entry_recorded, run_id: isString });
const { test_id: _testId, ...spanFields } = payloadSchemas.span_recorded;
export const isSpan = object<Span>({ ...spanFields, run_id: isString });
export const isSnapshot = object<Snapshot>({ ...payloadSchemas.snapshot, run_id: isString });
export const isMockInteraction = object<MockInteraction>({
  ...payloadSchemas.mock_interaction,
  run_id: isString,
});
export const isMockWarning = object<MockWarning>({
  ...payloadSchemas.mock_warning,
  run_id: isString,
});

const isEvidenceTarget = (value: unknown): value is EvidenceTarget => {
  if (!isRecord(value)) return false;
  switch (value.kind) {
    case "entry":
      return isEntry(value.value);
    case "span":
      return isSpan(value.value);
    case "snapshot":
      return isSnapshot(value.value);
    case "interaction":
      return isMockInteraction(value.value);
    case "warning":
      return isMockWarning(value.value);
    default:
      return false;
  }
};
export const isFocusedEvidence = object<FocusedEvidence>({
  target: isEvidenceTarget,
  entries: arrayOf(isEntry),
  spans: arrayOf(isSpan),
  interactions: arrayOf(isMockInteraction),
  warnings: arrayOf(isMockWarning),
  has_more_before: isBoolean,
  has_more_after: isBoolean,
  context_limit: isNumber,
});

const isAgentSetupScope = object<AgentSetupScope>({
  command: isString,
  skill_path: isString,
  config_path: isString,
  configuration: isString,
});
const isAgentSetupProvider = object<AgentSetupProvider>({
  id: isString,
  label: isString,
  note: isString,
  install_link: isNullableString,
  project: isAgentSetupScope,
  global: isAgentSetupScope,
});
export const isAgentSetupResponse = object<AgentSetupResponse>({
  endpoint: isString,
  providers: arrayOf(isAgentSetupProvider),
});

const isProfileFrame = object<ProfileSeries["hotspots"][number]["frame"]>({
  name: isString,
  file: isString,
  line: isNumber,
});
const isProfileSeries = object<ProfileSeries>({
  service: isString,
  metric: isString,
  unit: isString,
  total: isNumber,
  sample_records: isNumber,
  from_ms: isNumber,
  until_ms: isNumber,
  sample_rates: arrayOf(isNumber),
  profile_ids: isStringArray,
  hotspots: arrayOf(
    object<ProfileSeries["hotspots"][number]>({
      frame: isProfileFrame,
      self_value: isNumber,
      inclusive_value: isNumber,
      self_percent: isNumber,
    }),
  ),
  stacks: arrayOf(
    object<ProfileSeries["stacks"][number]>({ frames: arrayOf(isProfileFrame), value: isNumber }),
  ),
  omitted_stack_value: isNumber,
  findings: arrayOf(
    object<ProfileSeries["findings"][number]>({
      kind: isString,
      evidence: isString,
      suggestion: isString,
    }),
  ),
});
export const isProfileReport = object<ProfileReport>({
  run_id: isString,
  app_name: isString,
  series: arrayOf(isProfileSeries),
  truncated: isBoolean,
  interpretation: isString,
});

const isProfileTrendSeries = object<ProfileTrendSeries>({
  service: isString,
  metric: isString,
  unit: isString,
  runs: arrayOf(
    object({
      run_id: isString,
      started_at: isString,
      status: isRunStatus,
      total: isNumber,
      sample_records: isNumber,
    }),
  ),
  bottlenecks: arrayOf(
    object({
      method: isString,
      file: isString,
      hot_runs: isNumber,
      median_self_percent: isNumber,
      change_percentage_points: isNumber,
      self_percent_by_run: arrayOf(isNumber),
    }),
  ),
});

export const isProfileTrendReport = object<ProfileTrendReport>({
  app_name: isString,
  runs_considered: isNumber,
  run_limit: isNumber,
  hotspot_threshold_percent: isNumber,
  min_sample_records: isNumber,
  series: arrayOf(
    (value): value is ProfileTrendSeries =>
      isProfileTrendSeries(value) &&
      value.bottlenecks.every((signal) => signal.self_percent_by_run.length === value.runs.length),
  ),
  truncated: isBoolean,
  interpretation: isString,
});

const isHeapSample = object<HeapReport["baseline"]>({
  captured_at: isString,
  capture_ms: isNumber,
  total_bytes: isNumber,
  total_instances: isNumber,
});

const isHeapSource = (value: unknown): value is HeapReport["source"] =>
  value === "test_jvm" || value === "application_hprof" || value === "go_pprof";

type HeapRetention = NonNullable<HeapReport["retention"]>;
const isHeapRetention = object<HeapRetention>({
  status: (value): value is HeapRetention["status"] =>
    value === "completed" ||
    value === "capture_failed" ||
    value === "analysis_failed" ||
    value === "analysis_timed_out",
  capture_ms: isNumber,
  analysis_ms: isNumber,
  objects: arrayOf(
    object({
      class_name: isString,
      shallow_bytes: isNumber,
      retained_bytes: isNumber,
      root_kind: isNullableString,
      path_to_root: arrayOf(object({ class_name: isString, field_name: isNullableString })),
    }),
  ),
});

export const isHeapDiagnostics = object<HeapDiagnostics>({
  run_id: isString,
  interpretation: isString,
  report: nullable(
    object<HeapReport>({
      source: isHeapSource,
      runtime: isString,
      baseline: isHeapSample,
      before_stop: isHeapSample,
      classes: arrayOf(
        object({ name: isString, delta_bytes: isNumber, delta_instances: isNumber }),
      ),
      classes_truncated: isBoolean,
      retention: nullable(isHeapRetention),
    }),
  ),
});

const isHeapTrendSeries = object<HeapTrendSeries>({
  source: isHeapSource,
  runtime: isString,
  runs: arrayOf(
    object({
      run_id: isString,
      started_at: isString,
      status: isRunStatus,
      baseline_bytes: isNumber,
      before_stop_bytes: isNumber,
      largest_retainers: nullable(
        (v): v is Record<string, number> => isRecord(v) && Object.values(v).every(isNumber),
      ),
      classes_truncated: isBoolean,
    }),
  ),
  signals: arrayOf(
    object({
      class_name: isString,
      growing_runs: isNumber,
      delta_bytes_by_run: arrayOf(nullable(isNumber)),
    }),
  ),
  signals_truncated: isBoolean,
});

export const isHeapTrendReport = object<HeapTrendReport>({
  app_name: isString,
  run_limit: isNumber,
  min_growth_bytes: isNumber,
  more_runs: isBoolean,
  interpretation: isString,
  series: arrayOf(
    (value): value is HeapTrendSeries =>
      isHeapTrendSeries(value) &&
      value.signals.every((signal) => signal.delta_bytes_by_run.length === value.runs.length),
  ),
});

export const isTestPage = object<TestPage>({
  tests: arrayOf(isTest),
  next_cursor: isNullableString,
  total: isNumber,
  remaining: isNumber,
  summary: object<TestPage["summary"]>({
    total: isNumber,
    passed: isNumber,
    failed: isNumber,
    running: isNumber,
  }),
});

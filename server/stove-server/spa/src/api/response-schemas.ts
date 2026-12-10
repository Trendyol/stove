import { isRetentionPolicy } from "../utils/retention";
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
  Finding,
  FocusedEvidence,
  HealthCheck,
  HealthResponse,
  HeapDiagnostics,
  HeapGrowthPattern,
  HeapHolder,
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
  isNullableNumber,
  isNullableString,
  isNumber,
  isRecord,
  isRunStatus,
  isSpanStatus,
  isStatus,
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

export const isEntry = object<Entry>({
  run_id: isString,
  id: isNumber,
  test_id: isString,
  timestamp: isString,
  system: isString,
  action: isString,
  result: isStatus,
  input: isNullableString,
  output: isNullableString,
  metadata: isNullableString,
  expected: isNullableString,
  actual: isNullableString,
  error: isNullableString,
  trace_id: isNullableString,
  assertion_id: isString,
  attempt_count: isNumber,
  failure_count: isNumber,
});
export const isSpan = object<Span>({
  run_id: isString,
  id: isNumber,
  trace_id: isString,
  span_id: isString,
  parent_span_id: isNullableString,
  operation_name: isString,
  service_name: isString,
  start_time_nanos: isNumber,
  end_time_nanos: isNumber,
  status: isSpanStatus,
  attributes: isNullableString,
  exception_type: isNullableString,
  exception_message: isNullableString,
  exception_stack_trace: isNullableString,
});
export const isSnapshot = object<Snapshot>({
  run_id: isString,
  id: isNumber,
  test_id: isString,
  system: isString,
  state_json: isString,
  summary: isString,
  captured_at: isNullableString,
  trigger: isString,
});
export const isMockInteraction = object<MockInteraction>({
  run_id: isString,
  id: isNumber,
  test_id: isNullableString,
  timestamp: isString,
  system: isString,
  protocol: isString,
  method: isString,
  target: isString,
  matched: isBoolean,
  stub_id: isNullableString,
  attribution: isString,
  request_body: isNullableString,
  request_body_truncated: isBoolean,
  response_body: isNullableString,
  response_body_truncated: isBoolean,
  status: isString,
  latency_ms: isNullableNumber,
  near_misses: isStringArray,
  trace_id: isNullableString,
  scenario_name: isNullableString,
  scenario_state: isNullableString,
  next_scenario_state: isNullableString,
  configured_delay_ms: isNullableNumber,
  fault: isNullableString,
  client_deadline_ms: isNullableNumber,
});
export const isMockWarning = object<MockWarning>({
  run_id: isString,
  id: isNumber,
  test_id: isNullableString,
  timestamp: isString,
  system: isString,
  kind: isString,
  message: isString,
  stub_id: isNullableString,
  target: isNullableString,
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

/** Reading aids shared by profile and heap reports. */
export const isFinding = object<Finding>({
  kind: isString,
  evidence: isString,
  suggestion: isString,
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
  findings: arrayOf(isFinding),
  survival: nullable(
    object<NonNullable<ProfileSeries["survival"]>>({
      surviving_metric: isString,
      unit: isString,
      surviving_total: isNumber,
      sites: arrayOf(
        object({
          frame: isProfileFrame,
          surviving_value: isNumber,
          allocated_value: isNumber,
          surviving_percent: isNullableNumber,
        }),
      ),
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
const isHeapRetainingReference = object({ class_name: isString, field_name: isNullableString });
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
      path_to_root: arrayOf(isHeapRetainingReference),
      retained_classes: arrayOf(
        object({
          class_name: isString,
          bytes: isNumber,
          instances: isNumber,
          partial: isBoolean,
        }),
      ),
    }),
  ),
});

const isHeapGrowthPattern = (value: unknown): value is HeapGrowthPattern =>
  value === "sustained" || value === "stopped" || value === "intermittent";

export const isHeapDiagnostics = object<HeapDiagnostics>({
  run_id: isString,
  interpretation: isString,
  holders: arrayOf(
    object<HeapHolder>({
      class_name: isString,
      retained_bytes: isNumber,
      retained_instances: isNumber,
      partial: isBoolean,
      holder_class: isString,
      held_by: nullable(isHeapRetainingReference),
    }),
  ),
  findings: arrayOf(isFinding),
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
  comparability: object<HeapTrendSeries["comparability"]>({
    varying_metadata: (v): v is Record<string, string[]> =>
      isRecord(v) && Object.values(v).every(isStringArray),
    test_counts: object({ min: isNumber, max: isNumber }),
  }),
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
      metadata: isStringRecord,
      total_tests: isNumber,
    }),
  ),
  signals: arrayOf(
    object({
      class_name: isString,
      growing_runs: isNumber,
      delta_bytes_by_run: arrayOf(nullable(isNumber)),
      delta_instances_by_run: arrayOf(nullable(isNumber)),
      pattern: isHeapGrowthPattern,
      first_growing_run: isNumber,
      median_delta_bytes: isNumber,
      max_delta_bytes: isNumber,
      median_growth_percent: isNumber,
      passed_median_delta_bytes: isNullableNumber,
      failed_median_delta_bytes: isNullableNumber,
    }),
  ),
  signals_truncated: isBoolean,
  findings: arrayOf(isFinding),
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
      value.signals.every(
        (signal) =>
          signal.delta_bytes_by_run.length === value.runs.length &&
          signal.delta_instances_by_run.length === value.runs.length,
      ),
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

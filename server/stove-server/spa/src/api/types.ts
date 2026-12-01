import type { Status } from "../utils/status";
import type { components } from "./generated/schema";

export type { Status };

export const EVENT_TYPE = {
  RUN_DELETED: "run_deleted",
  RUN_STARTED: "run_started",
  RUN_ENVIRONMENT: "run_environment",
  RUN_ENDED: "run_ended",
  APPLICATION_METRICS: "application_metrics",
  HEAP_DIAGNOSTICS: "heap_diagnostics",
  TEST_STARTED: "test_started",
  TEST_ENDED: "test_ended",
  ENTRY_RECORDED: "entry_recorded",
  SPAN_RECORDED: "span_recorded",
  SNAPSHOT: "snapshot",
  MOCK_INTERACTION: "mock_interaction",
  MOCK_WARNING: "mock_warning",
} as const satisfies { [Type in EventType as Uppercase<Type>]: Type };

export type EventType = LiveDashboardEvent["event_type"];

// REST shapes are owned by the Rust OpenAPI contract.
export type AppSummary = components["schemas"]["AppSummary"];
export type RunPage = components["schemas"]["RunPage"];
export type RunMetadataFacet = components["schemas"]["RunMetadataFacet"];
export type TopFilterSettings = components["schemas"]["TopFilterSettings"];
export type TopFilterCatalog = components["schemas"]["TopFilterCatalog"];
export type TopFilterValue = components["schemas"]["TopFilterValue"];
export type MetaResponse = components["schemas"]["MetaResponse"];
export type HealthResponse = components["schemas"]["HealthResponse"];
export type HealthCheck = components["schemas"]["HealthCheck"];
export type McpMeta = components["schemas"]["McpMeta"];
export type Run = components["schemas"]["Run"];
export type Test = components["schemas"]["Test"];
export type EvidenceCounts = components["schemas"]["EvidenceCounts"];
export type AdminStatus = components["schemas"]["StorageStats"];
export type PurgePreview = components["schemas"]["PurgePreview"];
export type PurgeResult = components["schemas"]["PurgeResult"];
export type DatabaseSchema = components["schemas"]["DatabaseSchema"];
export type DatabaseTable = components["schemas"]["DatabaseTable"];
export type DatabaseColumn = components["schemas"]["DatabaseColumn"];
export type DatabaseQueryResult = components["schemas"]["DatabaseQueryResult"];
export type Entry = components["schemas"]["Entry"];
export type Span = components["schemas"]["Span"];
export type Snapshot = components["schemas"]["Snapshot"];
export type MockInteraction = components["schemas"]["MockInteraction"];
export type MockWarning = components["schemas"]["MockWarning"];
export type RunStatus = components["schemas"]["RunStatus"];
export type SpanStatus = components["schemas"]["SpanStatus"];
export type PurgePreviewRequest = components["schemas"]["PurgePreviewRequest"];
export type PurgeRequest = components["schemas"]["PurgeRequest"];

export type DatabaseQueryRequest = components["schemas"]["DatabaseQueryRequest"];

// Preserve each generated union variant while making its envelope and payload readonly.
type ReadonlyEvent<Event> = { readonly [Field in keyof Event]: Readonly<Event[Field]> };

export type LiveDashboardEvent = ReadonlyEvent<components["schemas"]["LiveDashboardEvent"]>;
export type LiveEventOf<Type extends EventType> = Extract<LiveDashboardEvent, { event_type: Type }>;
export type LivePayloads = { [Type in EventType]: LiveEventOf<Type>["payload"] };

export type FocusedEvidence = components["schemas"]["FocusedEvidence"];
export type EvidenceTarget = components["schemas"]["EvidenceTarget"];

export type AgentSetupResponse = components["schemas"]["AgentSetupResponse"];
export type AgentSetupProvider = components["schemas"]["AgentSetupProvider"];
export type AgentSetupScope = components["schemas"]["AgentSetupScope"];

export type ProfileReport = components["schemas"]["ProfileReport"];
export type ProfileSeries = components["schemas"]["Series"];
export type ProfileTrendReport = components["schemas"]["ProfileTrendReport"];
export type ProfileTrendSeries = components["schemas"]["ProfileTrendSeries"];
export type HeapDiagnostics = components["schemas"]["HeapDiagnostics"];
export type HeapReport = components["schemas"]["HeapReport"];
export type HeapTrendReport = components["schemas"]["HeapTrendReport"];
export type HeapTrendSeries = components["schemas"]["HeapTrendSeries"];

export type TestPage = components["schemas"]["TestPage"];
export type TestSummary = components["schemas"]["TestSummary"];

export type RetentionPolicy = components["schemas"]["RetentionPolicy"];
export type RetentionRule = components["schemas"]["RetentionRule"];

export type RunEnvironment = components["schemas"]["RunEnvironmentEvent"];
export type RunComponent = components["schemas"]["RunComponent"];
export type ComponentPhase = components["schemas"]["ComponentPhase"];

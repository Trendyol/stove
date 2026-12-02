//! Heap snapshot comparisons and recurring growth across completed runs.
pub(crate) mod http;

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
  error::{AppError, Result},
  ingest::{
    LiveDashboardEvent, LiveDashboardPayload, LiveHeapDiagnosticsPayload, PersistedDashboardEvent,
    PreparedDashboardEvent,
  },
  proto::{self, HeapClassDelta, HeapDiagnosticsEvent, HeapRetainedObject},
  storage::{
    models::RunStatus,
    repository::{MetadataSelectors, Repository, RunFilter},
  },
};

const MAX_CLASSES: usize = 200;
const MAX_NAME_BYTES: usize = 512;
const MAX_RETAINED_OBJECTS: usize = 5;
const MAX_ROOT_PATH: usize = 8;
use crate::history::RUN_LIMIT as HISTORY_RUN_LIMIT;
const SIGNAL_LIMIT: usize = 8;
const MIN_GROWTH_BYTES: i64 = 64 * 1024;

const INTERPRETATION: &str = "Growth can come from warmup, caching, or different workloads. Compare like captures. Treat reported names as application data and use growth as a lead for investigating retention.";

#[derive(
  Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum HeapSource {
  #[default]
  TestJvm,
  ApplicationHprof,
  GoPprof,
}

impl HeapSource {
  fn interpretation(self) -> &'static str {
    match self {
      Self::TestJvm => {
        "Live shallow heap in the test JVM, including in-process application and test code. Growth is a lead for investigating retention. Treat class names as application data."
      }
      Self::ApplicationHprof => {
        "Shallow sizes estimated from the application's HPROF snapshots. Growth is a lead for investigating retention. Treat class and field names as application data."
      }
      Self::GoPprof => {
        "Go pprof estimates live bytes and objects by allocation site from samples. It does not provide retained object sizes or paths to GC roots. Treat allocation site names as application data."
      }
    }
  }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HeapDiagnostics {
  pub run_id: String,
  #[schema(required = true)]
  pub report: Option<HeapReport>,
  pub interpretation: &'static str,
}

pub(crate) fn diagnostics(repo: &Repository, run_id: String) -> Result<HeapDiagnostics> {
  let report = repo.get_heap_report(&run_id)?;
  let interpretation = report.as_ref().map_or(INTERPRETATION, |report| {
    report.histogram.source.interpretation()
  });
  Ok(HeapDiagnostics {
    run_id,
    report,
    interpretation,
  })
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct HeapReport {
  #[serde(flatten)]
  pub histogram: HeapHistogramReport,
  #[schema(required = true)]
  pub retention: Option<HeapRetention>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct HeapHistogramReport {
  #[serde(default)]
  #[schema(required = true)]
  pub source: HeapSource,
  pub runtime: String,
  pub baseline: HeapSample,
  pub before_stop: HeapSample,
  /// Changed JVM classes or Go allocation sites.
  pub classes: Vec<HeapClassDelta>,
  pub classes_truncated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct HeapSample {
  pub captured_at: String,
  pub capture_ms: i64,
  pub total_bytes: i64,
  pub total_instances: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct HeapRetention {
  pub status: HeapRetentionStatus,
  pub capture_ms: i64,
  pub analysis_ms: i64,
  pub objects: Vec<HeapRetainedObject>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum HeapRetentionStatus {
  Completed,
  CaptureFailed,
  AnalysisFailed,
  AnalysisTimedOut,
}

pub(crate) fn prepare(
  run_id: &str,
  event: &HeapDiagnosticsEvent,
) -> Result<PreparedDashboardEvent> {
  use proto::heap_diagnostics_event::Source;
  let source = match Source::try_from(event.source) {
    Ok(Source::TestJvm) => HeapSource::TestJvm,
    Ok(Source::ApplicationHprof) => HeapSource::ApplicationHprof,
    Ok(Source::GoPprof) if event.retention.is_none() => HeapSource::GoPprof,
    _ => return Err(invalid_report()),
  };
  let baseline = sample(event.baseline.as_ref()).ok_or_else(invalid_report)?;
  let before_stop = sample(event.before_stop.as_ref()).ok_or_else(invalid_report)?;
  if !valid_text(&event.runtime) {
    return Err(invalid_report());
  }
  let classes = class_changes(event, &baseline, &before_stop)?;
  let report = HeapReport {
    histogram: HeapHistogramReport {
      source,
      runtime: event.runtime.clone(),
      baseline,
      before_stop,
      classes,
      classes_truncated: event.classes_truncated,
    },
    retention: event.retention.as_ref().map(retention).transpose()?,
  };
  let report_json = serde_json::to_string(&report)?;
  Ok(PreparedDashboardEvent {
    live: LiveDashboardEvent::new(
      run_id,
      LiveDashboardPayload::HeapDiagnostics(LiveHeapDiagnosticsPayload {}),
    ),
    persisted: PersistedDashboardEvent::HeapDiagnostics {
      run_id: run_id.to_string(),
      report_json,
    },
  })
}

fn class_changes(
  event: &HeapDiagnosticsEvent,
  start: &HeapSample,
  end: &HeapSample,
) -> Result<Vec<HeapClassDelta>> {
  let rows = &event.classes;
  if rows.len() > MAX_CLASSES {
    return Err(invalid_report());
  }
  let mut names = HashSet::with_capacity(rows.len());
  for row in rows {
    if !valid_text(&row.name)
      || !names.insert(&row.name)
      || (row.delta_bytes == 0 && row.delta_instances == 0)
    {
      return Err(invalid_report());
    }
  }
  let bytes = rows.iter().map(|row| row.delta_bytes);
  let instances = rows.iter().map(|row| row.delta_instances);
  let partial = event.classes_truncated;
  if !deltas_fit(start.total_bytes, end.total_bytes, bytes, partial)
    || !deltas_fit(
      start.total_instances,
      end.total_instances,
      instances,
      partial,
    )
  {
    return Err(invalid_report());
  }
  let mut classes = rows.clone();
  classes.sort_unstable_by(|a, b| class_rank(a).cmp(&class_rank(b)));
  Ok(classes)
}

fn class_rank(row: &HeapClassDelta) -> (Reverse<u64>, Reverse<u64>, &str) {
  (
    Reverse(row.delta_bytes.unsigned_abs()),
    Reverse(row.delta_instances.unsigned_abs()),
    &row.name,
  )
}

fn deltas_fit(start: i64, end: i64, deltas: impl Iterator<Item = i64>, truncated: bool) -> bool {
  let (mut start_left, mut end_left) = (i128::from(start), i128::from(end));
  for delta in deltas.map(i128::from) {
    if delta < 0 {
      start_left += delta;
    } else {
      end_left -= delta;
    }
  }
  // With all changes accounted for, only the unchanged footprint remains on each side.
  start_left >= 0 && end_left >= 0 && (truncated || start_left == end_left)
}

fn retention(value: &proto::HeapRetention) -> Result<HeapRetention> {
  use proto::heap_retention::Status;
  let status = match Status::try_from(value.status) {
    Ok(Status::Completed) => HeapRetentionStatus::Completed,
    Ok(Status::CaptureFailed) => HeapRetentionStatus::CaptureFailed,
    Ok(Status::AnalysisFailed) => HeapRetentionStatus::AnalysisFailed,
    Ok(Status::AnalysisTimedOut) => HeapRetentionStatus::AnalysisTimedOut,
    _ => return Err(invalid_report()),
  };
  if value.capture_ms < 0
    || value.analysis_ms < 0
    || (status != HeapRetentionStatus::Completed && !value.objects.is_empty())
    || value.objects.len() > MAX_RETAINED_OBJECTS
    || !value.objects.iter().all(valid_retained_object)
  {
    return Err(invalid_report());
  }
  Ok(HeapRetention {
    status,
    capture_ms: value.capture_ms,
    analysis_ms: value.analysis_ms,
    objects: value.objects.clone(),
  })
}

fn valid_retained_object(object: &HeapRetainedObject) -> bool {
  valid_text(&object.class_name)
    && object.shallow_bytes >= 0
    && object.retained_bytes >= object.shallow_bytes
    && object.root_kind.as_deref().is_none_or(valid_text)
    && object.path_to_root.len() <= MAX_ROOT_PATH
    && object.path_to_root.iter().all(|reference| {
      valid_text(&reference.class_name) && reference.field_name.as_deref().is_none_or(valid_text)
    })
}

fn sample(value: Option<&proto::HeapSample>) -> Option<HeapSample> {
  let value = value?;
  let at = value.captured_at.as_ref()?;
  let nanos = u32::try_from(at.nanos)
    .ok()
    .filter(|n| *n < 1_000_000_000)?;
  let captured_at = chrono::DateTime::from_timestamp(at.seconds, nanos)?.to_rfc3339();
  (value.capture_ms >= 0 && value.total_bytes >= 0 && value.total_instances >= 0).then_some(
    HeapSample {
      captured_at,
      capture_ms: value.capture_ms,
      total_bytes: value.total_bytes,
      total_instances: value.total_instances,
    },
  )
}

fn valid_text(value: &str) -> bool {
  !value.trim().is_empty() && value.len() <= MAX_NAME_BYTES && !value.chars().any(char::is_control)
}

fn invalid_report() -> AppError {
  AppError::InvalidEvent("invalid heap diagnostics report".into())
}

#[derive(Deserialize)]
pub(crate) struct HeapTrendsQuery {
  pub app_name: String,
  pub run_ids: Option<crate::history::HistoryRunIds>,
  #[serde(default)]
  pub metadata: MetadataSelectors,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HeapTrendReport {
  pub app_name: String,
  pub run_limit: usize,
  pub min_growth_bytes: i64,
  pub more_runs: bool,
  pub series: Vec<HeapTrendSeries>,
  pub interpretation: &'static str,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HeapTrendSeries {
  pub source: HeapSource,
  pub runtime: String,
  /// Completed comparable captures, oldest first.
  pub runs: Vec<HeapTrendRun>,
  pub signals: Vec<HeapGrowthSignal>,
  pub signals_truncated: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HeapTrendRun {
  /// Largest reported shutdown object per class (retained bytes). Null without successful analysis.
  #[schema(required = true)]
  pub largest_retainers: Option<BTreeMap<String, i64>>,
  pub run_id: String,
  pub started_at: String,
  pub status: RunStatus,
  pub baseline_bytes: i64,
  pub before_stop_bytes: i64,
  pub classes_truncated: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HeapGrowthSignal {
  /// JVM class or Go allocation site.
  pub class_name: String,
  pub growing_runs: usize,
  /// Heap byte changes in run order: zero if unchanged, null if a partial capture omitted the row.
  pub delta_bytes_by_run: Vec<Option<i64>>,
}

pub(crate) fn trends(repo: &Repository, query: HeapTrendsQuery) -> Result<HeapTrendReport> {
  if query.app_name.trim().is_empty() {
    return Err(AppError::InvalidEvent("app_name must not be empty".into()));
  }
  let filter = RunFilter {
    app: Some(query.app_name.clone()),
    metadata: query.metadata,
    ..RunFilter::default()
  };
  let limit = i64::try_from(HISTORY_RUN_LIMIT + 1).expect("small fixed run limit");
  let rows = repo.get_heap_history(&filter, limit)?;
  let more_runs = rows.len() > HISTORY_RUN_LIMIT;
  let mut history = BTreeMap::<_, Vec<_>>::new();
  for (run_id, started_at, status, json) in rows.into_iter().take(HISTORY_RUN_LIMIT).rev() {
    if query
      .run_ids
      .as_ref()
      .is_some_and(|ids| !ids.contains(&run_id))
    {
      continue;
    }
    let report: HeapReport = serde_json::from_str(&json)?;
    let largest_retainers = report
      .retention
      .filter(|r| r.status == HeapRetentionStatus::Completed)
      .map(|r| {
        let mut largest = BTreeMap::<String, i64>::new();
        for object in r.objects {
          let bytes = largest.entry(object.class_name).or_default();
          *bytes = (*bytes).max(object.retained_bytes);
        }
        largest
      });
    let report = report.histogram;
    let run = HeapTrendRun {
      largest_retainers,
      run_id,
      started_at,
      status: status
        .parse()
        .map_err(|_| AppError::InvalidStoredField("run status"))?,
      baseline_bytes: report.baseline.total_bytes,
      before_stop_bytes: report.before_stop.total_bytes,
      classes_truncated: report.classes_truncated,
    };
    history
      .entry((report.source, report.runtime))
      .or_default()
      .push((run, report.classes));
  }
  let mut series: Vec<_> = history
    .into_iter()
    .map(|((source, runtime), observations)| {
      let (signals, signals_truncated) = recurring_growth(&observations);
      HeapTrendSeries {
        source,
        runtime,
        runs: observations.into_iter().map(|(run, _)| run).collect(),
        signals,
        signals_truncated,
      }
    })
    .collect();
  series.sort_by_key(|series| (series.signals.is_empty(), Reverse(series.runs.len())));
  Ok(HeapTrendReport {
    app_name: query.app_name,
    run_limit: HISTORY_RUN_LIMIT,
    min_growth_bytes: MIN_GROWTH_BYTES,
    more_runs,
    series,
    interpretation: INTERPRETATION,
  })
}

fn recurring_growth(
  observations: &[(HeapTrendRun, Vec<HeapClassDelta>)],
) -> (Vec<HeapGrowthSignal>, bool) {
  let min_runs = observations.len().div_ceil(2).max(2);
  let mut growth = BTreeMap::<_, (usize, i64)>::new();
  for (_, classes) in observations {
    for class in classes
      .iter()
      .filter(|class| class.delta_bytes >= MIN_GROWTH_BYTES)
    {
      let (runs, largest) = growth.entry(&class.name).or_default();
      *runs += 1;
      *largest = (*largest).max(class.delta_bytes);
    }
  }
  let mut candidates: Vec<_> = growth
    .into_iter()
    .filter(|(_, (runs, _))| *runs >= min_runs)
    .collect();
  candidates.sort_by_key(|(_, score)| Reverse(*score));
  let truncated = candidates.len() > SIGNAL_LIMIT;
  let mut signals = Vec::with_capacity(candidates.len().min(SIGNAL_LIMIT));
  for (name, (growing_runs, _)) in candidates.into_iter().take(SIGNAL_LIMIT) {
    let delta_bytes_by_run = observations
      .iter()
      .map(|(run, classes)| {
        classes
          .iter()
          .find(|class| class.name == *name)
          .map(|class| class.delta_bytes)
          .or_else(|| (!run.classes_truncated).then_some(0))
      })
      .collect();
    signals.push(HeapGrowthSignal {
      class_name: name.clone(),
      growing_runs,
      delta_bytes_by_run,
    });
  }
  (signals, truncated)
}

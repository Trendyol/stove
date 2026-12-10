//! Heap snapshot comparisons and recurring growth across completed runs.
mod findings;
pub(crate) mod http;

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
  error::{AppError, Result},
  finding::Finding,
  ingest::PersistedDashboardEvent,
  proto::{self, HeapClassDelta, HeapDiagnosticsEvent, HeapRetainedObject},
  storage::{
    models::RunStatus,
    repository::{HeapHistoryRun, MetadataSelectors, Repository, RunFilter},
  },
};

const MAX_CLASSES: usize = 200;
const MAX_NAME_BYTES: usize = 512;
const MAX_RETAINED_OBJECTS: usize = 5;
const MAX_RETAINED_CLASSES: usize = 5;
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
  /// Growing classes and the reported objects that keep them alive.
  pub holders: Vec<HeapHolder>,
  /// Reading aids derived from this capture. They are leads, never verdicts.
  pub findings: Vec<Finding>,
}

/// A class that grew in this run and the reported object that keeps its instances alive.
#[derive(Debug, Serialize, ToSchema)]
pub struct HeapHolder {
  /// JVM class name, spelled as in the class changes.
  pub class_name: String,
  /// Shallow bytes of the examined instances that reach a GC root through the holding object.
  pub retained_bytes: i64,
  pub retained_instances: i64,
  /// Only part of the class's instances were examined, so the counts are a lower bound.
  pub partial: bool,
  /// Class of the object that keeps the class alive.
  pub holder_class: String,
  /// First reference from the holding object toward a GC root, when its path was reported.
  #[schema(required = true)]
  pub held_by: Option<proto::HeapRetainingReference>,
}

pub(crate) fn diagnostics(repo: &Repository, run_id: String) -> Result<HeapDiagnostics> {
  let report = repo.get_heap_report(&run_id)?;
  let interpretation = report.as_ref().map_or(INTERPRETATION, |report| {
    report.histogram.source.interpretation()
  });
  let holders = report.as_ref().map_or_default(holders);
  let findings = report
    .as_ref()
    .map_or_default(|report| findings::for_capture(report, &holders));
  Ok(HeapDiagnostics {
    run_id,
    report,
    interpretation,
    holders,
    findings,
  })
}

/// Matches the classes that grew to the retained objects that report keeping them alive.
fn holders(report: &HeapReport) -> Vec<HeapHolder> {
  let Some(retention) = report
    .retention
    .as_ref()
    .filter(|r| r.status == HeapRetentionStatus::Completed)
  else {
    return Vec::new();
  };
  let mut holders: Vec<_> = retention
    .objects
    .iter()
    .flat_map(|object| {
      object
        .retained_classes
        .iter()
        .filter(|kept| {
          report
            .histogram
            .classes
            .iter()
            .any(|class| class.name == kept.class_name && class.delta_bytes > 0)
        })
        .map(|kept| HeapHolder {
          class_name: kept.class_name.clone(),
          retained_bytes: kept.bytes,
          retained_instances: kept.instances,
          partial: kept.partial,
          holder_class: object.class_name.clone(),
          held_by: object.path_to_root.first().cloned(),
        })
    })
    .collect();
  holders.sort_by_key(|holder| {
    (
      Reverse(holder.retained_bytes),
      Reverse(holder.retained_instances),
    )
  });
  holders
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
) -> Result<PersistedDashboardEvent> {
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
  Ok(PersistedDashboardEvent::HeapDiagnostics {
    run_id: run_id.to_string(),
    report_json,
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
  let mut classes = HashSet::with_capacity(object.retained_classes.len());
  valid_text(&object.class_name)
    && object.shallow_bytes >= 0
    && object.retained_bytes >= object.shallow_bytes
    && object.root_kind.as_deref().is_none_or(valid_text)
    && object.path_to_root.len() <= MAX_ROOT_PATH
    && object.path_to_root.iter().all(|reference| {
      valid_text(&reference.class_name) && reference.field_name.as_deref().is_none_or(valid_text)
    })
    && object.retained_classes.len() <= MAX_RETAINED_CLASSES
    && object
      .retained_classes
      .iter()
      .all(|class| valid_text(&class.class_name) && class.bytes >= 0 && class.instances >= 0)
    && object
      .retained_classes
      .iter()
      .all(|class| classes.insert(&class.class_name))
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
  /// How these runs differ; differences can change heap growth without a leak.
  pub comparability: HeapComparability,
  pub signals: Vec<HeapGrowthSignal>,
  pub signals_truncated: bool,
  /// Reading aids derived from these captures. They are leads, never verdicts.
  pub findings: Vec<Finding>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HeapComparability {
  /// Metadata keys that hold more than one value among these runs, each with its values in sorted order.
  pub varying_metadata: BTreeMap<String, Vec<String>>,
  /// Smallest and largest number of tests among these runs.
  pub test_counts: HeapTestCounts,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HeapTestCounts {
  pub min: i32,
  pub max: i32,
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
  /// Exact run metadata such as branch or commit, to tell comparable runs apart.
  pub metadata: BTreeMap<String, String>,
  /// Number of tests in the run; a larger workload can retain more memory without a leak.
  pub total_tests: i32,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HeapGrowthSignal {
  /// JVM class or Go allocation site.
  pub class_name: String,
  pub growing_runs: usize,
  /// Heap byte changes in run order: zero if unchanged, null if a partial capture omitted the row.
  pub delta_bytes_by_run: Vec<Option<i64>>,
  /// Instance changes in run order, with the same zero and null rules as the byte changes.
  pub delta_instances_by_run: Vec<Option<i64>>,
  /// Where the growing runs sit in the history.
  pub pattern: HeapGrowthPattern,
  /// Position of the first growing run in `runs`, counting from zero.
  pub first_growing_run: usize,
  /// Typical growth among the growing runs, which limits the effect of a single unusual run.
  pub median_delta_bytes: i64,
  pub max_delta_bytes: i64,
  /// Median growth among growing runs as a share of each run's shutdown heap.
  pub median_growth_percent: f64,
  /// Median growth among growing runs that passed, or null when no passing run grew.
  #[schema(required = true)]
  pub passed_median_delta_bytes: Option<i64>,
  /// Median growth among growing runs that failed, or null when no failing run grew.
  #[schema(required = true)]
  pub failed_median_delta_bytes: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum HeapGrowthPattern {
  /// Every run since the first growing run grew again, including the latest run.
  Sustained,
  /// Consecutive runs grew, but the latest runs did not.
  Stopped,
  /// Growing and non-growing runs alternate.
  Intermittent,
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
  let mut holders_by_series = BTreeMap::<_, Vec<(usize, HeapHolder)>>::new();
  for run in rows.into_iter().take(HISTORY_RUN_LIMIT).rev() {
    let HeapHistoryRun {
      run_id,
      started_at,
      status,
      report_json,
      metadata,
      total_tests,
    } = run;
    if query
      .run_ids
      .as_ref()
      .is_some_and(|ids| !ids.contains(&run_id))
    {
      continue;
    }
    let report: HeapReport = serde_json::from_str(&report_json)?;
    let capture_holders = holders(&report);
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
      metadata,
      total_tests,
    };
    let key = (report.source, report.runtime.clone());
    let captures = history.entry(key.clone()).or_default();
    // The position of each holder's run in this group, so a finding can name it.
    holders_by_series.entry(key).or_default().extend(
      capture_holders
        .into_iter()
        .map(|holder| (captures.len(), holder)),
    );
    captures.push((run, report.classes));
  }
  let mut series: Vec<_> = history
    .into_iter()
    .map(|(key, observations)| {
      let (signals, signals_truncated) = recurring_growth(&observations);
      let runs: Vec<HeapTrendRun> = observations.into_iter().map(|(run, _)| run).collect();
      let run_holders = holders_by_series.remove(&key).unwrap_or_default();
      let mut series = HeapTrendSeries {
        comparability: comparability(&runs),
        runs,
        signals,
        signals_truncated,
        source: key.0,
        runtime: key.1,
        findings: Vec::new(),
      };
      series.findings = findings::for_history(&series, &run_holders);
      series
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

fn comparability(runs: &[HeapTrendRun]) -> HeapComparability {
  let mut values: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
  for run in runs {
    for (key, value) in &run.metadata {
      values.entry(key).or_default().insert(value);
    }
  }
  let test_counts = || runs.iter().map(|run| run.total_tests);
  HeapComparability {
    varying_metadata: values
      .into_iter()
      .filter(|(_, values)| values.len() > 1)
      .map(|(key, values)| {
        (
          key.to_owned(),
          values.into_iter().map(ToOwned::to_owned).collect(),
        )
      })
      .collect(),
    test_counts: HeapTestCounts {
      min: test_counts().min().unwrap_or_default(),
      max: test_counts().max().unwrap_or_default(),
    },
  }
}

/// Change of one class in one capture: bytes and instances.
type ClassChange = (i64, i64);

fn recurring_growth(
  observations: &[(HeapTrendRun, Vec<HeapClassDelta>)],
) -> (Vec<HeapGrowthSignal>, bool) {
  let reported: Vec<BTreeMap<&str, ClassChange>> = observations
    .iter()
    .map(|(_, classes)| {
      classes
        .iter()
        .map(|class| {
          (
            class.name.as_str(),
            (class.delta_bytes, class.delta_instances),
          )
        })
        .collect()
    })
    .collect();
  let names: BTreeSet<&str> = reported.iter().flat_map(BTreeMap::keys).copied().collect();
  let min_runs = observations.len().div_ceil(2).max(2);
  let mut signals: Vec<_> = names
    .into_iter()
    .filter_map(|name| growth_signal(name, observations, &reported, min_runs))
    .collect();
  // Frequency first; sustained growth outranks intermittent growth, then the typical size decides.
  signals.sort_by_key(|signal| Reverse(signal_rank(signal)));
  let truncated = signals.len() > SIGNAL_LIMIT;
  signals.truncate(SIGNAL_LIMIT);
  (signals, truncated)
}

fn signal_rank(signal: &HeapGrowthSignal) -> (usize, bool, i64) {
  (
    signal.growing_runs,
    signal.pattern == HeapGrowthPattern::Sustained,
    signal.median_delta_bytes,
  )
}

fn growth_signal(
  name: &str,
  observations: &[(HeapTrendRun, Vec<HeapClassDelta>)],
  reported: &[BTreeMap<&str, ClassChange>],
  min_runs: usize,
) -> Option<HeapGrowthSignal> {
  // A class missing from a complete capture did not change; a partial capture leaves it unknown.
  let changes: Vec<Option<ClassChange>> = observations
    .iter()
    .zip(reported)
    .map(|((run, _), classes)| {
      classes
        .get(name)
        .copied()
        .or_else(|| (!run.classes_truncated).then_some((0, 0)))
    })
    .collect();
  let growing: Vec<usize> = (0..changes.len())
    .filter(|&index| changes[index].is_some_and(|(bytes, _)| bytes >= MIN_GROWTH_BYTES))
    .collect();
  if growing.len() < min_runs {
    return None;
  }
  let mut bytes: Vec<i64> = growing
    .iter()
    .map(|&index| changes[index].map_or_default(|change| change.0))
    .collect();
  let mut shares: Vec<f64> = growing
    .iter()
    .map(|&index| {
      growth_share(
        changes[index].map_or_default(|change| change.0),
        observations[index].0.before_stop_bytes,
      )
    })
    .collect();
  // Failure paths, such as retries, can retain more of a class without a larger leak.
  let median_for = |status: RunStatus| -> Option<i64> {
    let mut values: Vec<i64> = growing
      .iter()
      .filter(|&&index| observations[index].0.status == status)
      .map(|&index| changes[index].map_or_default(|change| change.0))
      .collect();
    (!values.is_empty()).then(|| median_i64(&mut values))
  };
  Some(HeapGrowthSignal {
    class_name: name.to_owned(),
    growing_runs: growing.len(),
    delta_bytes_by_run: changes.iter().map(|change| change.map(|c| c.0)).collect(),
    delta_instances_by_run: changes.iter().map(|change| change.map(|c| c.1)).collect(),
    pattern: growth_pattern(&growing, changes.len()),
    first_growing_run: growing[0],
    max_delta_bytes: bytes.iter().copied().max().unwrap_or_default(),
    median_delta_bytes: median_i64(&mut bytes),
    median_growth_percent: median_f64(&mut shares),
    passed_median_delta_bytes: median_for(RunStatus::Passed),
    failed_median_delta_bytes: median_for(RunStatus::Failed),
  })
}

fn growth_pattern(growing: &[usize], runs: usize) -> HeapGrowthPattern {
  let first = growing[0];
  let last = growing[growing.len() - 1];
  if last - first + 1 != growing.len() {
    return HeapGrowthPattern::Intermittent;
  }
  if last == runs - 1 {
    HeapGrowthPattern::Sustained
  } else {
    HeapGrowthPattern::Stopped
  }
}

#[allow(clippy::cast_precision_loss)] // Shares are approximate; byte counts remain exact.
fn growth_share(bytes: i64, before_stop_bytes: i64) -> f64 {
  if before_stop_bytes <= 0 {
    return 0.0;
  }
  100.0 * bytes as f64 / before_stop_bytes as f64
}

/// Middle value; an even count averages its two middle values.
fn median_i64(values: &mut [i64]) -> i64 {
  values.sort_unstable();
  let middle = values.len() / 2;
  values[middle].midpoint(values[(values.len() - 1) / 2])
}

fn median_f64(values: &mut [f64]) -> f64 {
  values.sort_unstable_by(f64::total_cmp);
  let middle = values.len() / 2;
  values[middle].midpoint(values[(values.len() - 1) / 2])
}

#[cfg(test)]
mod tests {
  use super::*;

  const KIB: i64 = 1024;
  const MIB: i64 = 1024 * KIB;

  /// Byte and instance changes of `app.Cache` per run, oldest first.
  /// Zero leaves the class unchanged; a negative value is a partial capture without the row.
  fn history(changes: &[(i64, i64)]) -> Vec<(HeapTrendRun, Vec<HeapClassDelta>)> {
    changes
      .iter()
      .enumerate()
      .map(|(index, &(bytes, instances))| {
        let truncated = bytes < 0;
        let classes = if bytes > 0 {
          vec![HeapClassDelta {
            name: "app.Cache".into(),
            delta_bytes: bytes,
            delta_instances: instances,
          }]
        } else {
          Vec::new()
        };
        (run(index, truncated), classes)
      })
      .collect()
  }

  fn run(index: usize, truncated: bool) -> HeapTrendRun {
    HeapTrendRun {
      largest_retainers: None,
      run_id: format!("run-{index}"),
      started_at: format!("2024-06-0{}T10:00:00Z", index + 1),
      status: if index.is_multiple_of(2) {
        RunStatus::Passed
      } else {
        RunStatus::Failed
      },
      baseline_bytes: 8 * MIB,
      before_stop_bytes: 16 * MIB,
      classes_truncated: truncated,
      metadata: BTreeMap::from([("commit".into(), index.to_string())]),
      total_tests: 6,
    }
  }

  #[test]
  fn sustained_growth_reports_where_it_started_and_its_typical_size() {
    let observations = history(&[
      (0, 0),
      (128 * KIB, 512),
      (256 * KIB, 1024),
      (512 * KIB, 2048),
    ]);
    let (signals, truncated) = recurring_growth(&observations);
    assert!(!truncated);
    assert_eq!(signals.len(), 1);
    let signal = &signals[0];
    assert_eq!(signal.pattern, HeapGrowthPattern::Sustained);
    assert_eq!(signal.first_growing_run, 1);
    assert_eq!(signal.growing_runs, 3);
    assert_eq!(signal.median_delta_bytes, 256 * KIB);
    assert_eq!(signal.max_delta_bytes, 512 * KIB);
    // 128 KiB, 256 KiB and 512 KiB of a 16 MiB shutdown heap: the median share is 1.5625%.
    assert!((signal.median_growth_percent - 1.5625).abs() < 1e-9);
    assert_eq!(
      signal.delta_bytes_by_run,
      vec![Some(0), Some(128 * KIB), Some(256 * KIB), Some(512 * KIB)]
    );
    assert_eq!(
      signal.delta_instances_by_run,
      vec![Some(0), Some(512), Some(1024), Some(2048)]
    );
    // Runs alternate between passed and failed, so each outcome has its own typical growth.
    assert_eq!(signal.passed_median_delta_bytes, Some(256 * KIB));
    assert_eq!(signal.failed_median_delta_bytes, Some(320 * KIB));
  }

  #[test]
  fn outcome_growth_is_unknown_when_no_run_of_that_outcome_grew() {
    let mut passed_only = history(&[(128 * KIB, 1), (0, 0), (128 * KIB, 1)]);
    passed_only[1].0.status = RunStatus::Passed;
    let signal = &recurring_growth(&passed_only).0[0];
    assert_eq!(signal.passed_median_delta_bytes, Some(128 * KIB));
    assert_eq!(signal.failed_median_delta_bytes, None);
  }

  #[test]
  fn comparability_lists_only_the_metadata_and_workload_that_differ() {
    let mut runs: Vec<HeapTrendRun> = (0..3).map(|index| run(index, false)).collect();
    for (index, run) in runs.iter_mut().enumerate() {
      run.metadata.insert("branch".into(), "main".into());
      run.total_tests = 6 + i32::try_from(index % 2).expect("small test count");
    }
    let result = comparability(&runs);
    assert_eq!(
      result.varying_metadata,
      BTreeMap::from([(
        "commit".to_string(),
        vec!["0".to_string(), "1".to_string(), "2".to_string()]
      )])
    );
    assert_eq!((result.test_counts.min, result.test_counts.max), (6, 7));
    let mut same = vec![run(0, false), run(1, false)];
    same[1].metadata = same[0].metadata.clone();
    let result = comparability(&same);
    assert_eq!(result.varying_metadata.len(), 0);
    assert_eq!((result.test_counts.min, result.test_counts.max), (6, 6));
  }

  #[test]
  fn growth_that_ends_is_stopped_and_growth_that_skips_runs_is_intermittent() {
    let stopped = recurring_growth(&history(&[(128 * KIB, 1), (128 * KIB, 1), (0, 0), (0, 0)])).0;
    assert_eq!(stopped[0].pattern, HeapGrowthPattern::Stopped);
    assert_eq!(stopped[0].first_growing_run, 0);
    let intermittent =
      recurring_growth(&history(&[(128 * KIB, 1), (0, 0), (128 * KIB, 1), (0, 0)])).0;
    assert_eq!(intermittent[0].pattern, HeapGrowthPattern::Intermittent);
    // Five runs need three growing runs.
    assert_eq!(
      recurring_growth(&history(&[
        (128 * KIB, 1),
        (0, 0),
        (0, 0),
        (128 * KIB, 1),
        (0, 0)
      ]))
      .0
      .len(),
      0
    );
  }

  #[test]
  fn partial_captures_leave_changes_unknown_instead_of_counting_them_as_zero() {
    let observations = history(&[(128 * KIB, 1), (-1, 0), (128 * KIB, 1)]);
    let signals = recurring_growth(&observations).0;
    assert_eq!(
      signals[0].delta_bytes_by_run,
      vec![Some(128 * KIB), None, Some(128 * KIB)]
    );
    assert_eq!(
      signals[0].delta_instances_by_run,
      vec![Some(1), None, Some(1)]
    );
    assert_eq!(signals[0].pattern, HeapGrowthPattern::Intermittent);
    assert_eq!(signals[0].median_delta_bytes, 128 * KIB);
  }

  #[test]
  fn signals_rank_frequency_then_sustained_growth_then_typical_size() {
    let class = |name: &str, bytes: i64| HeapClassDelta {
      name: name.into(),
      delta_bytes: bytes,
      delta_instances: 1,
    };
    let observations: Vec<_> = (0..6)
      .map(|index| {
        let classes = vec![
          class("app.Often", MIN_GROWTH_BYTES),
          if index >= 3 {
            class("app.Sustained", MIB)
          } else {
            class("app.Often", MIN_GROWTH_BYTES)
          },
          if index % 2 == 0 {
            class("app.Intermittent", 2 * MIB)
          } else {
            class("app.Often", MIN_GROWTH_BYTES)
          },
          if index < 3 {
            class("app.Stopped", 512 * KIB)
          } else {
            class("app.Often", MIN_GROWTH_BYTES)
          },
        ];
        (run(index, false), classes)
      })
      .collect();
    let signals = recurring_growth(&observations).0;
    let names: Vec<_> = signals
      .iter()
      .map(|signal| signal.class_name.as_str())
      .collect();
    assert_eq!(
      names,
      [
        "app.Often",
        "app.Sustained",
        "app.Intermittent",
        "app.Stopped"
      ]
    );
    assert_eq!(signals[1].first_growing_run, 3);
    assert_eq!(signals[1].pattern, HeapGrowthPattern::Sustained);
  }

  #[test]
  fn the_strongest_signals_are_kept_when_the_limit_is_reached() {
    let classes: Vec<_> = (0..10)
      .map(|index| HeapClassDelta {
        name: format!("app.Class{index:02}"),
        delta_bytes: MIN_GROWTH_BYTES * (index + 1),
        delta_instances: 1,
      })
      .collect();
    let observations: Vec<_> = (0..2)
      .map(|index| (run(index, false), classes.clone()))
      .collect();
    let (signals, truncated) = recurring_growth(&observations);
    assert!(truncated);
    assert_eq!(signals.len(), SIGNAL_LIMIT);
    assert_eq!(signals[0].class_name, "app.Class09");
    assert_eq!(signals.last().unwrap().class_name, "app.Class02");
  }
}

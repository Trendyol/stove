//! Reading aids for one heap capture and for a capture history.
//!
//! Each finding states recorded evidence and a next step. None of them declares
//! a leak: growth can come from warmup, caching or a different workload.

use std::collections::BTreeMap;

use super::{
  HeapGrowthPattern, HeapGrowthSignal, HeapHolder, HeapReport, HeapRetentionStatus, HeapSource,
  HeapTrendSeries, MIN_GROWTH_BYTES,
};
use crate::finding::Finding;

/// A class that grows this much more often in one outcome is worth a separate finding.
const OUTCOME_RATIO: f64 = 2.0;
const MAX_OUTCOME_FINDINGS: usize = 2;
const MAX_DOMINATOR_FINDINGS: usize = 2;
const MAX_LISTED_KEYS: usize = 4;
const MAX_HOLDER_FINDINGS: usize = 2;

pub(super) fn for_capture(report: &HeapReport, holders: &[HeapHolder]) -> Vec<Finding> {
  let mut findings = Vec::new();
  let histogram = &report.histogram;
  if histogram.classes_truncated {
    findings.push(Finding::new(
      "partial_capture",
      "Some changes could not be attributed or did not fit in this capture. Changes in classes \
       that are not listed are unknown."
        .into(),
      "Compare the capture totals with the listed changes. Treat unlisted growth as unknown, \
       not as zero.",
    ));
  }
  findings.extend(growth_concentration(report));
  findings.extend(
    holders
      .iter()
      .take(MAX_HOLDER_FINDINGS)
      .map(|holder| holder_finding(holder, None, "growth_holder")),
  );
  findings.extend(retention_capture(report));
  findings
}

/// A holding object named by the shutdown analysis, for this run or for a run of the history.
fn holder_finding(holder: &HeapHolder, run: Option<usize>, kind: &str) -> Finding {
  let bound = |value: String| {
    if holder.partial {
      format!("at least {value}")
    } else {
      value
    }
  };
  let kept = if run.is_some() { "kept" } else { "keeps" };
  let held = match &holder.held_by {
    Some(reference) => format!(
      " It is held by {}.",
      reference.field_name.as_ref().map_or_else(
        || reference.class_name.clone(),
        |field| format!("{}.{field}", reference.class_name)
      )
    ),
    None => " The field that holds it was not reported.".to_string(),
  };
  let scope = run.map_or_else(String::new, |run| format!("In run {run}, "));
  Finding::new(
    kind,
    format!(
      "{scope}{} {kept} {} of {} alive in {} {}.{held}",
      holder.holder_class,
      bound(format_bytes(holder.retained_bytes)),
      holder.class_name,
      bound(holder.retained_instances.to_string()),
      if holder.retained_instances == 1 {
        "instance"
      } else {
        "instances"
      }
    ),
    "Inspect this field. A class that this object keeps alive in several runs points to retention here.",
  )
}

fn growth_concentration(report: &HeapReport) -> Option<Finding> {
  let rows = if report.histogram.source == HeapSource::GoPprof {
    "allocation sites"
  } else {
    "classes"
  };
  let growing: Vec<_> = report
    .histogram
    .classes
    .iter()
    .filter(|class| class.delta_bytes > 0)
    .collect();
  let largest = growing.iter().max_by_key(|class| class.delta_bytes)?;
  let total: i128 = growing
    .iter()
    .map(|class| i128::from(class.delta_bytes))
    .sum();
  // With one row there is nothing to compare; from two rows, half the growth is a lead.
  (growing.len() > 1 && i128::from(largest.delta_bytes) * 2 >= total).then(|| {
    Finding::new(
      "growth_concentrated",
      format!(
        "{} accounts for {}% of the growth in this capture: {} of the {} that {} growing {} added.",
        largest.name,
        whole_percent(largest.delta_bytes, total),
        format_bytes(largest.delta_bytes),
        format_bytes(i64::try_from(total).unwrap_or(i64::MAX)),
        growing.len(),
        rows
      ),
      "Follow this class in the shutdown dominators to learn which object keeps it alive.",
    )
  })
}

fn retention_capture(report: &HeapReport) -> Option<Finding> {
  // Go heap profiles carry no object graph, so there is no retention analysis to suggest.
  if report.histogram.source == HeapSource::GoPprof {
    return None;
  }
  let rows = "classes";
  let growing = report
    .histogram
    .classes
    .iter()
    .filter(|class| class.delta_bytes >= MIN_GROWTH_BYTES)
    .count();
  match &report.retention {
    None if growing > 0 => Some(Finding::new(
      "retention_unavailable",
      format!(
        "{growing} {rows} grew by at least {} in this run, but the shutdown heap was not analyzed.",
        format_bytes(MIN_GROWTH_BYTES)
      ),
      "Enable retainedObjects = true in heapDiagnostics and rerun to record the largest retained \
       objects and their paths toward GC roots.",
    )),
    Some(retention) if retention.status != HeapRetentionStatus::Completed => {
      Some(retention_failure(retention.status, retention.analysis_ms))
    }
    _ => None,
  }
}

fn retention_failure(status: HeapRetentionStatus, analysis_ms: i64) -> Finding {
  let evidence = match status {
    HeapRetentionStatus::CaptureFailed => {
      "The JVM could not write the shutdown heap dump, so retained objects are unknown."
    }
    HeapRetentionStatus::AnalysisTimedOut => {
      "Analysis of the shutdown heap dump timed out, so retained objects are unknown."
    }
    _ => "The shutdown heap dump could not be analyzed, so retained objects are unknown.",
  };
  Finding::new(
    "retention_failed",
    format!("{evidence} The attempt took {analysis_ms} ms."),
    "Class changes are still available. Rerun to retry the analysis.",
  )
}

pub(super) fn for_history(
  series: &HeapTrendSeries,
  holders: &[(usize, HeapHolder)],
) -> Vec<Finding> {
  let mut findings = Vec::new();
  let runs = series.runs.len();
  if let Some(signal) = series.signals.first() {
    findings.push(Finding::new(
      "recurring_growth",
      format!(
        "{} grew by at least {} in {} of {runs} runs, {}. The median growth was {} ({}% of the \
         shutdown heap).",
        signal.class_name,
        format_bytes(MIN_GROWTH_BYTES),
        signal.growing_runs,
        pattern_text(signal, runs),
        format_bytes(signal.median_delta_bytes),
        decimal(signal.median_growth_percent)
      ),
      "Inspect a growing run and follow its shutdown dominators to learn which object keeps this \
       class alive.",
    ));
  }
  // The latest run that names an object keeping the recurring class alive follows the lead.
  // Within that run the largest holding object is first, so it stays the maximum when scanning backwards.
  if let Some(lead) = series.signals.first().and_then(|signal| {
    holders
      .iter()
      .filter(|(_, holder)| holder.class_name == signal.class_name)
      .rev()
      .max_by_key(|(run, _)| *run)
  }) {
    findings.push(holder_finding(
      &lead.1,
      Some(lead.0 + 1),
      "recurring_growth_holder",
    ));
  }
  findings.extend(
    series
      .signals
      .iter()
      .filter_map(outcome_growth)
      .take(MAX_OUTCOME_FINDINGS),
  );
  findings.extend(dominator_growth(series).take(MAX_DOMINATOR_FINDINGS));
  if series.source != HeapSource::GoPprof
    && !series.signals.is_empty()
    && series
      .runs
      .iter()
      .all(|run| run.largest_retainers.is_none())
  {
    findings.push(Finding::new(
      "retention_unavailable",
      format!(
        "None of these runs analyzed the shutdown heap, so the objects that hold {} are unknown.",
        series.signals[0].class_name
      ),
      "Enable retainedObjects = true in heapDiagnostics and rerun, then inspect a growing run.",
    ));
  }
  findings.extend(mixed_workloads(series));
  findings
}

fn pattern_text(signal: &HeapGrowthSignal, runs: usize) -> String {
  match signal.pattern {
    HeapGrowthPattern::Sustained if signal.growing_runs == runs => "in every run".into(),
    HeapGrowthPattern::Sustained => {
      format!(
        "and in every run since run {}",
        signal.first_growing_run + 1
      )
    }
    HeapGrowthPattern::Stopped => format!(
      "in consecutive runs, most recently in run {}",
      signal.first_growing_run + signal.growing_runs
    ),
    HeapGrowthPattern::Intermittent => "in runs that are not consecutive".into(),
  }
}

fn outcome_growth(signal: &HeapGrowthSignal) -> Option<Finding> {
  let (passed, failed) = (
    signal.passed_median_delta_bytes?,
    signal.failed_median_delta_bytes?,
  );
  let (larger, smaller) = if failed >= passed {
    (failed, passed)
  } else {
    (passed, failed)
  };
  let ratio = ratio(larger, smaller);
  let outcome = if failed >= passed {
    "failing"
  } else {
    "passing"
  };
  (smaller > 0 && ratio >= OUTCOME_RATIO).then(|| {
    Finding::new(
      "outcome_correlated_growth",
      format!(
        "{} grew by a median of {} in failing runs and {} in passing runs, {} times more in {outcome} runs.",
        signal.class_name,
        format_bytes(failed),
        format_bytes(passed),
        decimal(ratio)
      ),
      "Failure paths such as retries can retain more objects without a larger leak. Compare \
       passing runs to learn the expected growth, then check what the failing tests retain.",
    )
  })
}

/// Largest reported object of one class at shutdown, compared between the first and last run that reported it.
fn dominator_growth(series: &HeapTrendSeries) -> impl Iterator<Item = Finding> {
  let mut reported: BTreeMap<&str, Vec<(usize, i64)>> = BTreeMap::new();
  for (index, run) in series.runs.iter().enumerate() {
    for (class, bytes) in run.largest_retainers.iter().flatten() {
      reported
        .entry(class.as_str())
        .or_default()
        .push((index, *bytes));
    }
  }
  let mut growth: Vec<_> = reported
    .into_iter()
    .map(|(class, sizes)| {
      let (first_run, first) = sizes[0];
      let (last_run, last) = sizes[sizes.len() - 1];
      (class, first_run, first, last_run, last, last - first)
    })
    .filter(|(_, _, _, _, _, growth)| *growth >= MIN_GROWTH_BYTES)
    .collect();
  growth.sort_by_key(|(_, _, _, _, _, growth)| std::cmp::Reverse(*growth));
  growth
    .into_iter()
    .map(|(class, first_run, first, last_run, last, growth)| {
      Finding::new(
        "dominator_growth",
        format!(
          "The largest reported {class} object retained {} in run {} and {} in run {}, an increase of {}.",
          format_bytes(first),
          first_run + 1,
          format_bytes(last),
          last_run + 1,
          format_bytes(growth)
        ),
        "Compare the shutdown dominators of these runs. The sizes come from separate processes and \
         can overlap.",
      )
    })
}

fn mixed_workloads(series: &HeapTrendSeries) -> Option<Finding> {
  let keys: Vec<&String> = series.comparability.varying_metadata.keys().collect();
  let counts = &series.comparability.test_counts;
  if keys.is_empty() && counts.min == counts.max {
    return None;
  }
  let mut differences = Vec::new();
  if !keys.is_empty() {
    let listed: Vec<String> = keys[..keys.len().min(MAX_LISTED_KEYS)]
      .iter()
      .map(|key| {
        let values = &series.comparability.varying_metadata[*key];
        format!("{key} ({})", values.join(", "))
      })
      .collect();
    let hidden = keys.len().saturating_sub(MAX_LISTED_KEYS);
    differences.push(format!(
      "They differ in {}{}.",
      listed.join("; "),
      if hidden > 0 {
        format!(" and {hidden} more keys")
      } else {
        String::new()
      }
    ));
  }
  if counts.min != counts.max {
    differences.push(format!("They ran {} to {} tests.", counts.min, counts.max));
  }
  Some(Finding::new(
    "mixed_workloads",
    format!(
      "These runs are not an identical workload. {}",
      differences.join(" ")
    ),
    "Narrow the history with metadata filters so the compared runs do similar work, then check \
     whether the growth remains.",
  ))
}

/// Bytes with a binary unit and at most one decimal, for example `64 KiB` or `1.5 MiB`.
pub(super) fn format_bytes(bytes: i64) -> String {
  const UNITS: [(&str, u64); 4] = [
    ("GiB", 1 << 30),
    ("MiB", 1 << 20),
    ("KiB", 1 << 10),
    ("B", 1),
  ];
  let absolute = bytes.unsigned_abs();
  let (unit, scale) = UNITS
    .iter()
    .find(|(_, scale)| absolute >= *scale)
    .unwrap_or(&UNITS[3]);
  let sign = if bytes < 0 { "-" } else { "" };
  match (absolute % scale) * 10 / scale {
    0 => format!("{sign}{} {unit}", absolute / scale),
    tenths => format!("{sign}{}.{tenths} {unit}", absolute / scale),
  }
}

/// Share in percent rounded to a whole number.
fn whole_percent(part: i64, whole: i128) -> i128 {
  ((i128::from(part) * 100 + whole / 2) / whole).max(0)
}

/// One decimal place, as text.
fn decimal(value: f64) -> String {
  format!("{value:.1}")
}

#[allow(clippy::cast_precision_loss)] // The ratio is a reading aid; byte counts stay exact.
fn ratio(larger: i64, smaller: i64) -> f64 {
  larger as f64 / smaller as f64
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::{
    heap::{
      HeapClassDelta, HeapComparability, HeapGrowthPattern, HeapHistogramReport, HeapRetention,
      HeapRetentionStatus, HeapSample, HeapTestCounts, HeapTrendRun,
    },
    storage::models::RunStatus,
  };

  const KIB: i64 = 1024;

  fn capture(classes: &[(&str, i64)], truncated: bool) -> HeapReport {
    HeapReport {
      histogram: HeapHistogramReport {
        source: HeapSource::TestJvm,
        runtime: "jvm".into(),
        baseline: HeapSample {
          captured_at: String::new(),
          capture_ms: 1,
          total_bytes: 1_000_000,
          total_instances: 10,
        },
        before_stop: HeapSample {
          captured_at: String::new(),
          capture_ms: 1,
          total_bytes: 2_000_000,
          total_instances: 20,
        },
        classes: classes
          .iter()
          .map(|(name, delta_bytes)| HeapClassDelta {
            name: (*name).into(),
            delta_bytes: *delta_bytes,
            delta_instances: 1,
          })
          .collect(),
        classes_truncated: truncated,
      },
      retention: None,
    }
  }

  fn kinds(findings: &[Finding]) -> Vec<&str> {
    findings
      .iter()
      .map(|finding| finding.kind.as_str())
      .collect()
  }

  #[test]
  fn a_holding_object_is_named_for_the_capture_and_for_the_latest_run_of_the_history() {
    let holder = HeapHolder {
      class_name: "app.Cache".into(),
      retained_bytes: 64 * KIB,
      retained_instances: 1,
      partial: true,
      holder_class: "app.Index".into(),
      held_by: Some(crate::proto::HeapRetainingReference {
        class_name: "app.Roots".into(),
        field_name: Some("index".into()),
      }),
    };
    assert_eq!(
      holder_finding(&holder, None, "growth_holder").evidence,
      "app.Index keeps at least 64 KiB of app.Cache alive in at least 1 instance. It is held by app.Roots.index."
    );
    let series = history(vec![signal(Some(64 * KIB), Some(320 * KIB))]);
    let findings = for_history(&series, &[(1, holder)]);
    assert_eq!(
      kinds(&findings),
      [
        "recurring_growth",
        "recurring_growth_holder",
        "outcome_correlated_growth",
        "dominator_growth"
      ]
    );
    assert_eq!(
      findings[1].evidence,
      "In run 2, app.Index kept at least 64 KiB of app.Cache alive in at least 1 instance. It is held by app.Roots.index."
    );
  }

  #[test]
  fn byte_sizes_use_binary_units_with_at_most_one_decimal() {
    for (bytes, text) in [
      (0, "0 B"),
      (1, "1 B"),
      (1_536, "1.5 KiB"),
      (64 * KIB, "64 KiB"),
      (1_572_864, "1.5 MiB"),
      (-64 * KIB, "-64 KiB"),
    ] {
      assert_eq!(format_bytes(bytes), text);
    }
  }

  #[test]
  fn growth_is_called_concentrated_only_when_one_class_covers_at_least_half_of_several() {
    assert_eq!(
      kinds(&for_capture(&capture(&[("app.Solo", 900)], false), &[])),
      Vec::<&str>::new()
    );
    assert_eq!(
      kinds(&for_capture(
        &capture(&[("app.A", 40), ("app.B", 30), ("app.C", 30)], false),
        &[]
      )),
      Vec::<&str>::new()
    );
    let findings = for_capture(&capture(&[("app.A", 900), ("app.B", 100)], true), &[]);
    assert_eq!(kinds(&findings), ["partial_capture", "growth_concentrated"]);
    assert!(findings[1].evidence.starts_with("app.A accounts for 90% of the growth in this capture: 900 B of the 1000 B that 2 growing classes added."));
  }

  #[test]
  fn retention_is_suggested_only_for_jvm_captures_with_notable_growth() {
    let growth = capture(&[("app.A", 64 * KIB)], false);
    assert_eq!(kinds(&for_capture(&growth, &[])), ["retention_unavailable"]);
    assert_eq!(
      kinds(&for_capture(&capture(&[("app.A", 63 * KIB)], false), &[])),
      Vec::<&str>::new()
    );
    let mut go = capture(&[("checkout.cachePrice:42", 64 * KIB)], false);
    go.histogram.source = HeapSource::GoPprof;
    assert_eq!(kinds(&for_capture(&go, &[])), Vec::<&str>::new());
    let mut timed_out = growth.clone();
    timed_out.retention = Some(HeapRetention {
      status: HeapRetentionStatus::AnalysisTimedOut,
      capture_ms: 10,
      analysis_ms: 30_001,
      objects: Vec::new(),
    });
    let findings = for_capture(&timed_out, &[]);
    assert_eq!(kinds(&findings), ["retention_failed"]);
    assert!(
      findings[0].evidence.contains("timed out") && findings[0].evidence.contains("30001 ms")
    );
  }

  fn history_run(status: RunStatus, retainers: Option<[(&str, i64); 1]>) -> HeapTrendRun {
    HeapTrendRun {
      largest_retainers: retainers.map(|entries| {
        entries
          .into_iter()
          .map(|(name, bytes)| (name.to_string(), bytes))
          .collect()
      }),
      run_id: String::new(),
      started_at: String::new(),
      status,
      baseline_bytes: 1_000_000,
      before_stop_bytes: 2_000_000,
      classes_truncated: false,
      metadata: BTreeMap::from([("branch".into(), "main".into())]),
      total_tests: 6,
    }
  }

  fn signal(passed: Option<i64>, failed: Option<i64>) -> HeapGrowthSignal {
    HeapGrowthSignal {
      class_name: "app.Cache".into(),
      growing_runs: 4,
      delta_bytes_by_run: vec![],
      delta_instances_by_run: vec![],
      pattern: HeapGrowthPattern::Sustained,
      first_growing_run: 0,
      median_delta_bytes: passed.unwrap_or(0).max(failed.unwrap_or(0)),
      max_delta_bytes: 0,
      median_growth_percent: 1.0,
      passed_median_delta_bytes: passed,
      failed_median_delta_bytes: failed,
    }
  }

  fn history(signals: Vec<HeapGrowthSignal>) -> HeapTrendSeries {
    HeapTrendSeries {
      source: HeapSource::TestJvm,
      runtime: "jvm".into(),
      runs: vec![
        history_run(RunStatus::Passed, Some([("app.Index", 1024)])),
        history_run(RunStatus::Failed, None),
        history_run(
          RunStatus::Passed,
          Some([("app.Index", 2 * 1024 * 1024 + 1024)]),
        ),
        history_run(RunStatus::Failed, None),
      ],
      comparability: HeapComparability {
        varying_metadata: BTreeMap::new(),
        test_counts: HeapTestCounts { min: 6, max: 6 },
      },
      signals,
      signals_truncated: false,
      findings: Vec::new(),
    }
  }

  #[test]
  fn history_findings_rank_the_lead_then_its_context() {
    let series = history(vec![signal(Some(64 * KIB), Some(320 * KIB))]);
    let findings = for_history(&series, &[]);
    assert_eq!(
      kinds(&findings),
      [
        "recurring_growth",
        "outcome_correlated_growth",
        "dominator_growth"
      ]
    );
    assert!(findings[0].evidence.starts_with(
      "app.Cache grew by at least 64 KiB in 4 of 4 runs, in every run. The median growth was 320 KiB (1.0% of the shutdown heap)."
    ));
    assert!(findings[1].evidence.starts_with(
      "app.Cache grew by a median of 320 KiB in failing runs and 64 KiB in passing runs, 5.0 times more in failing runs."
    ));
    assert!(findings[2].evidence.starts_with(
      "The largest reported app.Index object retained 1 KiB in run 1 and 2 MiB in run 3, an increase of 2 MiB."
    ));
    // The outcome finding needs a real difference between passing and failing runs.
    let equal = history(vec![signal(Some(64 * KIB), Some(64 * KIB))]);
    assert_eq!(
      kinds(&for_history(&equal, &[])),
      ["recurring_growth", "dominator_growth"]
    );
    // A class that is not among the reported dominators adds no finding of its own.
    let unreported = history(vec![signal(Some(64 * KIB), None)]);
    assert_eq!(
      kinds(&for_history(&unreported, &[])),
      ["recurring_growth", "dominator_growth"]
    );
  }

  #[test]
  fn missing_retention_analysis_and_differing_workloads_are_reported_last() {
    let series = HeapTrendSeries {
      source: HeapSource::TestJvm,
      runtime: "jvm".into(),
      runs: (0..2)
        .map(|_| history_run(RunStatus::Passed, None))
        .collect(),
      comparability: HeapComparability {
        varying_metadata: BTreeMap::from([(
          "branch".into(),
          vec!["main".into(), "release".into()],
        )]),
        test_counts: HeapTestCounts { min: 6, max: 8 },
      },
      signals: vec![signal(Some(64 * KIB), None)],
      signals_truncated: false,
      findings: Vec::new(),
    };
    let findings = for_history(&series, &[]);
    assert_eq!(
      kinds(&findings),
      [
        "recurring_growth",
        "retention_unavailable",
        "mixed_workloads"
      ]
    );
    assert!(
      findings[2]
        .evidence
        .ends_with("They differ in branch (main, release). They ran 6 to 8 tests.")
    );
  }
}

//! Run in release mode. Set STOVE_BENCH_COUNT_ALLOCATIONS at build time to measure
//! Rust allocator requests instead of wall time, so instrumentation cannot bias timing.
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::Instant;

use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::{Compression, write::GzEncoder};
use serde_json::json;
use sha2::{Digest, Sha256};
use stove::profiling::{ProfileQuery, StoredChunk, report};
use stove::storage::repository::Repository;

const COUNT: bool = option_env!("STOVE_BENCH_COUNT_ALLOCATIONS").is_some();
thread_local! {
  static COUNTS: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
}

struct Allocator;
#[global_allocator]
static ALLOCATOR: Allocator = Allocator;

fn request(bytes: usize) {
  if COUNT {
    COUNTS.update(|(calls, total)| (calls + 1, total + bytes as u64));
  }
}

// SAFETY: each operation forwards its pointer and layout unchanged to System.
unsafe impl GlobalAlloc for Allocator {
  unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
    request(layout.size());
    unsafe { System.alloc(layout) }
  }
  unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
    request(layout.size());
    unsafe { System.alloc_zeroed(layout) }
  }
  unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
    request(size);
    unsafe { System.realloc(ptr, layout, size) }
  }
  unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
    unsafe { System.dealloc(ptr, layout) }
  }
}

fn seed(leaves: usize, memory: bool) -> anyhow::Result<Repository> {
  let repo = Repository::connect_sqlite(":memory:", &Default::default())?;
  repo.save_run_start("bench", "checkout", "2026-01-01T00:00:00Z", &[])?;
  let mut frames = vec![json!({"name":"runtime.Thread.run","file":"Thread.java","line":1})];
  let (metric, unit) = if memory {
    for i in 1..32 {
      frames.push(json!({"name":format!("vendor.Call{i}"), "file":"Call.java", "line":i}));
    }
    ("memory:alloc_in_new_tlab_bytes", "bytes")
  } else {
    ("cpu:cpu", "nanoseconds")
  };
  let callers: Vec<_> = (0..frames.len()).collect();
  let mut samples = Vec::with_capacity(leaves);
  for i in 1..=leaves {
    let package = if i % 8 == 0 {
      "app.checkout"
    } else {
      "vendor.library"
    };
    frames.push(json!({
      "name": format!("{package}.Processor{i:04}.process"),
      "file": format!("src/main/java/checkout/Processor{i:04}.java"), "line": 42
    }));
    let mut ids = callers.clone();
    ids.push(frames.len() - 1);
    samples.push(json!({"frame_ids":ids,"value":1 + i % 23,"labels":{}}));
  }
  let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
  serde_json::to_writer(
    &mut gzip,
    &json!({"frame_table":frames, "sample_rate":100,
    "profiles":[{"metric":metric,"unit":unit,"samples":samples}]}),
  )?;
  repo.save_profile(&StoredChunk {
    id: "cpu".into(),
    run_id: "bench".into(),
    service: "checkout".into(),
    instance: "one".into(),
    from_ms: 0,
    until_ms: 1000,
    payload: gzip.finish()?,
  })?;
  Ok(repo)
}

fn main() -> anyhow::Result<()> {
  for (leaves, prefix, memory) in [
    (16, None, false),
    (4096, None, false),
    (4096, Some("app.checkout"), false),
    (4096, None, true),
  ] {
    let repo = seed(leaves, memory)?;
    let query = ProfileQuery {
      package_prefixes: prefix.map(str::to_owned),
      ..Default::default()
    };
    let run = || report(&repo, "bench", &query);
    let result = run()?;
    assert_eq!(result.series[0].sample_records, leaves);
    let visible = if prefix.is_some() { leaves / 8 } else { leaves };
    assert_eq!(result.series[0].stacks.len(), visible.min(200));
    let digest = STANDARD.encode(Sha256::digest(serde_json::to_vec(&result)?));
    let metric = result.series[0].metric.clone();
    drop(result);
    for _ in 0..5 {
      drop(run()?);
    }

    let mut measurements = Vec::new();
    for _ in 0..31 {
      let before = COUNTS.get();
      let start = Instant::now();
      let result = std::hint::black_box(run()?);
      let elapsed = start.elapsed().as_nanos();
      let (calls, bytes) = COUNTS.get();
      drop(result);
      measurements.push(if COUNT {
        json!({"calls": calls - before.0, "bytes": bytes - before.1})
      } else {
        json!({"ns": elapsed})
      });
    }
    println!(
      "{}",
      json!({"metric":metric,"leaves":leaves, "prefix":prefix, "sha256":digest, "samples":measurements})
    );
  }
  Ok(())
}

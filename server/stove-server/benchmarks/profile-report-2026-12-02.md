# Stove Server profiling and PostgreSQL benchmarks · 2 December 2026

The largest allocation saving was on an unfiltered CPU report with 4,096 distinct
leaf methods: **1,473,350 fewer bytes requested per report (18.5%)**. Focusing on
application code saved less because the previous version already filtered frames
before creating hotspots. All three serialized reports matched their baseline
SHA-256 digest. Elapsed time did not improve consistently.

## Profile report

Baseline: `b819c26b`. Candidate: the same revision with the changes to
`src/profiling/query.rs` (Git blob `49445ddacf7a`). Both used the same
[benchmark](../examples/benchmark_profiles.rs), release settings and locked
dependencies on an Apple M5 Pro, macOS 27.2.1, Rust 1.100.1.

| Recording / query | Rust allocation calls, before → after | Requested bytes, before → after | Median time, before → after | p95 time, before → after |
| --- | ---: | ---: | ---: | ---: |
| 16 leaf methods, all code | 294 → 261 | 116,333 → 113,076 (−2.8%) | 60.9 → 64.8 µs | 123.8 → 122.5 µs |
| 4,096 leaf methods, all code | 35,264 → 26,709 | 7,951,441 → 6,478,091 (−18.5%) | 3.82 → 3.56 ms | 5.04 → 4.85 ms |
| Same 4,096, application package only (512 leaves) | 28,088 → 26,703 | 5,815,532 → 5,679,411 (−2.3%) | 3.13 → 3.32 ms | 3.80 → 5.38 ms |

Each query read a gzip-compressed recording from in-memory SQLite. The synthetic
stacks share one caller and have distinct weighted leaves. Measurement starts at
the Rust `report` call and ends when it returns: database reads, decoding,
aggregation and ranking are included; fixture setup, serialization, network
transport and dropping the returned report are excluded.

Allocation counts were identical across 31 measured calls per case. They count
Rust allocator requests on the calling thread, including the full requested size
of reallocations; they do not measure peak or retained memory, or SQLite's native
allocations. Timing used separate binaries with counting compiled out: five warmup
calls per case per process, then 31 measurements. Four processes per revision
gave 124 samples per case, with run order ABBA BAAB (A = baseline). Process
medians for the large unfiltered query ranged from 3.29–4.26 ms before and
2.98–4.41 ms after. Treat latency differences as local observations.

## PostgreSQL load suite

The existing [load suite](../acceptance-tests/load.rs) ran on PostgreSQL 18.6
in Docker, with a fresh database each time. Each run seeded 50,000 runs and one
run with 2,000 tests, then issued 120 mixed dashboard, REST and MCP requests
with 12 concurrent clients. This measures dashboard reads, not profile ranking.

| Release build | Overall p95 for each of four runs | Median run p95 | Slowest request |
| --- | --- | ---: | ---: |
| Baseline | 170, 179, 155, 160 ms | 165 ms | 238 ms |
| Candidate | 169, 161, 170, 187 ms | 169.5 ms | 259 ms |

All eight runs passed the 2,000 ms p95 budget, including each of the 12 request
types. The overall p95 ranges overlap. The ordinary debug load suite also passed
on the candidate (148 ms p95).

## Reproduce

From `server/stove-server` in each checkout, use the same copy of
`examples/benchmark_profiles.rs` (copy it into the baseline checkout). If
`spa/dist` is missing, first run `(cd spa && npm ci && npm run build:assets)`
to generate the assets that the Rust server embeds.

```sh
export SKIP_SPA_BUILD=1
unset STOVE_BENCH_COUNT_ALLOCATIONS
cargo run --release --locked --example benchmark_profiles
STOVE_BENCH_COUNT_ALLOCATIONS=1 cargo run --release --locked --example benchmark_profiles
cargo test --release --locked --test load -- --nocapture
```

The example prints one JSON line per case with its digest and raw measurements.
For a timing comparison, prebuild both revisions, then run their timing binaries
in alternating order without compiling or running the load suite concurrently.

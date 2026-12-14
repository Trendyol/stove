# CPU and allocation report costs, 14 December 2026

Compared local checkpoint `8a0c6d4b` with the profiling changes in this checkout.
Both builds used the updated [benchmark](../examples/benchmark_profiles.rs).
The serialized report SHA-256 matched across builds for every case.

| Profile | Median ms | p95 ms | Rust allocation calls | Requested bytes |
| --- | ---: | ---: | ---: | ---: |
| CPU, 16 leaves | 0.0492 → 0.0510 | 0.0635 → 0.0798 | 261 → 259 | 113,100 → 82,986 |
| CPU, 4,096 leaves | 2.815 → 2.238 | 2.954 → 2.321 | 26,709 → 17,716 | 6,478,115 → 6,314,609 |
| CPU, 512 of 4,096 leaves in focus | 2.704 → 2.208 | 2.907 → 2.390 | 26,703 → 17,718 | 5,679,435 → 5,474,929 |
| JVM allocation, 4,096 leaves | 21.756 → 12.307 | 23.897 → 13.343 | 67,832 → 46,532 | 13,592,108 → 10,735,354 |

CPU stacks have one shared caller. Allocation stacks have 32. The larger gain
reflects the cost of comparing long shared paths during aggregation. The small
CPU case took 1.8 microseconds longer at the median and 16.3 longer at p95.

For each revision, use the [release commands](profile-report-2026-12-02.md#reproduce)
for the timing and counting binaries. Copy the updated example into the baseline
before building. Run the prebuilt timing binaries in ABBA BAAB order, with A
as the checkpoint. Each process runs five warmups and 31 measurements per case
for 124 timed reports per revision. Allocation figures are from the first
instrumented call after warmup. Hash table iteration can vary between processes.

The measurements cover report generation from gzipped synthetic data in
in-memory SQLite. They exclude ingestion, serialization, transport, and dropping
the report. Requested bytes include reallocations and exclude native SQLite
memory. The separate server test below measures process memory under load.

## Concurrent PostgreSQL requests

Both builds in this comparison include the stack ranking improvements.
The baseline used one query per chunk. The candidate also batches reads,
reuses gzip output buffers and aggregates trend values directly from leaves.

| Median across four server processes | Before | After |
| --- | ---: | ---: |
| Wall time for 160 requests | 1.702 s | 0.530 s |
| Server CPU time | 4.527 s | 3.330 s |
| Peak resident memory | 55.1 MiB | 56.6 MiB |

| Endpoint | Median ms | p95 ms |
| --- | ---: | ---: |
| Run profile | 79.28 → 26.66 | 94.55 → 31.02 |
| Two-run trend | 156.94 → 37.17 | 189.10 → 42.75 |
| JFR upload | 14.89 → 14.82 | 20.85 → 18.16 |

The local test used release builds, macOS and PostgreSQL 18.7 in Docker.
Each process served eight concurrent HTTP clients issuing 40 repetitions of
two report requests, one trend request and one upload. Each of two runs held
96 copies of the normalized [JFR fixture](../tests/fixtures/profiling/dump1.jfr.gz)
with different IDs and windows. Uploads used the same fixture and its labels,
distinct timestamps and a separate run. All responses returned HTTP 200 and
the response body digest prefixes matched. Each report returned the expected
CPU total. Batching reduced the 96 payload reads to six plus the same index
query. A batch holds up to 16 chunks and 1 MiB of stored data, with a larger
chunk read alone.

Runs alternated ABBA BAAB. Endpoint statistics pool requests across the four
processes per build. Process measurements use macOS wait4 user and system
CPU time and maximum RSS, including startup and shutdown, excluding PostgreSQL
and clients. The baseline logged a PostgreSQL driver panic on shutdown in all
four runs. The updated server shut down cleanly in all four.

A separate 32-chunk trial completed faster (0.373 s) but increased peak RSS
by about 5 MiB over its baseline. The 16-chunk limit kept the increase to
about 1.5 MiB. These results describe a local fixture workload. Measure again
with representative recording sizes, network latency and concurrency before
sizing a production deployment.

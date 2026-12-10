#![deny(clippy::all)]
#![warn(clippy::pedantic)]
// Allow these pedantic lints project-wide — they conflict with our conventions.
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::missing_errors_doc)]
#![allow(clippy::missing_panics_doc)]
#![allow(clippy::redundant_closure_for_method_calls)]

pub const STOVE_SERVER_VERSION: &str = env!("STOVE_VERSION");

pub(crate) mod agent_setup;
mod application_metrics;
pub mod config;
pub(crate) mod error;
pub mod finding;
pub(crate) mod focus;
pub mod grpc;
pub(crate) mod heap;
mod history;
pub mod http;
pub mod ingest;
pub(crate) mod mcp;
pub(crate) mod metrics;
pub(crate) mod navigation;
pub mod profiling;
pub mod run_expiry;
pub mod skills;
pub mod storage;

/// Generated protobuf types from shared `.proto` contract.
// async-trait emits a redundant must_use attribute on generated service futures.
#[allow(clippy::pedantic, clippy::double_must_use)]
pub mod proto {
  tonic::include_proto!("stove.dashboard.v1");
}

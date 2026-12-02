use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand, ValueEnum};
use serde::Deserialize;

pub const DEFAULT_RUN_IDLE_TIMEOUT_SECONDS: u64 = 3600;

const DEFAULT_HTTP_PORT: u16 = 4040;
const DEFAULT_GRPC_PORT: u16 = 4041;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum LogFormat {
  #[default]
  Json,
  Text,
}

/// Event counts per transport batch and per ordered PostgreSQL transaction.
#[derive(Clone, Copy, Debug)]
pub struct EventBatching {
  pub(crate) http: usize,
  pub(crate) grpc: u16,
  pub(crate) postgres_group: usize,
}

impl Default for EventBatching {
  fn default() -> Self {
    Self {
      http: 256,
      grpc: 256,
      postgres_group: 32,
    }
  }
}

impl EventBatching {
  pub fn new(http_batch_size: usize, postgres_group_size: usize) -> Result<Self> {
    Self {
      http: http_batch_size,
      postgres_group: postgres_group_size,
      ..Self::default()
    }
    .validated()
  }

  fn validated(self) -> Result<Self> {
    for (name, value) in [
      ("http_batch_size", self.http),
      ("grpc_batch_size", usize::from(self.grpc)),
      ("postgres_group_size", self.postgres_group),
    ] {
      anyhow::ensure!(
        (1..=1024).contains(&value),
        "{name} must be between 1 and 1024, got {value}"
      );
    }
    Ok(self)
  }
}

/// Resolved server configuration. Command-line arguments and environment variables
/// override values loaded from the optional TOML or JSON configuration file.
#[allow(clippy::struct_excessive_bools)] // CLI flags are naturally bool-heavy
pub struct Config {
  pub event_batching: EventBatching,
  pub http_event_limit_bytes: usize,
  pub log_format: LogFormat,
  pub public_url: Option<String>,
  pub port: u16,
  pub grpc_port: u16,
  pub db: String,
  pub database_url: Option<String>,
  pub retention: crate::storage::repository::RetentionPolicy,
  pub run_idle_timeout_seconds: u64,
  pub clear: bool,
  pub fresh_start: bool,
  pub update_skills: bool,
  pub no_skills_check: bool,
  pub command: Option<StoveCommand>,
}

/// Command-line and environment overrides. Optional value types preserve whether
/// an override was supplied, which is required for deterministic file merging.
#[derive(Parser)]
#[command(
  name = "stove",
  about = "Stove Server \u{2014} local e2e test observability",
  version = env!("STOVE_VERSION")
)]
#[allow(clippy::struct_excessive_bools)] // CLI flags are naturally bool-heavy
struct CliConfig {
  /// Log output format (default: json)
  #[arg(long, env = "STOVE_LOG_FORMAT", value_enum)]
  log_format: Option<LogFormat>,

  /// Browser-accessible URL, including an optional gateway path prefix
  #[arg(long, env = "STOVE_PUBLIC_URL")]
  public_url: Option<String>,
  /// Path to a TOML server configuration file
  #[arg(long, env = "STOVE_CONFIG_FILE", value_name = "PATH")]
  config_file: Option<PathBuf>,

  /// HTTP port for the web UI and REST API
  #[arg(long, env = "STOVE_PORT")]
  port: Option<u16>,

  /// gRPC port for receiving events from Stove test process
  #[arg(long, env = "STOVE_GRPC_PORT")]
  grpc_port: Option<u16>,

  /// Path to `SQLite` database file
  #[arg(long, env = "STOVE_DB")]
  db: Option<PathBuf>,

  /// `PostgreSQL` connection URL. When set, it replaces the local `SQLite` database.
  #[arg(long, env = "STOVE_DATABASE_URL", conflicts_with = "database_url_file")]
  database_url: Option<String>,

  /// Read the `PostgreSQL` connection URL from this file
  #[arg(
    long,
    env = "STOVE_DATABASE_URL_FILE",
    value_name = "PATH",
    conflicts_with = "database_url"
  )]
  database_url_file: Option<PathBuf>,

  /// Passed runs kept per application (default 3). Zero keeps unlimited history.
  #[arg(long, env = "STOVE_RETENTION_PASSED_RUNS_PER_APP")]
  retention_passed_runs_per_app: Option<usize>,

  /// Failed runs kept per application (default 5). Zero keeps unlimited history.
  #[arg(long, env = "STOVE_RETENTION_FAILED_RUNS_PER_APP")]
  retention_failed_runs_per_app: Option<usize>,

  /// Ordered metadata retention rules as a JSON array. Admin changes persist.
  #[arg(long, env = "STOVE_RETENTION_RULES")]
  retention_rules: Option<String>,

  /// Maximum events per HTTP batch, advertised to clients (1..=1024; default 256).
  #[arg(long, env = "STOVE_HTTP_BATCH_SIZE")]
  http_batch_size: Option<usize>,

  /// Maximum events per gRPC batch, advertised to clients (1..=1024; default 256).
  #[arg(long, env = "STOVE_GRPC_BATCH_SIZE")]
  grpc_batch_size: Option<u16>,

  /// Maximum events per PostgreSQL ingestion transaction (1..=1024; default 32).
  #[arg(long, env = "STOVE_POSTGRES_GROUP_SIZE")]
  postgres_group_size: Option<usize>,

  /// Maximum HTTP event request size in MiB (default 64).
  #[arg(long, env = "STOVE_HTTP_EVENT_LIMIT_MIB")]
  http_event_limit_mib: Option<u16>,

  /// Idle seconds before deleting an inactive running run. Zero disables expiry; Admin changes persist across restarts.
  #[arg(long, env = "STOVE_RUN_IDLE_TIMEOUT_SECONDS")]
  run_idle_timeout_seconds: Option<u64>,

  /// Clear all stored runs and exit
  #[arg(long)]
  clear: bool,

  /// Drop and recreate the database from scratch (backs up existing file first)
  #[arg(long)]
  fresh_start: bool,

  /// Fetch and apply Stove agent skills to .agents/skills/stove on startup without prompting.
  /// Useful for automation inside repositories.
  #[arg(long)]
  update_skills: bool,

  /// Skip the startup Stove agent skills check entirely.
  #[arg(long)]
  no_skills_check: bool,

  /// Optional subcommand. When omitted, the server runs the dashboard.
  #[command(subcommand)]
  command: Option<StoveCommand>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileConfig {
  http_batch_size: Option<usize>,
  grpc_batch_size: Option<u16>,
  postgres_group_size: Option<usize>,
  http_event_limit_mib: Option<u16>,
  log_format: Option<LogFormat>,
  run_idle_timeout_seconds: Option<u64>,
  public_url: Option<String>,
  port: Option<u16>,
  grpc_port: Option<u16>,
  db: Option<PathBuf>,
  database_url: Option<String>,
  database_url_file: Option<PathBuf>,
  retention_passed_runs_per_app: Option<usize>,
  retention_failed_runs_per_app: Option<usize>,
  retention_rules: Option<Vec<crate::storage::repository::RetentionRule>>,
}

/// Top-level subcommands for the Stove Server.
#[derive(Subcommand, Debug)]
pub enum StoveCommand {
  /// Manage Stove agent skills under the current project.
  Skills {
    #[command(subcommand)]
    command: SkillsCommand,
  },
}

/// Agent conventions used by standalone skill installation and MCP setup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum SkillAgent {
  #[default]
  Universal,
  Codex,
  Claude,
  Cursor,
  Opencode,
}

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
pub enum SkillName {
  #[default]
  Stove,
  StoveServer,
}

impl SkillName {
  pub(crate) fn directory(self) -> &'static str {
    match self {
      Self::Stove => "stove",
      Self::StoveServer => "stove-server",
    }
  }
}

/// Installation is project-scoped unless a destination is explicitly selected.
#[derive(Args, Debug, Default)]
#[allow(clippy::struct_excessive_bools)] // Independent installation switches.
pub struct SkillInstallOptions {
  /// Install the test-authoring skill or the server configuration skill.
  #[arg(long, value_enum, default_value = "stove")]
  pub skill: SkillName,

  /// Install in the current directory instead of the Git root (legacy alias for --path .).
  /// Installation replaces the selected Stove skill directory.
  #[arg(long, conflicts_with_all = ["path", "global"])]
  pub force: bool,

  /// Project directory to configure, including directories outside Git.
  #[arg(long, value_name = "DIRECTORY", conflicts_with = "global")]
  pub path: Option<PathBuf>,

  /// Install for the current user, across projects.
  #[arg(long)]
  pub global: bool,

  /// Agent to configure. Universal uses .agents/skills and does not configure MCP.
  #[arg(long, value_enum, default_value = "universal")]
  pub agent: SkillAgent,

  /// Copy a local Stove skill directory instead of downloading from GitHub.
  #[arg(long, value_name = "SKILL_DIRECTORY")]
  pub source: Option<PathBuf>,

  /// Show destinations and configuration without downloading or writing files.
  #[arg(long)]
  pub dry_run: bool,

  /// Also configure the selected agent's Stove MCP connection.
  #[arg(long)]
  pub configure_mcp: bool,

  /// MCP endpoint for a local or shared Stove server.
  #[arg(long, value_name = "URL", requires = "configure_mcp")]
  pub mcp_url: Option<String>,
}

/// `stove skills <...>` subcommands.
#[derive(Subcommand, Debug)]
pub enum SkillsCommand {
  /// Install or update Stove skills; optionally configure an agent's MCP connection.
  Install(SkillInstallOptions),
}

impl Config {
  pub fn parse() -> Result<Self> {
    Self::resolve(CliConfig::parse())
  }

  pub fn try_parse_from<I, T>(arguments: I) -> Result<Self>
  where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
  {
    Self::resolve(CliConfig::try_parse_from(arguments)?)
  }

  fn resolve(cli: CliConfig) -> Result<Self> {
    let file = cli
      .config_file
      .as_deref()
      .map(load_config_file)
      .transpose()?;
    let file_base = cli.config_file.as_deref().and_then(Path::parent);

    let database_url = resolve_database_url(&cli, file.as_ref(), file_base)?;
    let db = cli.db.map_or_else(
      || {
        file
          .as_ref()
          .and_then(|config| config.db.clone())
          .map_or_else(default_db_path, |path| resolve_path(&path, file_base))
      },
      |path| path.to_string_lossy().into_owned(),
    );

    let public_url = cli
      .public_url
      .or_else(|| file.as_ref().and_then(|config| config.public_url.clone()))
      .map(|value| crate::navigation::validate_public_url(&value).map_err(anyhow::Error::msg))
      .transpose()?;
    let defaults = crate::storage::repository::RetentionPolicy::default();
    let retention = crate::storage::repository::RetentionPolicy {
      passed_runs_per_app: cli
        .retention_passed_runs_per_app
        .or_else(|| file.as_ref().and_then(|c| c.retention_passed_runs_per_app))
        .unwrap_or(defaults.passed_runs_per_app),
      failed_runs_per_app: cli
        .retention_failed_runs_per_app
        .or_else(|| file.as_ref().and_then(|c| c.retention_failed_runs_per_app))
        .unwrap_or(defaults.failed_runs_per_app),
      rules: cli
        .retention_rules
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .context("parse retention_rules as a JSON array")?
        .or_else(|| file.as_ref().and_then(|c| c.retention_rules.clone()))
        .unwrap_or_default(),
    };
    retention.validate()?;
    let http_event_limit_mib = cli
      .http_event_limit_mib
      .or_else(|| file.as_ref().and_then(|config| config.http_event_limit_mib))
      .unwrap_or(crate::http::server::DEFAULT_HTTP_EVENT_LIMIT_MIB);
    anyhow::ensure!(
      (1..=2047).contains(&http_event_limit_mib),
      "HTTP event limit must be between 1 and 2047 MiB"
    );
    let batch_defaults = EventBatching::default();
    let event_batching = EventBatching {
      http: cli
        .http_batch_size
        .or_else(|| file.as_ref().and_then(|c| c.http_batch_size))
        .unwrap_or(batch_defaults.http),
      grpc: cli
        .grpc_batch_size
        .or_else(|| file.as_ref().and_then(|c| c.grpc_batch_size))
        .unwrap_or(batch_defaults.grpc),
      postgres_group: cli
        .postgres_group_size
        .or_else(|| file.as_ref().and_then(|c| c.postgres_group_size))
        .unwrap_or(batch_defaults.postgres_group),
    }
    .validated()?;
    Ok(Self {
      event_batching,
      http_event_limit_bytes: usize::from(http_event_limit_mib) * 1024 * 1024,
      log_format: cli
        .log_format
        .or_else(|| file.as_ref().and_then(|config| config.log_format))
        .unwrap_or_default(),
      run_idle_timeout_seconds: cli
        .run_idle_timeout_seconds
        .or_else(|| {
          file
            .as_ref()
            .and_then(|config| config.run_idle_timeout_seconds)
        })
        .unwrap_or(DEFAULT_RUN_IDLE_TIMEOUT_SECONDS),
      public_url,
      port: cli
        .port
        .or_else(|| file.as_ref().and_then(|config| config.port))
        .unwrap_or(DEFAULT_HTTP_PORT),
      grpc_port: cli
        .grpc_port
        .or_else(|| file.as_ref().and_then(|config| config.grpc_port))
        .unwrap_or(DEFAULT_GRPC_PORT),
      db,
      database_url,
      retention,
      clear: cli.clear,
      fresh_start: cli.fresh_start,
      update_skills: cli.update_skills,
      no_skills_check: cli.no_skills_check,
      command: cli.command,
    })
  }
}

fn load_config_file(path: &Path) -> Result<FileConfig> {
  let contents = std::fs::read_to_string(path)
    .with_context(|| format!("read Stove configuration file {}", path.display()))?;
  let extension = path
    .extension()
    .and_then(|extension| extension.to_str())
    .map(str::to_ascii_lowercase);
  match extension.as_deref() {
    Some("json") => parse_config(&contents, config_rs::FileFormat::Json)
      .with_context(|| format!("parse JSON Stove configuration file {}", path.display())),
    Some("toml") => parse_config(&contents, config_rs::FileFormat::Toml)
      .with_context(|| format!("parse TOML Stove configuration file {}", path.display())),
    _ => parse_extensionless_config(&contents, path),
  }
}

fn parse_extensionless_config(contents: &str, path: &Path) -> Result<FileConfig> {
  match parse_config(contents, config_rs::FileFormat::Toml) {
    Ok(config) => Ok(config),
    Err(toml_error) => parse_config(contents, config_rs::FileFormat::Json).map_err(|json_error| {
      anyhow::anyhow!(
        "parse Stove configuration file {} as TOML or JSON; TOML: {}; JSON: {}",
        path.display(),
        toml_error,
        json_error
      )
    }),
  }
}

fn parse_config(contents: &str, format: config_rs::FileFormat) -> Result<FileConfig> {
  config_rs::Config::builder()
    .add_source(config_rs::File::from_str(contents, format))
    .build()?
    .try_deserialize()
    .map_err(Into::into)
}

fn resolve_database_url(
  cli: &CliConfig,
  file: Option<&FileConfig>,
  file_base: Option<&Path>,
) -> Result<Option<String>> {
  if cli.database_url.is_some() || cli.database_url_file.is_some() {
    return database_url_from_sources(
      cli.database_url.as_deref(),
      cli.database_url_file.as_deref(),
      None,
    );
  }

  let Some(file) = file else {
    return Ok(None);
  };
  database_url_from_sources(
    file.database_url.as_deref(),
    file.database_url_file.as_deref(),
    file_base,
  )
}

fn database_url_from_sources(
  inline: Option<&str>,
  file_path: Option<&Path>,
  relative_to: Option<&Path>,
) -> Result<Option<String>> {
  match (inline, file_path) {
    (Some(_), Some(_)) => bail!(
      "configure only one of database_url and database_url_file (or their CLI/environment equivalents)"
    ),
    (Some(url), None) => validate_database_url(url).map(Some),
    (None, Some(path)) => {
      let path = rebase_path(path, relative_to);
      let contents = std::fs::read_to_string(&path)
        .with_context(|| format!("read PostgreSQL connection URL from {}", path.display()))?;
      validate_database_url(contents.trim()).map(Some)
    }
    (None, None) => Ok(None),
  }
}

fn validate_database_url(url: &str) -> Result<String> {
  if url.is_empty() {
    bail!("PostgreSQL connection URL must not be empty");
  }
  Ok(url.to_string())
}

fn resolve_path(path: &Path, relative_to: Option<&Path>) -> String {
  rebase_path(path, relative_to)
    .to_string_lossy()
    .into_owned()
}

fn rebase_path(path: &Path, relative_to: Option<&Path>) -> PathBuf {
  if path.is_absolute() {
    path.to_path_buf()
  } else if let Some(base) = relative_to {
    base.join(path)
  } else {
    path.to_path_buf()
  }
}

/// If `--fresh-start` is set, backs up the existing database file and deletes the original.
/// Returns `Ok(Some(backup_path))` if a backup was created, `Ok(None)` if no file existed.
/// Skips in-memory databases.
pub fn handle_fresh_start(db_path: &str) -> std::io::Result<Option<String>> {
  if db_path == ":memory:" {
    return Ok(None);
  }

  let path = Path::new(db_path);
  if !path.exists() {
    return Ok(None);
  }

  let timestamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
  let backup_path = format!("{db_path}.backup-{timestamp}");
  std::fs::copy(path, &backup_path)?;
  std::fs::remove_file(path)?;
  Ok(Some(backup_path))
}

/// Returns the default database path in the user's home directory.
fn default_db_path() -> String {
  dirs_fallback()
    .join(".stove-dashboard.db")
    .to_string_lossy()
    .to_string()
}

/// Best-effort home directory lookup without pulling in the `dirs` crate.
fn dirs_fallback() -> std::path::PathBuf {
  std::env::var("HOME")
    .or_else(|_| std::env::var("USERPROFILE"))
    .map_or_else(
      |_| std::env::current_dir().unwrap_or_else(|_| ".".into()),
      std::path::PathBuf::from,
    )
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::fs;
  use tempfile::TempDir;

  #[test]
  fn fresh_start_backs_up_and_deletes_existing_db() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("test.db");
    fs::write(&db_path, b"some data").unwrap();

    let result = handle_fresh_start(db_path.to_str().unwrap()).unwrap();

    assert!(result.is_some(), "should return backup path");
    let backup_path = result.unwrap();
    assert!(Path::new(&backup_path).exists(), "backup file should exist");
    assert!(!db_path.exists(), "original file should be deleted");
    assert_eq!(fs::read(&backup_path).unwrap(), b"some data");
  }

  #[test]
  fn fresh_start_returns_none_when_file_does_not_exist() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("nonexistent.db");

    let result = handle_fresh_start(db_path.to_str().unwrap()).unwrap();

    assert!(result.is_none());
  }

  #[test]
  fn fresh_start_skips_in_memory_database() {
    let result = handle_fresh_start(":memory:").unwrap();

    assert!(result.is_none());
  }

  #[test]
  fn cli_parses_default_values() {
    let config = Config::try_parse_from(["stove"]).unwrap();

    assert_eq!(config.port, 4040);
    assert_eq!(config.grpc_port, 4041);
    assert_eq!(config.event_batching.postgres_group, 32);
    assert!(config.database_url.is_none());
    assert_eq!(config.retention.passed_runs_per_app, 3);
    assert_eq!(config.retention.failed_runs_per_app, 5);
    assert_eq!(config.run_idle_timeout_seconds, 3600);
    assert!(!config.clear);
    assert!(!config.fresh_start);
  }

  #[test]
  fn public_url_uses_config_file_and_cli_precedence() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("stove.toml");
    fs::write(&path, "public_url = \"https://stove.example/observe/\"\n").unwrap();
    let arguments = ["stove", "--config-file", path.to_str().unwrap()];
    let config = Config::try_parse_from(arguments).unwrap();
    assert_eq!(
      config.public_url.as_deref(),
      Some("https://stove.example/observe")
    );
    let config = Config::try_parse_from(
      arguments
        .into_iter()
        .chain(["--public-url", "https://other.example/"]),
    )
    .unwrap();
    assert_eq!(config.public_url.as_deref(), Some("https://other.example"));
    assert!(Config::try_parse_from(["stove", "--public-url", "/relative"]).is_err());
  }

  #[test]
  fn batch_limits_use_cli_over_file_and_reject_out_of_range_values() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("stove.toml");
    fs::write(
      &path,
      "http_batch_size = 512\ngrpc_batch_size = 8\npostgres_group_size = 64",
    )
    .unwrap();
    let config = Config::try_parse_from([
      "stove",
      "--config-file",
      path.to_str().unwrap(),
      "--http-batch-size",
      "128",
    ])
    .unwrap();
    assert_eq!(config.event_batching.http, 128);
    assert_eq!(config.event_batching.grpc, 8);
    assert_eq!(config.event_batching.postgres_group, 64);
    for flag in [
      "--http-batch-size",
      "--grpc-batch-size",
      "--postgres-group-size",
    ] {
      for invalid in ["0", "1025"] {
        assert!(Config::try_parse_from(["stove", flag, invalid]).is_err());
      }
    }
  }

  #[test]
  fn cli_parses_custom_ports() {
    let config =
      Config::try_parse_from(["stove", "--port", "8080", "--grpc-port", "9090"]).unwrap();

    assert_eq!(config.port, 8080);
    assert_eq!(config.grpc_port, 9090);
  }

  #[test]
  fn cli_parses_clear_flag() {
    let config = Config::try_parse_from(["stove", "--clear"]).unwrap();

    assert!(config.clear);
  }

  #[test]
  fn cli_parses_fresh_start_flag() {
    let config = Config::try_parse_from(["stove", "--fresh-start"]).unwrap();

    assert!(config.fresh_start);
  }

  #[test]
  fn cli_parses_custom_db_path() {
    let config = Config::try_parse_from(["stove", "--db", "/tmp/my.db"]).unwrap();

    assert_eq!(config.db, "/tmp/my.db");
  }

  #[test]
  fn cli_parses_postgres_database_url() {
    let config = Config::try_parse_from([
      "stove",
      "--database-url",
      "postgresql://stove:secret@db.example/stove",
    ])
    .unwrap();

    assert_eq!(
      config.database_url.as_deref(),
      Some("postgresql://stove:secret@db.example/stove")
    );
  }

  #[test]
  fn cli_reads_postgres_database_url_from_a_secret_file() {
    let dir = TempDir::new().unwrap();
    let secret_path = dir.path().join("database-url");
    fs::write(&secret_path, "postgresql://stove:secret@db.example/stove\n").unwrap();

    let config = Config::try_parse_from([
      "stove",
      "--database-url-file",
      secret_path.to_str().unwrap(),
    ])
    .unwrap();

    assert_eq!(
      config.database_url.as_deref(),
      Some("postgresql://stove:secret@db.example/stove")
    );
  }

  #[test]
  fn toml_config_resolves_relative_database_and_secret_paths() {
    let dir = TempDir::new().unwrap();
    let secret_path = dir.path().join("database-url");
    let config_path = dir.path().join("stove.toml");
    fs::write(&secret_path, "postgresql://stove:secret@postgres/stove\n").unwrap();
    fs::write(
      &config_path,
      r#"
port = 8080
grpc_port = 8081
db = "data/stove.db"
database_url_file = "database-url"
retention_passed_runs_per_app = 50
run_idle_timeout_seconds = 7200
"#,
    )
    .unwrap();

    let config =
      Config::try_parse_from(["stove", "--config-file", config_path.to_str().unwrap()]).unwrap();

    assert_eq!(config.port, 8080);
    assert_eq!(config.grpc_port, 8081);
    assert_eq!(
      config.db,
      dir.path().join("data/stove.db").to_string_lossy()
    );
    assert_eq!(
      config.database_url.as_deref(),
      Some("postgresql://stove:secret@postgres/stove")
    );
    assert_eq!(config.retention.passed_runs_per_app, 50);
    assert_eq!(config.run_idle_timeout_seconds, 7200);
  }

  #[test]
  fn json_config_uses_the_same_schema() {
    let dir = TempDir::new().unwrap();
    let config_path = dir.path().join("stove.json");
    fs::write(
      &config_path,
      r#"{
  "port": 7070,
  "grpc_port": 7071,
  "database_url": "postgresql://stove:secret@postgres/stove",
  "retention_passed_runs_per_app": 25,
  "run_idle_timeout_seconds": 0
}"#,
    )
    .unwrap();

    let config =
      Config::try_parse_from(["stove", "--config-file", config_path.to_str().unwrap()]).unwrap();

    assert_eq!(config.port, 7070);
    assert_eq!(config.grpc_port, 7071);
    assert_eq!(config.run_idle_timeout_seconds, 0);
    assert_eq!(
      config.database_url.as_deref(),
      Some("postgresql://stove:secret@postgres/stove")
    );
    assert_eq!(config.retention.passed_runs_per_app, 25);
  }

  #[test]
  fn cli_values_override_config_file_values_and_sources() {
    let dir = TempDir::new().unwrap();
    let config_path = dir.path().join("stove.toml");
    fs::write(
      &config_path,
      "port = 5050\ndatabase_url_file = \"missing-secret\"\nretention_passed_runs_per_app = 10\n",
    )
    .unwrap();

    let config = Config::try_parse_from([
      "stove",
      "--config-file",
      config_path.to_str().unwrap(),
      "--port",
      "6060",
      "--database-url",
      "postgresql://override/stove",
      "--retention-passed-runs-per-app",
      "2",
    ])
    .unwrap();

    assert_eq!(config.port, 6060);
    assert_eq!(
      config.database_url.as_deref(),
      Some("postgresql://override/stove")
    );
    assert_eq!(config.retention.passed_runs_per_app, 2);
  }

  #[test]
  fn config_rejects_multiple_database_url_sources() {
    let dir = TempDir::new().unwrap();
    let config_path = dir.path().join("stove.json");
    fs::write(
      &config_path,
      r#"{"database_url":"postgresql://inline/stove","database_url_file":"database-url"}"#,
    )
    .unwrap();

    let error = Config::try_parse_from(["stove", "--config-file", config_path.to_str().unwrap()])
      .err()
      .expect("conflicting database URL sources should fail");

    assert!(error.to_string().contains("configure only one"));
  }

  #[test]
  fn cli_parses_custom_run_retention() {
    let config =
      Config::try_parse_from(["stove", "--retention-passed-runs-per-app", "25"]).unwrap();

    assert_eq!(config.retention.passed_runs_per_app, 25);
  }

  #[test]
  fn idle_timeout_cli_overrides_file_and_can_disable() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("stove.toml");
    fs::write(&path, "run_idle_timeout_seconds = 7200").unwrap();
    let config = Config::try_parse_from([
      "stove",
      "--config-file",
      path.to_str().unwrap(),
      "--run-idle-timeout-seconds",
      "0",
    ])
    .unwrap();
    assert_eq!(config.run_idle_timeout_seconds, 0);
  }

  #[test]
  fn cli_defaults_skills_flags_off() {
    let config = Config::try_parse_from(["stove"]).unwrap();
    assert!(!config.update_skills);
    assert!(!config.no_skills_check);
    assert!(config.command.is_none());
  }

  #[test]
  fn cli_parses_update_skills_flag() {
    let config = Config::try_parse_from(["stove", "--update-skills"]).unwrap();
    assert!(config.update_skills);
  }

  #[test]
  fn cli_parses_no_skills_check_flag() {
    let config = Config::try_parse_from(["stove", "--no-skills-check"]).unwrap();
    assert!(config.no_skills_check);
  }

  #[test]
  fn cli_parses_skills_install_subcommand() {
    let config = Config::try_parse_from(["stove", "skills", "install"]).unwrap();
    let Some(StoveCommand::Skills { command }) = config.command else {
      panic!("expected skills subcommand");
    };
    let SkillsCommand::Install(SkillInstallOptions { force, .. }) = command;
    assert!(!force);
  }

  #[test]
  fn cli_parses_skills_install_force() {
    let config = Config::try_parse_from(["stove", "skills", "install", "--force"]).unwrap();
    let Some(StoveCommand::Skills { command }) = config.command else {
      panic!("expected skills subcommand");
    };
    let SkillsCommand::Install(SkillInstallOptions { force, .. }) = command;
    assert!(force);
  }
}

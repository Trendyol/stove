//! An observation derived from recorded evidence, with a suggested next step.
//!
//! Findings are leads and never verdicts. Profiling and heap reports share this
//! shape so the dashboard and MCP agents read both the same way.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Finding {
  /// Stable identifier that names the rule, such as `recurring_growth`.
  #[schema(example = "recurring_growth")]
  pub kind: String,
  /// What the recorded evidence shows.
  pub evidence: String,
  /// A next step the reader can take. It does not assert a cause.
  pub suggestion: String,
}

impl Finding {
  pub(crate) fn new(kind: &str, evidence: String, suggestion: &str) -> Self {
    Self {
      kind: kind.into(),
      evidence,
      suggestion: suggestion.into(),
    }
  }
}

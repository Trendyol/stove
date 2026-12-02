//! Select comparable runs within the existing, bounded application history.
use crate::error::{AppError, Result};
use serde::{Deserialize, de::DeserializeOwned};

pub(crate) const RUN_LIMIT: usize = 10;

#[derive(Deserialize)]
#[serde(try_from = "Vec<String>")]
pub(crate) struct HistoryRunIds(Vec<String>);

impl TryFrom<Vec<String>> for HistoryRunIds {
  type Error = &'static str;

  fn try_from(ids: Vec<String>) -> std::result::Result<Self, Self::Error> {
    if ids.is_empty() || ids.len() > RUN_LIMIT || ids.iter().any(|id| id.trim().is_empty()) {
      return Err("expected 1 to 10 nonempty run IDs");
    }
    Ok(Self(ids))
  }
}

pub(crate) fn parse_selector<T: DeserializeOwned>(
  name: &str,
  json: Option<&str>,
) -> Result<Option<T>> {
  json
    .map(serde_json::from_str)
    .transpose()
    .map_err(|error| AppError::InvalidEvent(format!("Invalid {name}: {error}")))
}

impl HistoryRunIds {
  pub(crate) fn contains(&self, id: &str) -> bool {
    self.0.iter().any(|selected| selected == id)
  }
}

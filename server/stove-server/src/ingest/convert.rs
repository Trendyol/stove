//! Conversion helpers between protobuf wire types and the dashboard's
//! internal event representation, shared by every preparer.

pub(super) fn format_timestamp(ts: Option<&prost_types::Timestamp>) -> String {
  ts.map_or_default(|timestamp| {
    #[allow(clippy::cast_sign_loss)]
    chrono::DateTime::from_timestamp(timestamp.seconds, timestamp.nanos as u32)
      .map_or_default(|datetime| datetime.to_rfc3339())
  })
}

pub(super) fn non_empty(value: &str) -> Option<String> {
  if value.is_empty() {
    None
  } else {
    Some(value.to_string())
  }
}

use tokio::sync::{Notify, watch};

/// Wakes SSE clients when the durable event log advances.
/// Slow clients keep only a cursor; the database holds events they have yet to read.
pub struct SseManager {
  latest: watch::Sender<u64>,
  commit_notify: Notify,
}

impl SseManager {
  #[must_use]
  pub fn new() -> Self {
    Self {
      latest: watch::Sender::new(0),
      commit_notify: Notify::new(),
    }
  }

  pub(crate) fn publish(&self, id: u64) {
    self.latest.send_if_modified(|latest| {
      if id <= *latest {
        return false;
      }
      *latest = id;
      true
    });
  }

  pub(crate) fn notify_commit(&self) {
    self.commit_notify.notify_one();
  }

  pub(crate) async fn wait_for_commit(&self) {
    self.commit_notify.notified().await;
  }

  #[must_use]
  pub fn subscribe(&self) -> watch::Receiver<u64> {
    self.latest.subscribe()
  }

  #[must_use]
  pub(crate) fn latest_id(&self) -> u64 {
    *self.latest.borrow()
  }
}

impl Default for SseManager {
  fn default() -> Self {
    Self::new()
  }
}

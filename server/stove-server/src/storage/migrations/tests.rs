use std::sync::Arc;

use crate::{ingest::EventIngestor, proto, storage::repository::Repository};

pub(super) const PRE_PULL_DATA: &str = "
  INSERT INTO runs(id, app_name, started_at) VALUES ('legacy', 'app', '2026-01-01');
  INSERT INTO tests(run_id, id, test_name, started_at) VALUES ('legacy', 'test', 'original test', '2026-01-01');
  INSERT INTO live_events(id, event_id, run_id, event_type, payload) VALUES (7, 'start', 'legacy', 'run_started', '{}');
  INSERT INTO dashboard_event_inbox(event_id, run_id, sequence, live_event_id) VALUES ('start', 'legacy', 1, 7);
";

pub(crate) fn assert_pull_upgrade(repo: Repository) {
  let repo = Arc::new(repo);
  let ingestor = EventIngestor::new(repo.clone());
  let start = proto::DashboardEvent {
    run_id: "legacy".into(),
    event_id: "start".into(),
    sequence: 1,
    event: Some(proto::dashboard_event::Event::RunStarted(
      proto::RunStartedEvent::default(),
    )),
  };
  assert!(ingestor.ingest(&start).unwrap().duplicate);
  assert_eq!(
    repo.get_test("legacy", "test").unwrap().unwrap().test_name,
    "original test"
  );
  assert!(
    !repo
      .database_schema()
      .unwrap()
      .tables
      .iter()
      .any(|t| t.name == "live_events")
  );
  let mut next = proto::DashboardEvent {
    event_id: "end-test".into(),
    event: Some(proto::dashboard_event::Event::TestEnded(
      proto::TestEndedEvent {
        test_id: "test".into(),
        status: "PASSED".into(),
        ..Default::default()
      },
    )),
    ..start.clone()
  };
  assert!(ingestor.ingest(&next).is_err());
  next.sequence = 2;
  assert!(!ingestor.ingest(&next).unwrap().duplicate);
  assert!(ingestor.ingest(&next).unwrap().duplicate);
  repo.purge_runs(&["legacy".into()], true).unwrap();
  assert!(repo.get_run("legacy").unwrap().is_none());
  assert!(!ingestor.ingest(&start).unwrap().duplicate);
}

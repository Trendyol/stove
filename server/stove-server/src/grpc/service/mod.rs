//! gRPC service that receives dashboard events from Stove test processes.
//!
//! This module is a transport-thin wrapper around
//! [`EventIngestor`](crate::ingest::EventIngestor), which owns the event
//! preparation, transactional commit, and live broadcast orchestration shared
//! with the HTTP ingestion endpoint.

use prost::Message;
use tonic::Request;
use tonic::Response;
use tonic::Status;
use tonic::Streaming;

use crate::error::AppError;
use crate::ingest::EventIngestor;
use crate::proto;

/// gRPC service implementation that receives events from Stove test processes.
pub struct DashboardEventServiceImpl {
  ingestor: EventIngestor,
}

impl DashboardEventServiceImpl {
  #[must_use]
  pub fn new(ingestor: EventIngestor) -> Self {
    Self { ingestor }
  }

  fn batch_capable_ack(&self, mut ack: proto::EventAck) -> Response<proto::EventAck> {
    ack.max_batch_events = self.ingestor.batching.grpc.into();
    Response::new(ack)
  }

  async fn next_event(
    &self,
    stream: &mut Streaming<proto::DashboardEvent>,
  ) -> Result<Option<proto::DashboardEvent>, Status> {
    stream.message().await.inspect_err(|_| {
      self
        .ingestor
        .metrics()
        .stream_errors
        .with_label_values(&["grpc"])
        .inc();
    })
  }
}

#[tonic::async_trait]
impl proto::dashboard_event_service_server::DashboardEventService for DashboardEventServiceImpl {
  async fn stream_events(
    &self,
    request: Request<Streaming<proto::DashboardEvent>>,
  ) -> std::result::Result<Response<proto::EventAck>, Status> {
    let _active = self.ingestor.metrics().stream("grpc");
    let mut stream = request.into_inner();
    while let Some(event) = self.next_event(&mut stream).await? {
      self.ingestor.ingest(&event).map_err(to_status)?;
    }
    Ok(Response::new(EventIngestor::accepted_ack()))
  }

  async fn send_event_batch(
    &self,
    request: Request<Streaming<proto::DashboardEvent>>,
  ) -> Result<Response<proto::EventAck>, Status> {
    let _active = self.ingestor.metrics().stream("grpc");
    let mut stream = request.into_inner();
    let mut events = Vec::new();
    let mut bytes = 0;
    while let Some(event) = self.next_event(&mut stream).await? {
      bytes += event.encoded_len() + 5; // Each gRPC message has a five-byte frame header.
      if bytes > crate::ingest::MAX_BATCH_BYTES {
        return Err(Status::invalid_argument("event batch exceeds 1 MiB"));
      }
      crate::ingest::push_batch_event(&mut events, event, self.ingestor.batching.grpc.into())
        .map_err(to_status)?;
    }
    let ack = self
      .ingestor
      .ingest_request_batch(events)
      .await
      .map_err(to_status)?;
    Ok(self.batch_capable_ack(ack))
  }

  async fn send_event(
    &self,
    request: Request<proto::DashboardEvent>,
  ) -> std::result::Result<Response<proto::EventAck>, Status> {
    let event = request.into_inner();
    self
      .ingestor
      .ingest(&event)
      .map(|ack| self.batch_capable_ack(ack))
      .map_err(to_status)
  }
}

#[allow(clippy::needless_pass_by_value)]
fn to_status(error: AppError) -> Status {
  match error {
    error if error.is_database_unavailable() => Status::unavailable(error.to_string()),
    AppError::NotFound(_) => Status::not_found(error.to_string()),
    AppError::InvalidEvent(message) => Status::invalid_argument(message),
    AppError::Database(_)
    | AppError::Diesel(_)
    | AppError::DieselConnection(_)
    | AppError::DatabasePool(_)
    | AppError::Migration(_)
    | AppError::Postgres(_)
    | AppError::PostgresTls(_)
    | AppError::GrpcTransport(_)
    | AppError::Serialization(_)
    | AppError::InvalidStoredField(_)
    | AppError::Startup(_) => Status::internal(error.to_string()),
  }
}

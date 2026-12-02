package com.trendyol.stove.dashboard

import com.trendyol.stove.dashboard.api.*
import com.trendyol.stove.dashboard.api.DashboardEventServiceGrpcKt.DashboardEventServiceCoroutineImplBase
import io.grpc.Server
import io.grpc.ServerBuilder
import kotlinx.coroutines.flow.Flow

internal fun startGrpcServer(
  received: MutableList<DashboardEvent>,
  beforeAck: suspend (DashboardEvent) -> Unit = {}
): Server {
  val accepted = EventAck.newBuilder().setAccepted(true).build()
  val service = object : DashboardEventServiceCoroutineImplBase() {
    override suspend fun sendEvent(request: DashboardEvent): EventAck {
      beforeAck(request)
      received.add(request)
      return accepted
    }

    override suspend fun streamEvents(requests: Flow<DashboardEvent>): EventAck {
      requests.collect { received.add(it) }
      return accepted
    }
  }

  return ServerBuilder.forPort(0)
    .addService(service)
    .build()
    .start()
}

internal fun runStartedEvent(index: Int, appName: String = "test-app"): DashboardEvent =
  DashboardEvent.newBuilder()
    .setRunId("run-$index")
    .setRunStarted(
      RunStartedEvent.newBuilder()
        .setAppName(appName)
        .build()
    )
    .build()

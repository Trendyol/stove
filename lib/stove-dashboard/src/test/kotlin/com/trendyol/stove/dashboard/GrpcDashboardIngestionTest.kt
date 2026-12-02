package com.trendyol.stove.dashboard

import com.trendyol.stove.dashboard.api.DashboardEvent
import com.trendyol.stove.dashboard.api.DashboardEventServiceGrpcKt.DashboardEventServiceCoroutineImplBase
import com.trendyol.stove.dashboard.api.EventAck
import io.grpc.ServerBuilder
import io.grpc.Status
import io.kotest.core.spec.style.FunSpec
import io.kotest.matchers.shouldBe
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.toList
import java.util.concurrent.CopyOnWriteArrayList

class GrpcDashboardIngestionTest : FunSpec({
  test("batches up to the advertised count and retries a mismatched acknowledgement with the same IDs") {
    val singles = CopyOnWriteArrayList<Long>()
    val batches = CopyOnWriteArrayList<List<DashboardEvent>>()
    sendBacklog(7, single = { event ->
      singles += event.sequence
      event.ack()
    }, batch = { events ->
      batches.add(events)
      if (batches.size == 1) events.first().ack() else events.last().ack()
    })

    singles.toList() shouldBe listOf(1L)
    batches.map { events -> events.map { it.sequence } } shouldBe
      listOf(listOf(2L, 3L, 4L), listOf(2L, 3L, 4L), listOf(5L, 6L, 7L))
    batches[0] shouldBe batches[1]
  }

  test("replays a rejected batch individually with stable IDs and no sequence gap") {
    val singles = CopyOnWriteArrayList<DashboardEvent>()
    val batches = CopyOnWriteArrayList<List<DashboardEvent>>()
    sendBacklog(4, single = { event ->
      singles += event
      if (event.runStarted.appName == "3") throw Status.INVALID_ARGUMENT.asException()
      event.ack()
    }, batch = { events ->
      batches.add(events)
      throw Status.INVALID_ARGUMENT.asException()
    })

    val batch = batches.single()
    batch.map { it.sequence } shouldBe listOf(2L, 3L, 4L)
    singles.drop(1).map { it.eventId } shouldBe batch.map { it.eventId }
    singles.map { it.sequence } shouldBe listOf(1L, 2L, 3L, 3L)
  }

  test("uses only unary calls when an older server does not advertise batching") {
    val singles = CopyOnWriteArrayList<Long>()
    val batches = CopyOnWriteArrayList<List<DashboardEvent>>()
    sendBacklog(4, single = { event ->
      singles += event.sequence
      EventAck.newBuilder().setAccepted(true).build()
    }, batch = { events ->
      batches.add(events)
      throw Status.UNIMPLEMENTED.asException()
    })

    singles.toList() shouldBe listOf(1L, 2L, 3L, 4L)
    batches.size shouldBe 0
  }
})

private fun DashboardEvent.ack(): EventAck = EventAck.newBuilder()
  .setAccepted(true).setEventId(eventId).setSequence(sequence).setMaxBatchEvents(3).build()

private fun sendBacklog(total: Int, single: (DashboardEvent) -> EventAck, batch: (List<DashboardEvent>) -> EventAck) {
  val queued = CompletableDeferred<Unit>()
  val service = object : DashboardEventServiceCoroutineImplBase() {
    override suspend fun sendEvent(request: DashboardEvent): EventAck {
      queued.await()
      return single(request)
    }

    override suspend fun sendEventBatch(requests: Flow<DashboardEvent>): EventAck = batch(requests.toList())
  }
  val server = ServerBuilder.forPort(0).addService(service).build().start()
  try {
    val emitter = DashboardEmitter(DashboardIngestion.Grpc(port = server.port))
    for (i in 1..total) emitter.tryEmit(runStartedEvent(1, i.toString()))
    queued.complete(Unit)
    emitter.close()
  } finally {
    server.shutdownNow()
  }
}

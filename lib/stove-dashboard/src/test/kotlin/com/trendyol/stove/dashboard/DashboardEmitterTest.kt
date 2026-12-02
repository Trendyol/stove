package com.trendyol.stove.dashboard

import com.trendyol.stove.dashboard.api.*
import io.grpc.*
import io.kotest.core.spec.style.FunSpec
import io.kotest.matchers.collections.shouldContain
import io.kotest.matchers.shouldBe
import kotlinx.coroutines.delay
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import kotlin.time.Duration.Companion.milliseconds

class DashboardEmitterTest :
  FunSpec({

    test("emits events to a running gRPC server") {
      val received = CopyOnWriteArrayList<DashboardEvent>()
      val server = startGrpcServer(received)

      try {
        val emitter = DashboardEmitter(DashboardIngestion.Grpc(port = server.port))
        val event = runStartedEvent(1)

        emitter.tryEmit(event)
        emitter.tryEmit(event)

        emitter.close()

        received.size shouldBe 2
        received[0].runId shouldBe "run-1"
        received.map { it.sequence } shouldBe listOf(1L, 2L)
        received.map { it.eventId }.toSet().size shouldBe 2
      } finally {
        server.shutdownNow()
      }
    }

    test("auto-disables after consecutive failures without throwing") {
      // Connect to a port that is not listening
      val emitter = DashboardEmitter(DashboardIngestion.Grpc(port = 1), maxFailures = 2)

      repeat(10) { emitter.tryEmit(runStartedEvent(it)) }
      emitter.close()
    }

    test("does not drop burst events while receiver is temporarily blocked") {
      val received = CopyOnWriteArrayList<DashboardEvent>()
      val firstRequestStarted = CountDownLatch(1)
      val releaseFirstRequest = CountDownLatch(1)
      val server = startGrpcServer(received) {
        if (firstRequestStarted.count > 0) {
          firstRequestStarted.countDown()
          releaseFirstRequest.await(5, TimeUnit.SECONDS)
        }
      }

      try {
        val emitter = DashboardEmitter(DashboardIngestion.Grpc(port = server.port))
        val totalEvents = 700

        repeat(totalEvents) { index ->
          emitter.tryEmit(runStartedEvent(index))
        }

        firstRequestStarted.await(2, TimeUnit.SECONDS) shouldBe true
        releaseFirstRequest.countDown()

        emitter.close()

        received.size shouldBe totalEvents
      } finally {
        server.shutdownNow()
      }
    }

    test("assigns per-run identities in queue order under concurrent producers") {
      val received = CopyOnWriteArrayList<DashboardEvent>()
      val server = startGrpcServer(received)

      try {
        val emitter = DashboardEmitter(DashboardIngestion.Grpc(port = server.port))
        val event = runStartedEvent(1).toBuilder().setRunId("shared-run").build()
        val producers = List(100) { Thread { emitter.tryEmit(event) } }

        producers.forEach(Thread::start)
        producers.forEach(Thread::join)
        emitter.close()

        received.map { it.sequence } shouldBe (1L..100L).toList()
        received.map { it.eventId }.toSet().size shouldBe 100
      } finally {
        server.shutdownNow()
      }
    }

    test("keeps emitting after per-event validation rejections (INVALID_ARGUMENT)") {
      // The server rejects individual events (e.g. unknown test `default`) with INVALID_ARGUMENT.
      // These are per-event validation errors, not transport outages, so they must NOT trip
      // the consecutive-failure auto-disable. A subsequent valid event must still be delivered.
      val received = CopyOnWriteArrayList<DashboardEvent>()
      val server = startGrpcServer(received) { event ->
        if (event.runId.startsWith("bad-")) {
          throw StatusException(Status.INVALID_ARGUMENT.withDescription("unknown test `default`"))
        }
      }

      try {
        val emitter = DashboardEmitter(DashboardIngestion.Grpc(port = server.port), maxFailures = 2)

        // More consecutive rejections than maxFailures — must not disable the emitter.
        repeat(5) { index -> emitter.tryEmit(runStartedEvent(index).toBuilder().setRunId("bad-$index").build()) }
        emitter.tryEmit(runStartedEvent(99).toBuilder().setRunId("good-99").build())

        emitter.close()

        received.map { it.runId } shouldContain "good-99"
      } finally {
        server.shutdownNow()
      }
    }

    test("auto-disables on consecutive transport failures (UNAVAILABLE)") {
      val attempts = AtomicInteger(0)
      val received = CopyOnWriteArrayList<DashboardEvent>()
      val server = startGrpcServer(received) {
        attempts.incrementAndGet()
        throw StatusException(Status.UNAVAILABLE.withDescription("server down"))
      }

      try {
        val emitter = DashboardEmitter(DashboardIngestion.Grpc(port = server.port), maxFailures = 3)

        repeat(10) { index -> emitter.tryEmit(runStartedEvent(index)) }

        emitter.close()

        // Once disabled after maxFailures, no further events are attempted against the server.
        attempts.get() shouldBe 3
      } finally {
        server.shutdownNow()
      }
    }

    test("close drains queued events before shutting down") {
      val received = CopyOnWriteArrayList<DashboardEvent>()
      val server = startGrpcServer(received) {
        delay(12.milliseconds)
      }

      try {
        val emitter = DashboardEmitter(DashboardIngestion.Grpc(port = server.port))
        val totalEvents = 350

        repeat(totalEvents) { index ->
          emitter.tryEmit(runStartedEvent(index))
        }

        emitter.close()

        received.size shouldBe totalEvents
      } finally {
        server.shutdownNow()
      }
    }

    test("close does not abandon the terminal event when draining makes progress past the inactivity limit") {
      val received = CopyOnWriteArrayList<DashboardEvent>()
      val server = startGrpcServer(received) {
        delay(100.milliseconds)
      }

      try {
        val emitter = DashboardEmitter(DashboardIngestion.Grpc(port = server.port))
        repeat(8) { emitter.tryEmit(runStartedEvent(it)) }
        emitter.tryEmit(
          DashboardEvent.newBuilder()
            .setRunId("run-2")
            .setRunEnded(RunEndedEvent.getDefaultInstance())
            .build()
        )

        emitter.close(500.milliseconds)

        received.size shouldBe 9
        received.last().hasRunEnded() shouldBe true
      } finally {
        server.shutdownNow()
      }
    }
  })

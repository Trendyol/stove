package com.trendyol.stove.dashboard

import com.sun.net.httpserver.HttpExchange
import com.sun.net.httpserver.HttpServer
import com.trendyol.stove.dashboard.api.DashboardEvent
import com.trendyol.stove.dashboard.api.EventAck
import com.trendyol.stove.system.Stove
import io.kotest.assertions.throwables.shouldThrow
import io.kotest.core.spec.style.FunSpec
import io.kotest.matchers.shouldBe
import java.net.InetSocketAddress
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

class HttpDashboardIngestionTest :
  FunSpec({

    test("dashboard system selects HTTP ingestion explicitly") {
      val received = CopyOnWriteArrayList<DashboardEvent>()
      startMockServer(received).use { server ->
        val system = DashboardSystem(
          Stove(),
          DashboardSystemOptions(
            appName = "test-app",
            ingestion = DashboardIngestion.Http(server.baseUrl)
          )
        )

        system.run()
        system.stop()

        received.first().hasRunStarted() shouldBe true
        received.last().hasRunEnded() shouldBe true
      }
    }

    test("gRPC ingestion has local defaults and validates its endpoint") {
      DashboardSystemOptions(appName = "test-app").ingestion shouldBe DashboardIngestion.Grpc()
      shouldThrow<IllegalArgumentException> {
        DashboardIngestion.Grpc(host = "")
      }
      shouldThrow<IllegalArgumentException> {
        DashboardIngestion.Grpc(port = 0)
      }
    }

    test("HTTP ingestion requires an absolute HTTP(S) base URL") {
      shouldThrow<IllegalArgumentException> {
        DashboardIngestion.Http("ftp://stove.internal")
      }
      shouldThrow<IllegalArgumentException> {
        DashboardIngestion.Http("/relative/path")
      }
    }

    test("emits events to a running HTTP server") {
      val received = CopyOnWriteArrayList<DashboardEvent>()
      startMockServer(received).use { server ->
        val emitter = DashboardEmitter(DashboardIngestion.Http(server.baseUrl))
        val event = runStartedEvent(1)

        emitter.tryEmit(event)
        emitter.tryEmit(event)

        emitter.close()

        received.size shouldBe 2
        received[0].runId shouldBe "run-1"
        received.map { it.sequence } shouldBe listOf(1L, 2L)
        received.map { it.eventId }.toSet().size shouldBe 2
      }
    }

    test("retries an ambiguous batch with its original IDs in a single request") {
      val received = CopyOnWriteArrayList<DashboardEvent>()
      val queued = CountDownLatch(1)
      val requests = CopyOnWriteArrayList<Boolean>()
      val attempts = mutableListOf<String>()
      startMockServer(received, batchSize = 256, onRequest = { batched ->
        requests += batched
        queued.await(5, TimeUnit.SECONDS)
      }) { event ->
        if (event.sequence == 10L) attempts += event.eventId
        if (event.sequence == 10L && attempts.size == 1) 503 else 200
      }.use { server ->
        val emitter = DashboardEmitter(DashboardIngestion.Http(server.baseUrl))
        repeat(257) { emitter.tryEmit(runStartedEvent(1)) }
        queued.countDown()
        emitter.close()

        requests.toList() shouldBe listOf(false, true, true)
        attempts.size shouldBe 2
        attempts.first() shouldBe attempts.last()
        received.map { it.sequence } shouldBe (1L..257L).toList()
      }
    }

    test("batches a backlog and replays a partially rejected batch without duplicates or sequence gaps") {
      val received = CopyOnWriteArrayList<DashboardEvent>()
      val batches = AtomicInteger()
      val requests = AtomicInteger()
      val duplicates = AtomicInteger()
      val queued = CountDownLatch(1)
      startMockServer(received, batchSize = 64, onRequest = { batched ->
        if (batched) batches.incrementAndGet()
        requests.incrementAndGet()
        queued.await(5, TimeUnit.SECONDS)
      }) { event ->
        when {
          event.runStarted.appName == "invalid" -> 400

          received.any { it.eventId == event.eventId } -> {
            duplicates.incrementAndGet()
            200
          }

          event.sequence != received.size + 1L -> 400

          else -> 200
        }
      }.use { server ->
        val emitter = DashboardEmitter(DashboardIngestion.Http(server.baseUrl))
        repeat(150) { index ->
          emitter.tryEmit(runStartedEvent(1, if (index == 10) "invalid" else index.toString()))
        }
        queued.countDown()
        emitter.close()
        received.map { it.runStarted.appName } shouldBe (0 until 150).filter { it != 10 }.map(Int::toString)
        received.map { it.sequence } shouldBe (1L..149L).toList()
        (duplicates.get() > 0) shouldBe true
        (batches.get() >= 3) shouldBe true
        (requests.get() < 75) shouldBe true
      }
    }

    test("splits the backlog by size and run while preserving each run's sequence") {
      val received = CopyOnWriteArrayList<DashboardEvent>()
      val requests = CopyOnWriteArrayList<Boolean>()
      val queued = CountDownLatch(1)
      startMockServer(received, batchSize = 64, onRequest = { batched ->
        requests += batched
        queued.await(5, TimeUnit.SECONDS)
      }).use { server ->
        val emitter = DashboardEmitter(DashboardIngestion.Http(server.baseUrl))
        val large = runStartedEvent(1, "x".repeat(600 * 1024))
        val events = listOf(runStartedEvent(1), runStartedEvent(1), large, large, runStartedEvent(2), runStartedEvent(1))
        events.forEach(emitter::tryEmit)
        queued.countDown()
        emitter.close()

        requests.toList() shouldBe listOf(false, true, false, false, false)
        received.map { it.runId } shouldBe events.map { it.runId }
        received.map { it.sequence } shouldBe listOf(1L, 2L, 3L, 4L, 1L, 5L)
      }
    }

    test("auto-disables after consecutive failures without throwing") {
      // Connect to a port that is not listening
      val emitter = DashboardEmitter(
        DashboardIngestion.Http("http://localhost:1"),
        maxFailures = 2
      )

      repeat(10) { emitter.tryEmit(runStartedEvent(it)) }
      emitter.close()
    }

    test("keeps emitting after per-event rejections (HTTP 400 and 413)") {
      // The server rejects individual events (e.g. unknown test `default`) with 400.
      // These are per-event validation errors, not transport outages, so they must NOT trip
      // the consecutive-failure auto-disable. A subsequent valid event must still be delivered.
      val received = CopyOnWriteArrayList<DashboardEvent>()
      startMockServer(received) { event ->
        when (event.runStarted.appName) {
          "bad" -> 400
          "oversized" -> 413
          else -> 200
        }
      }.use { server ->
        val emitter = DashboardEmitter(DashboardIngestion.Http(server.baseUrl), maxFailures = 2)
        emitter.tryEmit(runStartedEvent(1))
        for (name in listOf("bad", "bad", "oversized", "x".repeat(64 * 1024 * 1024))) {
          emitter.tryEmit(runStartedEvent(1, name))
        }
        emitter.tryEmit(runStartedEvent(1, "x".repeat(3 * 1024 * 1024)))

        emitter.close()

        received.map { it.sequence } shouldBe listOf(1L, 2L)
      }
    }

    test("auto-disables on consecutive server failures (HTTP 500)") {
      val attempts = AtomicInteger(0)
      val received = CopyOnWriteArrayList<DashboardEvent>()
      startMockServer(received) {
        attempts.incrementAndGet()
        500
      }.use { server ->
        val emitter = DashboardEmitter(
          DashboardIngestion.Http(server.baseUrl),
          maxFailures = 3
        )

        repeat(10) { index -> emitter.tryEmit(runStartedEvent(index)) }

        emitter.close()

        // Once disabled after maxFailures, no further events are attempted against the server.
        attempts.get() shouldBe 3
      }
    }

    test("close drains queued events before shutting down") {
      val received = CopyOnWriteArrayList<DashboardEvent>()
      startMockServer(received) {
        Thread.sleep(12)
        200
      }.use { server ->
        val emitter = DashboardEmitter(DashboardIngestion.Http(server.baseUrl))
        val totalEvents = 350

        repeat(totalEvents) { index ->
          emitter.tryEmit(runStartedEvent(index))
        }

        emitter.close()

        received.size shouldBe totalEvents
      }
    }
  })

private class MockHttpServer(private val server: HttpServer) : AutoCloseable {
  val baseUrl = "http://127.0.0.1:${server.address.port}"

  override fun close() = server.stop(0)
}

private fun startMockServer(
  received: MutableList<DashboardEvent>,
  batchSize: Int? = null,
  onRequest: (Boolean) -> Unit = {},
  respond: (DashboardEvent) -> Int = { 200 }
): MockHttpServer {
  val server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
  server.createContext("/api/v1/events") { exchange: HttpExchange ->
    val batched = exchange.requestURI.path.endsWith("/batch")
    onRequest(batched)
    val events = if (batched && batchSize != null) {
      generateSequence { DashboardEvent.parseDelimitedFrom(exchange.requestBody) }.toList()
    } else {
      listOf(DashboardEvent.parseFrom(exchange.requestBody.readBytes()))
    }
    var status = 200
    for (event in events) {
      status = respond(event)
      if (status != 200) break
      if (batchSize == null || received.none { it.eventId == event.eventId }) received.add(event)
    }
    if (status == 200) {
      val event = events.last()
      batchSize?.let { exchange.responseHeaders.add("stove-event-batch-size", it.toString()) }
      val ack = EventAck.newBuilder()
        .setAccepted(true)
        .setEventId(event.eventId)
        .setSequence(event.sequence)
        .build()
      exchange.responseHeaders.add("Content-Type", "application/x-protobuf")
      exchange.sendResponseHeaders(200, ack.serializedSize.toLong())
      exchange.responseBody.use(ack::writeTo)
    } else {
      val body = "rejected".toByteArray()
      exchange.sendResponseHeaders(status, body.size.toLong())
      exchange.responseBody.use { it.write(body) }
    }
  }
  server.start()
  return MockHttpServer(server)
}

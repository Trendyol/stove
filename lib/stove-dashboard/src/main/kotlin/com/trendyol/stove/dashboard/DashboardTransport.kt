@file:Suppress("TooGenericExceptionCaught")

package com.trendyol.stove.dashboard

import com.trendyol.stove.dashboard.api.DashboardEvent
import com.trendyol.stove.dashboard.api.DashboardEventServiceGrpcKt.DashboardEventServiceCoroutineStub
import com.trendyol.stove.dashboard.api.EventAck
import io.grpc.ManagedChannel
import io.grpc.ManagedChannelBuilder
import io.grpc.Status
import io.grpc.StatusException
import io.ktor.client.HttpClient
import io.ktor.client.engine.cio.CIO
import io.ktor.client.plugins.HttpTimeout
import io.ktor.client.request.accept
import io.ktor.client.request.post
import io.ktor.client.request.setBody
import io.ktor.client.statement.bodyAsBytes
import io.ktor.http.ContentType
import io.ktor.http.HttpStatusCode
import io.ktor.http.contentType
import kotlinx.coroutines.CancellationException
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.net.URI
import java.util.concurrent.TimeUnit

internal interface DashboardTransport {
  val name: String

  val batchSize: Int get() = 1

  suspend fun sendBatch(events: List<DashboardEvent>): Boolean = false

  suspend fun send(event: DashboardEvent): SendOutcome

  fun close()
}

internal sealed interface SendOutcome {
  data object Accepted : SendOutcome

  data class Rejected(val reason: String) : SendOutcome

  data class Failed(val cause: Exception) : SendOutcome
}

private fun EventAck.outcomeFor(event: DashboardEvent, matchIdentity: Boolean = false): SendOutcome {
  val matchesEvent = eventId == event.eventId && sequence == event.sequence
  return if (accepted && (!matchIdentity || matchesEvent)) {
    SendOutcome.Accepted
  } else {
    SendOutcome.Failed(IllegalStateException("Dashboard server did not commit event ${event.eventId}"))
  }
}

internal fun DashboardIngestion.createTransport(): DashboardTransport = when (this) {
  is DashboardIngestion.Grpc -> GrpcDashboardTransport(host, port)
  is DashboardIngestion.Http -> HttpDashboardTransport(eventsUri)
}

private class GrpcDashboardTransport(
  host: String,
  port: Int
) : DashboardTransport {
  private val channel: ManagedChannel = ManagedChannelBuilder
    .forAddress(host, port)
    .usePlaintext()
    .build()
  private val stub = DashboardEventServiceCoroutineStub(channel)

  override val name: String = "gRPC"

  override suspend fun send(event: DashboardEvent): SendOutcome = try {
    stub
      .withDeadlineAfter(REQUEST_TIMEOUT_SECONDS, TimeUnit.SECONDS)
      .sendEvent(event)
      .outcomeFor(event)
  } catch (error: StatusException) {
    if (error.status.code == Status.Code.INVALID_ARGUMENT) {
      SendOutcome.Rejected(error.status.description ?: "invalid event")
    } else {
      SendOutcome.Failed(error)
    }
  } catch (cancelled: CancellationException) {
    throw cancelled
  } catch (error: Exception) {
    SendOutcome.Failed(error)
  }

  override fun close() {
    channel.shutdown()
    try {
      channel.awaitTermination(SHUTDOWN_TIMEOUT_SECONDS, TimeUnit.SECONDS)
    } catch (_: InterruptedException) {
      Thread.currentThread().interrupt()
    }
    if (!channel.isTerminated) channel.shutdownNow()
  }

  private companion object {
    private const val REQUEST_TIMEOUT_SECONDS = 10L
    private const val SHUTDOWN_TIMEOUT_SECONDS = 5L
  }
}

private class HttpDashboardTransport(private val eventsUri: URI) : DashboardTransport {
  private val eventLimitMiB = System.getenv("STOVE_HTTP_EVENT_LIMIT_MIB")?.let {
    requireNotNull(it.toIntOrNull()?.takeIf { limit -> limit in 1..2047 }) {
      "STOVE_HTTP_EVENT_LIMIT_MIB must be between 1 and 2047"
    }
  } ?: DEFAULT_EVENT_LIMIT_MIB
  private val eventLimitBytes = eventLimitMiB * 1024 * 1024

  private val client = HttpClient(CIO) {
    expectSuccess = false
    install(HttpTimeout) {
      connectTimeoutMillis = CONNECT_TIMEOUT_MS
      requestTimeoutMillis = REQUEST_TIMEOUT_MS
    }
  }

  override val name: String = "HTTP"
  override var batchSize: Int = 1
    private set

  override suspend fun sendBatch(events: List<DashboardEvent>): Boolean {
    val bytes = ByteArrayOutputStream()
    events.forEach { it.writeDelimitedTo(bytes) }
    val body = bytes.toByteArray()
    suspend fun submit() = post(body, events.last(), batch = true)
    // A timeout can hide a committed batch. Retry the same IDs in one round trip.
    return when (submit()) {
      SendOutcome.Accepted -> true
      is SendOutcome.Rejected -> false
      is SendOutcome.Failed -> submit() == SendOutcome.Accepted
    }
  }

  override suspend fun send(event: DashboardEvent): SendOutcome = if (event.serializedSize > eventLimitBytes) {
    SendOutcome.Rejected("event exceeds the configured $eventLimitMiB MiB HTTP limit")
  } else {
    post(event.toByteArray(), event)
  }

  private suspend fun post(bytes: ByteArray, last: DashboardEvent, batch: Boolean = false): SendOutcome = try {
    val response = client.post(if (batch) "$eventsUri/batch" else eventsUri.toString()) {
      contentType(PROTOBUF_CONTENT_TYPE)
      accept(PROTOBUF_CONTENT_TYPE)
      setBody(bytes)
    }
    val responseBody = response.bodyAsBytes()
    when (response.status) {
      HttpStatusCode.OK -> EventAck.parseFrom(responseBody).outcomeFor(last, matchIdentity = batch).also { outcome ->
        if (outcome == SendOutcome.Accepted) {
          batchSize = response.headers["stove-event-batch-size"]?.toIntOrNull()?.coerceIn(1, MAX_BATCH_EVENTS) ?: 1
        }
      }

      HttpStatusCode.BadRequest -> SendOutcome.Rejected(String(responseBody, Charsets.UTF_8))

      HttpStatusCode.PayloadTooLarge -> SendOutcome.Rejected("HTTP 413: event exceeds the request size limit")

      else -> SendOutcome.Failed(IOException("Dashboard server responded with HTTP ${response.status.value}"))
    }
  } catch (cancelled: CancellationException) {
    throw cancelled
  } catch (error: Exception) {
    SendOutcome.Failed(error)
  }

  override fun close() = client.close()

  private companion object {
    private const val MAX_BATCH_EVENTS = 1024
    private const val DEFAULT_EVENT_LIMIT_MIB = 64
    private val PROTOBUF_CONTENT_TYPE = ContentType.parse("application/x-protobuf")
    private const val CONNECT_TIMEOUT_MS = 5_000L
    private const val REQUEST_TIMEOUT_MS = 10_000L
  }
}

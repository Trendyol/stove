package com.trendyol.stove.dashboard

import com.trendyol.stove.dashboard.api.ApplicationMetricsEvent
import io.ktor.client.HttpClient
import io.ktor.client.engine.cio.CIO
import io.ktor.client.request.header
import io.ktor.client.request.prepareGet
import io.ktor.client.statement.bodyAsChannel
import io.ktor.http.HttpStatusCode
import io.ktor.http.contentLength
import io.ktor.utils.io.readBuffer
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.io.readByteArray
import java.io.IOException
import java.time.Instant
import kotlin.time.Duration.Companion.seconds

private const val MAX_METRICS_BYTES = 512 * 1024
private const val SCRAPE_TOO_LARGE = "Metrics response exceeded 512 KiB."

internal suspend fun scrapeApplicationMetrics(url: String): ApplicationMetricsEvent {
  val capture = ApplicationMetricsEvent.newBuilder().setCapturedAt(Instant.now().toTimestamp())
  return try {
    withTimeoutOrNull(5.seconds) { fetchMetrics(url, capture) }
      ?: capture.setError("Metrics scrape timed out after 5 seconds.")
  } catch (cancelled: CancellationException) {
    throw cancelled
  } catch (_: IOException) {
    capture.setError("Could not read the metrics endpoint.")
  } catch (_: Exception) {
    capture.setError("Could not capture application metrics.")
  }.build()
}

private suspend fun fetchMetrics(url: String, capture: ApplicationMetricsEvent.Builder): ApplicationMetricsEvent.Builder = HttpClient(CIO) {
  followRedirects = false
  engine { requestTimeout = 0 }
}.use { client ->
  client.prepareGet(url) { header("Accept", "text/plain; version=0.0.4") }.execute { response ->
    if (response.status != HttpStatusCode.OK) return@execute capture.setError("Metrics endpoint returned HTTP ${response.status.value}.")
    if ((response.contentLength() ?: 0) > MAX_METRICS_BYTES) return@execute capture.setError(SCRAPE_TOO_LARGE)

    // Read one extra byte to detect an oversized response without buffering the rest.
    val bytes = response.bodyAsChannel().readBuffer(MAX_METRICS_BYTES + 1L).readByteArray()
    if (bytes.size > MAX_METRICS_BYTES) return@execute capture.setError(SCRAPE_TOO_LARGE)
    capture.setScrape(bytes.decodeToString(throwOnInvalidSequence = true))
  }
}

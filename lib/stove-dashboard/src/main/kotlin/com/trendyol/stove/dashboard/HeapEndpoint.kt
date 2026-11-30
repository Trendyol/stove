package com.trendyol.stove.dashboard

import com.trendyol.stove.dashboard.api.HeapDiagnosticsEvent.Source
import io.ktor.client.HttpClient
import io.ktor.client.engine.cio.CIO
import io.ktor.client.request.header
import io.ktor.client.request.prepareGet
import io.ktor.client.statement.HttpResponse
import io.ktor.client.statement.bodyAsChannel
import io.ktor.http.HttpStatusCode
import io.ktor.http.contentLength
import io.ktor.utils.io.readAvailable
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import java.net.URI
import java.nio.file.Files
import java.nio.file.Path
import kotlin.time.Duration.Companion.seconds

private const val MAX_HPROF_BYTES = 512L * 1024 * 1024
private const val MAX_PPROF_BYTES = 16L * 1024 * 1024
private const val MAX_RUNTIME_LABEL_BYTES = 512
private const val DOWNLOAD_BUFFER_BYTES = 64 * 1024

/** Memory snapshot formats supported by [heapDiagnostics]. */
enum class HeapEndpointFormat(internal val source: Source, internal val runtimeLabel: String, internal val maxBytes: Long) {
  HPROF(Source.APPLICATION_HPROF, "Application JVM", MAX_HPROF_BYTES),
  GO_PPROF(Source.GO_PPROF, "Go", MAX_PPROF_BYTES)
}

internal class HeapEndpoint(
  url: String,
  val format: HeapEndpointFormat,
  val runtime: String,
  private val headers: Map<String, String>
) : AutoCloseable {
  private val uri = URI(url)
  private val transport = lazy {
    HttpClient(CIO) {
      followRedirects = false
      // download() owns the deadline, including streaming the response to disk.
      engine { requestTimeout = 0 }
    }
  }

  init {
    require(uri.scheme in setOf("http", "https") && uri.host != null && uri.rawUserInfo == null && uri.rawFragment == null) {
      "Heap endpoint must be an HTTP(S) URL without credentials or a fragment"
    }
    require(runtime.isNotBlank() && runtime.toByteArray().size <= MAX_RUNTIME_LABEL_BYTES && runtime.none(Char::isISOControl)) {
      "Heap runtime label must be nonempty and at most $MAX_RUNTIME_LABEL_BYTES UTF-8 bytes"
    }
  }

  suspend fun download(path: Path) = withContext(Dispatchers.IO) {
    val completed = withTimeoutOrNull(60.seconds) {
      val request = transport.value.prepareGet(uri.toASCIIString()) {
        this@HeapEndpoint.headers.forEach { (name, value) -> header(name, value) }
      }
      request.execute { response -> writeSnapshot(response, path) }
    }
    check(completed != null) { "Heap endpoint download timed out" }
  }

  private suspend fun writeSnapshot(response: HttpResponse, path: Path) {
    check(response.status == HttpStatusCode.OK) { "Heap endpoint must return a complete HTTP 200 response" }
    val length = response.contentLength()
    require(length == null || length in 1..format.maxBytes) { "Heap snapshot exceeds its download limit or is empty" }

    val body = response.bodyAsChannel()
    val buffer = ByteArray(DOWNLOAD_BUFFER_BYTES)
    var received = 0L
    Files.newOutputStream(path).use { file ->
      while (true) {
        val count = body.readAvailable(buffer)
        if (count < 0) break
        received += count
        require(received <= format.maxBytes) { "Heap snapshot exceeds its download limit" }
        file.write(buffer, 0, count)
      }
    }
    check(received > 0 && (length == null || length == received)) { "Incomplete heap snapshot" }
  }

  override fun close() {
    if (transport.isInitialized()) transport.value.close()
  }
}

package stove.ktor.bff

import com.sun.net.httpserver.HttpExchange
import com.sun.net.httpserver.HttpServer
import org.graalvm.nativeimage.VMRuntime
import java.net.InetSocketAddress
import java.nio.file.Files
import java.security.MessageDigest

/** The native E2E runner supplies both settings. The browser-facing server has no heap route. */
internal fun nativeTestHeapEndpoint(environment: Map<String, String> = System.getenv()): AutoCloseable? {
  val port = environment["BFF_TEST_HEAP_PORT"]?.toInt() ?: return null
  val token = requireNotNull(environment["BFF_TEST_HEAP_TOKEN"]?.takeIf(String::isNotBlank))
  val server = HttpServer.create(InetSocketAddress("127.0.0.1", port), 0)
  server.createContext("/heap") { exchange -> exchange.use { it.sendNativeHeap(token) } }
  server.start()
  return AutoCloseable { server.stop(0) }
}

private fun HttpExchange.sendNativeHeap(token: String) {
  if (requestMethod != "GET" || requestURI.path != "/heap" || !authorized(token)) {
    sendResponseHeaders(404, -1)
    return
  }

  val directory = Files.createTempDirectory("bff-native-heap-")
  val dump = directory.resolve("live.hprof")
  try {
    VMRuntime.dumpHeap(dump.toString(), true)
    responseHeaders.set("Content-Type", "application/octet-stream")
    sendResponseHeaders(200, Files.size(dump))
    Files.copy(dump, responseBody)
  } finally {
    Files.deleteIfExists(dump)
    Files.deleteIfExists(directory)
  }
}

private fun HttpExchange.authorized(token: String): Boolean {
  val presented = requestHeaders.getFirst("Authorization").orEmpty().toByteArray()
  return MessageDigest.isEqual(presented, "Bearer $token".toByteArray())
}

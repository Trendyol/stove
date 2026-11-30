package stove.ktor.bff.tests

import com.trendyol.stove.system.PortFinder
import io.kotest.core.spec.style.FunSpec
import io.kotest.matchers.shouldBe
import io.ktor.client.HttpClient
import io.ktor.client.engine.cio.CIO
import io.ktor.client.request.*
import io.ktor.http.HttpStatusCode
import stove.ktor.bff.nativeTestHeapEndpoint

class NativeTestHeapEndpointTest : FunSpec({
  test("native heap capture is disabled by default and requires the per-run token") {
    nativeTestHeapEndpoint(emptyMap()) shouldBe null

    val port = PortFinder.findAvailablePort()
    val url = "http://127.0.0.1:$port/heap"
    val settings = mapOf("BFF_TEST_HEAP_PORT" to port.toString(), "BFF_TEST_HEAP_TOKEN" to "test-token")
    requireNotNull(nativeTestHeapEndpoint(settings)).use {
      HttpClient(CIO).use { http ->
        http.get(url).status shouldBe HttpStatusCode.NotFound
        http.get(url) { bearerAuth("wrong-token") }.status shouldBe HttpStatusCode.NotFound
      }
    }
  }
})

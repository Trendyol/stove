package com.trendyol.stove.container

import com.sun.net.httpserver.HttpServer
import com.trendyol.stove.http.HttpClientSystemOptions
import com.trendyol.stove.http.http
import com.trendyol.stove.http.httpClient
import com.trendyol.stove.system.ReadinessStrategy
import com.trendyol.stove.system.Stove
import com.trendyol.stove.system.abstractions.SystemKey
import com.trendyol.stove.system.providedApplication
import com.trendyol.stove.system.stove
import io.kotest.assertions.throwables.shouldThrow
import io.kotest.core.spec.style.FunSpec
import io.kotest.matchers.shouldBe
import io.kotest.matchers.string.shouldContain
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import org.testcontainers.containers.GenericContainer
import java.net.InetSocketAddress

class MappedServerTest :
  FunSpec({
    val command = listOf("sh", "-c", "echo ready > /tmp/health && exec python -m http.server 8080 --directory /tmp")

    test("readiness and HTTP share the actual mapped endpoint") {
      val target = ContainerTarget.Server(internalPort = 8080)
      var resolved = 0
      Stove().use { suite ->
        suite.with {
          httpClient(baseUrl = target::baseUrl) { url ->
            resolved++
            HttpClientSystemOptions(url)
          }
          containerApp("python:3.13-alpine", target, command = command)
        }
        resolved shouldBe 0
        suite.run()
        resolved shouldBe 1
        repeat(2) {
          stove {
            http {
              getBodilessResponse("/health") { it.status shouldBe 200 }
            }
          }
        }
        resolved shouldBe 1
      }
      shouldThrow<IllegalStateException> { target.baseUrl }
    }

    test("fixed clients capture their URL on registration alongside a keyed mapped client") {
      val fixed = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
      fixed.createContext("/health") { it.use { call -> call.sendResponseHeaders(204, -1) } }
      fixed.start()
      try {
        val app = ContainerTarget.Server(internalPort = 8080)
        val mappedKey = object : SystemKey {}
        val fixedKey = object : SystemKey {}
        var address = "http://127.0.0.1:${fixed.address.port}"
        Stove().use { suite ->
          suite.with {
            httpClient { HttpClientSystemOptions(address) }
            // Keep the pre-existing positional call unambiguous.
            httpClient(fixedKey, { HttpClientSystemOptions(address) })
            httpClient(mappedKey, baseUrl = app::baseUrl)
            address = "http://127.0.0.1:1"
            containerApp("python:3.13-alpine", app, command = command)
          }
          suite.run()
          stove {
            http { getBodilessResponse("/health") { it.status shouldBe 204 } }
            http(fixedKey) { getBodilessResponse("/health") { it.status shouldBe 204 } }
            http(mappedKey) { getBodilessResponse("/health") { it.status shouldBe 200 } }
          }
        }
      } finally {
        fixed.stop(0)
      }
    }

    test("a missing runtime URL fails startup before the first request") {
      Stove().use { suite ->
        suite.with {
          httpClient(baseUrl = { error("missing endpoint") })
          providedApplication()
        }
        shouldThrow<IllegalStateException> { suite.run() }.message shouldContain "missing endpoint"
      }
    }

    test("two applications can use the same internal port concurrently") {
      val targets = List(2) { ContainerTarget.Server(internalPort = 8080) }
      val apps = targets.map { ContainerApplicationUnderTest("python:3.13-alpine", it, command = command) }
      try {
        coroutineScope { apps.map { async { it.start(emptyList()) } }.awaitAll() }
        targets.map { it.baseUrl }.distinct().size shouldBe 2
      } finally {
        apps.forEach { it.stop() }
      }
    }

    test("managed probes use the Docker host for both fixed and assigned ports") {
      val container = object : GenericContainer<Nothing>("python:3.13-alpine") {
        override fun getHost(): String = "docker.example.org"
        override fun getMappedPort(originalPort: Int): Int = 32100
      }
      val fixed = ContainerTarget.Server(8080)
      val mapped = ContainerTarget.Server(internalPort = 8080)
      for ((target, port) in listOf(fixed to 8080, mapped to 32100)) {
        val readiness = target.bind(container) as ReadinessStrategy.HttpGet
        target.baseUrl shouldBe "http://docker.example.org:$port"
        readiness.url shouldBe target.baseUrl + "/health"
      }
    }

    test("a custom absolute probe keeps its own address") {
      val probe = ReadinessStrategy.HttpGet("https://gateway.example.org/health")
      val target = ContainerTarget.Server(internalPort = 8080, readiness = probe)
      target.bind(GenericContainer<Nothing>("python:3.13-alpine")) shouldBe probe
    }

    test("an unsuccessful second binding cannot release the first application") {
      val target = ContainerTarget.Server(internalPort = 8080)
      val first = object : GenericContainer<Nothing>("python:3.13-alpine") {
        override fun getHost(): String = "localhost"
        override fun getMappedPort(originalPort: Int): Int = 32100
      }
      val second = GenericContainer<Nothing>("python:3.13-alpine")
      target.bind(first)
      shouldThrow<IllegalStateException> { target.bind(second) }
      target.clear(second)
      target.baseUrl shouldBe "http://localhost:32100"
      target.clear(first)
      shouldThrow<IllegalStateException> { target.baseUrl }
    }

    test("unmanaged servers require an absolute HTTP readiness URL") {
      shouldThrow<IllegalArgumentException> {
        ContainerTarget.Server(8080, bindHostPort = false, readiness = ReadinessStrategy.HttpGet("/ready"))
      }
      val target = ContainerTarget.Server(8080, bindHostPort = false)
      (target.readiness as ReadinessStrategy.HttpGet).url shouldBe "http://localhost:8080/health"
    }

    test("a listening port with an unhealthy endpoint fails and releases the container") {
      val target = ContainerTarget.Server(internalPort = 8080, readiness = ReadinessStrategy.HttpGet("/missing", retries = 1))
      val container = GenericContainer<Nothing>("python:3.13-alpine")
      val app = ContainerApplicationUnderTest(
        image = "python:3.13-alpine",
        target = target,
        command = command,
        containerFactory = { container },
        launchConfigurationObserver = { _, _ -> }
      )
      shouldThrow<IllegalStateException> { app.start(emptyList()) }.message shouldContain "/missing"
      container.isRunning shouldBe false
      shouldThrow<IllegalStateException> { target.baseUrl }
    }
  })

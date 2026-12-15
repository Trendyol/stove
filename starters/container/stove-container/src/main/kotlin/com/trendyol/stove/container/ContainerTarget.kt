package com.trendyol.stove.container

import com.trendyol.stove.system.ReadinessStrategy
import org.testcontainers.containers.GenericContainer
import java.net.URI

sealed interface ContainerTarget {
  val readiness: ReadinessStrategy

  /** Specify [internalPort] alone for Docker assignment, or provide a fixed [hostPort]. */
  data class Server(
    val hostPort: Int,
    val internalPort: Int = hostPort,
    val portEnvVar: String = "PORT",
    val bindHostPort: Boolean = true,
    override val readiness: ReadinessStrategy =
      ReadinessStrategy.HttpGet(if (bindHostPort) "/health" else "http://localhost:$hostPort/health")
  ) : ContainerTarget {
    constructor(
      readiness: ReadinessStrategy = ReadinessStrategy.HttpGet("/health"),
      internalPort: Int,
      portEnvVar: String = "PORT"
    ) : this(0, internalPort, portEnvVar, true, readiness)

    init {
      require(hostPort in 0..65535) { "Invalid host port: $hostPort" }
      require(!bindHostPort || internalPort in 1..65535) { "Invalid internal port: $internalPort" }
      require(bindHostPort || readiness !is ReadinessStrategy.HttpGet || URI(readiness.url).isAbsolute) {
        "An absolute readiness URL is required when bindHostPort is disabled"
      }
    }

    @Volatile
    private var running: GenericContainer<*>? = null

    /** Host JVM endpoint while this server is running with Stove-managed port binding. */
    val baseUrl: String
      get() {
        val container = checkNotNull(running) { "Server endpoint requires a running container with bindHostPort enabled" }
        val port = if (hostPort == 0) container.getMappedPort(internalPort) else hostPort
        return URI("http", null, container.host, port, null, null, null).toString()
      }

    @Synchronized
    internal fun bind(container: GenericContainer<*>): ReadinessStrategy {
      if (!bindHostPort) return readiness
      check(running == null) { "Use a separate Server target for each running application" }
      running = container
      return if (readiness is ReadinessStrategy.HttpGet && readiness.url.startsWith("/")) {
        readiness.copy(url = baseUrl + readiness.url)
      } else {
        readiness
      }
    }

    @Synchronized
    internal fun clear(container: GenericContainer<*>) {
      if (running === container) running = null
    }
  }

  data class Worker(
    override val readiness: ReadinessStrategy = ReadinessStrategy.FixedDelay()
  ) : ContainerTarget
}

internal data class ContainerApplicationContext(
  val container: GenericContainer<*>
)

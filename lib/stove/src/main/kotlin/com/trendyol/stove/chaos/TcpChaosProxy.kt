package com.trendyol.stove.chaos

import java.io.Closeable
import java.io.IOException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.SocketException
import java.net.URI
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.SynchronousQueue
import java.util.concurrent.ThreadFactory
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

private const val MIN_TCP_PORT = 1
private const val MAX_TCP_PORT = 65_535
private const val DEFAULT_LOOPBACK_HOST = "127.0.0.1"
private const val TCP_SERVER_BACKLOG = 50
private const val TCP_CONNECT_TIMEOUT_MILLIS = 1_000
private const val PROXY_SHUTDOWN_TIMEOUT_SECONDS = 5L

data class TcpEndpoint(
  val host: String,
  val port: Int
) {
  init {
    require(host.isNotBlank()) { "TCP endpoint host cannot be blank" }
    require(port in MIN_TCP_PORT..MAX_TCP_PORT) {
      "TCP endpoint port must be between $MIN_TCP_PORT and $MAX_TCP_PORT"
    }
  }

  val authority: String
    get() = if (':' in host) "[$host]:$port" else "$host:$port"

  fun uri(scheme: String): URI {
    require(scheme.isNotBlank()) { "URI scheme cannot be blank" }
    return URI(scheme, null, host, port, null, null, null)
  }
}

/**
 * In-process TCP proxy for application-only network partition experiments.
 *
 * Point the application at [endpoint] while test systems keep using the dependency's direct
 * endpoint. Calling [partition] drops active connections and rejects new ones; [heal] allows new
 * connections without restarting the physical dependency.
 */
class TcpChaosProxy(
  override val name: String,
  private val listenHost: String = DEFAULT_LOOPBACK_HOST
) : Closeable,
  NetworkPartitionTarget {
  private val running = AtomicBoolean(false)
  private val traffic = TcpTrafficGate()
  private val connections = ConcurrentHashMap.newKeySet<Connection>()

  // Bounded workers and no pending task queue: saturation closes the new connection.
  private val executor = ThreadPoolExecutor(
    0,
    MAX_PROXY_WORKERS,
    WORKER_IDLE_SECONDS,
    TimeUnit.SECONDS,
    SynchronousQueue(),
    DaemonThreadFactory("$name-chaos-proxy")
  )
  private val pendingSources = ConcurrentHashMap.newKeySet<Socket>()
  private val lifecycleLock = ReentrantLock()
  private lateinit var targetSocketAddress: InetSocketAddress
  private var targetEndpoint: TcpEndpoint? = null
  private lateinit var server: ServerSocket

  val endpoint: TcpEndpoint
    get() {
      check(running.get()) { "$name proxy has not been started" }
      return TcpEndpoint(listenHost, server.localPort)
    }

  fun start(target: TcpEndpoint): Unit = lifecycleLock.withLock {
    if (running.get()) {
      check(targetEndpoint == target) { "$name proxy already targets $targetEndpoint" }
      return
    }
    check(!executor.isShutdown) { "$name proxy cannot be restarted after close" }

    targetEndpoint = target
    targetSocketAddress = InetSocketAddress(target.host, target.port)
    server = ServerSocket(0, TCP_SERVER_BACKLOG, InetAddress.getByName(listenHost))
    running.set(true)
    try {
      executor.execute(::acceptConnections)
    } catch (failure: RejectedExecutionException) {
      running.set(false)
      server.close()
      throw failure
    }
  }

  override fun partition() = applyFault(NetworkFault.Unavailable)

  internal fun applyFault(next: NetworkFault) {
    traffic.changeFault(next)
    if (next == NetworkFault.Unavailable) {
      pendingSources.forEach(Socket::closeQuietly)
      connections.forEach(Connection::close)
    }
  }

  override fun heal() = traffic.changeFault(null)

  internal fun captureStalledTraffic(direction: TrafficDirection): StalledTrafficObservation =
    traffic.captureStalledTraffic(direction)

  private fun acceptConnections() {
    while (running.get()) {
      try {
        scheduleConnection(server.accept())
      } catch (_: SocketException) {
        if (running.get()) throw IllegalStateException("$name proxy accept failed")
      }
    }
  }

  private fun scheduleConnection(source: Socket) {
    val epoch = traffic.epoch
    if (!canConnect(epoch)) {
      source.close()
      return
    }
    pendingSources += source
    // An unavailable transition may have scanned pending sources before this registration.
    if (!canConnect(epoch)) {
      discardPending(source)
      return
    }
    executeOrClose(Closeable { discardPending(source) }) { connect(source, epoch) }
  }

  private fun discardPending(source: Socket) {
    pendingSources -= source
    source.close()
  }

  private fun canConnect(epoch: Int): Boolean = running.get() && traffic.admitsConnection(epoch)

  private fun connect(source: Socket, epoch: Int) {
    val destination = Socket()
    try {
      destination.connect(targetSocketAddress, TCP_CONNECT_TIMEOUT_MILLIS)
      source.tcpNoDelay = true
      destination.tcpNoDelay = true
      val connection = Connection(source, destination)
      connections += connection
      if (!canConnect(epoch)) {
        closeConnection(connection)
        return
      }
      val cleanup = Closeable { closeConnection(connection) }
      executeOrClose(cleanup) { pump(connection, source, destination, TrafficDirection.Requests) }
      executeOrClose(cleanup) { pump(connection, destination, source, TrafficDirection.Responses) }
    } catch (_: Exception) {
      source.close()
      destination.close()
    } finally {
      pendingSources -= source
    }
  }

  private fun pump(
    connection: Connection,
    source: Socket,
    destination: Socket,
    direction: TrafficDirection
  ) {
    try {
      copyTraffic(connection, source, destination, direction)
    } catch (_: Exception) {
      // Shutdown and injected faults interrupt socket reads and forwarding gates.
    } finally {
      closeConnection(connection)
    }
  }

  private fun copyTraffic(
    connection: Connection,
    source: Socket,
    destination: Socket,
    direction: TrafficDirection
  ) {
    val input = source.getInputStream()
    val output = destination.getOutputStream()
    val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
    while (isOpen(connection) && traffic.canRead()) {
      val count = input.read(buffer)
      if (count < 0) return
      if (count == 0) continue
      if (!traffic.awaitForwarding(direction) { isOpen(connection) }) return
      output.write(buffer, 0, count)
    }
  }

  private fun closeConnection(connection: Connection) {
    connection.close()
    connections -= connection
    traffic.wakeWorkers()
  }

  private fun isOpen(connection: Connection): Boolean = running.get() && !connection.closed.get()

  override fun close() {
    lifecycleLock.withLock {
      if (executor.isShutdown) return
      running.set(false)
      if (::server.isInitialized) server.close()
      applyFault(NetworkFault.Unavailable)
      pendingSources.forEach(Socket::closeQuietly)
      executor.shutdownNow()
    }
    executor.awaitTermination(PROXY_SHUTDOWN_TIMEOUT_SECONDS, TimeUnit.SECONDS)
  }

  private fun executeOrClose(
    resource: Closeable,
    task: () -> Unit
  ) {
    try {
      executor.execute { task() }
    } catch (_: RejectedExecutionException) {
      resource.close()
    }
  }

  private class Connection(
    private val source: Socket,
    private val destination: Socket
  ) : Closeable {
    val closed = AtomicBoolean(false)

    override fun close() {
      if (!closed.compareAndSet(false, true)) return
      source.closeQuietly()
      destination.closeQuietly()
    }
  }

  private class DaemonThreadFactory(
    private val prefix: String
  ) : ThreadFactory {
    private val nextId = AtomicInteger()

    override fun newThread(task: Runnable): Thread =
      Thread(task, "$prefix-${nextId.getAndIncrement()}").apply { isDaemon = true }
  }
}

private const val MAX_PROXY_WORKERS = 257
private const val WORKER_IDLE_SECONDS = 60L

private fun Socket.closeQuietly() {
  try {
    close()
  } catch (_: IOException) {
    // A failed close must not prevent the remaining sockets from closing.
  }
}

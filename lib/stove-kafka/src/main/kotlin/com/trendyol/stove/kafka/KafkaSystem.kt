package com.trendyol.stove.kafka

import arrow.core.*
import com.trendyol.stove.functional.*
import com.trendyol.stove.kafka.intercepting.*
import com.trendyol.stove.messaging.*
import com.trendyol.stove.messaging.kafka.*
import com.trendyol.stove.reporting.*
import com.trendyol.stove.serialization.StoveSerde
import com.trendyol.stove.system.*
import com.trendyol.stove.system.abstractions.*
import com.trendyol.stove.system.annotations.StoveDsl
import com.trendyol.stove.tracing.TraceContext
import io.github.embeddedkafka.*
import io.grpc.Server
import io.grpc.netty.NettyServerBuilder
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.*
import org.apache.kafka.clients.admin.*
import org.apache.kafka.clients.consumer.*
import org.apache.kafka.clients.producer.*
import org.apache.kafka.common.TopicPartition
import org.apache.kafka.common.serialization.*
import org.slf4j.*
import scala.collection.immutable.`Map$`
import java.net.*
import java.util.*
import kotlin.reflect.KClass
import kotlin.time.*
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds

var stoveSerdeRef: StoveSerde<Any, ByteArray> = StoveSerde.jackson.anyByteArraySerde()

/**
 * Default port for the Stove Kafka Bridge gRPC server.
 * This can be overridden through [KafkaSystemOptions.bridgeGrpcServerPort].
 */
var stoveKafkaBridgePortDefault: String = PortFinder.findAvailablePortAsString()
const val STOVE_KAFKA_BRIDGE_PORT = "STOVE_KAFKA_BRIDGE_PORT"

/**
 * Kafka messaging system for testing message publishing and consumption.
 *
 * Provides a comprehensive DSL for testing Kafka-based messaging patterns:
 * - Publishing messages to topics
 * - Asserting messages are consumed by the application
 * - Asserting messages are published by the application
 * - Asserting message processing failures
 *
 * ## Publishing Messages
 *
 * ```kotlin
 * kafka {
 *     // Publish a message to a topic
 *     publish("orders.created", OrderCreatedEvent(orderId = "123", amount = 99.99))
 *
 *     // Publish with custom headers
 *     publish(
 *         topic = "orders.created",
 *         message = event,
 *         headers = mapOf("correlationId" to "abc-123")
 *     )
 *
 *     // Publish with specific key
 *     publish(
 *         topic = "orders.created",
 *         key = "customer-456",
 *         message = event
 *     )
 * }
 * ```
 *
 * ## Asserting Consumed Messages
 *
 * Verify your application consumed messages correctly:
 *
 * ```kotlin
 * kafka {
 *     publish("orders.created", OrderCreatedEvent(orderId = "123"))
 *
 *     // Assert the message was consumed
 *     shouldBeConsumed<OrderCreatedEvent> {
 *         actual.orderId == "123"
 *     }
 *
 *     // With custom timeout
 *     shouldBeConsumed<OrderCreatedEvent>(atLeastIn = 30.seconds) {
 *         actual.orderId == "123"
 *     }
 * }
 * ```
 *
 * ## Asserting Published Messages
 *
 * Verify your application published messages:
 *
 * ```kotlin
 * // Trigger action that publishes a message
 * http {
 *     postAndExpectBodilessResponse("/orders", body = request.some()) {
 *         it.status shouldBe 201
 *     }
 * }
 *
 * kafka {
 *     // Assert message was published
 *     shouldBePublished<OrderConfirmedEvent> {
 *         actual.orderId == request.id
 *     }
 *
 *     // Assert with header validation
 *     shouldBePublished<OrderConfirmedEvent> {
 *         actual.orderId == request.id &&
 *         metadata.headers["X-Correlation-Id"] == correlationId
 *     }
 * }
 * ```
 *
 * ## Asserting Failed Messages
 *
 * Verify messages failed processing (for error handling tests):
 *
 * ```kotlin
 * kafka {
 *     publish("orders.created", InvalidOrderEvent(orderId = "invalid"))
 *
 *     shouldBeFailed<InvalidOrderEvent> {
 *         actual.orderId == "invalid"
 *     }
 * }
 * ```
 *
 * ## Topic Management
 *
 * ```kotlin
 * kafka {
 *     // Create topics
 *     createTopics("orders.created", "orders.confirmed")
 *
 *     // Delete topics
 *     deleteTopics("orders.created")
 * }
 * ```
 *
 * ## Configuration
 *
 * ```kotlin
 * Stove()
 *     .with {
 *         kafka {
 *             stoveKafkaObjectMapperRef = myObjectMapper
 *             KafkaSystemOptions {
 *                 listOf(
 *                     "spring.kafka.bootstrap-servers=${it.bootstrapServers}",
 *                     "spring.kafka.consumer.group-id=test-group"
 *                 )
 *             }
 *         }
 *     }
 * ```
 *
 * @property stove The parent test system.
 * @see KafkaSystemOptions
 * @see KafkaExposedConfiguration
 */
@Suppress("TooManyFunctions", "unused", "MagicNumber")
@StoveDsl
class KafkaSystem(
  override val stove: Stove,
  private val context: KafkaContext
) : PluggedSystem,
  ExposesConfiguration,
  RunAware,
  AfterRunAware,
  BeforeRunAware,
  Reports {
  override val reportSystemName: String = "Kafka" + (context.keyName?.let { " [$it]" } ?: "")
  override fun snapshot(): SystemSnapshot {
    val currentTestId = reporter.currentTestId()

    val consumed = store.consumedMessages().filter { it.headers.belongsToTest(currentTestId) }
    val published = store.publishedMessages().filter { it.headers.belongsToTest(currentTestId) }
    val failed = store.failedMessages().filter { it.headers.belongsToTest(currentTestId) }
    val retried = store.retriedMessages().filter { it.headers.belongsToTest(currentTestId) }
    val topicPartitions = consumed.map { it.topic to it.partition }.toSet()
    val committed = store.committedMessages().filter { (it.topic to it.partition) in topicPartitions }

    return SystemSnapshot(
      system = reportSystemName,
      state = mapOf<String, Any>(
        "consumed" to consumed.map { it.toReportMap() },
        "published" to published.map { it.toReportMap() },
        "committed" to committed.map { it.toReportMap() },
        "failed" to failed.map { it.toReportMap() },
        "retried" to retried.map { it.toReportMap() }
      ),
      summary = listOf(
        "Consumed (this test)" to consumed.size,
        "Published (this test)" to published.size,
        "Committed (this test)" to committed.size,
        "Failed (this test)" to failed.size,
        "Retried (this test)" to retried.size
      ).joinToString("\n") { (label, count) -> "$label: $count" }
    )
  }

  private lateinit var exposedConfiguration: KafkaExposedConfiguration
  private lateinit var adminClient: Admin
  private lateinit var kafkaPublisher: KafkaProducer<String, Any>
  private lateinit var grpcServer: Server
  private var bridgePortDiscovery: AutoCloseable? = null
  private val bridgeRuntime = KafkaBridgeRuntime(context.options.serde, context.keyName)

  @PublishedApi
  internal val store: MessageStore = MessageStore()
  private val recorder = KafkaRecorder(store, context.options.topicSuffixes)
  private val assertions = KafkaAssertions(
    store = store.core,
    serde = context.options.serde,
    isErrorTopic = context.options.topicSuffixes::isErrorTopic,
    requireConsumedCommit = true
  )
  private val logger: Logger = LoggerFactory.getLogger(javaClass)
  private val state: StateStorage<KafkaExposedConfiguration> =
    stove.createStateStorage<KafkaExposedConfiguration, KafkaSystem>(context.keyName)

  override suspend fun beforeRun() {
    // Compatibility for no-arg serializers created outside KafkaSystemOptions. This system's own
    // publisher uses the serializer already bound to its options and never reads this global.
    stoveSerdeRef = context.options.serde
  }

  override suspend fun run() {
    exposedConfiguration = obtainExposedConfiguration()
    adminClient = createAdminClient(exposedConfiguration)
    grpcServer = startGrpcServer()
    bridgeRuntime.attach(grpcServer.port)
    bridgePortDiscovery = exposeBridgePortForInJvmDiscovery(context.keyName, grpcServer.port)
    kafkaPublisher = createPublisher(exposedConfiguration)
    runMigrationsIfNeeded()
  }

  override suspend fun afterRun() = Unit

  private suspend fun runMigrationsIfNeeded() {
    if (shouldRunMigrations()) {
      context.options.migrationCollection.run(KafkaMigrationContext(adminClient, context.options))
    }
  }

  private fun shouldRunMigrations(): Boolean = when {
    context.options is ProvidedKafkaSystemOptions -> context.options.runMigrations
    context.runtime is StoveKafkaContainer -> !state.isSubsequentRun() || stove.runMigrationsAlways
    context.runtime is EmbeddedKafkaRuntime -> !state.isSubsequentRun() || stove.runMigrationsAlways
    else -> throw UnsupportedOperationException("Unsupported runtime type: ${context.runtime::class}")
  }

  override suspend fun stop() {
    when (val runtime = context.runtime) {
      is ProvidedRuntime -> Unit
      is EmbeddedKafkaRuntime -> stopEmbeddedKafka()
      is StoveKafkaContainer -> runtime.stop()
      else -> throw UnsupportedOperationException("Unsupported runtime type: ${runtime::class}")
    }
  }

  override fun close(): Unit = runBlocking {
    val failures = mutableListOf<Pair<String, Throwable>>()

    suspend fun closeStep(
      name: String,
      block: suspend () -> Unit
    ) {
      try {
        block()
      } catch (error: Throwable) {
        failures += name to error
      }
    }

    if (::adminClient.isInitialized) closeStep("cleanup") { context.options.cleanup(adminClient) }
    // Producer close may execute acknowledgement callbacks, so the observer stays alive until after it finishes.
    if (::kafkaPublisher.isInitialized) closeStep("producer") { kafkaPublisher.close() }
    if (::adminClient.isInitialized) closeStep("admin") { adminClient.close() }
    if (::grpcServer.isInitialized) {
      closeStep("observer server") {
        grpcServer.shutdownNow()
        grpcServer.awaitTermination(CLOSE_TIMEOUT_IN_SECONDS, java.util.concurrent.TimeUnit.SECONDS)
      }
    }
    bridgePortDiscovery?.let { discovery -> closeStep("bridge port discovery") { discovery.close() } }
    closeStep("bridge runtime") { bridgeRuntime.close() }
    closeStep("Kafka runtime") { executeWithReuseCheck { stop() } }

    failures.forEach { (resource, error) -> logger.warn("Failed to close $resource: ${error.message}", error) }
  }

  override fun configuration(): List<String> {
    val bridgeEntries = bridgeRuntime.endpoint.configurationEntries()
    val bridgeKeys = bridgeRuntime.endpoint.clientProperties.keys
    val applicationEntries = context.options
      .configureExposedConfiguration(exposedConfiguration)
      .filterNot { entry -> entry.substringBefore('=') in bridgeKeys }
    return applicationEntries + bridgeEntries
  }

  suspend fun publish(
    topic: String,
    message: Any,
    key: Option<String> = None,
    headers: Map<String, String> = mapOf(),
    partition: Int = PARTITION_BY_KEY,
    testCase: Option<String> = None
  ): KafkaSystem = publishRecord(
    action = "Publish to '$topic'",
    input = Some(message),
    topic = topic,
    value = message,
    key = key.getOrNull(),
    headers = headers,
    partition = partition,
    testCase = testCase
  )

  /**
   * Publishes a tombstone — a record with a null value — for [key] to [topic].
   *
   * Compacted topics treat a null value as a deletion marker for the key, so this is the way to
   * exercise an application's compaction/deletion handling. The key is mandatory because a
   * tombstone without a key deletes nothing.
   *
   * Requires a value serializer that maps null to null; the default [StoveKafkaValueSerializer] does.
   */
  suspend fun publishTombstone(
    topic: String,
    key: String,
    headers: Map<String, String> = mapOf(),
    partition: Int = PARTITION_BY_KEY,
    testCase: Option<String> = None
  ): KafkaSystem = publishRecord(
    action = "Publish tombstone to '$topic'",
    input = None,
    topic = topic,
    value = null,
    key = key,
    headers = headers,
    partition = partition,
    testCase = testCase
  )

  /**
   * Publishes [message] to [topic] byte-for-byte, bypassing serialization.
   *
   * Intended for malformed/poison-pill payloads — e.g. asserting that a message the application
   * cannot deserialize lands in the dead-letter topic.
   *
   * Requires a value serializer that passes [ByteArray] through unchanged; the default
   * [StoveKafkaValueSerializer] does.
   */
  suspend fun publishRaw(
    topic: String,
    message: ByteArray,
    key: Option<String> = None,
    headers: Map<String, String> = mapOf(),
    partition: Int = PARTITION_BY_KEY,
    testCase: Option<String> = None
  ): KafkaSystem = publishRecord(
    action = "Publish raw bytes to '$topic'",
    input = Some(String(message, Charsets.UTF_8)),
    topic = topic,
    value = message,
    key = key.getOrNull(),
    headers = headers,
    partition = partition,
    testCase = testCase,
    extraMetadata = mapOf("sizeBytes" to message.size)
  )

  private suspend fun publishRecord(
    action: String,
    input: Option<Any>,
    topic: String,
    value: Any?,
    key: String?,
    headers: Map<String, String>,
    partition: Int,
    testCase: Option<String>,
    extraMetadata: Map<String, Any> = emptyMap()
  ): KafkaSystem {
    require(partition == PARTITION_BY_KEY || partition >= 0) {
      "partition must be non-negative or PARTITION_BY_KEY"
    }
    report(
      action = action,
      input = input,
      metadata = buildMap {
        key?.let { put("key", it) }
        put("headers", headers)
        put("partition", partition.takeUnless { it == PARTITION_BY_KEY } ?: "partitioner")
        putAll(extraMetadata)
      }
    ) {
      val selectedPartition = partition.takeUnless { it == PARTITION_BY_KEY }
      val record = ProducerRecord<String, Any>(topic, selectedPartition, key, value)
      headers.forEach { (k, v) -> record.headers().add(k, v.toByteArray()) }
      testCase.onSome { record.headers().add("testCase", it.toByteArray()) }
      injectTraceHeaders(record)
      kafkaPublisher.dispatch(record)
    }
    return this
  }

  private fun injectTraceHeaders(record: ProducerRecord<String, Any>) {
    TraceContext.current()?.let { ctx ->
      record.headers().remove(TraceContext.TRACEPARENT_HEADER)
      record.headers().remove(TraceContext.STOVE_TEST_ID_HEADER)
      record.headers().add(TraceContext.TRACEPARENT_HEADER, ctx.toTraceparent().toByteArray())
      record.headers().add(TraceContext.STOVE_TEST_ID_HEADER, ctx.testId.toByteArray())
    }
  }

  suspend inline fun <reified T : Any> shouldBeConsumed(
    atLeastIn: Duration = 5.seconds,
    crossinline condition: ObservedMessage<T>.() -> Boolean
  ): KafkaSystem = shouldBeConsumed(atLeastIn, times = 1, condition)

  /** Wait for at least [times] distinct matching records, counting each topic, partition and offset once. */
  suspend inline fun <reified T : Any> shouldBeConsumed(
    atLeastIn: Duration = 5.seconds,
    times: Int,
    crossinline condition: ObservedMessage<T>.() -> Boolean
  ): KafkaSystem = assertKafkaMessage(
    assertionName = "shouldBeConsumed",
    typeName = T::class.simpleName ?: "Unknown",
    timeout = atLeastIn,
    expected = "At least $times matching record(s) consumed within $atLeastIn"
  ) { onMatch ->
    shouldBeConsumedInternal(T::class, atLeastIn, times) { parsed ->
      parsed.message.isSome { o ->
        val result = condition(ObservedMessage(o, parsed.metadata))
        if (result) onMatch(o)
        result
      }
    }
  }

  suspend inline fun <reified T : Any> shouldBePublished(
    atLeastIn: Duration = 5.seconds,
    crossinline condition: ObservedMessage<T>.() -> Boolean
  ): KafkaSystem = assertKafkaMessage(
    assertionName = "shouldBePublished",
    typeName = T::class.simpleName ?: "Unknown",
    timeout = atLeastIn,
    expected = "Message matching condition within $atLeastIn"
  ) { onMatch ->
    shouldBePublishedInternal(T::class, atLeastIn) { parsed ->
      parsed.message.isSome { o ->
        val result = condition(ObservedMessage(o, parsed.metadata))
        if (result) onMatch(o)
        result
      }
    }
  }

  suspend inline fun <reified T : Any> shouldBeFailed(
    atLeastIn: Duration = 5.seconds,
    crossinline condition: ObservedMessage<T>.() -> Boolean
  ): KafkaSystem = assertKafkaMessage(
    assertionName = "shouldBeFailed",
    typeName = T::class.simpleName ?: "Unknown",
    timeout = atLeastIn,
    expected = "Failed message within $atLeastIn"
  ) { onMatch ->
    shouldBeFailedInternal(T::class, atLeastIn) { parsed ->
      parsed.message.isSome { o ->
        val result = condition(ObservedMessage(o, parsed.metadata))
        if (result) onMatch(o)
        result
      }
    }
  }

  /**
   * Helper to reduce boilerplate in Kafka assertion methods.
   * Handles try-catch, recording, and re-throwing.
   */
  @PublishedApi
  internal suspend inline fun <T : Any> assertKafkaMessage(
    assertionName: String,
    typeName: String,
    timeout: Duration,
    expected: String,
    crossinline block: suspend ((T) -> Unit) -> Unit
  ): KafkaSystem {
    runKafkaAssertion(
      reporter = reporter,
      systemName = reportSystemName,
      assertionName = assertionName,
      typeName = typeName,
      timeout = timeout,
      expected = expected
    ) { onMatch -> block(onMatch) }
    return this
  }

  suspend inline fun <reified T : Any> shouldBeRetried(
    atLeastIn: Duration = 5.seconds,
    times: Int = 1,
    crossinline condition: ObservedMessage<T>.() -> Boolean
  ): KafkaSystem = assertKafkaMessage(
    assertionName = "shouldBeRetried",
    typeName = T::class.simpleName ?: "Unknown",
    timeout = atLeastIn,
    expected = "Message retried $times time(s) matching condition within $atLeastIn"
  ) { onMatch ->
    shouldBeRetriedInternal(T::class, atLeastIn, times) { parsed ->
      parsed.message.isSome { o ->
        val result = condition(ObservedMessage(o, parsed.metadata))
        if (result) onMatch(o)
        result
      }
    }
  }

  /**
   * Waits until a consumed message on [topic] matches [condition] and returns it.
   * Seeing a consumed message does not mean it is committed.
   */
  suspend inline fun peekConsumedMessages(
    atLeastIn: Duration = 5.seconds,
    topic: String,
    crossinline condition: (ConsumedRecord) -> Boolean
  ): ConsumedRecord = withTimeout(atLeastIn) {
    store
      .consumedRecords()
      .filter { it.topic == topic }
      .map { ConsumedRecord(it.topic, it.key, it.message.toByteArray(), it.headers, it.offset, it.partition) }
      .first { condition(it) }
  }

  /**
   * Waits until a committed message on [topic] matches [condition] and returns it.
   */
  suspend inline fun peekCommittedMessages(
    atLeastIn: Duration = 5.seconds,
    topic: String,
    crossinline condition: (CommittedRecord) -> Boolean
  ): CommittedRecord = withTimeout(atLeastIn) {
    store
      .committedRecords()
      .filter { it.topic == topic }
      .map { CommittedRecord(it.topic, it.metadata, it.offset, it.partition) }
      .first { condition(it) }
  }

  /**
   * Waits until a published message on [topic] matches [condition] and returns it.
   */
  suspend inline fun peekPublishedMessages(
    atLeastIn: Duration = 5.seconds,
    topic: String,
    crossinline condition: (PublishedRecord) -> Boolean
  ): PublishedRecord = withTimeout(atLeastIn) {
    store
      .publishedRecords()
      .filter { it.topic == topic }
      .map { PublishedRecord(it.topic, it.key, it.message.toByteArray(), it.headers) }
      .first { condition(it) }
  }

  /**
   * Creates an inflight consumer that consumes messages from the given topic.
   */
  suspend fun <K : Any, V : Any> consumer(
    topic: String,
    readOnly: Boolean = true,
    autoOffsetReset: String = "earliest",
    autoCreateTopics: Boolean = false,
    config: (Properties) -> Unit = {},
    keyDeserializer: Deserializer<K> = StoveKafkaValueDeserializer(),
    valueDeserializer: Deserializer<V> = StoveKafkaValueDeserializer(),
    keepConsumingAtLeastFor: Duration = 5.seconds,
    pollTimeout: Duration = (keepConsumingAtLeastFor.inWholeMilliseconds / 2).milliseconds,
    groupId: String = UUID.randomUUID().toString(),
    onConsume: suspend (ConsumerRecord<K, V>) -> Unit
  ) = consume(
    autoOffsetReset,
    readOnly,
    autoCreateTopics,
    config,
    keyDeserializer,
    valueDeserializer,
    topic,
    pollTimeout,
    keepConsumingAtLeastFor,
    groupId,
    onConsume
  )

  /**
   * Pauses the container. Use with care, as it will pause the container which might affect other tests.
   * This operation is not supported when using a provided instance or embedded Kafka.
   */
  fun pause(): KafkaSystem = withContainerOrWarn("pause") { it.pause() }

  /**
   * Unpauses the container. Use with care, as it will unpause the container which might affect other tests.
   * This operation is not supported when using a provided instance or embedded Kafka.
   */
  fun unpause(): KafkaSystem = withContainerOrWarn("unpause") { it.unpause() }

  /**
   * Provides access to the message store of the KafkaSystem.
   */
  fun messageStore(): MessageStore = this.store

  suspend fun adminOperations(block: suspend Admin.() -> Unit) = block(adminClient)

  @PublishedApi
  internal suspend fun <T : Any> shouldBeConsumedInternal(
    clazz: KClass<T>,
    atLeastIn: Duration,
    condition: (message: ParsedMessage<T>) -> Boolean
  ): Unit = assertions.waitUntilConsumed(atLeastIn, clazz, condition)

  @PublishedApi
  internal suspend fun <T : Any> shouldBeConsumedInternal(
    clazz: KClass<T>,
    atLeastIn: Duration,
    times: Int,
    condition: (message: ParsedMessage<T>) -> Boolean
  ): Unit = assertions.waitUntilConsumed(atLeastIn, clazz, times, condition)

  @PublishedApi
  internal suspend fun <T : Any> shouldBeFailedInternal(
    clazz: KClass<T>,
    atLeastIn: Duration,
    condition: (message: ParsedMessage<T>) -> Boolean
  ): Unit = assertions.waitUntilFailed(atLeastIn, clazz, condition)

  @PublishedApi
  internal suspend fun <T : Any> shouldBePublishedInternal(
    clazz: KClass<T>,
    atLeastIn: Duration,
    condition: (message: ParsedMessage<T>) -> Boolean
  ): Unit = assertions.waitUntilPublished(atLeastIn, clazz, condition)

  @PublishedApi
  internal suspend fun <T : Any> shouldBeRetriedInternal(
    clazz: KClass<T>,
    atLeastIn: Duration,
    times: Int,
    condition: (message: ParsedMessage<T>) -> Boolean
  ): Unit = assertions.waitUntilRetried(atLeastIn, times, clazz, condition)

  private suspend fun obtainExposedConfiguration(): KafkaExposedConfiguration =
    when {
      context.options is ProvidedKafkaSystemOptions -> context.options.config
      context.runtime is EmbeddedKafkaRuntime -> startEmbeddedKafka()
      context.runtime is StoveKafkaContainer -> startKafkaContainer(context.runtime)
      else -> throw UnsupportedOperationException("Unsupported runtime type: ${context.runtime::class}")
    }

  private suspend fun startEmbeddedKafka(): KafkaExposedConfiguration = state.capture {
    val config = EmbeddedKafkaConfig.apply(0, 0, `Map$`.`MODULE$`.empty(), `Map$`.`MODULE$`.empty(), `Map$`.`MODULE$`.empty())
    val server = EmbeddedKafka.start(config)
    while (!EmbeddedKafka.isRunning()) {
      delay(100.milliseconds)
    }
    KafkaExposedConfiguration("0.0.0.0:${server.config().kafkaPort()}", StoveKafkaBridge::class.java.name)
  }

  private suspend fun startKafkaContainer(container: StoveKafkaContainer): KafkaExposedConfiguration = state.capture {
    container.start()
    KafkaExposedConfiguration(container.bootstrapServers, StoveKafkaBridge::class.java.name)
  }

  private suspend fun stopEmbeddedKafka() {
    EmbeddedKafka.stop()
    while (EmbeddedKafka.isRunning()) {
      delay(100.milliseconds)
    }
  }

  private suspend fun <K : Any, V : Any> consume(
    autoOffsetReset: String,
    readOnly: Boolean,
    autoCreateTopics: Boolean,
    config: (Properties) -> Unit,
    keyDeserializer: Deserializer<K>,
    valueDeserializer: Deserializer<V>,
    topic: String,
    pollTimeout: Duration,
    keepConsumingAtLeastFor: Duration,
    groupId: String,
    onConsume: suspend (ConsumerRecord<K, V>) -> Unit
  ) = withContext(Dispatchers.IO) {
    val props = createConsumerProperties(autoOffsetReset, autoCreateTopics, groupId)
      .apply(config)
      .apply { putAll(bridgeRuntime.clientProperties) }
    // KafkaConsumer calls are serialized in this coroutine; no poll/commit/close calls can overlap.
    KafkaConsumer(props, keyDeserializer, valueDeserializer).use { consumer ->
      consumer.subscribe(listOf(topic))
      consumer.pollFor(keepConsumingAtLeastFor, pollTimeout, readOnly, onConsume)
    }
  }

  private suspend fun <K : Any, V : Any> KafkaConsumer<K, V>.pollFor(
    keepConsumingAtLeastFor: Duration,
    pollTimeout: Duration,
    readOnly: Boolean,
    onConsume: suspend (ConsumerRecord<K, V>) -> Unit
  ) {
    val startedAt = TimeSource.Monotonic.markNow()
    while (currentCoroutineContext().isActive && startedAt.elapsedNow() < keepConsumingAtLeastFor) {
      for (record in poll(pollTimeout.toJavaDuration())) {
        currentCoroutineContext().ensureActive()
        if (startedAt.elapsedNow() >= keepConsumingAtLeastFor) break

        // Once a callback starts, the duration deadline does not cancel it halfway through.
        // External coroutine cancellation still propagates normally.
        onConsume(record)
        if (!readOnly) {
          val offset = TopicPartition(record.topic(), record.partition()) to OffsetAndMetadata(record.offset() + 1)
          commitSync(mapOf(offset))
        }
      }
    }
  }

  private fun createConsumerProperties(
    autoOffsetReset: String,
    autoCreateTopics: Boolean,
    groupId: String
  ): Properties = Properties().apply {
    putAll(context.options.properties)
    this[ConsumerConfig.BOOTSTRAP_SERVERS_CONFIG] = exposedConfiguration.bootstrapServers
    this[ConsumerConfig.GROUP_ID_CONFIG] = groupId
    this[ConsumerConfig.AUTO_OFFSET_RESET_CONFIG] = autoOffsetReset
    this[ConsumerConfig.ENABLE_AUTO_COMMIT_CONFIG] = false
    this[ConsumerConfig.ALLOW_AUTO_CREATE_TOPICS_CONFIG] = autoCreateTopics
    this[ConsumerConfig.INTERCEPTOR_CLASSES_CONFIG] = exposedConfiguration.interceptorClass
    putIfAbsent(ConsumerConfig.CLIENT_ID_CONFIG, "stove-kafka-consumer-$groupId")
    putAll(bridgeRuntime.clientProperties)
  }

  private fun createPublisher(config: KafkaExposedConfiguration): KafkaProducer<String, Any> {
    val properties = buildMap {
      putAll(context.options.properties)
      put(ProducerConfig.BOOTSTRAP_SERVERS_CONFIG, config.bootstrapServers)
      putIfAbsent(ProducerConfig.CLIENT_ID_CONFIG, "stove-kafka-producer-${bridgeRuntime.systemId}")
      putIfAbsent(ProducerConfig.ACKS_CONFIG, "1")
      if (context.options.listenPublishedMessagesFromStove) {
        put(ProducerConfig.INTERCEPTOR_CLASSES_CONFIG, config.interceptorClass)
      }
      putAll(bridgeRuntime.clientProperties)
    }
    return KafkaProducer(properties, StringSerializer(), context.options.valueSerializer)
  }

  private fun createAdminClient(config: KafkaExposedConfiguration): Admin = Admin.create(
    buildMap {
      putAll(context.options.properties)
      put(AdminClientConfig.BOOTSTRAP_SERVERS_CONFIG, config.bootstrapServers)
      put(AdminClientConfig.CLIENT_ID_CONFIG, "stove-kafka-admin-client")
    }.toProperties()
  )

  private suspend fun startGrpcServer(): Server = Try {
    NettyServerBuilder
      .forAddress(InetSocketAddress(InetAddress.getLoopbackAddress(), context.bridgeServerPort))
      .executor(bridgeRuntime.scope.also { it.ensureActive() }.asExecutor)
      .addService(StoveKafkaObserverGrpcServer(recorder))
      .handshakeTimeout(GRPC_TIMEOUT_IN_SECONDS, java.util.concurrent.TimeUnit.SECONDS)
      .permitKeepAliveTime(GRPC_TIMEOUT_IN_SECONDS, java.util.concurrent.TimeUnit.SECONDS)
      .keepAliveTime(GRPC_TIMEOUT_IN_SECONDS, java.util.concurrent.TimeUnit.SECONDS)
      .keepAliveTimeout(GRPC_TIMEOUT_IN_SECONDS, java.util.concurrent.TimeUnit.SECONDS)
      .maxConnectionAge(GRPC_TIMEOUT_IN_SECONDS, java.util.concurrent.TimeUnit.SECONDS)
      .maxConnectionAgeGrace(GRPC_TIMEOUT_IN_SECONDS, java.util.concurrent.TimeUnit.SECONDS)
      .maxConnectionIdle(GRPC_TIMEOUT_IN_SECONDS, java.util.concurrent.TimeUnit.SECONDS)
      .maxInboundMessageSize(MAX_MESSAGE_SIZE)
      .maxInboundMetadataSize(MAX_MESSAGE_SIZE)
      .permitKeepAliveWithoutCalls(true)
      .build()
      .start()
      .also { waitUntilHealthy(it, 30.seconds) }
  }.recover {
    logger.error("Failed to start Stove Message Sink Grpc Server", it)
    throw it
  }.map {
    logger.info("Stove Sink Grpc Server started on port ${it.port} for bridge ${bridgeRuntime.id}")
    it
  }.get()

  private suspend fun waitUntilHealthy(server: Server, duration: Duration) {
    val handle = GrpcUtils.createClientHandle(server.port.toString(), bridgeRuntime.scope)
    try {
      var healthy = false
      withTimeout(duration) {
        while (!healthy) {
          logger.info("Waiting for Stove Message Sink Grpc Server to be healthy")
          Try {
            val response = handle.client.healthCheck().execute(HealthCheckRequest())
            healthy = response.status == HealthCheckResponse.ServingStatus.SERVING
          }
          delay(GRPC_SERVER_DELAY.milliseconds)
        }
        logger.info("Stove Message Sink Grpc Server is healthy!")
      }
    } finally {
      handle.close()
    }
  }

  private inline fun withContainerOrWarn(
    operation: String,
    action: (StoveKafkaContainer) -> Unit
  ): KafkaSystem = when (val runtime = context.runtime) {
    is ProvidedRuntime, is EmbeddedKafkaRuntime -> {
      logger.warn("$operation() is not supported when using embedded Kafka or a provided instance")
      this
    }

    is StoveKafkaContainer -> {
      action(runtime)
      this
    }

    else -> {
      throw UnsupportedOperationException("Unsupported runtime type: ${runtime::class}")
    }
  }

  companion object {
    /** Sentinel used by [publish] to let Kafka's configured partitioner choose the partition. */
    const val PARTITION_BY_KEY: Int = -1

    private const val GRPC_SERVER_DELAY = 500L
    private const val GRPC_TIMEOUT_IN_SECONDS = 300L
    private const val CLOSE_TIMEOUT_IN_SECONDS = 5L
    private const val MAX_MESSAGE_SIZE = 1024 * 1024 * 1024
  }
}

private fun ConsumedMessage.toReportMap(): Map<String, Any> = mapOf(
  "id" to id,
  "topic" to topic,
  "key" to key,
  "partition" to partition,
  "offset" to offset,
  "headers" to headers,
  "message" to String(message.toByteArray())
)

private fun PublishedMessage.toReportMap(): Map<String, Any> = mapOf(
  "id" to id,
  "topic" to topic,
  "key" to key,
  "headers" to headers,
  "message" to String(message.toByteArray())
)

private fun CommittedMessage.toReportMap(): Map<String, Any> = mapOf<String, Any>(
  "topic" to topic,
  "partition" to partition,
  "offset" to offset
)

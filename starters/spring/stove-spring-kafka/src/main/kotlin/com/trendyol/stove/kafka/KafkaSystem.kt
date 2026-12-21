package com.trendyol.stove.kafka

import arrow.core.*
import com.trendyol.stove.functional.*
import com.trendyol.stove.messaging.*
import com.trendyol.stove.messaging.kafka.*
import com.trendyol.stove.reporting.*
import com.trendyol.stove.serialization.StoveSerde
import com.trendyol.stove.system.*
import com.trendyol.stove.system.abstractions.*
import com.trendyol.stove.tracing.TraceContext
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.*
import org.apache.kafka.clients.admin.*
import org.apache.kafka.clients.producer.*
import org.apache.kafka.common.header.internals.RecordHeader
import org.apache.kafka.common.serialization.*
import org.slf4j.*
import org.springframework.beans.factory.*
import org.springframework.context.ApplicationContext
import org.springframework.kafka.core.*
import org.springframework.kafka.listener.RecordInterceptor
import kotlin.reflect.KClass
import kotlin.time.*
import kotlin.time.Duration.Companion.seconds

@KafkaDsl
@Suppress("TooManyFunctions", "unused", "TooGenericExceptionCaught")
class KafkaSystem(
  override val stove: Stove,
  private val context: KafkaContext
) : PluggedSystem,
  RunnableSystemWithContext<ApplicationContext>,
  ExposesConfiguration,
  Reports {
  private val logger: Logger = LoggerFactory.getLogger(javaClass)
  private lateinit var applicationContext: ApplicationContext
  private lateinit var kafkaTemplate: KafkaTemplate<Any, Any>
  private lateinit var exposedConfiguration: KafkaExposedConfiguration
  private lateinit var admin: Admin
  val getInterceptor: () -> TestSystemKafkaInterceptor<Any, Any> = { applicationContext.getBean() }

  // The application's value serializer would re-encode raw bytes, so publishRaw uses a
  // Stove-owned producer that writes ByteArray values to the wire unchanged.
  private val rawKafkaTemplate = lazy {
    val producerFactory = DefaultKafkaProducerFactory<Any, Any>(
      buildMap {
        putAll(context.options.properties)
        put(ProducerConfig.BOOTSTRAP_SERVERS_CONFIG, exposedConfiguration.bootstrapServers)
        put(ProducerConfig.KEY_SERIALIZER_CLASS_CONFIG, StringSerializer::class.java)
        put(ProducerConfig.VALUE_SERIALIZER_CLASS_CONFIG, ByteArraySerializer::class.java)
        put(ProducerConfig.CLIENT_ID_CONFIG, "stove-kafka-raw-producer")
      }
    )
    KafkaTemplate(producerFactory).configureForStove()
  }

  override fun snapshot(): SystemSnapshot {
    val currentTestId = reporter.currentTestId()
    val store = getInterceptor().getStore()

    val consumed = store.consumedRecords().filter { it.metadata.headers.belongsToTest(currentTestId) }
    val produced = store.producedRecords().filter { it.metadata.headers.belongsToTest(currentTestId) }
    val failed = store.failedRecords().filter { it.metadata.headers.belongsToTest(currentTestId) }

    return SystemSnapshot(
      system = reportSystemName,
      state = mapOf(
        "consumed" to consumed.map { it.toReportMap() },
        "produced" to produced.map { it.toReportMap() },
        "failed" to failed.map { it.toReportMap() }
      ),
      summary = listOf(
        "Consumed (this test)" to consumed.size,
        "Produced (this test)" to produced.size,
        "Failed (this test)" to failed.size
      ).joinToString("\n") { (label, count) -> "$label: $count" }
    )
  }

  private fun StoveMessage.Consumed.toReportMap(): Map<String, Any> = buildMap {
    put("topic", topic)
    put("key", metadata.key)
    put("offset", offset ?: 0L)
    put("headers", metadata.headers)
    put("value", String(value))
  }

  private fun StoveMessage.Published.toReportMap(): Map<String, Any> = buildMap {
    put("topic", topic)
    put("key", metadata.key)
    put("headers", metadata.headers)
    put("value", String(value))
  }

  private fun StoveMessage.Failed.toReportMap(): Map<String, Any> = buildMap {
    put("topic", topic)
    put("key", metadata.key)
    put("headers", metadata.headers)
    put("reason", reason.message ?: "Unknown error")
    put("value", String(value))
  }

  private val state: StateStorage<KafkaExposedConfiguration> =
    stove.createStateStorage<KafkaExposedConfiguration, KafkaSystem>()

  /**
   * Publishes a message to the given topic.
   * The message will be serialized using the provided serde.
   *
   * If the KafkaTemplate of the application is desired to be used, then [BridgeSystem] functionality can be used.
   * For example:
   * ```kotlin
   * stove {
   *   using<KafkaTemplate<Any, Any>> {
   *      this.send(ProducerRecord("topic", "message"))
   *   }
   * }
   * ```
   * [BridgeSystem] should be enabled while configuring the [Stove].
   * @param topic The topic to publish the message to.
   * @param message The message to publish.
   * @param key The key of the message.
   * @param partition The partition to publish the message to.
   * @param headers The headers of the message.
   * @param serde The serde to serialize the message.
   * @param testCase The test case of the message.
   * @return KafkaSystem
   */
  suspend fun publish(
    topic: String,
    message: Any,
    key: Option<String> = None,
    partition: Option<Int> = None,
    headers: Map<String, String> = mapOf(),
    serde: Option<StoveSerde<Any, *>> = None,
    testCase: Option<String> = None
  ): KafkaSystem = publishRecord(
    template = kafkaTemplate,
    action = "Publish to '$topic'",
    input = Some(message),
    topic = topic,
    value = message,
    key = key.getOrNull(),
    partition = partition,
    headers = headers,
    testCase = testCase
  )

  /**
   * Publishes a tombstone — a record with a null value — for [key] to [topic].
   *
   * Compacted topics treat a null value as a deletion marker for the key, so this is the way to
   * exercise an application's compaction/deletion handling. The key is mandatory because a
   * tombstone without a key deletes nothing.
   *
   * Sent through the application's KafkaTemplate, so key bytes match regular [publish] calls.
   * Requires a value serializer that maps null to null; Kafka's and Spring's standard serializers do.
   */
  suspend fun publishTombstone(
    topic: String,
    key: String,
    partition: Option<Int> = None,
    headers: Map<String, String> = mapOf(),
    testCase: Option<String> = None
  ): KafkaSystem = publishRecord(
    template = kafkaTemplate,
    action = "Publish tombstone to '$topic'",
    input = None,
    topic = topic,
    value = null,
    key = key,
    partition = partition,
    headers = headers,
    testCase = testCase
  )

  /**
   * Publishes [message] to [topic] byte-for-byte, bypassing serialization.
   *
   * Intended for malformed/poison-pill payloads — e.g. asserting that a message the application
   * cannot deserialize is handled by its error path.
   *
   * Sent through a dedicated Stove-owned producer (String keys, ByteArray values), because the
   * application's own value serializer would re-encode the bytes.
   */
  suspend fun publishRaw(
    topic: String,
    message: ByteArray,
    key: Option<String> = None,
    partition: Option<Int> = None,
    headers: Map<String, String> = mapOf(),
    testCase: Option<String> = None
  ): KafkaSystem = publishRecord(
    template = rawKafkaTemplate.value,
    action = "Publish raw bytes to '$topic'",
    input = Some(String(message, Charsets.UTF_8)),
    topic = topic,
    value = message,
    key = key.getOrNull(),
    partition = partition,
    headers = headers,
    testCase = testCase,
    extraMetadata = mapOf("sizeBytes" to message.size)
  )

  private suspend fun publishRecord(
    template: KafkaTemplate<Any, Any>,
    action: String,
    input: Option<Any>,
    topic: String,
    value: Any?,
    key: String?,
    partition: Option<Int>,
    headers: Map<String, String>,
    testCase: Option<String>,
    extraMetadata: Map<String, Any> = emptyMap()
  ): KafkaSystem {
    report(
      action = action,
      input = input,
      metadata = buildMap {
        put("key", key ?: "")
        put("headers", headers)
        put("partition", partition.getOrNull()?.toString() ?: "")
        putAll(extraMetadata)
      }
    ) {
      val record = ProducerRecord<String, Any>(
        topic,
        partition.getOrNull(),
        key,
        value,
        headers
          .toMutableMap()
          .addTestCase(testCase)
          .addTraceContext(TraceContext.current())
          .map { RecordHeader(it.key, it.value.toByteArray()) }
      )
      context.options.ops.send(template, record)
    }
    return this
  }

  /**
   * Admin operations for Kafka.
   */
  suspend fun adminOperations(block: suspend Admin.() -> Unit) = block(admin)

  /**
   * Waits until a published message on [topic] matches [condition] and returns it.
   *
   * Works on the raw observed message, so it can assert payloads the typed assertions cannot
   * deserialize — tombstones (empty [MessageProperties.value]) and [publishRaw] bytes.
   */
  suspend fun peekPublishedMessages(
    atLeastIn: Duration = 5.seconds,
    topic: String,
    condition: (MessageProperties) -> Boolean
  ): MessageProperties = withTimeout(atLeastIn) {
    getInterceptor()
      .getStore()
      .core
      .publishedRecords()
      .mapNotNull { it.source as? StoveMessage.Published }
      .filter { it.topic == topic }
      .first { condition(it) }
  }

  /**
   * Waits until a consumed message on [topic] matches [condition] and returns it.
   */
  suspend fun peekConsumedMessages(
    atLeastIn: Duration = 5.seconds,
    topic: String,
    condition: (MessageProperties) -> Boolean
  ): MessageProperties = withTimeout(atLeastIn) {
    getInterceptor()
      .getStore()
      .core
      .consumedRecords()
      .mapNotNull { it.source as? StoveMessage.Consumed }
      .filter { it.topic == topic }
      .first { condition(it) }
  }

  /**
   * Waits until a failed message on [topic] matches [condition] and returns it.
   *
   * Useful for poison-pill scenarios where the payload cannot be deserialized to any type.
   */
  suspend fun peekFailedMessages(
    atLeastIn: Duration = 5.seconds,
    topic: String,
    condition: (MessageProperties) -> Boolean
  ): MessageProperties = withTimeout(atLeastIn) {
    getInterceptor()
      .getStore()
      .core
      .failedRecords()
      .mapNotNull { it.source as? StoveMessage.Failed }
      .filter { it.topic == topic }
      .first { condition(it) }
  }

  /**
   * Asserts that a message is consumed.
   */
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

  /**
   * Asserts that a message is failed.
   */
  suspend inline fun <reified T : Any> shouldBeFailed(
    atLeastIn: Duration = 5.seconds,
    crossinline condition: FailedObservedMessage<T>.() -> Boolean
  ): KafkaSystem = assertKafkaMessage(
    assertionName = "shouldBeFailed",
    typeName = T::class.simpleName ?: "Unknown",
    timeout = atLeastIn,
    expected = "Failed message matching condition within $atLeastIn"
  ) { onMatch ->
    shouldBeFailedInternal(T::class, atLeastIn) { parsed ->
      parsed as FailedParsedMessage<T>
      parsed.message.isSome { o ->
        val result = condition(FailedObservedMessage(o, parsed.metadata, parsed.reason))
        if (result) onMatch(o)
        result
      }
    }
  }

  /**
   * Asserts that a message is published.
   */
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

  @PublishedApi
  internal suspend fun <T : Any> shouldBeConsumedInternal(
    clazz: KClass<T>,
    atLeastIn: Duration,
    condition: (message: ParsedMessage<T>) -> Boolean
  ): Unit = getInterceptor().waitUntilConsumed(atLeastIn, clazz, 1, condition)

  @PublishedApi
  internal suspend fun <T : Any> shouldBeConsumedInternal(
    clazz: KClass<T>,
    atLeastIn: Duration,
    times: Int,
    condition: (message: ParsedMessage<T>) -> Boolean
  ): Unit = getInterceptor().waitUntilConsumed(atLeastIn, clazz, times, condition)

  @PublishedApi
  internal suspend fun <T : Any> shouldBeFailedInternal(
    clazz: KClass<T>,
    atLeastIn: Duration,
    condition: (message: ParsedMessage<T>) -> Boolean
  ): Unit = getInterceptor().waitUntilFailed(atLeastIn, clazz, condition)

  @PublishedApi
  internal suspend fun <T : Any> shouldBePublishedInternal(
    clazz: KClass<T>,
    atLeastIn: Duration,
    condition: (message: ParsedMessage<T>) -> Boolean
  ): Unit = getInterceptor().waitUntilPublished(atLeastIn, clazz, condition)

  override fun configuration(): List<String> = context.options.configureExposedConfiguration(exposedConfiguration)

  /**
   * Pauses the container. Use with care, as it will pause the container which might affect other tests.
   * This operation is not supported when using a provided instance.
   * @return KafkaSystem
   */
  fun pause(): KafkaSystem = withContainerOrWarn("pause") { it.pause() }

  /**
   * Unpauses the container. Use with care, as it will pause the container which might affect other tests.
   * This operation is not supported when using a provided instance.
   * @return KafkaSystem
   */
  fun unpause(): KafkaSystem = withContainerOrWarn("unpause") { it.unpause() }

  override suspend fun stop(): Unit = whenContainer { it.stop() }

  override fun close(): Unit = runBlocking {
    Try {
      closeAll(
        { if (this@KafkaSystem::admin.isInitialized) context.options.cleanup(admin) },
        { if (rawKafkaTemplate.isInitialized()) rawKafkaTemplate.value.destroy() },
        { if (this@KafkaSystem::kafkaTemplate.isInitialized) kafkaTemplate.destroy() },
        { executeWithReuseCheck { stop() } }
      )
    }.recover {
      logger.warn("got an error while closing KafkaSystem", it)
    }
  }

  override suspend fun beforeRun() = Unit

  override suspend fun run() {
    exposedConfiguration = obtainExposedConfiguration()
  }

  override suspend fun afterRun(context: ApplicationContext) {
    applicationContext = context
    checkIfInterceptorConfiguredProperly(context)
    kafkaTemplate = createKafkaTemplate(context, exposedConfiguration)
    admin = createAdminClient(exposedConfiguration)
    runMigrationsIfNeeded()
  }

  private suspend fun obtainExposedConfiguration(): KafkaExposedConfiguration =
    when {
      context.options is ProvidedKafkaSystemOptions -> context.options.config
      context.runtime is StoveKafkaContainer -> startKafkaContainer(context.runtime)
      else -> throw UnsupportedOperationException("Unsupported runtime type: ${context.runtime::class}")
    }

  private suspend fun startKafkaContainer(container: StoveKafkaContainer): KafkaExposedConfiguration =
    state.capture {
      container.start()
      KafkaExposedConfiguration(container.bootstrapServers)
    }

  private suspend fun runMigrationsIfNeeded() {
    if (shouldRunMigrations()) {
      context.options.migrationCollection.run(KafkaMigrationContext(admin, context.options))
    }
  }

  private fun shouldRunMigrations(): Boolean = when {
    context.options is ProvidedKafkaSystemOptions -> context.options.runMigrations
    context.runtime is StoveKafkaContainer -> !state.isSubsequentRun() || stove.runMigrationsAlways
    else -> throw UnsupportedOperationException("Unsupported runtime type: ${context.runtime::class}")
  }

  private fun createAdminClient(
    exposedConfiguration: KafkaExposedConfiguration
  ): Admin = Admin.create(
    buildMap {
      putAll(context.options.properties)
      put(AdminClientConfig.BOOTSTRAP_SERVERS_CONFIG, exposedConfiguration.bootstrapServers)
      put(AdminClientConfig.CLIENT_ID_CONFIG, "stove-kafka-admin-client")
    }
  )

  private fun createKafkaTemplate(
    context: ApplicationContext,
    exposedConfiguration: KafkaExposedConfiguration
  ): KafkaTemplate<Any, Any> {
    val kafkaTemplates: Map<String, KafkaTemplate<Any, Any>> = context.getBeansOfType()
    return kafkaTemplates
      .values
      .onEach { it.configureForStove() }
      .firstOrNone { safeContains(it, exposedConfiguration) }
      .getOrElse {
        logger.warn("No KafkaTemplate found for the configured bootstrap servers, using a fallback KafkaTemplate")
        createFallbackTemplate(exposedConfiguration)
      }
  }

  @Suppress("UNCHECKED_CAST")
  private fun safeContains(
    kafkaTemplate: KafkaTemplate<Any, Any>,
    exposedConfiguration: KafkaExposedConfiguration
  ): Boolean = kafkaTemplate.producerFactory.configurationProperties[ProducerConfig.BOOTSTRAP_SERVERS_CONFIG]
    .toOption()
    .map {
      when (it) {
        is String -> it
        is Iterable<*> -> (it as Iterable<String>).joinToString(",")
        else -> it.toString()
      }
    }.isSome { it.contains(exposedConfiguration.bootstrapServers) }

  private fun createFallbackTemplate(exposedConfiguration: KafkaExposedConfiguration): KafkaTemplate<Any, Any> {
    val producerFactory = DefaultKafkaProducerFactory<Any, Any>(
      buildMap {
        putAll(context.options.properties)
        put(ProducerConfig.BOOTSTRAP_SERVERS_CONFIG, exposedConfiguration.bootstrapServers)
        put(ProducerConfig.KEY_SERIALIZER_CLASS_CONFIG, context.options.fallbackSerde.keySerializer::class.java)
        put(ProducerConfig.VALUE_SERIALIZER_CLASS_CONFIG, context.options.fallbackSerde.valueSerializer::class.java)
      }
    )
    return KafkaTemplate(producerFactory).configureForStove()
  }

  private fun KafkaTemplate<Any, Any>.configureForStove(): KafkaTemplate<Any, Any> = apply {
    setProducerListener(getInterceptor())
    setCloseTimeout(1.seconds.toJavaDuration())
  }

  private fun checkIfInterceptorConfiguredProperly(context: ApplicationContext) {
    val interceptors: Map<String, RecordInterceptor<*, *>> = context.getBeansOfType()

    fun stoveInterceptionPresent(): Boolean = interceptors.values.any { it is TestSystemKafkaInterceptor<*, *> }
    if (!stoveInterceptionPresent()) {
      throw AssertionError(
        "Kafka interceptor is not an instance of TestSystemKafkaInterceptor, " +
          "please make sure that you have configured the Stove Kafka interceptor in your Spring Application properly." +
          "You can use stoveSpringRegistrar to add the interceptor to your Spring Application: " +
          """
              TestAppRunner.run(params) {
                addInitializers(
                  stoveSpringRegistrar {
                    bean<TestSystemKafkaInterceptor<*, *>>(isPrimary = true)
                  }
                )
              }          
          """.trimIndent()
      )
    }
  }

  private inline fun withContainerOrWarn(
    operation: String,
    action: (StoveKafkaContainer) -> Unit
  ): KafkaSystem = when (val runtime = context.runtime) {
    is StoveKafkaContainer -> {
      action(runtime)
      this
    }

    is ProvidedRuntime -> {
      logger.warn("$operation() is not supported when using a provided instance")
      this
    }

    else -> {
      throw UnsupportedOperationException("Unsupported runtime type: ${runtime::class}")
    }
  }

  private inline fun whenContainer(action: (StoveKafkaContainer) -> Unit) {
    if (context.runtime is StoveKafkaContainer) {
      action(context.runtime)
    }
  }

  companion object {
    /**
     * Exposes the [KafkaTemplate] to the [KafkaSystem].
     * Use this for advanced Kafka operations not covered by the DSL.
     */
    fun KafkaSystem.kafkaTemplate(): KafkaTemplate<Any, Any> = kafkaTemplate
  }
}

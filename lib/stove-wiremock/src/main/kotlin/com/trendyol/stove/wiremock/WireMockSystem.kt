@file:Suppress("unused")

package com.trendyol.stove.wiremock

import arrow.core.*
import com.github.benmanes.caffeine.cache.*
import com.github.tomakehurst.wiremock.WireMockServer
import com.github.tomakehurst.wiremock.client.*
import com.github.tomakehurst.wiremock.client.WireMock.*
import com.github.tomakehurst.wiremock.common.Metadata
import com.github.tomakehurst.wiremock.core.WireMockConfiguration.wireMockConfig
import com.github.tomakehurst.wiremock.extension.Extension
import com.github.tomakehurst.wiremock.http.Fault
import com.github.tomakehurst.wiremock.http.RequestMethod
import com.github.tomakehurst.wiremock.matching.*
import com.github.tomakehurst.wiremock.stubbing.*
import com.github.tomakehurst.wiremock.verification.LoggedRequest
import com.trendyol.stove.functional.*
import com.trendyol.stove.interactions.MockInteraction
import com.trendyol.stove.interactions.MockInteractionListener
import com.trendyol.stove.interactions.MockInteractionListeners
import com.trendyol.stove.interactions.MockInteractionPublisher
import com.trendyol.stove.interactions.MockWarning
import com.trendyol.stove.interactions.MockWarningKind
import com.trendyol.stove.interactions.MockWarningListener
import com.trendyol.stove.interactions.MockWarningListeners
import com.trendyol.stove.interactions.MockWarningPublisher
import com.trendyol.stove.interactions.resolveAttribution
import com.trendyol.stove.interactions.traceparentTraceId
import com.trendyol.stove.reporting.*
import com.trendyol.stove.scoping.TestScopeCleanupListener
import com.trendyol.stove.scoping.stoveTestId
import com.trendyol.stove.serialization.StoveSerde
import com.trendyol.stove.system.Stove
import com.trendyol.stove.system.abstractions.*
import com.trendyol.stove.system.closeAll
import com.trendyol.stove.wiremock.WireMockHeaders.APPLICATION_JSON
import com.trendyol.stove.wiremock.WireMockHeaders.APPLICATION_JSON_UTF8
import com.trendyol.stove.wiremock.WireMockHeaders.CONTENT_TYPE
import com.trendyol.stove.wiremock.WireMockReportActions.VALIDATE_ALL_REQUESTS_SHOULD_MATCH
import com.trendyol.stove.wiremock.WireMockReportMetadataKeys.RESPONSE_HEADERS
import com.trendyol.stove.wiremock.WireMockReportMetadataKeys.STATUS_CODE
import kotlinx.coroutines.runBlocking
import wiremock.org.slf4j.*
import java.util.*
import java.util.concurrent.ConcurrentHashMap
import kotlin.time.Duration

/**
 * Callback invoked after a stub is removed (when `removeStubAfterRequestMatched` is enabled).
 */
typealias AfterStubRemoved = (ServeEvent, Cache<UUID, StubMapping>) -> Unit

/**
 * Callback invoked after a request is handled by WireMock.
 */
typealias AfterRequestHandler = (ServeEvent, Cache<UUID, StubMapping>) -> Unit

/**
 * WireMock HTTP mocking system for testing external service integrations.
 *
 * WireMock allows you to mock external HTTP services that your application depends on,
 * enabling isolated testing without actual network calls.
 *
 * ## Mocking GET Requests
 *
 * ```kotlin
 * wiremock {
 *     // Simple GET mock
 *     mockGet(
 *         url = "/api/users/123",
 *         statusCode = 200,
 *         responseBody = User(id = "123", name = "John").some()
 *     )
 *
 *     // GET with custom headers
 *     mockGet(
 *         url = "/api/users/123",
 *         statusCode = 200,
 *         responseBody = user.some(),
 *         responseHeaders = mapOf(
 *             "Content-Type" to "application/json",
 *             "X-Custom-Header" to "value"
 *         )
 *     )
 * }
 * ```
 *
 * ## Mocking POST Requests
 *
 * ```kotlin
 * wiremock {
 *     // POST with request and response bodies
 *     mockPost(
 *         url = "/api/payments",
 *         statusCode = 200,
 *         requestBody = PaymentRequest(amount = 99.99).some(),
 *         responseBody = PaymentResponse(transactionId = "txn-123").some()
 *     )
 *
 *     // POST returning error
 *     mockPost(
 *         url = "/api/payments",
 *         statusCode = 400,
 *         responseBody = ErrorResponse(code = "INVALID_AMOUNT").some()
 *     )
 * }
 * ```
 *
 * ## Mocking PUT, DELETE, PATCH
 *
 * ```kotlin
 * wiremock {
 *     mockPut(
 *         url = "/api/users/123",
 *         statusCode = 200,
 *         requestBody = UpdateUserRequest(name = "Jane").some(),
 *         responseBody = User(id = "123", name = "Jane").some()
 *     )
 *
 *     mockDelete(
 *         url = "/api/users/123",
 *         statusCode = 204
 *     )
 *
 *     mockPatch(
 *         url = "/api/users/123",
 *         statusCode = 200,
 *         requestBody = mapOf("status" to "active").some(),
 *         responseBody = User(id = "123", status = "active").some()
 *     )
 * }
 * ```
 *
 * ## Verifying Requests
 *
 * ```kotlin
 * wiremock {
 *     // Verify a request was made exactly once
 *     shouldHaveBeenCalled(RequestMethod.GET, "/api/users/123")
 *
 *     // Verify request count
 *     shouldHaveBeenCalled(exactly(2)) {
 *         postRequestedFor(urlEqualTo("/api/payments"))
 *     }
 *
 *     // Verify with request body
 *     shouldHaveBeenCalled {
 *         postRequestedFor(urlEqualTo("/api/users"))
 *             .withRequestBody(matchingJsonPath("$.name", equalTo("John")))
 *     }
 * }
 * ```
 *
 * ## Test Workflow Example
 *
 * ```kotlin
 * test("should process payment via external gateway") {
 *     stove {
 *         // Mock external payment gateway
 *         wiremock {
 *             mockPost(
 *                 url = "/gateway/charge",
 *                 statusCode = 200,
 *                 responseBody = GatewayResponse(success = true, txnId = "123").some()
 *             )
 *         }
 *
 *         // Make request to our application (which calls the gateway)
 *         http {
 *             postAndExpectJson<OrderResponse>(
 *                 uri = "/orders",
 *                 body = CreateOrderRequest(amount = 99.99).some()
 *             ) { order ->
 *                 order.status shouldBe "PAID"
 *                 order.transactionId shouldBe "123"
 *             }
 *         }
 *
 *         // Verify the gateway was called
 *         wiremock {
 *             shouldHaveBeenCalled(RequestMethod.POST, "/gateway/charge")
 *         }
 *     }
 * }
 * ```
 *
 * ## Configuration
 *
 * ```kotlin
 * Stove()
 *     .with {
 *         wiremock {
 *             WireMockSystemOptions(
 *                 port = 9090,
 *                 removeStubAfterRequestMatched = true,  // Clean stubs after use
 *                 afterRequest = { event, _ ->
 *                     println("Request: ${event.request}")
 *                 }
 *             )
 *         }
 *     }
 * ```
 *
 * @property stove The parent test system.
 * @see WireMockSystemOptions
 */
@WiremockDsl
@Suppress("LargeClass", "TooManyFunctions")
class WireMockSystem(
  override val stove: Stove,
  private val ctx: WireMockContext
) : PluggedSystem,
  ValidatedSystem,
  RunAware,
  ExposesConfiguration,
  Reports,
  MockInteractionPublisher,
  MockWarningPublisher {
  override val reportSystemName: String = WireMockReportSystem.name(ctx.keyName)
  private val stubLog: Cache<UUID, StubMapping> = Caffeine.newBuilder().build()
  private val callJournal = WireMockCallJournal()
  private val interactionListeners = MockInteractionListeners()
  private val warningListeners = MockWarningListeners()
  private val validatedTests = ConcurrentHashMap.newKeySet<String>()
  private val serde: StoveSerde<Any, ByteArray> = ctx.serde
  private val dslCompiler = WireMockDslCompiler(serde)
  private val verification = WireMockVerification(this, callJournal, serde)
  private val cleanupListener = TestScopeCleanupListener(::clearTestScope)
  private val reportListener = object : ReportEventListener {
    override fun onTestStarted(ctx: StoveTestContext) {
      cleanupListener.onTestStarted(ctx)
      callJournal.startTest(ctx.testId)
    }

    override fun onTestEnded(testId: String) {
      try {
        emitTestEndWarnings(testId)
      } finally {
        callJournal.endTest(testId)
        cleanupListener.onTestEnded(testId)
        removeTestStubs(testId)
      }
    }
  }
  private var reportListenerRegistered = false
  private lateinit var exposedConfiguration: WireMockExposedConfiguration

  override fun configuration(): List<String> = ctx.configureExposedConfiguration(exposedConfiguration)

  override fun snapshot(): SystemSnapshot =
    WireMockSnapshotBuilder(reportSystemName, callJournal, wireMock.stubMappings)
      .build(reporter.currentTestId())

  private var wireMock: WireMockServer
  private val stubInstaller: WireMockStubInstaller
  private val logger: Logger = LoggerFactory.getLogger(javaClass)
  private val dynamicResponses = WireMockDynamicResponses()

  init {
    val cfg = wireMockConfig()
      .port(ctx.port)
      .extensions(WireMockRequestListener(stubLog, ctx.afterRequest, callJournal::record, ::emitInteraction))
      .extensions(dynamicResponses)
    val stoveExtensions = mutableListOf<Extension>()
    if (ctx.removeStubAfterRequestMatched) {
      stoveExtensions.add(WireMockVacuumCleaner(stubLog, ctx.afterStubRemoved))
    }
    stoveExtensions.forEach { cfg.extensions(it) }
    wireMock = WireMockServer(cfg.let(ctx.configure))
    stubInstaller = WireMockStubInstaller(wireMock, ::recordStub)
    stoveExtensions.filterIsInstance<WireMockVacuumCleaner>().forEach { it.wireMock(wireMock) }
  }

  /**
   * Starts the WireMock server.
   */
  override suspend fun run() {
    if (!reportListenerRegistered) {
      stove.addReportListener(reportListener)
      reportListenerRegistered = true
    }
    wireMock.start()
    exposedConfiguration = WireMockExposedConfiguration(
      host = LOCALHOST,
      port = wireMock.port()
    )
  }

  /**
   * Stops the WireMock server.
   */
  override suspend fun stop(): Unit = wireMock.shutdownServer()

  /**
   * Registers a GET stub with the structured DSL.
   *
   * The URL is matched as a path so query parameters can be declared independently.
   */
  suspend fun mockGet(
    url: String,
    name: String? = null,
    configure: StubDsl.() -> Unit
  ): WireMockSystem = stub(RequestMethod.GET, path(url), name, configure)

  /** Registers a POST stub with the structured DSL. */
  suspend fun mockPost(
    url: String,
    name: String? = null,
    configure: StubDsl.() -> Unit
  ): WireMockSystem = stub(RequestMethod.POST, path(url), name, configure)

  /** Registers a PUT stub with the structured DSL. */
  suspend fun mockPut(
    url: String,
    name: String? = null,
    configure: StubDsl.() -> Unit
  ): WireMockSystem = stub(RequestMethod.PUT, path(url), name, configure)

  /** Registers a PATCH stub with the structured DSL. */
  suspend fun mockPatch(
    url: String,
    name: String? = null,
    configure: StubDsl.() -> Unit
  ): WireMockSystem = stub(RequestMethod.PATCH, path(url), name, configure)

  /** Registers a DELETE stub with the structured DSL. */
  suspend fun mockDelete(
    url: String,
    name: String? = null,
    configure: StubDsl.() -> Unit
  ): WireMockSystem = stub(RequestMethod.DELETE, path(url), name, configure)

  /** Registers a HEAD stub with the structured DSL. */
  suspend fun mockHead(
    url: String,
    name: String? = null,
    configure: StubDsl.() -> Unit
  ): WireMockSystem = stub(RequestMethod.HEAD, path(url), name, configure)

  /** Renders a scalar path, query or header value using this system's JSON serialization rules. */
  fun scalarParameter(value: Any): String {
    val node = StoveSerde.jackson.default.readTree(serde.serialize(value))
    require(node.isTextual || node.isNumber || node.isBoolean) { "Expected a scalar HTTP parameter for ${value.javaClass.name}" }
    return node.asText()
  }

  /** Builds a reusable request specification. */
  fun request(
    method: RequestMethod,
    target: RequestTarget,
    configure: RequestDsl.() -> Unit = {}
  ): RequestSpec =
    RequestSpec(
      RequestDsl(RequestModel(method, target))
        .apply(configure)
        .build()
    )

  /** Registers a structured stub from an HTTP method and target. */
  suspend fun stub(
    method: RequestMethod,
    target: RequestTarget,
    name: String? = null,
    configure: StubDsl.() -> Unit
  ): WireMockSystem =
    registerDslStub(
      name = name,
      definition = StubDsl(RequestModel(method, target))
        .apply(configure)
        .build()
    )

  /** Registers a structured stub from a reusable request specification. */
  suspend fun stub(
    request: RequestSpec,
    name: String? = null,
    configure: StubDsl.() -> Unit
  ): WireMockSystem =
    registerDslStub(
      name = name,
      definition = StubDsl(request.model)
        .apply(configure)
        .build()
    )

  /** Verifies calls using the same reusable request specification used for stubbing. */
  suspend fun shouldHaveBeenCalled(
    request: RequestSpec,
    count: CountMatchingStrategy = exactly(1)
  ): WireMockSystem =
    verification.shouldHaveBeenCalled(count) {
      dslCompiler.pattern(request.model)
    }

  /** Verifies calls with an inline structured request description. */
  suspend fun shouldHaveBeenCalled(
    method: RequestMethod,
    target: RequestTarget,
    count: CountMatchingStrategy = exactly(1),
    configure: RequestDsl.() -> Unit = {}
  ): WireMockSystem =
    shouldHaveBeenCalled(
      request = request(method, target, configure),
      count = count
    )

  /** Verifies that no call matched the reusable request specification. */
  suspend fun shouldNotHaveBeenCalled(request: RequestSpec): WireMockSystem =
    verification.shouldNotHaveBeenCalled {
      dslCompiler.pattern(request.model)
    }

  /** Verifies that no call matched an inline structured request description. */
  suspend fun shouldNotHaveBeenCalled(
    method: RequestMethod,
    target: RequestTarget,
    configure: RequestDsl.() -> Unit = {}
  ): WireMockSystem =
    shouldNotHaveBeenCalled(request(method, target, configure))

  /** Returns current-test calls matching the reusable request specification. */
  fun callsFor(request: RequestSpec): List<LoggedRequest> =
    verification.callsFor {
      dslCompiler.pattern(request.model)
    }

  /** Returns current-test calls matching an inline structured request description. */
  fun callsFor(
    method: RequestMethod,
    target: RequestTarget,
    configure: RequestDsl.() -> Unit = {}
  ): List<LoggedRequest> =
    callsFor(request(method, target, configure))

  /**
   * Registers a native WireMock mapping while retaining Stove naming, scoping,
   * reporting, journaling, and cleanup.
   *
   * Stove assigns the installed mapping a managed ID, replacing any ID configured
   * on the returned builder.
   */
  suspend fun rawStub(
    name: String? = null,
    configure: RawStubDsl.() -> MappingBuilder
  ): WireMockSystem {
    requireValidStubName(name, "Raw stub")
    val mapping = RawStubDsl(serde).configure().build()
    return registerManagedMapping(name, mapping)
  }

  /**
   * Mocks a GET request with exact URL matching.
   *
   * @param url The exact URL to match.
   * @param statusCode The HTTP status code to return.
   * @param responseBody Optional response body to return.
   * @param metadata Optional metadata to attach to the stub.
   * @param responseHeaders Optional response headers.
   * @return This [WireMockSystem] for chaining.
   */
  suspend fun mockGet(
    url: String,
    statusCode: Int,
    responseBody: Option<Any> = None,
    metadata: Map<String, String> = mapOf(),
    responseHeaders: Map<String, String> = mapOf(),
    delay: Duration? = null
  ): WireMockSystem =
    mockRequest(
      methodName = RequestMethod.GET.value(),
      url = url,
      method = ::get,
      statusCode = statusCode,
      responseBody = responseBody,
      metadata = metadata,
      responseHeaders = responseHeaders,
      reportMetadata = mapOf(STATUS_CODE to statusCode, RESPONSE_HEADERS to responseHeaders),
      delay = delay
    )

  /**
   * Mocks a POST request with exact URL and request body matching.
   *
   * The request body must match exactly (ignoring field order but not extra fields).
   * For partial body matching, use [mockPostContaining] instead.
   *
   * @param url The exact URL to match.
   * @param statusCode The HTTP status code to return.
   * @param requestBody Optional request body to match exactly.
   * @param responseBody Optional response body to return.
   * @param metadata Optional metadata to attach to the stub.
   * @param responseHeaders Optional response headers.
   * @return This [WireMockSystem] for chaining.
   * @see mockPostContaining
   */
  suspend fun mockPost(
    url: String,
    statusCode: Int,
    requestBody: Option<Any> = None,
    responseBody: Option<Any> = None,
    metadata: Map<String, Any> = mapOf(),
    responseHeaders: Map<String, String> = mapOf(),
    delay: Duration? = null
  ): WireMockSystem =
    mockRequest(
      methodName = RequestMethod.POST.value(),
      url = url,
      method = ::post,
      statusCode = statusCode,
      requestBody = requestBody,
      responseBody = responseBody,
      metadata = metadata,
      responseHeaders = responseHeaders,
      delay = delay
    )

  /**
   * Mocks a PUT request with exact URL and request body matching.
   *
   * The request body must match exactly (ignoring field order but not extra fields).
   * For partial body matching, use [mockPutContaining] instead.
   *
   * @param url The exact URL to match.
   * @param statusCode The HTTP status code to return.
   * @param requestBody Optional request body to match exactly.
   * @param responseBody Optional response body to return.
   * @param metadata Optional metadata to attach to the stub.
   * @param responseHeaders Optional response headers.
   * @return This [WireMockSystem] for chaining.
   * @see mockPutContaining
   */
  suspend fun mockPut(
    url: String,
    statusCode: Int,
    requestBody: Option<Any> = None,
    responseBody: Option<Any> = None,
    metadata: Map<String, Any> = mapOf(),
    responseHeaders: Map<String, String> = mapOf(),
    delay: Duration? = null
  ): WireMockSystem =
    mockRequest(
      methodName = RequestMethod.PUT.value(),
      url = url,
      method = ::put,
      statusCode = statusCode,
      requestBody = requestBody,
      responseBody = responseBody,
      metadata = metadata,
      responseHeaders = responseHeaders,
      delay = delay
    )

  /**
   * Mocks a PATCH request with exact URL and request body matching.
   *
   * The request body must match exactly (ignoring field order but not extra fields).
   * For partial body matching, use [mockPatchContaining] instead.
   *
   * @param url The exact URL to match.
   * @param statusCode The HTTP status code to return.
   * @param requestBody Optional request body to match exactly.
   * @param responseBody Optional response body to return.
   * @param metadata Optional metadata to attach to the stub.
   * @param responseHeaders Optional response headers.
   * @return This [WireMockSystem] for chaining.
   * @see mockPatchContaining
   */
  suspend fun mockPatch(
    url: String,
    statusCode: Int,
    requestBody: Option<Any> = None,
    responseBody: Option<Any> = None,
    metadata: Map<String, Any> = mapOf(),
    responseHeaders: Map<String, String> = mapOf(),
    delay: Duration? = null
  ): WireMockSystem =
    mockRequest(
      methodName = RequestMethod.PATCH.value(),
      url = url,
      method = ::patch,
      statusCode = statusCode,
      requestBody = requestBody,
      responseBody = responseBody,
      metadata = metadata,
      responseHeaders = responseHeaders,
      delay = delay
    )

  /**
   * Mocks a DELETE request with exact URL matching.
   *
   * @param url The exact URL to match.
   * @param statusCode The HTTP status code to return.
   * @param metadata Optional metadata to attach to the stub.
   * @return This [WireMockSystem] for chaining.
   */
  suspend fun mockDelete(
    url: String,
    statusCode: Int,
    metadata: Map<String, Any> = mapOf(),
    delay: Duration? = null
  ): WireMockSystem =
    mockRequest(
      methodName = RequestMethod.DELETE.value(),
      url = url,
      method = ::delete,
      statusCode = statusCode,
      metadata = metadata,
      delay = delay
    )

  /**
   * Mocks a HEAD request with exact URL matching.
   *
   * @param url The exact URL to match.
   * @param statusCode The HTTP status code to return.
   * @param metadata Optional metadata to attach to the stub.
   * @return This [WireMockSystem] for chaining.
   */
  suspend fun mockHead(
    url: String,
    statusCode: Int,
    metadata: Map<String, Any> = mapOf(),
    delay: Duration? = null
  ): WireMockSystem =
    mockRequest(
      methodName = RequestMethod.HEAD.value(),
      url = url,
      method = ::head,
      statusCode = statusCode,
      metadata = metadata,
      delay = delay
    )

  /**
   * Mocks a PUT request with full configuration control.
   *
   * This method provides access to the underlying WireMock [MappingBuilder] for advanced
   * configuration scenarios like custom matchers, headers, or response transformers.
   *
   * @param url The URL or URL pattern to match.
   * @param urlPatternFn Function to create URL pattern. Defaults to exact URL matching.
   *                     Use `{ urlPathMatching(it) }` for regex patterns.
   * @param configure Lambda to configure the request and response using WireMock's API.
   * @return This [WireMockSystem] for chaining.
   */
  suspend fun mockPutConfigure(
    url: String,
    urlPatternFn: (url: String) -> UrlPattern = { urlEqualTo(it) },
    configure: (MappingBuilder, StoveSerde<Any, ByteArray>) -> MappingBuilder
  ): WireMockSystem = mockRequestConfigure(RequestMethod.PUT.value(), url, urlPatternFn, ::put, configure)

  /**
   * Mocks a PATCH request with full configuration control.
   *
   * This method provides access to the underlying WireMock [MappingBuilder] for advanced
   * configuration scenarios like custom matchers, headers, or response transformers.
   *
   * @param url The URL or URL pattern to match.
   * @param urlPatternFn Function to create URL pattern. Defaults to exact URL matching.
   *                     Use `{ urlPathMatching(it) }` for regex patterns.
   * @param configure Lambda to configure the request and response using WireMock's API.
   * @return This [WireMockSystem] for chaining.
   */
  suspend fun mockPatchConfigure(
    url: String,
    urlPatternFn: (url: String) -> UrlPattern = { urlEqualTo(it) },
    configure: (MappingBuilder, StoveSerde<Any, ByteArray>) -> MappingBuilder
  ): WireMockSystem = mockRequestConfigure(RequestMethod.PATCH.value(), url, urlPatternFn, ::patch, configure)

  /**
   * Mocks a GET request with full configuration control.
   *
   * This method provides access to the underlying WireMock [MappingBuilder] for advanced
   * configuration scenarios like custom matchers, headers, or response transformers.
   *
   * @param url The URL or URL pattern to match.
   * @param urlPatternFn Function to create URL pattern. Defaults to exact URL matching.
   *                     Use `{ urlPathMatching(it) }` for regex patterns.
   * @param configure Lambda to configure the request and response using WireMock's API.
   * @return This [WireMockSystem] for chaining.
   */
  suspend fun mockGetConfigure(
    url: String,
    urlPatternFn: (url: String) -> UrlPattern = { urlEqualTo(it) },
    configure: (MappingBuilder, StoveSerde<Any, ByteArray>) -> MappingBuilder
  ): WireMockSystem = mockRequestConfigure(RequestMethod.GET.value(), url, urlPatternFn, ::get, configure)

  /**
   * Mocks a HEAD request with full configuration control.
   *
   * This method provides access to the underlying WireMock [MappingBuilder] for advanced
   * configuration scenarios like custom matchers, headers, or response transformers.
   *
   * @param url The URL or URL pattern to match.
   * @param urlPatternFn Function to create URL pattern. Defaults to exact URL matching.
   *                     Use `{ urlPathMatching(it) }` for regex patterns.
   * @param configure Lambda to configure the request and response using WireMock's API.
   * @return This [WireMockSystem] for chaining.
   */
  suspend fun mockHeadConfigure(
    url: String,
    urlPatternFn: (url: String) -> UrlPattern = { urlEqualTo(it) },
    configure: (MappingBuilder, StoveSerde<Any, ByteArray>) -> MappingBuilder
  ): WireMockSystem = mockRequestConfigure(RequestMethod.HEAD.value(), url, urlPatternFn, ::head, configure)

  /**
   * Mocks a DELETE request with full configuration control.
   *
   * This method provides access to the underlying WireMock [MappingBuilder] for advanced
   * configuration scenarios like custom matchers, headers, or response transformers.
   *
   * @param url The URL or URL pattern to match.
   * @param urlPatternFn Function to create URL pattern. Defaults to exact URL matching.
   *                     Use `{ urlPathMatching(it) }` for regex patterns.
   * @param configure Lambda to configure the request and response using WireMock's API.
   * @return This [WireMockSystem] for chaining.
   */
  suspend fun mockDeleteConfigure(
    url: String,
    urlPatternFn: (url: String) -> UrlPattern = { urlEqualTo(it) },
    configure: (MappingBuilder, StoveSerde<Any, ByteArray>) -> MappingBuilder
  ): WireMockSystem = mockRequestConfigure(RequestMethod.DELETE.value(), url, urlPatternFn, ::delete, configure)

  /**
   * Mocks a POST request with full configuration control.
   *
   * This method provides access to the underlying WireMock [MappingBuilder] for advanced
   * configuration scenarios like custom matchers, headers, or response transformers.
   *
   * @param url The URL or URL pattern to match.
   * @param urlPatternFn Function to create URL pattern. Defaults to exact URL matching.
   *                     Use `{ urlPathMatching(it) }` for regex patterns.
   * @param configure Lambda to configure the request and response using WireMock's API.
   * @return This [WireMockSystem] for chaining.
   */
  suspend fun mockPostConfigure(
    url: String,
    urlPatternFn: (url: String) -> UrlPattern = { urlEqualTo(it) },
    configure: (MappingBuilder, StoveSerde<Any, ByteArray>) -> MappingBuilder
  ): WireMockSystem = mockRequestConfigure(RequestMethod.POST.value(), url, urlPatternFn, ::post, configure)

  /**
   * Mocks a network-level fault: connection reset, empty response, malformed chunk, or
   * random data. Makes "client timeout / retry / circuit breaker" tests one-liners.
   *
   * ```kotlin
   * wiremock {
   *     mockFault(RequestMethod.GET, "/payments/status", Fault.CONNECTION_RESET_BY_PEER)
   * }
   * ```
   *
   * @param method The HTTP method to match.
   * @param url The URL to match.
   * @param fault The WireMock [Fault] to inject.
   * @param urlPatternFn Function to create URL pattern. Defaults to exact URL matching.
   * @param metadata Optional metadata to attach to the stub.
   * @return This [WireMockSystem] for chaining.
   */
  suspend fun mockFault(
    method: RequestMethod,
    url: String,
    fault: Fault,
    urlPatternFn: (url: String) -> UrlPattern = { urlEqualTo(it) },
    metadata: Map<String, Any> = mapOf()
  ): WireMockSystem =
    registerStub(
      action = WireMockReportActions.registerFaultStub(method.value(), url, fault.name),
      metadata = mapOf("fault" to fault.name)
    ) {
      val stub = request(method.value(), urlPatternFn(url))
      stub.withMetadata(enrichMetadataWithTestId(metadata))
      stub.willReturn(aResponse().withFault(fault))
    }

  /**
   * Mocks a request whose response is computed from the actual request at serve time.
   *
   * ```kotlin
   * wiremock {
   *     mockDynamic(RequestMethod.POST, "/orders") { request, serde ->
   *         val order = serde.deserialize(request.body, Map::class.java)
   *         aResponse()
   *             .withStatus(201)
   *             .withBody("""{"orderId":"${order["id"]}"}""")
   *     }
   * }
   * ```
   *
   * @param method The HTTP method to match.
   * @param url The URL to match.
   * @param urlPatternFn Function to create URL pattern. Defaults to exact URL matching.
   * @param metadata Optional metadata to attach to the stub.
   * @param respond Computes the response from the received request; the system's serde is provided.
   * @return This [WireMockSystem] for chaining.
   */
  suspend fun mockDynamic(
    method: RequestMethod,
    url: String,
    urlPatternFn: (url: String) -> UrlPattern = { urlEqualTo(it) },
    metadata: Map<String, Any> = mapOf(),
    respond: (request: LoggedRequest, serde: StoveSerde<Any, ByteArray>) -> ResponseDefinitionBuilder
  ): WireMockSystem {
    val dynamicId = UUID.randomUUID().toString()
    dynamicResponses.register(dynamicId) { request -> respond(request, serde) }
    return registerStub(action = WireMockReportActions.registerDynamicStub(method.value(), url)) {
      val stub = request(method.value(), urlPatternFn(url))
      stub.withMetadata(
        enrichMetadataWithTestId(metadata + (WireMockDynamicResponses.METADATA_KEY to dynamicId))
      )
      stub.willReturn(aResponse().withTransformers(WireMockDynamicResponses.NAME))
    }
  }

  /**
   * Configures stateful stub behavior for scenario-based testing.
   *
   * Use this method when you need different responses for the same URL based on
   * the order of requests (e.g., first call returns success, second returns error).
   *
   * ## Example
   *
   * ```kotlin
   * wiremock {
   *     behaviourFor("/api/resource", ::post) { serde ->
   *         initially {
   *             aResponse().withStatus(200).withBody("first response")
   *         }
   *         then {
   *             aResponse().withStatus(500).withBody("server error")
   *         }
   *     }
   * }
   * ```
   *
   * @param url The URL to match.
   * @param method Function to create the HTTP method matcher (e.g., `::post`, `::get`).
   * @param block Lambda to define the sequence of responses.
   */
  suspend fun behaviourFor(
    url: String,
    method: (String) -> MappingBuilder,
    block: StubBehaviourBuilder.(StoveSerde<Any, ByteArray>) -> Unit
  ) {
    report(action = WireMockReportActions.registerBehaviourStub(url)) {
      stubBehaviour(
        wireMockServer = wireMock,
        serde = serde,
        url = url,
        method = method,
        metadata = enrichMetadataWithTestId(emptyMap()),
        installStub = stubInstaller::install,
        block = block
      )
    }
  }

  /**
   * Mocks a POST request with partial body matching.
   *
   * Unlike [mockPost], this method allows matching requests where the body
   * **contains** the specified fields, without requiring an exact match of
   * the entire request body. This is useful when you only care about specific
   * fields in the request for test matching purposes.
   *
   * ## Features
   * - **AND logic**: When multiple fields are specified, ALL must match
   * - **Dot notation**: Use `"order.customer.id"` to match deep nested keys
   * - **Partial object matching**: Nested objects match if they contain at least the specified fields
   * - **Multiple fields**: Specify multiple keys to match several fields in one mock
   *
   * ## Examples
   *
   * ```kotlin
   * // Match a top-level field
   * wiremock {
   *     mockPostContaining(
   *         url = "/orders",
   *         requestContaining = mapOf("productId" to 123),
   *         responseBody = OrderResponse(id = "order-1").some()
   *     )
   * }
   *
   * // Match a deeply nested field using dot notation
   * wiremock {
   *     mockPostContaining(
   *         url = "/orders",
   *         requestContaining = mapOf("order.customer.id" to "cust-123"),
   *         responseBody = OrderResponse(id = "order-1").some()
   *     )
   * }
   *
   * // Match multiple fields at different depths
   * wiremock {
   *     mockPostContaining(
   *         url = "/orders",
   *         requestContaining = mapOf(
   *             "order.customer.id" to "cust-123",
   *             "order.payment.method" to "credit_card"
   *         ),
   *         responseBody = OrderResponse(id = "order-1").some()
   *     )
   * }
   * ```
   *
   * @param url The URL to match.
   * @param requestContaining Map of field paths to values. Supports dot notation for nested paths (e.g., "order.customer.id").
   * @param statusCode The HTTP status code to return. Defaults to 200.
   * @param responseBody Optional response body to return.
   * @param metadata Optional metadata to attach to the stub.
   * @param responseHeaders Optional response headers.
   * @param urlPatternFn Function to create URL pattern. Defaults to exact URL matching.
   * @return This [WireMockSystem] for chaining.
   */
  suspend fun mockPostContaining(
    url: String,
    requestContaining: Map<String, Any>,
    statusCode: Int = 200,
    responseBody: Option<Any> = None,
    metadata: Map<String, Any> = mapOf(),
    responseHeaders: Map<String, String> = mapOf(),
    urlPatternFn: (url: String) -> UrlPattern = { urlEqualTo(it) },
    delay: Duration? = null
  ): WireMockSystem = mockRequestContaining(
    url = url,
    method = ::post,
    requestContaining = requestContaining,
    statusCode = statusCode,
    responseBody = responseBody,
    metadata = metadata,
    responseHeaders = responseHeaders,
    urlPatternFn = urlPatternFn,
    delay = delay
  )

  /**
   * Mocks a PUT request with partial body matching.
   *
   * Unlike [mockPut], this method allows matching requests where the body
   * **contains** the specified fields, without requiring an exact match of
   * the entire request body. This is useful when you only care about specific
   * fields in the request for test matching purposes.
   *
   * ## Features
   * - **AND logic**: When multiple fields are specified, ALL must match
   * - **Dot notation**: Use `"user.profile.settings.theme"` to match deep nested keys
   * - **Partial object matching**: Nested objects match if they contain at least the specified fields
   * - **Multiple fields**: Specify multiple keys to match several fields in one mock
   *
   * ## Examples
   *
   * ```kotlin
   * // Match a top-level field
   * wiremock {
   *     mockPutContaining(
   *         url = "/users/123",
   *         requestContaining = mapOf("userId" to "user-123"),
   *         responseBody = User(id = "123", name = "Updated").some()
   *     )
   * }
   *
   * // Match a deeply nested field using dot notation
   * wiremock {
   *     mockPutContaining(
   *         url = "/users/123",
   *         requestContaining = mapOf("user.profile.settings.theme" to "dark"),
   *         responseBody = User(id = "123").some()
   *     )
   * }
   * ```
   *
   * @param url The URL to match.
   * @param requestContaining Map of field paths to values. Supports dot notation for nested paths (e.g., "user.profile.id").
   * @param statusCode The HTTP status code to return. Defaults to 200.
   * @param responseBody Optional response body to return.
   * @param metadata Optional metadata to attach to the stub.
   * @param responseHeaders Optional response headers.
   * @param urlPatternFn Function to create URL pattern. Defaults to exact URL matching.
   * @return This [WireMockSystem] for chaining.
   */
  suspend fun mockPutContaining(
    url: String,
    requestContaining: Map<String, Any>,
    statusCode: Int = 200,
    responseBody: Option<Any> = None,
    metadata: Map<String, Any> = mapOf(),
    responseHeaders: Map<String, String> = mapOf(),
    urlPatternFn: (url: String) -> UrlPattern = { urlEqualTo(it) },
    delay: Duration? = null
  ): WireMockSystem = mockRequestContaining(
    url = url,
    method = ::put,
    requestContaining = requestContaining,
    statusCode = statusCode,
    responseBody = responseBody,
    metadata = metadata,
    responseHeaders = responseHeaders,
    urlPatternFn = urlPatternFn,
    delay = delay
  )

  /**
   * Mocks a PATCH request with partial body matching.
   *
   * Unlike [mockPatch], this method allows matching requests where the body
   * **contains** the specified fields, without requiring an exact match of
   * the entire request body. This is useful when you only care about specific
   * fields in the request for test matching purposes.
   *
   * ## Features
   * - **AND logic**: When multiple fields are specified, ALL must match
   * - **Dot notation**: Use `"document.section.text"` to match deep nested keys
   * - **Partial object matching**: Nested objects match if they contain at least the specified fields
   * - **Multiple fields**: Specify multiple keys to match several fields in one mock
   *
   * ## Examples
   *
   * ```kotlin
   * // Match a top-level field
   * wiremock {
   *     mockPatchContaining(
   *         url = "/users/123",
   *         requestContaining = mapOf("status" to "active"),
   *         responseBody = User(id = "123", status = "active").some()
   *     )
   * }
   *
   * // Match a deeply nested field using dot notation
   * wiremock {
   *     mockPatchContaining(
   *         url = "/documents/123",
   *         requestContaining = mapOf("document.section.paragraph.text" to "updated"),
   *         responseBody = Document(id = "123").some()
   *     )
   * }
   * ```
   *
   * @param url The URL to match.
   * @param requestContaining Map of field paths to values. Supports dot notation for nested paths (e.g., "config.settings.enabled").
   * @param statusCode The HTTP status code to return. Defaults to 200.
   * @param responseBody Optional response body to return.
   * @param metadata Optional metadata to attach to the stub.
   * @param responseHeaders Optional response headers.
   * @param urlPatternFn Function to create URL pattern. Defaults to exact URL matching.
   * @return This [WireMockSystem] for chaining.
   */
  suspend fun mockPatchContaining(
    url: String,
    requestContaining: Map<String, Any>,
    statusCode: Int = 200,
    responseBody: Option<Any> = None,
    metadata: Map<String, Any> = mapOf(),
    responseHeaders: Map<String, String> = mapOf(),
    urlPatternFn: (url: String) -> UrlPattern = { urlEqualTo(it) },
    delay: Duration? = null
  ): WireMockSystem = mockRequestContaining(
    url = url,
    method = ::patch,
    requestContaining = requestContaining,
    statusCode = statusCode,
    responseBody = responseBody,
    metadata = metadata,
    responseHeaders = responseHeaders,
    urlPatternFn = urlPatternFn,
    delay = delay
  )

  /**
   * Verifies that a request matching the provided criteria has been called.
   *
   * By default, the request must have been called exactly once. Use WireMock's count helpers
   * such as [moreThanOrExactly], [lessThan], or [exactly] to customize the expected count.
   */
  suspend fun shouldHaveBeenCalled(
    method: RequestMethod,
    url: String,
    count: CountMatchingStrategy = exactly(1),
    requestBody: Option<Any> = None,
    requestContaining: Map<String, Any> = emptyMap(),
    headers: Map<String, String> = emptyMap(),
    queryParams: Map<String, String> = emptyMap(),
    urlPatternFn: (url: String) -> UrlPattern = { urlEqualTo(it) }
  ): WireMockSystem =
    verification.shouldHaveBeenCalled(
      method = method,
      url = url,
      count = count,
      requestBody = requestBody,
      requestContaining = requestContaining,
      headers = headers,
      queryParams = queryParams,
      urlPatternFn = urlPatternFn
    )

  /**
   * Verifies that a request matching the provided WireMock pattern has been called.
   *
   * By default, the request must have been called exactly once.
   */
  suspend fun shouldHaveBeenCalled(
    count: CountMatchingStrategy = exactly(1),
    request: @WiremockDsl () -> RequestPatternBuilder
  ): WireMockSystem =
    verification.shouldHaveBeenCalled(count, request)

  /**
   * Verifies that no request matching the provided criteria has been called.
   */
  suspend fun shouldNotHaveBeenCalled(
    method: RequestMethod,
    url: String,
    requestBody: Option<Any> = None,
    requestContaining: Map<String, Any> = emptyMap(),
    headers: Map<String, String> = emptyMap(),
    queryParams: Map<String, String> = emptyMap(),
    urlPatternFn: (url: String) -> UrlPattern = { urlEqualTo(it) }
  ): WireMockSystem =
    verification.shouldNotHaveBeenCalled(
      method = method,
      url = url,
      requestBody = requestBody,
      requestContaining = requestContaining,
      headers = headers,
      queryParams = queryParams,
      urlPatternFn = urlPatternFn
    )

  /**
   * Verifies that no request matching the provided WireMock pattern has been called.
   */
  suspend fun shouldNotHaveBeenCalled(
    request: @WiremockDsl () -> RequestPatternBuilder
  ): WireMockSystem =
    verification.shouldNotHaveBeenCalled(request)

  /**
   * Returns requests from the current test matching the provided criteria.
   */
  fun callsFor(
    method: RequestMethod,
    url: String,
    requestBody: Option<Any> = None,
    requestContaining: Map<String, Any> = emptyMap(),
    headers: Map<String, String> = emptyMap(),
    queryParams: Map<String, String> = emptyMap(),
    urlPatternFn: (url: String) -> UrlPattern = { urlEqualTo(it) }
  ): List<LoggedRequest> =
    verification.callsFor(
      method = method,
      url = url,
      requestBody = requestBody,
      requestContaining = requestContaining,
      headers = headers,
      queryParams = queryParams,
      urlPatternFn = urlPatternFn
    )

  /**
   * Returns requests from the current test matching the provided WireMock pattern.
   */
  fun callsFor(
    request: @WiremockDsl () -> RequestPatternBuilder
  ): List<LoggedRequest> = verification.callsFor(request)

  private suspend fun mockRequest(
    methodName: String,
    url: String,
    method: (UrlPattern) -> MappingBuilder,
    statusCode: Int,
    requestBody: Option<Any> = None,
    responseBody: Option<Any> = None,
    metadata: Map<String, Any> = emptyMap(),
    responseHeaders: Map<String, String> = emptyMap(),
    reportMetadata: Map<String, Any> = mapOf(STATUS_CODE to statusCode),
    delay: Duration? = null
  ): WireMockSystem =
    mockRequest(
      action = WireMockReportActions.registerStub(methodName, url),
      request = method(urlEqualTo(url)),
      statusCode = statusCode,
      requestBody = requestBody,
      responseBody = responseBody,
      metadata = metadata,
      responseHeaders = responseHeaders,
      reportMetadata = reportMetadata,
      delay = delay
    )

  private suspend fun mockRequest(
    action: String,
    request: MappingBuilder,
    statusCode: Int,
    requestBody: Option<Any> = None,
    responseBody: Option<Any> = None,
    metadata: Map<String, Any> = emptyMap(),
    responseHeaders: Map<String, String> = emptyMap(),
    reportMetadata: Map<String, Any> = mapOf(STATUS_CODE to statusCode),
    delay: Duration? = null
  ): WireMockSystem =
    registerStub(
      action = action,
      input = requestBody,
      metadata = reportMetadata
    ) {
      configureBodyAndMetadata(request, metadata, requestBody)
      request.willReturn(configureResponse(statusCode, responseBody, responseHeaders, delay))
    }

  private suspend fun mockRequestConfigure(
    methodName: String,
    url: String,
    urlPatternFn: (url: String) -> UrlPattern,
    method: (UrlPattern) -> MappingBuilder,
    configure: (MappingBuilder, StoveSerde<Any, ByteArray>) -> MappingBuilder
  ): WireMockSystem =
    registerStub(action = WireMockReportActions.registerCustomStub(methodName, url)) {
      val configuredRequest = configure(method(urlPatternFn(url)), serde)
      configuredRequest.withMetadata(enrichMetadataWithTestId(emptyMap()))
      configuredRequest
    }

  private suspend fun mockRequestContaining(
    url: String,
    method: (UrlPattern) -> MappingBuilder,
    requestContaining: Map<String, Any>,
    statusCode: Int,
    responseBody: Option<Any>,
    metadata: Map<String, Any>,
    responseHeaders: Map<String, String>,
    urlPatternFn: (url: String) -> UrlPattern,
    delay: Duration? = null
  ): WireMockSystem {
    require(requestContaining.isNotEmpty()) { WireMockValidationMessages.REQUEST_CONTAINING_EMPTY }

    return registerStub(
      action = WireMockReportActions.registerPartialStub(url),
      input = requestContaining.some(),
      metadata = mapOf(STATUS_CODE to statusCode)
    ) {
      val mockRequest = method(urlPatternFn(url))
      mockRequest.withMetadata(enrichMetadataWithTestId(metadata))
      mockRequest.withHeader(CONTENT_TYPE, ContainsPattern(APPLICATION_JSON))
      mockRequest.configureBodyContaining(requestContaining, serde)
      val mockResponse = configureResponse(statusCode, responseBody, responseHeaders, delay)
      mockRequest.willReturn(mockResponse)
    }
  }

  /**
   * Validates that all registered stubs were matched by incoming requests.
   *
   * If any requests were received that didn't match a stub, this method throws
   * an [AssertionError] with details about the unmatched requests.
   *
   * This is typically called at the end of a test to ensure all expected
   * external service calls were properly mocked.
   *
   * @throws AssertionError if there are unmatched requests.
   */
  override suspend fun validate() {
    val currentTestId = reporter.currentTestId()
    validatedTests.add(currentTestId)

    // Fail-open scoping: the journal excludes a request only when it is provably
    // tagged with another test id; untagged requests fail every test active when observed.
    val unmatched = callJournal
      .serveEvents(currentTestId)
      .filterNot { it.wasMatched }
      .map { it.request }
    val passed = unmatched.isEmpty()

    if (!passed) {
      val error = unmatchedRequestsError(currentTestId, unmatched)

      reporter.record(
        ReportEntry.failure(
          system = reportSystemName,
          testId = reporter.currentTestId(),
          action = VALIDATE_ALL_REQUESTS_SHOULD_MATCH,
          error = error.message ?: WireMockValidationMessages.VALIDATION_FAILED,
          expected = WireMockValidationMessages.EXPECTED_NO_UNMATCHED_REQUESTS.some(),
          actual = WireMockValidationMessages.unmatchedRequestCount(unmatched.size).some()
        )
      )

      throw error
    } else {
      reporter.record(
        ReportEntry.action(
          system = reportSystemName,
          testId = reporter.currentTestId(),
          action = VALIDATE_ALL_REQUESTS_SHOULD_MATCH,
          passed = true,
          expected = WireMockValidationMessages.EXPECTED_NO_UNMATCHED_REQUESTS.some()
        )
      )
    }
  }

  private fun unmatchedRequestsError(testId: String, unmatched: List<LoggedRequest>): AssertionError {
    val scopedStubs = callJournal.stubs(testId)
    val problems = unmatched.joinToString("\n") { request ->
      WireMockValidationMessages.unmatchedRequestDetails(
        url = "${request.method.value()} ${request.url}",
        bodyAsString = request.bodyAsString,
        queryParams = serde.serialize(request.queryParams).decodeToString()
      ) + "\nClosest stubs:\n" + WireMockNearMisses.closestStubsFor(request, scopedStubs)
    }
    return AssertionError(WireMockValidationMessages.unmatchedRequests(problems))
  }

  /**
   * Closes the WireMock system and stops the server.
   */
  override fun close(): Unit = runBlocking {
    Try {
      closeAll(
        {
          if (reportListenerRegistered) {
            stove.removeReportListener(reportListener)
            reportListenerRegistered = false
          }
        },
        { stop() },
        {
          callJournal.clearAll()
          validatedTests.clear()
          dynamicResponses.clear()
        }
      )
    }.recover { logger.warn("${WireMockValidationMessages.STOP_FAILED_PREFIX} ${it.message}") }
  }

  private suspend fun registerDslStub(
    name: String?,
    definition: DslStubDefinition
  ): WireMockSystem {
    requireValidStubName(name, "Stub")
    return registerManagedMappings(name, dslCompiler.mappings(definition))
  }

  private fun requireValidStubName(name: String?, subject: String) {
    require(name == null || name.isNotBlank()) { "$subject name must not be blank" }
  }

  private suspend fun registerManagedMapping(
    explicitName: String?,
    mapping: StubMapping
  ): WireMockSystem =
    registerManagedMappings(explicitName, listOf(mapping))

  private suspend fun registerManagedMappings(
    explicitName: String?,
    mappings: List<StubMapping>
  ): WireMockSystem {
    require(mappings.isNotEmpty()) { "At least one stub mapping is required" }
    val preparedMappings = mappings.map { mapping ->
      val resolvedName = resolveStubName(explicitName, mapping)
      mapping.name = resolvedName.name
      mapping.metadata = Metadata(
        enrichMetadataWithTestId(mapping.metadata?.toMap().orEmpty())
      )
      mapping to resolvedName
    }
    val responseMetadata = preparedMappings.map { (mapping) ->
      mapping.response.status to mapping.response.headers?.all()
        ?.associate { it.key() to it.values() }
        .orEmpty()
    }
    val isBehaviour = preparedMappings.size > 1
    val displayName = preparedMappings.first().second.displayName
    val statuses = responseMetadata.map { it.first }
    val responseHeaders = responseMetadata.map { it.second }

    report(
      action = if (isBehaviour) {
        "Register behaviour stub: $displayName"
      } else {
        "Register stub: $displayName"
      },
      metadata = mapOf(
        STATUS_CODE to if (isBehaviour) statuses else statuses.single(),
        RESPONSE_HEADERS to if (isBehaviour) responseHeaders else responseHeaders.single()
      )
    ) {
      stubInstaller.installAll(preparedMappings.map { it.first })
    }
    return this
  }

  private fun resolveStubName(
    explicitName: String?,
    mapping: StubMapping
  ): ResolvedStubName {
    val method = mapping.request.method?.value() ?: "ANY"
    val target = mapping.request.url
      ?: mapping.request.urlPath
      ?: mapping.request.urlPattern
      ?: mapping.request.urlPathPattern
      ?: mapping.request.urlPathTemplate
      ?: mapping.request.urlMatcher?.toString()
      ?: "<any URL>"
    val inferredName = "$method $target"
    val description = explicitName
      ?.trim()
      ?.takeIf { it.isNotEmpty() }
      ?: mapping.name
        ?.trim()
        ?.takeIf { it.isNotEmpty() }

    return ResolvedStubName(
      name = description ?: inferredName,
      displayName = description
        ?.takeUnless { it == inferredName }
        ?.let { "$it [$inferredName]" }
        ?: inferredName
    )
  }

  private suspend fun registerStub(
    action: String,
    input: Option<Any> = None,
    metadata: Map<String, Any> = emptyMap(),
    request: () -> MappingBuilder
  ): WireMockSystem {
    report(action = action, input = input, metadata = metadata) {
      registerStub(request())
    }
    return this
  }

  private fun registerStub(request: MappingBuilder) {
    stubInstaller.install(request)
  }

  private fun recordStub(stub: StubMapping) {
    stubLog.put(stub.id, stub)
    callJournal.recordStub(stub)
  }

  private fun clearTestScope(testId: String) {
    removeTestStubs(testId)
    callJournal.clear(testId)
    validatedTests.remove(testId)
  }

  private fun removeTestStubs(testId: String) {
    if (!wireMock.isRunning) return
    val activeIds = wireMock.stubMappings.map(StubMapping::getId).toSet()
    callJournal.taggedStubs(testId)
      .forEach { stub ->
        stubLog.invalidate(stub.id)
        dynamicResponses.unregister(stub)
        if (stub.id !in activeIds) return@forEach
        runCatching {
          synchronized(wireMock) {
            wireMock.removeStub(stub)
          }
        }.onFailure { e -> logger.warn("Failed to remove test-scoped stub ${stub.id}: ${e.message}") }
      }
  }

  private fun enrichMetadataWithTestId(metadata: Map<String, Any>): Map<String, Any> =
    reporter.currentTestIdOrNull()?.let { metadata + (STOVE_TEST_ID_KEY to it) } ?: metadata

  override fun addInteractionListener(listener: MockInteractionListener): Unit = interactionListeners.add(listener)

  override fun removeInteractionListener(listener: MockInteractionListener): Unit = interactionListeners.remove(listener)

  override fun addWarningListener(listener: MockWarningListener): Unit = warningListeners.add(listener)

  override fun removeWarningListener(listener: MockWarningListener): Unit = warningListeners.remove(listener)

  /**
   * Warnings computed when a test ends, strictly from evidence provably owned by that test:
   * stubs it registered that nothing matched, and unmatched requests it provably sent while
   * never calling validate(). Diagnostics only — never failures.
   */
  internal fun emitTestEndWarnings(testId: String) {
    runCatching {
      val ownServeEvents = callJournal.taggedServeEvents(testId)
      callJournal
        .taggedStubs(testId)
        .filterNot { callJournal.wasStubMatched(it.id) }
        .forEach { stub ->
          val target = "${stub.request.method?.value() ?: "?"} ${stub.request.url ?: stub.request.urlPath ?: ""}".trim()
          warningListeners.emit(
            MockWarning(
              system = reportSystemName,
              kind = MockWarningKind.UNUSED_STUB,
              testId = testId,
              message = "Stub $target was registered by this test but never matched — dead fixture, " +
                "or the interaction this test thinks it proves never happened.",
              stubId = stub.id.toString(),
              target = target
            )
          )
        }

      val ownUnmatched = ownServeEvents.filterNot { it.wasMatched }
      if (ownUnmatched.isNotEmpty() && testId !in validatedTests) {
        warningListeners.emit(
          MockWarning(
            system = reportSystemName,
            kind = MockWarningKind.UNVALIDATED_UNMATCHED,
            testId = testId,
            message = "${ownUnmatched.size} unmatched request(s) provably belong to this test; " +
              "validate() would have failed had the test called it.",
            target = ownUnmatched.first().request.url
          )
        )
      }
    }.onFailure { e -> logger.warn("Failed to emit test-end warnings: ${e.message}") }
  }

  /**
   * Emits one completed exchange per serve event — matched or not — after the response
   * has been fully transmitted, so timing is final. Emission failures never affect the
   * request being served.
   */
  private fun emitInteraction(serveEvent: ServeEvent) {
    runCatching {
      val request = serveEvent.request
      val headers = request.headerMap()
      val stubTestId = serveEvent.stubMapping?.stoveTestId()
      val (testId, attribution) = resolveAttribution(headers, stubTestId)
      emitCrossTestMatchWarning(serveEvent, headers.stoveTestId(), stubTestId)
      val (requestBody, requestTruncated) = MockInteraction.capturedBody(
        body = request.bodyAsString.orEmpty(),
        retainRawBody = ctx.retainRawInteractionBodies,
        redactor = ctx.interactionBodyRedactor
      )
      val response = serveEvent.response
      val matchedStub = serveEvent.stubMapping
      val (responseBody, responseTruncated) = MockInteraction.capturedBody(
        body = response?.bodyAsString.orEmpty(),
        retainRawBody = ctx.retainRawInteractionBodies,
        redactor = ctx.interactionBodyRedactor
      )
      interactionListeners.emit(
        MockInteraction(
          system = reportSystemName,
          protocol = MockInteraction.Protocol.HTTP,
          method = request.method.value(),
          target = request.url,
          matched = serveEvent.wasMatched,
          stubId = serveEvent.stubMapping?.id?.toString(),
          testId = testId,
          attribution = attribution,
          requestBody = requestBody,
          requestBodyTruncated = requestTruncated,
          responseBody = responseBody,
          responseBodyTruncated = responseTruncated,
          status = response?.fault?.name ?: response?.status?.toString().orEmpty(),
          latencyMs = serveEvent.timing?.totalTime?.takeIf { it >= 0 }?.toLong(),
          nearMisses = if (serveEvent.wasMatched) {
            emptyList()
          } else {
            WireMockNearMisses.closestStubCandidates(request, callJournal.stubs(testId.orEmpty()))
          },
          traceId = headers.traceparentTraceId(),
          timestamp = java.time.Instant.now(),
          scenarioName = matchedStub?.scenarioName,
          scenarioState = matchedStub?.requiredScenarioState,
          nextScenarioState = matchedStub?.newScenarioState,
          configuredDelayMs = matchedStub?.response?.fixedDelayMilliseconds?.toLong(),
          fault = matchedStub?.response?.fault?.name ?: response?.fault?.name
        )
      )
    }.onFailure { e -> logger.warn("Failed to emit mock interaction: ${e.message}") }
  }

  /** Both sides provably tagged and different: cross-test bleed the user should see. */
  private fun emitCrossTestMatchWarning(serveEvent: ServeEvent, requestTestId: String?, stubTestId: String?) {
    if (!serveEvent.wasMatched || requestTestId == stubTestId) return
    if (requestTestId == null || stubTestId == null) return
    warningListeners.emit(
      MockWarning(
        system = reportSystemName,
        kind = MockWarningKind.CROSS_TEST_MATCH,
        testId = requestTestId,
        message = "Request ${serveEvent.request.method.value()} ${serveEvent.request.url} sent by this test " +
          "was served by a stub registered in test '$stubTestId'.",
        stubId = serveEvent.stubMapping?.id?.toString(),
        target = serveEvent.request.url
      )
    )
  }

  private fun configureBodyAndMetadata(
    request: MappingBuilder,
    metadata: Map<String, Any>,
    body: Option<Any>
  ) {
    request.withMetadata(enrichMetadataWithTestId(metadata))
    body.onSome {
      request
        .withRequestBody(
          createWireMockJsonEqualityMatcher(it, serde, true, false)
        ).withHeader(CONTENT_TYPE, ContainsPattern(APPLICATION_JSON))
    }
  }

  private fun configureResponse(
    statusCode: Int,
    responseBody: Option<Any>,
    responseHeaders: Map<String, String>,
    delay: Duration? = null
  ): ResponseDefinitionBuilder? {
    val mockResponse = aResponse()
      .withStatus(statusCode)
      .withHeader(CONTENT_TYPE, APPLICATION_JSON_UTF8)
    responseHeaders.forEach {
      mockResponse.withHeader(it.key, it.value)
    }
    responseBody.onSome { mockResponse.withBody(serde.serialize(it)) }
    delay?.let {
      mockResponse.withFixedDelay(it.toWireMockDelayMilliseconds())
    }
    return mockResponse
  }

  companion object {
    /**
     * Metadata key used to associate stubs with test IDs for filtering in snapshots.
     */
    const val STOVE_TEST_ID_KEY = "stoveTestId"
    internal const val STOVE_PERSISTENT_STUB_KEY = "stovePersistentStub"
    private const val LOCALHOST = "localhost"

    /**
     * Exposes the [WireMockServer] instance for the given [WireMockSystem].
     * Use this for advanced WireMock operations not covered by the DSL.
     */
    @Suppress("unused")
    fun WireMockSystem.server(): WireMockServer = wireMock
  }

  private data class ResolvedStubName(
    val name: String,
    val displayName: String
  )
}

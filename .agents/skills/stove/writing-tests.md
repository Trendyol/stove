# Writing Tests Reference

## Contents
- [HTTP requests](#http-requests)
- [HTTP streaming](#http-streaming)
- [PostgreSQL queries](#postgresql-queries)
- [MySQL queries](#mysql-queries)
- [MSSQL queries](#mssql-queries)
- [Cassandra assertions](#cassandra-assertions)
- [MongoDB assertions](#mongodb-assertions)
- [Redis assertions](#redis-assertions)
- [Elasticsearch assertions](#elasticsearch-assertions)
- [Couchbase assertions](#couchbase-assertions)
- [Kafka assertions](#kafka-assertions)
- [WireMock mocking](#wiremock-mocking)
- [gRPC Mock](#grpc-mock)
- [gRPC Client](#grpc-client)
- [Bridge (DI access)](#bridge-di-access)
- [Trace validation](#trace-validation)
- [Keyed system tests](#keyed-system-tests)
- [Smoke testing (providedApplication)](#smoke-testing-providedapplication)
- [Multi-system test](#multi-system-test)
- [Anti-patterns](#anti-patterns)

Use `stove { }` in Kotest, Jupiter and annotated Cucumber steps. [Cucumber lambda steps](cucumber.md) already supply the validation receiver. Use the system DSL for supported operations; before introducing native handles or SDK-based helpers, follow [API selection](api-selection.md).

For authenticated HTTP requests, controllable JWTs, OAuth token grants, and token-request verification, read [OIDC usage](oidc.md).

## HTTP requests

```kotlin
// POST with typed response
http {
    postAndExpectBody<OrderResponse>(
        uri = "/orders",
        body = CreateOrderRequest(userId = "u1", amount = 99.99).some()
    ) { response ->
        response.status shouldBe 201
        response.body().orderId shouldNotBe null
    }
}

// POST expecting JSON directly
http {
    postAndExpectJson<OrderResponse>(
        uri = "/orders",
        body = CreateOrderRequest(userId = "u1", amount = 99.99).some()
    ) { order ->
        order.id shouldNotBe null
    }
}

// GET
http {
    get<UserResponse>("/users/123") { user ->
        user.name shouldBe "John"
    }
}

// GET with full response (status + headers + body)
http {
    getResponse<UserResponse>("/users/123") { response ->
        response.status shouldBe 200
        response.headers["Content-Type"] shouldContain "application/json"
        response.body().id shouldBe 123
    }
}

// GET list
http {
    getMany<ProductResponse>("/products", queryParams = mapOf("page" to "1")) { products ->
        products.size shouldBe 10
    }
}

// PUT
http {
    putAndExpectBody<ProductResponse>(
        uri = "/products/456",
        body = UpdateProductRequest(price = 899.99).some()
    ) { response ->
        response.status shouldBe 200
        response.body().price shouldBe 899.99
    }
}

// DELETE
http {
    deleteAndExpectBodilessResponse("/users/123") { response ->
        response.status shouldBe 204
    }
}

// Full verb surface (GETs take optional queryParams; all take headers + token):
// get / getResponse / getMany / getBodilessResponse / readJsonStream
// postAndExpectJson / postAndExpectBody / postAndExpectBodilessResponse
// putAndExpectJson / putAndExpectBody / putAndExpectBodilessResponse
// patchAndExpectJson / patchAndExpectBody / patchAndExpectBodilessResponse
// deleteAndExpectJson / deleteAndExpectBodilessResponse
// headAndExpectBodilessResponse / postMultipartAndExpectResponse

// Multipart upload
http {
    postMultipartAndExpectResponse<UploadResponse>(
        uri = "/products/import",
        body = listOf(
            StoveMultiPartContent.Text("name", "Laptop"),
            StoveMultiPartContent.File("file", "data.csv", csvBytes, MediaType.APPLICATION_OCTET_STREAM_VALUE)
        )
    ) { response ->
        response.status shouldBe 200
    }
}

// WebSocket
http {
    webSocket("/chat") {
        send("Hello!")
        val response = receiveText()
        response shouldBe "Echo: Hello!"
    }

    // Collect multiple messages
    webSocket("/events") {
        val messages = collectTexts(count = 5, timeout = 10.seconds)
        messages.size shouldBe 5
    }

    // Streaming with Flow
    webSocket("/stream") {
        incomingTexts().take(10).toList().size shouldBe 10
    }
}
```

## HTTP streaming

For JSON streaming (NDJSON) endpoints, use `readJsonStream<T>`. It deserializes with the configured content converter and reports the streaming operation:

```kotlin
http {
    readJsonStream<EventResponse>("/api/events/stream") { events ->
        val items = events.take(3).toList()
        items.map { it.id } shouldBe listOf("e1", "e2", "e3")
    }
}

// Serialize items to NDJSON for request body
val body = StoveSerde.jackson.anyByteArraySerde().serializeToStreamJson(
    listOf(Event("e1"), Event("e2"), Event("e3"))
)
```

For long-lived streams, bound collection with `take` and configure a test timeout in case too few items arrive. The lower-level `HttpStatement.readJsonTextStream` / `readJsonContentStream` extensions are options only when the required format or processing cannot be expressed through `readJsonStream`; check [native access guidance](api-selection.md#use-native-access-for-an-actual-gap) first.

## PostgreSQL queries

```kotlin
postgresql {
    // Execute DDL/DML
    shouldExecute(
        """
        INSERT INTO products (name, price) VALUES ('Laptop', 999.99)
        """.trimIndent()
    )

    // Query with typed mapper
    shouldQuery<OrderRow>(
        query = "SELECT * FROM orders WHERE user_id = '$userId'",
        mapper = { row ->
            OrderRow(
                id = row.string("id"),
                userId = row.string("user_id"),
                amount = row.double("amount"),
                status = row.string("status")
            )
        }
    ) { orders ->
        orders.size shouldBe 1
        orders.first().status shouldBe "CONFIRMED"
    }
}
```

For asynchronous database updates, retry only the read and assertion after triggering the application once.
Use a unique ID created by this test to avoid matching another test's data:

```kotlin
// Imports: io.kotest.assertions.nondeterministic.eventually,
// kotlin.time.Duration.Companion.seconds
eventually(5.seconds) {
    stove {
        postgresql {
            shouldQuery<String>(
                query = "SELECT status FROM orders WHERE id = '$orderId'",
                mapper = { row -> row.string("status") }
            ) { statuses ->
                statuses shouldBe listOf("CONFIRMED")
            }
        }
    }
}
```

## MySQL queries

Same API as PostgreSQL — uses `shouldExecute` and `shouldQuery` with a row mapper:

```kotlin
mysql {
    shouldExecute("INSERT INTO products (name, price) VALUES ('Laptop', 999.99)")

    shouldQuery<ProductRow>(
        query = "SELECT * FROM products WHERE name = 'Laptop'",
        mapper = { row -> ProductRow(row.string("name"), row.double("price")) }
    ) { products ->
        products.size shouldBe 1
    }
}
```

## MSSQL queries

Same API as PostgreSQL/MySQL:

```kotlin
mssql {
    shouldExecute("INSERT INTO orders (id, status) VALUES ('o1', 'NEW')")

    shouldQuery<OrderRow>(
        query = "SELECT * FROM orders WHERE id = 'o1'",
        mapper = { row -> OrderRow(row.string("id"), row.string("status")) }
    ) { orders ->
        orders.first().status shouldBe "NEW"
    }
}
```

## Cassandra assertions

```kotlin
cassandra {
    // Execute CQL
    shouldExecute("INSERT INTO orders (id, user_id, status) VALUES ('o1', 'u1', 'NEW')")

    // Query with ResultSet assertion
    shouldQuery("SELECT * FROM orders WHERE id = 'o1'") { resultSet ->
        val row = resultSet.one()!!
        row.getString("status") shouldBe "NEW"
    }

    // Native preparation is needed; execution stays in Stove.
    shouldExecute(session().prepare("DELETE FROM orders WHERE id = ?").bind("o1"))

    // Query with BoundStatement
    shouldQuery(session().prepare("SELECT * FROM orders WHERE id = ?").bind("o1")) { rs ->
        rs.one() shouldBe null
    }

    // Simulate downtime
    pause()
    // ... test resilience ...
    unpause()
}

// Execute cleanup CQL through Stove too.
cassandra {
    shouldExecute("TRUNCATE orders")
}
```

## MongoDB assertions

```kotlin
mongodb {
    // Import org.bson.types.ObjectId; domain id and BSON _id are separate fields.
    val objectId = ObjectId().toHexString()
    // Save a document
    save(Order(id = "o1", userId = "u1", amount = 99.99), objectId = objectId)

    // Save to specific collection
    save(Order(id = "o2", userId = "u2", amount = 50.0), collection = "archived_orders")

    // Get by ObjectId
    shouldGet<Order>(objectId = objectId) { order ->
        order.amount shouldBe 99.99
    }

    // Query with filter string
    shouldQuery<Order>(query = """{ "userId": "u1" }""") { orders ->
        orders.size shouldBe 1
        orders.first().status shouldBe "NEW"
    }

    // Delete
    shouldDelete(objectId = objectId)

    // Verify deletion
    shouldNotExist(objectId = objectId)

    // Simulate downtime
    pause()
    unpause()
}
```

For collection administration beyond these APIs, check setup/migrations and [native access guidance](api-selection.md#use-native-access-for-an-actual-gap) before using `client()`.

## Redis assertions

Redis uses the Lettuce client directly via `client()` as its primary data API. Close connections opened by the test; Stove owns the client lifecycle:

```kotlin
redis {
    // All operations via the Lettuce RedisClient
    val connection = client().connect()
    try {
        val commands = connection.sync()
        commands.set("order:o1", """{"status":"NEW"}""")
        commands.get("order:o1") shouldNotBe null
        commands.del("order:o1")
    } finally {
        connection.close()
    }
}

// Simulate downtime
redis {
    pause()
    try {
        // ... test resilience ...
    } finally {
        // Import kotlinx.coroutines.NonCancellable and withContext.
        withContext(NonCancellable) { unpause() }
    }
}
```

## Elasticsearch assertions

```kotlin
elasticsearch {
    // Save a document
    save(id = "p1", instance = Product("p1", "Laptop", 999.99), index = "products")

    // Get by key
    shouldGet<Product>(index = "products", key = "p1") { product ->
        product.name shouldBe "Laptop"
    }

    // Query with JSON string
    shouldQuery<Product>(
        query = """{ "match": { "name": "Laptop" } }""",
        index = "products"
    ) { products ->
        products.size shouldBe 1
    }

    // Query with Elasticsearch Query DSL object
    shouldQuery<Product>(
        query = Query.of { q -> q.match { m -> m.field("name").query("Laptop") } }
    ) { products ->
        products.shouldNotBeEmpty()
    }

    // Delete
    shouldDelete(key = "p1", index = "products")

    // Verify deletion
    shouldNotExist(key = "p1", index = "products")

    // Simulate downtime
    pause()
    unpause()
}
```

For index administration beyond these APIs, check setup/migrations and [native access guidance](api-selection.md#use-native-access-for-an-actual-gap) before using `client()`.

## Couchbase assertions

```kotlin
couchbase {
    // Save to default collection
    saveToDefaultCollection(id = "o1", instance = Order("o1", "u1", 99.99))

    // Save to specific collection
    save(collection = "archived", id = "o2", instance = Order("o2", "u2", 50.0))

    // Get by key (default collection)
    shouldGet<Order>(key = "o1") { order ->
        order.amount shouldBe 99.99
    }

    // Get from specific collection
    shouldGet<Order>(collection = "archived", key = "o2") { order ->
        order.userId shouldBe "u2"
    }

    // N1QL query
    shouldQuery<Order>(query = "SELECT c.* FROM `test-bucket` c WHERE c.userId = 'u1'") { orders ->
        orders.size shouldBe 1
    }

    // Delete (default collection)
    shouldDelete(key = "o1")

    // Delete from specific collection
    shouldDelete(collection = "archived", key = "o2")

    // Verify deletion
    shouldNotExist(key = "o1")
    shouldNotExist(collection = "archived", key = "o2")

    // Simulate downtime
    pause()
    unpause()
}
```

`save` / `saveToDefaultCollection` currently insert documents; they do not upsert existing ones. A required upsert can justify native access after checking the resolved API. For index or cluster administration, check setup/migrations and [native access guidance](api-selection.md#use-native-access-for-an-actual-gap) before using `cluster()` / `bucket()`.

## Kafka assertions

When the requirement is to prove that the **application under test consumed a
message**, use `shouldBeConsumed<T>(atLeastIn = ...)`. This is the consumption
assertion in both standalone and Spring Kafka. Match the expected topic and a
unique message ID; include a key/header predicate when the scenario requires it.
Let the assertion perform the bounded wait. Do not wrap it in `eventually`,
Awaitility, or a retry loop that can hide its failure diagnostics.

Do not implement equivalent detection through a test-side `KafkaConsumer`,
Stove's standalone `consumer`, offset/lag polling, `messageStore()` inspection,
`peekConsumedMessages` polling, sleeps, or custom listener/latch/counter hooks.
A second consumer reading the record proves broker availability, not that the
AUT consumed it. A database or HTTP outcome is useful **in addition** when the
scenario also requires business completion; it does not replace an explicitly
requested consumption assertion. Tests concerned only with a business outcome
do not need an extra consumption assertion.

If `shouldBeConsumed` cannot see the message, diagnose the existing integration:

- Confirm the selected Kafka module, system key, topic, predicate, and serde.
- Verify the AUT's actual listener/client has the interceptor or bridge wired;
  for Spring, registering the bean alone is insufficient without attaching it
  to the relevant listener factory. Include this wiring when creating the test,
  not as a deferred follow-up. For Go, use Stove's provided bridge; for other
  process apps, use the existing observer protocol. JVM DI `bridge()` alone does
  not enable Kafka observation. See the [wiring matrix](system-setup.md#wire-observation-before-asserting-consumption).
- Check observation routing and test correlation, then the selected integration's
  consumption/commit semantics. Standalone waits for a matching observed commit;
  Spring records listener success/failure; Go bridge hooks can report before
  business processing finishes.
- Keep matching failures and retries visible. The current consumed assertion
  rejects those outcomes; do not catch them and poll until the test turns green.
  For an expected failure or retry, use the corresponding supported assertion.

If the AUT is an uninstrumented deployed application that cannot be changed,
state that `shouldBeConsumed` cannot establish consumption in that setup. Use a
broker read only for a broker-record requirement, or assert an observable
business outcome as such. Document a genuine version/instrumentation limitation
before using a fallback; a missing observation or timeout alone is not an API gap.

```kotlin
// Verify published
kafka {
    shouldBePublished<OrderCreatedEvent>(atLeastIn = 10.seconds) {
        actual.orderId == orderId && actual.amount == 99.99
    }
}

// Verify consumed — requires the bridge/interceptor wired into the AUT
// (Spring: interceptor attached to listener factory; Go: bridge; JVM client: interceptor)
kafka {
    shouldBeConsumed<OrderCreatedEvent>(atLeastIn = 20.seconds) {
        metadata.topic == "order-events" && actual.orderId == orderId
    }
}

// Publish a message
kafka {
    publish(
        topic = "order-events",
        message = OrderCreated(orderId = "456", amount = 100.0),
        key = "order-456".some()
    )
}

// Verify failed handling
kafka {
    shouldBeFailed<FailingEvent>(atLeastIn = 10.seconds) {
        actual.id == 5L && reason is BusinessException
    }
}

// Standalone stove-kafka only: verify retries using the configured topic suffixes
kafka {
    shouldBeRetried<FailingEvent>(atLeastIn = 1.minutes, times = 3) {
        actual.id == "789"
    }
}

// Access message metadata
kafka {
    shouldBePublished<OrderCreatedEvent>(atLeastIn = 10.seconds) {
        actual.orderId == orderId &&
        metadata.topic == "order-events" &&
        metadata.headers["correlation-id"] != null
    }
}

// Standalone stove-kafka: peek observed records (no deserialization to a type)
kafka {
    peekPublishedMessages(atLeastIn = 5.seconds, topic = "order-events") { record ->
        record.key == "order-456"   // return true to stop peeking
    }
    // Also: peekConsumedMessages(...), peekCommittedMessages(...)
}

// Admin operations against the broker
kafka {
    adminOperations {
        createTopics(listOf(NewTopic("audit", 3, 1))).all().get()
    }
}

// Inflight consumer (stove-kafka standalone only) — a real
// KafkaConsumer inside the test, reading straight from the broker. Needs NO
// bridge/interceptor in the AUT, so it works against .provided() clusters
// (staging/pre-prod) as well as containers. This checks broker records,
// not AUT consumption; use shouldBeConsumed for the latter when instrumented.
kafka {
    val seen = mutableListOf<ConsumerRecord<String, String>>()
    consumer<String, String>(
        topic = "order-events",
        keyDeserializer = StringDeserializer(),
        valueDeserializer = StringDeserializer(),
        keepConsumingAtLeastFor = 10.seconds  // poll window (default: 5s)
    ) { record ->
        seen += record
    }
    seen.map { it.key() } shouldContain orderId
}
// Defaults: readOnly = true (no offset commits), autoOffsetReset = "earliest",
// random groupId per call. Override deserializers/config/groupId as needed.
```

Both integrations expose `shouldBePublished`, `shouldBeConsumed`, and `shouldBeFailed`. In current source, `shouldBeRetried`, `consumer`, and `peekCommittedMessages` belong to standalone `stove-kafka`. Spring also has `peekPublishedMessages`, `peekConsumedMessages`, and `peekFailedMessages`, but their callbacks receive `MessageProperties` (use `record.metadata.key`). Check the resolved module's API before sharing helpers between integrations.

The typed and `peek*` assertions read Stove's observer store. AUT traffic needs the matching bridge/interceptor; Spring uses `TestSystemKafkaInterceptor`, Go uses the [Go bridge](go-setup.md#step-3-kafka-bridge). Test-side sends can also enter the store: standalone has `listenPublishedMessagesFromStove` (default `false`), and Spring records through its producer listener. Match the output topic and a unique payload ID so the test cannot pass by observing its own input.

Observation is distinct from business completion. Go consumer hooks pre-report commits and can fire before the handler runs; producer hooks can fire before broker acknowledgment. Await an observable outcome such as a database change or response when testing processing. The standalone `consumer` reads the broker directly, but consuming there does not prove the AUT consumed the message. Select deserializers that match the wire format, as in the string example above.

## WireMock mocking

### Generated WireMock operations

1. Keep the consuming project's `stove-wiremock` test dependency and register WireMock at startup. Configure the application's upstream client to use the exposed base URL.
2. Apply `com.trendyol.stove` at the Stove version. In the Gradle build, register one input per API:

   ```kotlin
   stove {
     wiremock {
       api("supplier") { specFile.set(layout.projectDirectory.file("contracts/supplier.yaml")) }
     }
   }
   ```

   Use `specUrl` or inline `specText` instead of `specFile` if appropriate. The default Kotlin source set is `test`; set `sourceSet` inside `wiremock` for a custom suite. Compile that source set before importing `stove.generated.wiremock.supplier.supplier` and its models.
3. For contract-conforming responses, call the operation directly:

   ```kotlin
   wiremock {
     supplier.getSupplierPermission(supplierId = id) {
       ok(SupplierPermission(supplierId = id, isAllowed = true))
     }
   }
   ```

   Supply all path values. Query, header, and body arguments constrain matching only when supplied. For a nullable JSON request body, `body = null` matches the JSON value `null`; omitting `body` leaves it unconstrained. Select exactly one declared response.
4. For custom responses or retry scenarios, build a `RequestSpec` from the same accessor. For example, simulate an outage followed by recovery:

   ```kotlin
   wiremock {
     val request = supplier.requests.getSupplierPermission(supplierId = id)
     stub(request) {
       behaviour {
         respond { status = 503 }
         thenAlways { json(SupplierPermission(supplierId = id, isAllowed = true)) }
       }
     }
   }
   ```

   These response steps use Stove's ordinary response DSL: Kotlin checks the request arguments, but does not enforce the contract's response types here. After exercising the app, use the same request specification with `shouldHaveBeenCalled`, `shouldNotHaveBeenCalled`, or `callsFor`. For keyed servers, register and verify inside `wiremock(theSameKey)`.

Swagger 2.0 and OpenAPI 3.0/3.1 support JSON and bodyless operations. Register Swagger 2.0 inputs directly with the same DSL; check `consumes` and `produces` when a body operation is skipped. If generation skips an operation, use a handwritten stub for that operation. See the [WireMock guide](https://trendyol.github.io/stove/Components/04-wiremock/#typed-mocks-from-openapi) for schema mappings, URL refresh and offline behavior, and an executable inventory example.

### Handwritten WireMock operations

Prefer the structured DSL for new tests in 0.26+. It requires no opt-in annotation. Stove APIs may evolve in minor releases; release notes provide migration guidance when they do.

```kotlin
wiremock {
    mockGet("/inventory/$productId") {
        respond {
            status = 200
            json(InventoryResponse(available = true))
        }
    }

    mockPost("/payments/charge", name = "charge payment") {
        request {
            header("X-Tenant", "nl")
            contentTypeJson()
            jsonField("order.id", orderId)
        }
        respond {
            status = 200
            json(PaymentResult(success = true))
        }
    }
}
```

String verb functions match the URL path. Use `path`, `exactUrl`, or `pathRegex` when building a reusable request:

```kotlin
wiremock {
    val chargePayment = request(RequestMethod.POST, path("/payments/charge")) {
        header("X-Tenant", "nl")
        jsonField("order.id", orderId)
    }

    stub(chargePayment) {
        respond {
            status = 202
            text("accepted")
        }
    }

    // Exercise the AUT before point-in-time verification.

    shouldHaveBeenCalled(chargePayment, exactly(1))
    callsFor(chargePayment)
}
```

Request blocks support `header`, `query`, `contentTypeJson`, `jsonEqualTo`, `jsonField`, and `jsonPath`. Response blocks support `json`, `jsonNull`, `rawJson`, `text`, `bytes`, `empty`, status, headers, and delay.

Use `behaviour` for retry and recovery journeys. Transient responses are ordered; `thenAlways` is required and remains active:

```kotlin
wiremock {
    mockPost("/payments") {
        behaviour {
            repeat(2) {
                respond {
                    status = 503
                    json(mapOf("error" to "temporarily unavailable"))
                }
            }
            thenAlways {
                status = 200
                json(mapOf("recovered" to true))
            }
        }
    }

    mockGet("/slow") {
        behaviour {
            repeat(2) { timeout(2.seconds) }
            thenAlways { json(mapOf("recovered" to true)) }
        }
    }
}
```

Dynamic responses and network faults already have Stove APIs:

```kotlin
wiremock {
    mockFault(RequestMethod.GET, "/payments/status", Fault.CONNECTION_RESET_BY_PEER)
    mockDynamic(RequestMethod.POST, "/orders") { request, _ ->
        aResponse().withStatus(201).withBody("""{"echo":${request.bodyAsString}}""")
    }
}
```

If a required mapping feature is absent from the DSL, use `rawStub(name?)` before `server()`. For example, enabling the native response-template transformer requires a native builder:

```kotlin
wiremock {
    // The response DSL has no transformer selector; use a managed native mapping.
    rawStub("templated order response") {
        post(urlPathEqualTo("/orders"))
            .willReturn(aResponse().withBody("{{request.path}}").withTransformers("response-template"))
    }
}
```

`rawStub` retains Stove naming, test scoping, reporting, journaling, and cleanup. It assigns a managed mapping ID and replaces any `.withId(...)` value from the native builder. Unrestricted `server()` access requires a remaining gap; stubbing, verification, and captured-request inspection already have APIs. See [API selection](api-selection.md).

The stable `mock*(statusCode = ...)`, `mock*Containing`, `behaviourFor`, and verification overloads remain available for existing tests:

```kotlin
wiremock {
    mockGet(
        url = "/inventory/$productId",
        statusCode = 200,
        responseBody = InventoryResponse(available = true).some()
    )

    shouldHaveBeenCalled(RequestMethod.POST, "/payments/charge")

    shouldHaveBeenCalled(
        method = RequestMethod.POST,
        url = "/payments/charge",
        count = exactly(2),
        requestContaining = mapOf("order.id" to orderId),
        headers = mapOf("X-Api-Key" to "test"),
        queryParams = mapOf("retry" to "true")
    )

    shouldHaveBeenCalled(exactly(1)) {
        postRequestedFor(urlEqualTo("/payments/charge"))
            .withRequestBody(matchingJsonPath("$.amount"))
    }

    shouldNotHaveBeenCalled(RequestMethod.DELETE, "/payments/charge")
}
```

Mock verification is point-in-time by design — there is no `within`/timeout parameter. Run it after the anchor assertion (Kafka `atLeastIn`, awaited HTTP call) has absorbed any async wait. `validate()` fails on unmatched requests scoped fail-open to the current test (untagged traffic counts for every test), and failures include near-miss diffs against the closest stubs.

## gRPC Mock

Check the resolved Stove version for typed handlers and fixtures. With the [optional protoc plugin](gradle-config.md#generate-grpc-mocks), import `com.trendyol.stove.testing.grpcmock.services` and the generated service extension from the proto's Java package, e.g. `com.acme.testService`. This example uses protobuf Kotlin builders and `kotlinx.coroutines.flow.*`.

```kotlin
grpcMock {
    services {
        testService {
            unary { request -> testResponse { message = request.message } }
            serverStream { request -> flowOf(item { value = request.count }) }
            clientStream { requests -> testResponse { count = requests.count() } }
            bidiStream { requests -> requests.map { request -> testResponse { count = request.count } } }
        }
    }
}
```

Use `services { testService() }` for sample replies across the service or `services { testService { unary() } }` for one RPC. Samples are deterministic. Use explicit handlers for domain rules.

Without code generation by Stove, pass gRPC Java descriptors to `mockUnary`, `mockServerStream`, `mockClientStream`, or `mockTypedBidiStream` with the same handler shapes. Keep the concrete response type when migrating fixed replies. Widening to `Message` or `MethodDescriptor<*, *>` loses the type required by the compiler. Use `mockAuto(method)` for fixtures or `autoResponse(method).toBuilder()` to override sample fields.

For client streams, Stove matches the first message and replays it to the handler. For client and bidi streams, verification counts an RPC once if any message matches. Verification errors omit stream payloads. Each test retains only the messages captured through its end. Verification fails if capture exceeds 1,024 messages or 4 MiB per stream.

### Matchers, errors and verification

```kotlin
grpcMock {
    // Unary
    mockUnary(
        serviceName = "frauddetection.FraudDetectionService",
        methodName = "CheckFraud",
        response = CheckFraudResponse.newBuilder()
            .setIsFraudulent(false).setRiskScore(0.15).build()
    )

    // With request matching
    mockUnary(
        serviceName = "users.UserService",
        methodName = "GetUser",
        requestMatcher = RequestMatcher.ExactMessage(
            GetUserRequest.newBuilder().setUserId("123").build()
        ),
        response = GetUserResponse.newBuilder().setName("John").build()
    )

    // With authentication
    mockUnary(
        serviceName = "secure.SecureService",
        methodName = "GetSecret",
        metadataMatcher = MetadataMatcher.BearerToken("valid-token"),
        response = SecretResponse.newBuilder().setData("confidential").build()
    )

    // Server streaming
    mockServerStream(
        serviceName = "streaming.ItemService",
        methodName = "ListItems",
        responses = listOf(item1, item2, item3)
    )

    // Bidirectional streaming
    mockBidiStream(
        serviceName = "chat.ChatService",
        methodName = "Chat"
    ) { requestFlow ->
        requestFlow.map { bytes ->
            val req = ChatMessage.parseFrom(bytes)
            ChatMessage.newBuilder().setMessage("Echo: ${req.message}").build()
        }
    }

    // Error
    mockError(
        serviceName = "users.UserService",
        methodName = "GetUser",
        status = Status.Code.NOT_FOUND,
        message = "User not found"
    )
}
```

0.26+ additions — typed matching, descriptor stubbing, verification, resilience:

```kotlin
grpcMock {
    // Descriptor-typed stubbing: no service/method name strings, no typo'd UNIMPLEMENTED
    mockUnary(GreeterGrpc.getSayHelloMethod(), response = reply)

    // Typed request matcher (parses bytes as the proto type; unparseable never matches)
    mockUnary(
        serviceName = "users.UserService",
        methodName = "GetUser",
        requestMatcher = RequestMatcher.message<GetUserRequest> { it.userId == "123" },
        response = response
    )

    // Deadline testing: delay on any stub; client deadline yields DEADLINE_EXCEEDED
    mockUnary(service, method, response = reply, delay = 2.seconds)

    // Stream N items then fail mid-flight
    mockServerStream(service, method, responses = items, thenFailWith = Status.UNAVAILABLE)

    // Structured errors with trailers
    mockError(service, method, status = Status.Code.FAILED_PRECONDITION, trailers = metadata)

    // Typed, point-in-time, test-scoped verification (exact count; no timeout param)
    shouldHaveBeenCalled<GetUserRequest>("users.UserService", "GetUser") { it.userId == "123" }
    shouldNotHaveBeenCalled(GreeterGrpc.getSayHelloMethod())
}
```

Semantics to know (0.26+): among matching stubs the **last registered wins**; registering stubs of different RPC types for one method **fails fast** (`Error` stubs are type-agnostic and never conflict); bidi stubs **reject** `requestMatcher` (use `metadataMatcher` or inspect inside the handler); `validate()` is test-scoped fail-open and its failures name which matcher rejected each candidate stub.

## gRPC Client

For testing your own gRPC server:

```kotlin
grpc {
    channel<OrderQueryServiceGrpcKt.OrderQueryServiceCoroutineStub> {
        val response = getOrder(
            GetOrderRequest.newBuilder().setOrderId(orderId).build()
        )
        response.found shouldBe true
        response.order.status shouldBe "CONFIRMED"
    }
}
```

## Bridge (DI access)

Register the framework-specific `bridge()` before the application runner, then call
`using<T>` directly inside `stove {}`. For Quarkus, first configure the
[augmented classpath and e2e bean preservation](system-setup.md#quarkus-bridge-setup). Quarkus lookup
uses default CDI qualifiers and preserves generic types; request scopes must
already be active, and dependent instances are destroyed at `Stove.stop()`.

```kotlin
// Single bean
using<OrderService> {
    val order = getOrderByUserId(userId)
    order shouldNotBe null
    order!!.status shouldBe OrderStatus.CONFIRMED
}

// Multiple beans (up to 5 supported)
using<UserService, OrderService> { userService, orderService ->
    val user = userService.findById(123)
    val orders = orderService.findByUserId(123)
    orders.size shouldBeGreaterThan 0
}

using<A, B, C> { a, b, c -> /* ... */ }
```

## Trace validation

```kotlin
tracing {
    // Span assertions
    shouldContainSpan("OrderService.processOrder")
    shouldContainSpanMatching { it.operationName.contains("Repository") }
    shouldNotContainSpan("AdminService.delete")
    shouldNotHaveFailedSpans()
    shouldHaveSpanWithAttribute("http.request.method", "GET")

    // Performance assertions
    executionTimeShouldBeLessThan(500.milliseconds)
    spanCountShouldBeAtLeast(5)

    // Debugging
    println(renderTree())    // Hierarchical trace view
    println(renderSummary()) // Compact summary
}
```

For an expected failure, use `shouldHaveFailedSpan("PaymentGateway.charge")` instead of the no-failures assertion. Attribute names depend on the instrumentation version; inspect collected spans before choosing them. See [tracing.md](tracing.md) for instrumentation and asynchronous export.

## Keyed system tests

Access keyed systems by passing the `SystemKey` to the validation DSL:

```kotlin
// Given keys defined in setup:
// object AppDb : SystemKey
// object AnalyticsDb : SystemKey
// object PaymentService : SystemKey

test("should write to both databases") {
    stove {
        http {
            postAndExpectBody<OrderResponse>(
                uri = "/orders",
                body = CreateOrderRequest("u1", 99.99).some()
            ) { it.status shouldBe 201 }
        }

        // Assert against the app database
        postgresql(AppDb) {
            shouldQuery<OrderRow>(
                query = "SELECT * FROM orders WHERE user_id = 'u1'",
                mapper = { row -> OrderRow(row.string("id"), row.string("status")) }
            ) { it.size shouldBe 1 }
        }

        // Assert against the analytics database
        postgresql(AnalyticsDb) {
            shouldQuery<AnalyticsRow>(
                query = "SELECT * FROM events WHERE user_id = 'u1'",
                mapper = { row -> AnalyticsRow(row.string("event_type")) }
            ) { it.first().eventType shouldBe "ORDER_CREATED" }
        }
    }
}

// Keyed WireMock and HTTP
test("should call payment and inventory services") {
    stove {
        wiremock(PaymentService) {
            mockPost("/charge", 200, PaymentResult(true).some())
        }
        wiremock(InventoryService) {
            mockGet("/stock/item-1", 200, StockResponse(10).some())
        }

        http {
            postAndExpectBody<OrderResponse>("/orders", body = order.some()) {
                it.status shouldBe 201
            }
        }
    }
}
```

All systems support keyed access: `postgresql(key)`, `mysql(key)`, `mssql(key)`, `cassandra(key)`, `mongodb(key)`, `redis(key)`, `elasticsearch(key)`, `couchbase(key)`, `kafka(key)`, `wiremock(key)`, `grpcMock(key)`, `grpc(key)`, `http(key)`.

## Smoke testing (providedApplication)

With `providedApplication()`, test a remote/deployed application without starting it locally. No `Bridge`/`using<T>` — only infrastructure assertions:

```kotlin
test("staging smoke test — order flow") {
    stove {
        val userId = "smoke-${UUID.randomUUID()}"

        // Hit the remote API
        http {
            postAndExpectBody<OrderResponse>(
                uri = "/api/orders",
                body = CreateOrderRequest(userId, 49.99).some()
            ) { response ->
                response.status shouldBe 201
            }
        }

        // Verify side effects in the remote database
        postgresql(AppDb) {
            shouldQuery<OrderRow>(
                query = "SELECT * FROM orders WHERE user_id = '$userId'",
                mapper = { row -> OrderRow(row.string("id"), row.string("status")) }
            ) { orders ->
                orders.size shouldBe 1
                orders.first().status shouldBe "CONFIRMED"
            }
        }

        // Verify Kafka event on the remote cluster.
        // The deployed app has no Stove bridge/interceptor, so sink-based
        // assertions (shouldBePublished/shouldBeConsumed) won't see its
        // messages — use the inflight consumer to read from the broker directly.
        // This verifies an output record, not consumption by a downstream app.
        kafka {
            var found = false
            // Import org.apache.kafka.common.serialization.StringDeserializer.
            consumer<String, String>(
                topic = "order-events",
                keepConsumingAtLeastFor = 10.seconds,
                keyDeserializer = StringDeserializer(),
                valueDeserializer = StringDeserializer()
            ) { record ->
                if (record.value().contains(userId)) found = true
            }
            found shouldBe true
        }
    }
}
```

## Multi-system test

```kotlin
test("complete order flow") {
    stove {
        val userId = "user-${UUID.randomUUID()}"
        var orderId: String? = null

        grpcMock {
            mockUnary(
                serviceName = "frauddetection.FraudDetectionService",
                methodName = "CheckFraud",
                response = CheckFraudResponse.newBuilder()
                    .setIsFraudulent(false).build()
            )
        }

        wiremock {
            mockGet("/inventory/macbook", 200,
                responseBody = InventoryResponse("macbook", true, 10).some())
            mockPost("/payments/charge", 200,
                responseBody = PaymentResult(true, "txn-123", 2499.99).some())
        }

        http {
            postAndExpectBody<OrderResponse>(
                uri = "/api/orders",
                body = CreateOrderRequest(userId, "macbook", 2499.99).some()
            ) { response ->
                response.status shouldBe 201
                orderId = response.body().orderId
            }
        }

        postgresql {
            shouldQuery<OrderRow>(
                query = "SELECT * FROM orders WHERE user_id = '$userId'",
                mapper = { row ->
                    OrderRow(row.string("id"), row.string("user_id"),
                        row.string("product_id"), row.double("amount"),
                        row.string("status"))
                }
            ) { orders ->
                orders.size shouldBe 1
                orders.first().status shouldBe "CONFIRMED"
            }
        }

        kafka {
            shouldBePublished<OrderCreatedEvent>(10.seconds) {
                actual.userId == userId
            }
        }

        grpc {
            channel<OrderQueryServiceGrpcKt.OrderQueryServiceCoroutineStub> {
                val response = getOrder(
                    GetOrderRequest.newBuilder().setOrderId(orderId!!).build()
                )
                response.order.status shouldBe "CONFIRMED"
            }
        }

        using<OrderService> {
            getOrderByUserId(userId)!!.status shouldBe OrderStatus.CONFIRMED
        }
    }
}
```

## Anti-patterns

| Don't | Do |
|---|---|
| `Thread.sleep(5000)` | `shouldBePublished<Event>(atLeastIn = 10.seconds) { ... }` |
| Hardcoded IDs `"order-123"` | `UUID.randomUUID().toString()` |
| Shared mutable state | Independent tests with unique data |
| Only assert `status shouldBe 200` | Assert response body, DB state, events |
| Call real external services | Use WireMock / gRPC Mock |
| Start Stove inside individual tests | Kotest project lifecycle or the project's JUnit class/suite lifecycle; pair startup with teardown |
| Rebuild supported operations through native handles | Inspect system APIs, overloads, extensions, and builders; justify any remaining gap before using native access |

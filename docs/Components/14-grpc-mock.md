# gRPC Mock

Mock external gRPC services. Unary + all streaming modes. Request matchers, auth-aware metadata matchers, dynamic port for CI safety.

<a class="open-in-wizard" data-mk="grpc-mock">Open in setup wizard</a>

<!--{wizard:snippet id=sys.grpc-mock parts=gradle,configure,test}-->

<div class="stove-tldr" markdown>
<span class="stove-tldr-title">In 30 seconds</span>
Register <code>grpcMock { GrpcMockSystemOptions(port = 0) }</code> (port 0 = dynamic). Mock with <code>mockUnary("Svc", "Method", matcher, response)</code>. Streaming variants: <code>mockServerStream</code>, <code>mockClientStream</code>, <code>mockBidiStream</code>. Errors via <code>mockError(status, message)</code>. Match per-call metadata for auth scenarios.
</div>

## Configure

```kotlin
Stove().with {
  grpcMock {
    GrpcMockSystemOptions(
      port = 0,                              // dynamic, CI-safe
      removeStubAfterRequestMatched = false  // true = one-shot stubs
    )
  }
}.run()
```

## Typed handlers

Use the method descriptor from gRPC Java to infer both message types. Kotlin checks the response type for fixed responses and handlers. Stove checks the RPC mode at registration because a Java `MethodDescriptor` stores the streaming mode as a runtime value.

```kotlin
import com.trendyol.stove.testing.grpcmock.*
import kotlinx.coroutines.flow.*

grpcMock {
  mockUnary(TestServiceGrpc.getUnaryMethod()) { request ->
    testResponse { message = request.message }
  }
  mockServerStream(TestServiceGrpc.getServerStreamMethod()) { request ->
    flowOf(item { value = request.count }, item { value = 2 })
  }
  mockClientStream(TestServiceGrpc.getClientStreamMethod()) { requests ->
    val total = requests.fold(0) { sum, request -> sum + request.count }
    testResponse { count = total }
  }
  mockTypedBidiStream(TestServiceGrpc.getBidiStreamMethod()) { requests ->
    requests.map { request -> testResponse { message = request.message } }
  }
}
```

Client-streaming handlers can process messages as they arrive. Stove uses the first message to select the stub and replays it to the handler. A fixed response waits for the upload to finish. Bidirectional handlers can respond before the client finishes sending. Use `mockBidiStream` for the original byte-based API. A handler can throw a gRPC status exception after emitting messages to simulate a partial failure.

For client and bidirectional streams, `shouldHaveBeenCalled` counts each RPC once if any received message matches. An empty stream counts as a call without a predicate. Stove retains up to 1,024 messages or 4 MiB per stream for verification. Assertions fail explicitly if capture exceeds either limit. Streaming continues normally. Verification failures omit client-streaming and bidirectional payloads. When a test ends, its view of each stream stops growing, even if an overlapping test continues receiving messages.

When migrating existing descriptor calls, keep the concrete response type on both the descriptor and the response. A variable declared as `Message` or a descriptor widened to `MethodDescriptor<*, *>` loses that information.

## Automatic fixtures

Use `mockAuto(method)` for any RPC mode or `mockUnary(method)` for unary calls. Stove returns one sample per call, including a single element for server streaming. Bidirectional streams return one sample for each request.

```kotlin
grpcMock {
  mockAuto(TestServiceGrpc.getServerStreamMethod())
  val reply = autoResponse(TestServiceGrpc.getUnaryMethod())
  mockUnary(TestServiceGrpc.getUnaryMethod(), response = reply.toBuilder().setCount(42).build())
}
```

You can also start with `TestResponse.newBuilder().autoFill().setCount(42).build()`. Apply overrides **after** filling. Samples use field names for strings and bytes, 1 for numbers, true for booleans, the first enum value, the first eligible oneof member, and one entry per repeated or map field. Nested messages stop at four levels. Use explicit responses for domain constraints or deeply nested required fields. Automatic responses need a full protobuf message prototype.

## Generate a service DSL

The optional Stove protoc plugin generates Kotlin extensions in each service's Java package. Run it alongside gRPC Java for contracts in `src/test/proto`. Use JDK 17 or newer and the same Stove version as the runtime. Stove accepts proto2, proto3, and Editions 2023 and 2024. Other generators in the same invocation must support the chosen edition too. For example, `protoc-gen-grpckt` 1.5.0 rejects Editions files.

```kotlin
dependencies {
  testImplementation("com.trendyol:stove-grpc-mock:$stoveVersion")
}

protobuf {
  plugins {
    create("stove") {
      artifact = "com.trendyol:stove-grpc-mock:$stoveVersion:protoc@jar"
    }
  }
  generateProtoTasks {
    ofSourceSet("test").forEach { task ->
      task.plugins { create("stove") }
    }
  }
}
```

### Contracts in the main source set

If your service classes already come from `src/main/proto`, run the Stove generator on those contracts in the test task. This keeps Stove out of your production classpath. With the protobuf Gradle plugin 0.10.1, replace the `generateProtoTasks` block above with the following. Register gRPC Java and any other production generators on the main task only. This test task assumes all service contracts live in main.

```kotlin
generateProtoTasks {
  ofSourceSet("main").forEach { task ->
    task.plugins { create("grpc") }
  }
  ofSourceSet("test").forEach { task ->
    val contracts = files("src/main/proto")
    task.addSourceDirs(contracts)
    task.addIncludeDir(contracts)
    task.builtins { removeIf { it.name == "java" } }
    task.plugins { create("stove") }
  }
}
```

### Using generated services

Import `com.trendyol.stove.testing.grpcmock.services` and the generated extension, for example `com.acme.testService` for `TestService` in Java package `com.acme`. Call `grpcMock { services { testService() } }` to register samples for every method. Generated calls belong inside `services` so a service named `Stop` cannot shadow the server lifecycle API. Stove appends an underscore to JVM method names and their underscored variants. For example, services named `ToString` and `ToString_` become `toString_()` and `toString__()`. When two service names differ only in the case of their first letter in the same Java package, Stove preserves both spellings, for example `Foo()` and `foo()`.

To select individual methods, use a block. The generated handler signature follows the RPC's streaming mode.

```kotlin
grpcMock {
  services {
    testService {
      unary { request -> testResponse { message = request.message } }
      serverStream()
      clientStream()
      bidiStream { requests -> requests.map { request -> testResponse { count = request.count } } }
    }
  }
}
```

## Mocks

### Unary

```kotlin
stove {
  grpcMock {
    mockUnary(
      serviceName = "com.acme.InventoryService",
      methodName = "Reserve",
      requestMatcher = RequestMatcher.ExactMessage(
        ReserveRequest.newBuilder()
          .setProductId("p-1")
          .setQuantity(1)
          .build()
      ),
      response = ReserveResponse.newBuilder()
        .setReservationId("r-1")
        .setSuccess(true)
        .build()
    )
  }
}
```

### Custom matcher (raw bytes)

```kotlin
mockUnary(
  serviceName = "com.acme.AuditService",
  methodName = "Log",
  requestMatcher = RequestMatcher.Custom { bytes ->
    bytes.size > 0 && AuditEvent.parseFrom(bytes).level == "ERROR"
  },
  response = LogAck.newBuilder().setOk(true).build()
)
```

### Server stream

```kotlin
mockServerStream(
  serviceName = "com.acme.NotificationService",
  methodName = "Subscribe",
  requestMatcher = RequestMatcher.ExactMessage(SubscribeRequest.newBuilder().setUserId("u1").build()),
  responses = listOf(
    Notification.newBuilder().setMessage("hi").build(),
    Notification.newBuilder().setMessage("bye").build()
  )
)
```

### Client stream

Matching applies to the **first** message in the stream.

```kotlin
mockClientStream(
  serviceName = "com.acme.UploadService",
  methodName = "Upload",
  requestMatcher = RequestMatcher.Custom { bytes ->
    UploadChunk.parseFrom(bytes).fileName == "products.csv"
  },
  response = UploadAck.newBuilder().setReceived(100).build()
)
```

### Bidi stream

```kotlin
mockBidiStream(
  serviceName = "com.acme.ChatService",
  methodName = "Chat",
  handler = { requests ->
    requests.map { bytes ->
      val req = ChatMessage.parseFrom(bytes)
      ChatMessage.newBuilder().setText("echo: ${req.text}").build()
    }
  }
)
```

### Errors

```kotlin
mockError(
  serviceName = "com.acme.InventoryService",
  methodName = "Reserve",
  status = Status.NOT_FOUND,
  message = "product not stocked"
)
```

## Auth-aware matchers

`metadataMatcher` lets you stub differently based on headers / tokens.

```kotlin
mockUnary(
  serviceName = "com.acme.SecureService",
  methodName = "GetData",
  metadataMatcher = MetadataMatcher.All(
    MetadataMatcher.RequiresAuth,
    MetadataMatcher.HasHeader("x-tenant", "acme"),
    MetadataMatcher.BearerToken("user-jwt")
  ),
  requestMatcher = RequestMatcher.ExactMessage(GetDataRequest.getDefaultInstance()),
  response = DataResponse.newBuilder().setValue("ok").build()
)
```

Built-in matchers:

| Matcher | Use |
|---|---|
| `BearerToken("jwt")` | `Authorization: Bearer jwt` |
| `HasHeader("x-y", "z")` | exact header value |
| `RequiresAuth` | any `Authorization` header |
| `All(...)` | AND |

## Multiple services on one port

Several services can register on the same mock instance, no extra config:

```kotlin
stove {
  grpcMock {
    mockUnary("com.acme.InventoryService", "Reserve", /* ... */)
    mockUnary("com.acme.PaymentService", "Charge",   /* ... */)
  }
}
```

## Complete example

```kotlin
test("order checkout flow uses inventory + payment mocks") {
  stove {
    grpcMock {
      mockUnary(
        serviceName = "com.acme.InventoryService",
        methodName = "Reserve",
        requestMatcher = RequestMatcher.ExactMessage(
          ReserveRequest.newBuilder().setProductId("p-1").build()
        ),
        response = ReserveResponse.newBuilder().setReservationId("r-1").build()
      )

      mockUnary(
        serviceName = "com.acme.PaymentService",
        methodName = "Charge",
        requestMatcher = RequestMatcher.ExactMessage(
          ChargeRequest.newBuilder().setAmount(99.99).build()
        ),
        response = ChargeResponse.newBuilder().setTransactionId("t-1").build()
      )
    }

    http {
      postAndExpectBody<OrderResponse>("/orders", orderReq.some()) {
        it.status shouldBe 201
        it.body().reservationId shouldBe "r-1"
        it.body().transactionId shouldBe "t-1"
      }
    }
  }
}
```

## Pairs well with

- [gRPC Client](12-grpc.md) for asserting against the real gRPC services
- [WireMock](04-wiremock.md) for HTTP-mocked upstreams in the same flow

# Kafka

Real Kafka in a container or an existing cluster. Publish from tests, read directly with test consumers, and assert app-produced or app-consumed messages when the Stove Kafka bridge is wired into the AUT.

<a class="open-in-wizard" data-sys="kafka">Open in setup wizard</a>

<!--{wizard:snippet id=sys.kafka parts=gradle,configure,test}-->

<div class="stove-tldr" markdown>
<span class="stove-tldr-title">Two modes</span>
<strong>Standalone</strong> (<code>stove-kafka</code>). Plain Kafka client, works with any framework. <strong>Spring integration</strong> (<code>stove-spring-kafka</code>). Extra assertions for Spring's Kafka listeners. Assertions such as <code>shouldBePublished</code> and <code>shouldBeConsumed</code> rely on the Stove Kafka bridge being wired into your app's producer/consumer path so Stove can observe what the AUT publishes and consumes.
</div>

Choose exactly one Kafka integration. Both define overlapping classes. To check application consumption, follow [observation and matching](#prove-the-application-consumed-a-message).

## Bridge interceptor (required)

Stove can only assert app-side Kafka activity it can observe. For JVM Kafka clients, put the bridge interceptor on your app's producer and consumer interceptor lists. For non-JVM apps, use the language-specific bridge or report equivalent producer/consumer events yourself.

```kotlin
// expose Stove's interceptor class via property
"kafka.interceptorClasses=${cfg.interceptorClass}"
// or hardcode (less flexible):
"kafka.interceptorClasses=com.trendyol.stove.kafka.intercepting.StoveKafkaBridge"
```

The `kafka.interceptorClasses` *prefix* is whatever your app reads. Mirror your app's property names; Stove does not rewrite application configuration keys for you.

## Standalone setup

Register this system inside `Stove().with { }` before the application runner. Map the example keys to your application's Kafka properties and pass the interceptor to both clients. Forward `stove.kafka.bridge.id` and `stove.kafka.bridge.port` unchanged when routing observations for [multiple Kafka systems](20-multiple-systems.md).

```kotlin
kafka {
  KafkaSystemOptions(
    serde = StoveSerde.jackson.anyByteArraySerde(),
    configureExposedConfiguration = { cfg ->
      listOf(
        "kafka.bootstrapServers=${cfg.bootstrapServers}",
        "kafka.producer.interceptor.classes=${cfg.interceptorClass}",
        "kafka.consumer.interceptor.classes=${cfg.interceptorClass}"
      )
    }
  )
}
```

To reuse an existing Jackson mapper, pass it to `StoveSerde.jackson.anyByteArraySerde(mapper)`. The [Spring showcase](../recipes/order-flow.md#stoveconfigkt) demonstrates standalone Kafka with Spring Boot.

## Spring integration

When testing a Spring Boot service with Spring Kafka listeners, use the dedicated starter. Adds listener-aware assertions on top.

```kotlin
dependencies {
  testImplementation("com.trendyol:stove-spring-kafka")
}
```

Register the interceptor bean and attach it to each listener factory under test. The following examples show the bean registration.

=== "Spring Boot 2.x / 3.x"

    ```kotlin
    springBoot(runner = { params ->
      runApplication<MyApp>(*params) {
        addTestDependencies {
          bean<TestSystemKafkaInterceptor<*, *>>(isPrimary = true)
          bean { StoveSerde.jackson.anyByteArraySerde() }
        }
      }
    })
    ```

=== "Spring Boot 4.x"

    ```kotlin
    springBoot(runner = { params ->
      runApplication<MyApp>(*params) {
        addTestDependencies4x {
          registerBean<TestSystemKafkaInterceptor<*, *>>(primary = true)
          registerBean { StoveSerde.jackson.anyByteArraySerde() }
        }
      }
    })
    ```

## Test-friendly settings

Default Kafka client settings are tuned for production throughput, not test feedback. Without test-specific batching, offset, and commit settings, `shouldBePublished` / `shouldBeConsumed` can flake or time out.

```properties
# producer
linger.ms=0
batch.size=1

# consumer
auto.commit.interval.ms=100
auto.offset.reset=earliest
```

Plus broker-level auto-topic-create (handy for parameterized topic names). Wire these via the AUT's Kafka config, not via Stove options.

## Test DSL

### Publishing from the test

```kotlin
stove {
  kafka {
    publish(
      topic = "orders.created",
      message = OrderCreatedEvent(id = "1"),
      key = "1".some(),
      headers = mapOf("X-Correlation-ID" to "abc")
    )
  }
}
```

### Asserting published

```kotlin
stove {
  kafka {
    shouldBePublished<OrderCreatedEvent> {
      actual.id == "1"
    }
  }
}
```

How it works under the hood:

<div class="stove-flow" data-scenario="shouldBePublished"></div>

<a id="asserting-consumed-spring-integration"></a>
### Prove the application consumed a message

Use `shouldBeConsumed` with either Kafka integration. Give `incomingOrder` a fresh ID per test. Import `kotlin.time.Duration.Companion.seconds` for the timeout.

1. For [standalone JVM clients](#standalone-setup), configure the interceptor on the actual consumer. For [Spring Kafka](#spring-integration), attach the registered interceptor to each relevant listener factory. DI `bridge()` alone cannot observe records.
2. For [Go](../other-languages/go.md), install the Stove Kafka bridge. Other processes need to report observations through the observer protocol.
3. Match the topic and unique ID. The assertion waits for a matching observation within the specified time.

```kotlin
stove {
  kafka {
    publish("orders.input", incomingOrder)

    shouldBeConsumed<OrderInputEvent>(atLeastIn = 10.seconds) {
      metadata.topic == "orders.input" && actual.id == incomingOrder.id
    }
  }
}
```

If it times out, check the system key, topic, serialization, predicate and interceptor wiring. Standalone waits for an observed commit. Spring records listener outcomes. A Go hook may run before processing completes, so check the business effect separately when it matters.

For an uninstrumented deployment, a [test consumer](#inflight-consumer-standalone) can establish that the broker received a record. Proving that the application consumed it requires application-side observation.

<div class="stove-flow" data-scenario="shouldBeConsumed"></div>

### Duplicate inputs

**Unreleased in 0.29.3.** Check that the resolved Kafka integration supports the count overload. A second assertion with the same predicate can match the first record again. Give each test its own order ID and send the same order twice.

```kotlin
kafka {
  repeat(2) {
    publish("orders.input", incomingOrder, key = incomingOrder.id.some())
  }
  shouldBeConsumed<OrderInputEvent>(times = 2) {
    metadata.topic == "orders.input" && actual.id == incomingOrder.id
  }
}
```

Import `arrow.core.some` for a string key. The assertion waits for **at least** two distinct topic, partition and offset combinations. Replaying one offset counts once. A matching failure or retry still fails the assertion. If several writers share the same ID, include a test-specific correlation header in the predicate.

Check the business invariant separately, such as one durable outbox entry after processing completes. Remove one send to confirm the consumption check fails. Allow a second side effect to confirm the business check fails.

### Testing retry / failure paths

```kotlin
stove {
  kafka {
    publish("orders.input", invalidOrder)

    // App's listener should requeue / DLT
    shouldBePublished<DLTRecord<OrderInputEvent>> {
      actual.original.id == invalidOrder.id
    }
  }
}
```

### Working with metadata

```kotlin
stove {
  kafka {
    shouldBePublished<OrderCreatedEvent> {
      metadata.topic == "orders.created" &&
        metadata.headers["X-Correlation-ID"] == "abc"
    }
  }
}
```

`metadata` exposes `topic`, `key`, `headers`.

### Peek the in-flight stream (standalone)

Observe raw bridge-reported records on a topic without deserializing to a type. The condition receives each record; return `true` to stop peeking:

```kotlin
stove {
  kafka {
    peekPublishedMessages(atLeastIn = 5.seconds, topic = "orders.created") { record ->
      record.key == "1"
    }
    // Also: peekConsumedMessages(...), peekCommittedMessages(...)
  }
}
```

### Inflight consumer (standalone)

Spin up a real Kafka consumer inside the test, reading directly from the broker. It needs **no bridge or interceptor in the AUT**, which makes it the way to observe app-published messages when the app can't report to Stove — most notably against a [provided cluster](11-provided-instances.md) with a [deployed application](19-provided-application.md) (staging/pre-prod):

```kotlin
stove {
  kafka {
    val seen = mutableListOf<ConsumerRecord<String, String>>()
    consumer<String, String>(
      topic = "orders.created",
      keyDeserializer = StringDeserializer(),
      valueDeserializer = StringDeserializer(),
      keepConsumingAtLeastFor = 10.seconds  // poll window (default: 5s)
    ) { record ->
      seen += record
    }
    seen.map { it.key() } shouldContain orderId
  }
}
```

Defaults: `readOnly = true` (no offset commits), `autoOffsetReset = "earliest"`, a random `groupId` per call. Override `keyDeserializer` / `valueDeserializer` / `config` for non-string payloads.

Use a unique `orderId` from the action under test. The default consumer can read historical records. A consumer starting at `latest` after the action can miss fast output.

When a test must distinguish new records across multiple topics, capture their end offsets before the action in a project helper. The standalone consumer subscribes to one topic and exposes no signal that assignment and seeking have finished. Let the application's workflow DSL await completion, including retries, before checking the correlated records. Without that signal, an empty read only describes the records seen so far.

### Admin operations

```kotlin
stove {
  kafka {
    adminOperations {
      createTopics(listOf(NewTopic("audit", 3, 1))).all().get()
      listTopics().names().get() shouldContain "audit"
    }
  }
}
```

## Complete example

```kotlin hl_lines="7 13 19"
test("order placement publishes events end-to-end") {
  stove {
    val orderId = UUID.randomUUID().toString()

    http {
      postAndExpectBody<OrderResponse>(
        uri = "/orders",
        body = CreateOrderRequest(id = orderId).some()
      ) { it.status shouldBe 201 }
    }

    kafka {
      shouldBePublished<OrderCreatedEvent> {
        actual.id == orderId &&
          actual.status == "CREATED"
      }
    }
  }
}
```

## Provided Kafka cluster

For shared CI clusters: `KafkaSystemOptions.provided(bootstrapServers = ...)`. Add cleanup of test topics. See [Provided Instances · Kafka isolation](11-provided-instances.md#shared-infrastructure-isolation-pattern).

## Pairs well with

- [Tracing](15-tracing.md). Kafka spans appear with topic + partition attributes
- [Bridge](10-bridge.md). Register custom interceptor beans (or replace them per test)
- [Recipes · order flow](../recipes/order-flow.md). Multi-system Kafka assertion
- [Quarkus](../frameworks/quarkus.md). Quarkus needs a classloader tweak (see that page)

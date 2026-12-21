package com.trendyol.stove.kafka.tests

import arrow.core.some
import com.trendyol.stove.kafka.kafka
import com.trendyol.stove.kafka.setup.example.DomainEvents.ProductCreated
import com.trendyol.stove.kafka.setup.example.DomainEvents.ProductFailingCreated
import com.trendyol.stove.kafka.setup.example.KafkaTestShared
import com.trendyol.stove.system.stove
import io.github.nomisRev.kafka.createTopic
import io.kotest.assertions.throwables.shouldThrow
import io.kotest.core.spec.style.FunSpec
import io.kotest.matchers.collections.shouldNotContainAll
import io.kotest.matchers.nulls.shouldNotBeNull
import io.kotest.matchers.shouldBe
import kotlinx.coroutines.*
import org.apache.kafka.clients.admin.NewTopic
import org.apache.kafka.clients.consumer.ConsumerRecord
import org.apache.kafka.common.serialization.*
import org.apache.kafka.common.utils.Utils
import java.util.UUID
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds

class KafkaSystemTests :
  FunSpec({
    blockingTest = true
    val randomString = { UUID.randomUUID().toString() }

    test("duplicate payloads require a separate committed delivery") {
      stove {
        kafka {
          val id = randomString()
          val topic = KafkaTestShared.product.topic
          publish(topic, ProductCreated(id), key = id.some())
          shouldBeConsumed<ProductCreated>(30.seconds) { metadata.topic == topic && actual.productId == id }
          shouldThrow<AssertionError> {
            shouldBeConsumed<ProductCreated>(300.milliseconds, times = 2) { metadata.topic == topic && actual.productId == id }
          }
          publish(topic, ProductCreated(id), key = id.some())
          shouldBeConsumed<ProductCreated>(30.seconds, times = 2) { metadata.topic == topic && actual.productId == id }
        }
      }
    }

    test("migration should create test topics") {
      stove {
        kafka {
          adminOperations {
            val topics = listTopics().names().get()
            // Verify migration-created topics exist
            topics.contains("migration-test-topic") shouldBe true
            topics.contains("migration-test-topic-2") shouldBe true

            // Verify partition count
            val topicDescription = describeTopics(listOf("migration-test-topic-2")).allTopicNames().get()
            topicDescription["migration-test-topic-2"]?.partitions()?.size shouldBe 2
          }
        }
      }
    }

    test("When publish then it should work") {
      stove {
        kafka {
          val key = randomString()
          val productId = "$key[productCreated]"
          publish(KafkaTestShared.product.topic, message = ProductCreated(productId), key = key.some())
          shouldBePublished<ProductCreated> {
            actual.productId == productId
          }

          peekPublishedMessages(topic = KafkaTestShared.product.topic) {
            it.key == key
          }

          shouldBeConsumed<ProductCreated>(1.minutes) {
            actual.productId == productId
          }

          peekConsumedMessages(topic = KafkaTestShared.product.topic) {
            it.key == key
          }
        }
      }
    }

    test("default publishing uses Kafka partitioning") {
      stove {
        kafka {
          val topic = "partitioning-${randomString()}"
          val group = "group-${randomString()}"
          val key = generateSequence(0) { it + 1 }
            .map { "partition-one-$it" }
            .first { candidate ->
              Utils.toPositive(Utils.murmur2(candidate.toByteArray())) % 2 == 1
            }

          adminOperations {
            createTopic(NewTopic(topic, 2, 1))
          }
          publish(topic, message = ProductCreated(key), key = key.some())

          var consumedPartition: Int? = null
          consumer<String, ProductCreated>(
            topic = topic,
            readOnly = false,
            keyDeserializer = StringDeserializer(),
            // Leave enough time for the first group join in all three Kafka runtimes.
            keepConsumingAtLeastFor = 6.seconds,
            pollTimeout = 250.milliseconds,
            groupId = group
          ) { record ->
            consumedPartition = record.partition()
          }

          consumedPartition shouldBe 1
        }
      }
    }

    test("publishTombstone publishes a null value under the given key") {
      stove {
        kafka {
          val key = randomString()
          val topic = randomString()

          adminOperations {
            createTopic(NewTopic(topic, 1, 1))
          }

          publishTombstone(topic, key = key)

          peekPublishedMessages(topic = topic) {
            it.key == key && it.value.isEmpty()
          }

          var consumedKey: String? = null
          var consumedValue: Any? = "sentinel"
          consumer<String, Any>(
            topic = topic,
            readOnly = false,
            keyDeserializer = StringDeserializer(),
            keepConsumingAtLeastFor = 6.seconds,
            pollTimeout = 250.milliseconds
          ) { record ->
            consumedKey = record.key()
            consumedValue = record.value()
          }

          consumedKey shouldBe key
          consumedValue shouldBe null
        }
      }
    }

    test("publishRaw publishes the given bytes unchanged") {
      stove {
        kafka {
          val key = randomString()
          val topic = randomString()
          val poisonPill = "{not-valid-json!!".toByteArray()

          adminOperations {
            createTopic(NewTopic(topic, 1, 1))
          }

          publishRaw(topic, poisonPill, key = key.some())

          peekPublishedMessages(topic = topic) {
            it.key == key && it.value.contentEquals(poisonPill)
          }

          var consumed: ByteArray? = null
          consumer<String, ByteArray>(
            topic = topic,
            readOnly = false,
            keyDeserializer = StringDeserializer(),
            valueDeserializer = ByteArrayDeserializer(),
            keepConsumingAtLeastFor = 6.seconds,
            pollTimeout = 250.milliseconds
          ) { record ->
            consumed = record.value()
          }

          consumed.shouldNotBeNull().contentEquals(poisonPill) shouldBe true
        }
      }
    }

    test("condition exceptions propagate unchanged") {
      stove {
        kafka {
          val key = randomString()
          val productId = "$key[productCreated]"
          val topic = randomString()

          adminOperations {
            createTopic(NewTopic(topic, 1, 1))
          }

          publish(topic, message = ProductCreated(productId), key = key.some())

          val failure = shouldThrow<IllegalStateException> {
            shouldBePublished<ProductCreated> {
              if (actual.productId == productId) error("condition failed")
              false
            }
          }
          failure.message shouldBe "condition failed"
        }
      }
    }

    test("parent cancellation is not converted to an assertion failure") {
      stove {
        kafka {
          shouldThrow<TimeoutCancellationException> {
            withTimeout(100.milliseconds) {
              shouldBePublished<ProductCreated>(1.minutes) { false }
            }
          }
        }
      }
    }

    test("lots of messages") {
      stove {
        kafka {
          val messages = ProductCreated.randoms(100)
          messages.map { async { publish(KafkaTestShared.bulk.topic, it, key = randomString().some()) } }.awaitAll()
          messages.map { async { shouldBePublished<ProductCreated> { actual.productId == it.productId } } }.awaitAll()
          messages.map { async { shouldBeConsumed<ProductCreated>(1.minutes) { actual.productId == it.productId } } }.awaitAll()

          peekConsumedMessages(topic = KafkaTestShared.bulk.topic) {
            it.offset == 99L
          }

          peekCommittedMessages(topic = KafkaTestShared.bulk.topic) { record ->
            record.offset == 100L // next offset
          }
        }
      }
    }

    test("When publish to a failing consumer should end-up throwing exception") {
      stove {
        kafka {
          val string = randomString()
          val productId = "$string[productFailingCreated]"
          val key = string.some()
          publish(KafkaTestShared.failing.topic, ProductFailingCreated(productId), key = key)
          shouldBeRetried<ProductFailingCreated>(atLeastIn = 1.minutes, times = 3) {
            actual.productId == productId
          }

          shouldBePublished<ProductFailingCreated>(atLeastIn = 1.minutes) {
            this.metadata.topic == KafkaTestShared.failing.deadLetterTopic
          }

          peekPublishedMessages(topic = KafkaTestShared.failing.deadLetterTopic) {
            it.key == string
          }
        }
      }
    }

    test("in-flight consumer should commit the message after consuming it successfully") {
      stove {
        kafka {
          val key = randomString()
          val productId = "$key[productCreated]"
          val topic = randomString()

          adminOperations {
            createTopic(NewTopic(topic, 1, 1))
          }

          publish(topic, message = ProductCreated(productId), key = key.some())
          shouldBePublished<ProductCreated> {
            actual.productId == productId
          }

          consumer<String, ProductCreated>(topic, keyDeserializer = StringDeserializer(), readOnly = false) {
            println(it) // it should commit
          }

          shouldBeConsumed<ProductCreated> {
            actual.productId == productId
          }
        }
      }
    }

    test("in-flight consumer completes a started callback when its duration elapses") {
      stove {
        kafka {
          val key = randomString()
          val productId = "$key[productCreated]"
          val topic = randomString()

          adminOperations {
            createTopic(NewTopic(topic, 1, 1))
          }

          publish(topic, message = ProductCreated(productId), key = key.some())
          shouldBePublished<ProductCreated> { actual.productId == productId }

          var callbackCompleted = false
          consumer<String, ProductCreated>(
            topic = topic,
            readOnly = false,
            keyDeserializer = StringDeserializer(),
            keepConsumingAtLeastFor = 5.seconds,
            pollTimeout = 250.milliseconds
          ) {
            delay(6.seconds)
            callbackCompleted = true
          }

          callbackCompleted shouldBe true
          shouldBeConsumed<ProductCreated> { actual.productId == productId }
        }
      }
    }

    test("in-flight consumer: same consumer group after consuming successfully should not consume the same message again") {
      stove {
        kafka {
          val key = randomString()
          val productId = "$key[productCreated]"
          val topic = randomString()

          adminOperations {
            createTopic(NewTopic(topic, 1, 1))
          }

          publish(topic, message = ProductCreated(productId), key = key.some())
          shouldBePublished<ProductCreated> {
            actual.productId == productId
          }

          val consumerGroup1 = randomString()
          consumer<String, ProductCreated>(topic, keyDeserializer = StringDeserializer(), readOnly = true, autoOffsetReset = "earliest", groupId = consumerGroup1) {
            println(it)
          }

          delay(3.seconds)
          val consumedMessages = this.messageStore().consumedMessages().filter { it.topic == topic }
          val committedMessages = this.messageStore().committedMessages().filter { it.topic == topic }
          committedMessages.map { it.offset } shouldNotContainAll consumedMessages.map { it.offset }

          // and consumer can re-read
          val reReadMessages = mutableListOf<ConsumerRecord<*, *>>()
          consumer<String, ProductCreated>(topic, keyDeserializer = StringDeserializer(), readOnly = true, autoOffsetReset = "earliest", groupId = consumerGroup1) {
            reReadMessages.add(it)
          }
          reReadMessages.size shouldBe consumedMessages.size

          // and consumer can commit
          consumer<String, ProductCreated>(topic, keyDeserializer = StringDeserializer(), readOnly = false, autoOffsetReset = "earliest", groupId = consumerGroup1) {
            println(it)
          }

          val committedMessagesAfterCommit = mutableListOf<ConsumerRecord<*, *>>()
          consumer<String, ProductCreated>(topic, keyDeserializer = StringDeserializer(), readOnly = true, autoOffsetReset = "earliest", groupId = consumerGroup1) {
            committedMessagesAfterCommit.add(it)
          }
          committedMessagesAfterCommit.size shouldBe 0
        }
      }
    }
  })

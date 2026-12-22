package com.trendyol.stove.testing.grpcmock

import com.trendyol.stove.grpc.grpc
import com.trendyol.stove.scoping.TestScopedJournal
import com.trendyol.stove.system.stove
import com.trendyol.stove.testing.grpcmock.test.*
import io.grpc.MethodDescriptor
import io.grpc.MethodDescriptor.MethodType
import io.grpc.Status
import io.grpc.StatusException
import io.kotest.assertions.throwables.shouldThrow
import io.kotest.core.spec.style.FunSpec
import io.kotest.matchers.shouldBe
import io.kotest.matchers.string.shouldContain
import io.kotest.matchers.string.shouldNotContain
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.*
import java.util.concurrent.TimeUnit

class TypedRpcTest :
  FunSpec({
    test("stream snapshots stay consistent during concurrent writes") {
      val payloads = StreamPayloads()
      val method = "test.Service/Upload"
      val before = payloads.snapshot(method)
      coroutineScope {
        repeat(8) { writer ->
          launch(Dispatchers.Default) {
            repeat(100) { payloads.record(byteArrayOf(writer.toByte())) }
            val snapshot = payloads.snapshot(method)
            snapshot.count { it.single().toInt() == writer } shouldBe 100
          }
        }
      }
      before.size shouldBe 0
      payloads.snapshot(method).size shouldBe 800
    }

    test("service DSL infers input and output for every RPC shape") {
      stove {
        grpcMock {
          services {
            testService {
              unary { request -> testResponse { message = request.message } }
              serverStream { request -> flowOf(item { value = request.count }, item { value = 2 }) }
              clientStream { requests -> testResponse { count = requests.fold(0) { sum, request -> sum + request.count } } }
              bidiStream { requests -> requests.map { request -> testResponse { count = request.count } } }
            }
          }
        }
        grpc {
          channel<TestServiceGrpcKt.TestServiceCoroutineStub> {
            val first = testRequest { count = 3 }
            val requests = flowOf(first, testRequest { count = 4 })
            unary(testRequest { message = "hello" }).message shouldBe "hello"
            serverStream(first).map { it.value }.toList() shouldBe listOf(3, 2)
            clientStream(requests).count shouldBe 7
            bidiStream(requests).map { it.count }.toList() shouldBe listOf(3, 4)
          }
        }
      }
    }

    test("automatic fixtures handle all RPC shapes including an empty client stream") {
      stove {
        grpcMock {
          services { testService() }
        }
        grpc {
          channel<TestServiceGrpcKt.TestServiceCoroutineStub> {
            val request = testRequest {}
            val expected = testResponse {
              message = "message"
              count = 1
            }
            unary(request) shouldBe expected
            serverStream(request).single().id shouldBe "id"
            clientStream(emptyFlow()) shouldBe expected
            bidiStream(flowOf(request, request)).toList() shouldBe listOf(expected, expected)
          }
        }
        grpcMock {
          shouldHaveBeenCalled(TestServiceGrpc.getClientStreamMethod())
          shouldNotHaveBeenCalled(TestServiceGrpc.getClientStreamMethod()) { it.count == 0 }
        }
      }
    }

    test("individual methods accept automatic fixtures without custom handlers") {
      stove {
        grpcMock {
          mockUnary(TestServiceGrpc.getUnaryMethod())
          services { testService { serverStream() } }
        }
        grpc {
          channel<TestServiceGrpcKt.TestServiceCoroutineStub> {
            unary(testRequest {}) shouldBe autoResponse(TestServiceGrpc.getUnaryMethod())
            serverStream(testRequest {}).single().value shouldBe 1
          }
        }
      }
    }

    test("typed handlers preserve the five public callback cases") {
      val reply = testResponse { count = 9 }
      val adapter = StubDefinition.BidiStream { flowOf(reply) }
      for (type in MethodType.entries.filterNot { it == MethodType.UNKNOWN }) {
        val stub = RegisteredStub(StubKey("test", "Call"), adapter, type, null)
        val resolved = stub.resolve(emptyFlow())
        stub.typeName shouldBe resolved.javaClass.simpleName
        val actual = when (resolved) {
          is StubDefinition.Unary -> MethodType.UNARY.also { resolved.response shouldBe reply }
          is StubDefinition.ClientStream -> MethodType.CLIENT_STREAMING.also { resolved.response shouldBe reply }
          is StubDefinition.ServerStream -> MethodType.SERVER_STREAMING
          is StubDefinition.BidiStream -> MethodType.BIDI_STREAMING
          is StubDefinition.Error -> error("Unexpected error stub")
        }
        actual shouldBe type
      }
    }

    test("client stream delivers the first message before the client sends the next") {
      val consumed = CompletableDeferred<Unit>()
      stove {
        grpcMock {
          mockClientStream(TestServiceGrpc.getClientStreamMethod()) { requests ->
            val sum = requests.fold(0) { total, request ->
              consumed.complete(Unit)
              total + request.count
            }
            testResponse { count = sum }
          }
        }
        grpc {
          channel<TestServiceGrpcKt.TestServiceCoroutineStub> {
            val upload = flow {
              emit(testRequest { count = 5 })
              consumed.await()
              emit(testRequest { count = 8 })
            }
            withTimeout(5000) { clientStream(upload).count } shouldBe 13
          }
        }
        grpcMock {
          shouldHaveBeenCalled(TestServiceGrpc.getClientStreamMethod()) { it.count == 8 }
        }
      }
    }

    test("bidi replies before half-close and verifies real messages once per call") {
      val received = CompletableDeferred<Unit>()
      val method = TestServiceGrpc.getBidiStreamMethod()
      stove {
        grpcMock {
          mockTypedBidiStream(method) { requests ->
            requests.map { request -> testResponse { count = request.count } }
          }
        }
        grpc {
          channel<TestServiceGrpcKt.TestServiceCoroutineStub> {
            val upload = flow {
              emit(testRequest { count = 3 })
              received.await()
              emit(testRequest { count = 4 })
            }
            withTimeout(5000) {
              bidiStream(upload).onEach { received.complete(Unit) }.map { it.count }.toList()
            } shouldBe listOf(3, 4)
          }
        }
        grpcMock {
          shouldHaveBeenCalled(method) { it.count > 0 }
          shouldNotHaveBeenCalled(method) { it.count == 0 }
          shouldThrow<AssertionError> { shouldNotHaveBeenCalled(method) { it.count == 4 } }
        }
      }
    }

    test("the byte-based bidi descriptor overload still decodes and counts a stream once") {
      val method = TestServiceGrpc.getBidiStreamMethod()
      stove {
        grpcMock {
          shouldNotHaveBeenCalled(method)
          mockBidiStream(method) { requests ->
            requests.map { bytes -> testResponse { count = TestRequest.parseFrom(bytes).count } }
          }
        }
        grpc {
          channel<TestServiceGrpcKt.TestServiceCoroutineStub> {
            val requests = flowOf(testRequest { count = 2 }, testRequest { count = 3 })
            bidiStream(requests).map { it.count }.toList() shouldBe listOf(2, 3)
          }
        }
        grpcMock {
          shouldHaveBeenCalled("test.TestService", "BidiStream", TestRequest.parser())
        }
      }
    }

    test("verification failures redact client and bidi payloads while reporting counts") {
      val upload = TestServiceGrpc.getClientStreamMethod()
      val chat = TestServiceGrpc.getBidiStreamMethod()
      val requests = flowOf(testRequest { message = "first-secret" }, testRequest { message = "later-secret" })
      stove {
        grpcMock {
          mockAuto(upload)
          mockAuto(chat)
        }
        grpc {
          channel<TestServiceGrpcKt.TestServiceCoroutineStub> {
            clientStream(requests)
            bidiStream(requests).count() shouldBe 2
          }
        }
        grpcMock {
          for (method in listOf(upload, chat)) {
            val failure = shouldThrow<AssertionError> {
              shouldNotHaveBeenCalled(method) { it.message == "later-secret" }
            }
            failure.message shouldContain "found 1 of 1"
            failure.message shouldContain "redacted"
            failure.message shouldNotContain "first-secret"
            failure.message shouldNotContain "later-secret"
          }
        }
      }
    }

    test("a closed test retains its prefix when an overlapping stream grows and overflows") {
      val stream = StreamPayloads()
      val request = ReceivedRequest(StubKey("test", "Upload"), byteArrayOf(), matched = true)
      val entry = JournaledRequest(request, stream = stream)
      val journal = TestScopedJournal<JournaledRequest>()
      journal.startTest("first")
      journal.startTest("second")
      journal.record(null, entry)
      stream.record(byteArrayOf(1))
      val closed = journal.closeStreamWindow("first")
      stream.record(byteArrayOf(2))
      journal.entriesWithinTest("second").single().messages(null).size shouldBe 2
      entry.messages(closed).single().first() shouldBe 1.toByte()
      stream.record(ByteArray(4 * 1024 * 1024))
      val overflow = journal.closeStreamWindow("second")
      shouldThrow<AssertionError> { entry.messages(overflow) }
      entry.messages(closed).size shouldBe 1
    }

    test("stream verification fails closed if the evidence limit is exceeded") {
      val payloads = StreamPayloads()
      repeat(1025) { payloads.record(byteArrayOf()) }
      shouldThrow<AssertionError> { payloads.snapshot("test.Service/Upload") }
    }

    test("generated lifecycle and equality calls register the intended RPCs") {
      stove {
        grpcMock {
          services {
            stop()
            equals_ {
              equals_ { testResponse { count = 42 } }
            }
          }
        }
        grpc {
          channel<EqualsGrpcKt.EqualsCoroutineStub> {
            equals(testRequest {}).count shouldBe 42
          }
          channel<StopGrpcKt.StopCoroutineStub> {
            close(testRequest {}).single().id shouldBe "id"
            toString(testRequest {}).count shouldBe 1
          }
        }
      }
    }

    test("a stalled reader exerts backpressure and cancellation stops a grpc.testing producer") {
      val stopped = CompletableDeferred<Unit>()
      val exhausted = CompletableDeferred<Unit>()
      val large = item { name = "x".repeat(128 * 1024) }
      stove {
        grpcMock {
          services {
            stop {
              close {
                flow {
                  try {
                    repeat(256) { emit(large) }
                    exhausted.complete(Unit)
                    awaitCancellation()
                  } finally {
                    stopped.complete(Unit)
                  }
                }
              }
            }
          }
        }
        grpc {
          channel<StopGrpcKt.StopCoroutineStub> {
            withTimeout(5000) {
              close(testRequest {}).onEach {
                withTimeoutOrNull(250) { exhausted.await() } shouldBe null
              }.first()
              stopped.await()
            }
          }
        }
      }
    }

    test("deadline cancels a suspended handler even for grpc.testing services") {
      val started = CompletableDeferred<Unit>()
      val stopped = CompletableDeferred<Unit>()
      stove {
        grpcMock {
          mockServerStream(StopGrpc.getCloseMethod()) {
            flow {
              started.complete(Unit)
              try {
                awaitCancellation()
              } finally {
                stopped.complete(Unit)
              }
            }
          }
        }
        grpc {
          channel<StopGrpcKt.StopCoroutineStub> {
            shouldThrow<StatusException> {
              withDeadlineAfter(1, TimeUnit.SECONDS).close(testRequest {}).collect()
            }.status.code shouldBe Status.Code.DEADLINE_EXCEEDED
            started.isCompleted shouldBe true
            withTimeout(5000) { stopped.await() }
          }
        }
      }
    }

    test("sample generation handles maps, optional fields, oneofs, recursive types and overrides") {
      val sample = SampleTree.newBuilder().autoFill().setTitle("override").build()
      sample.labelsList shouldBe listOf("labels")
      sample.countsMap shouldBe mapOf("key" to 1)
      sample.enabled shouldBe true
      sample.data.toStringUtf8() shouldBe "data"
      sample.total shouldBe 1L
      sample.ratio shouldBe 1f
      sample.price shouldBe 1.0
      sample.state shouldBe SampleTree.State.READY
      sample.title shouldBe "override"
      sample.hasNumber() shouldBe false
      sample.child.child.child.child.hasChild() shouldBe false
    }

    test("automatic responses require a response marshaller with a prototype") {
      val method = TestServiceGrpc.getUnaryMethod()
      val custom = object : MethodDescriptor.Marshaller<TestResponse> by method.responseMarshaller {}
      val error = shouldThrow<IllegalArgumentException> {
        autoResponse(method.toBuilder().setResponseMarshaller(custom).build())
      }
      error.message shouldContain method.fullMethodName
    }

    test("unexpected handler errors become INTERNAL without exposing the exception message") {
      stove {
        grpcMock {
          mockUnary(TestServiceGrpc.getUnaryMethod()) { error("private failure") }
        }
        grpc {
          channel<TestServiceGrpcKt.TestServiceCoroutineStub> {
            val failure = shouldThrow<StatusException> { unary(testRequest {}) }
            failure.status.code shouldBe Status.Code.INTERNAL
            failure.message shouldNotContain "private failure"
          }
        }
      }
    }

    test("descriptor stubs reject a wrong RPC mode and preserve mid-stream gRPC errors") {
      stove {
        grpcMock {
          shouldThrow<IllegalArgumentException> {
            mockUnary(TestServiceGrpc.getServerStreamMethod()) { item {} }
          }
          mockServerStream(TestServiceGrpc.getServerStreamMethod()) {
            flow {
              emit(item { value = 3 })
              throw Status.ABORTED.asException()
            }
          }
        }
        grpc {
          channel<TestServiceGrpcKt.TestServiceCoroutineStub> {
            val values = mutableListOf<Int>()
            shouldThrow<StatusException> {
              serverStream(testRequest {}).collect { values.add(it.value) }
            }.status.code shouldBe Status.Code.ABORTED
            values shouldBe listOf(3)
          }
        }
      }
    }
  })

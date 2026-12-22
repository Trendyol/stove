package com.trendyol.stove.testing.grpcmock

@DslMarker
@Target(AnnotationTarget.CLASS, AnnotationTarget.TYPEALIAS, AnnotationTarget.TYPE, AnnotationTarget.FUNCTION)
annotation class GrpcMockDsl

/** Receiver for generated services. Keeps RPC names separate from server lifecycle operations. */
@GrpcMockDsl
class GrpcMockServices internal constructor(
  val system: GrpcMockSystem
)

suspend fun GrpcMockSystem.services(block: suspend GrpcMockServices.() -> Unit) {
  GrpcMockServices(this).block()
}

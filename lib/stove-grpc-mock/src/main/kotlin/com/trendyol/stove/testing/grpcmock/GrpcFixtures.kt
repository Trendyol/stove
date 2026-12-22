package com.trendyol.stove.testing.grpcmock

import com.google.protobuf.ByteString
import com.google.protobuf.Descriptors.FieldDescriptor
import com.google.protobuf.Descriptors.FieldDescriptor.JavaType
import com.google.protobuf.Message
import io.grpc.MethodDescriptor
import kotlinx.coroutines.flow.map

/** Populate a fresh protobuf builder before applying test-specific overrides. */
fun <B : Message.Builder> B.autoFill(): B = apply { fillSample(0) }

private const val MAX_DEPTH = 4

private fun Message.Builder.fillSample(depth: Int) {
  for (field in descriptorForType.fields) {
    if (field.containingOneof?.let { hasOneof(it) } == true ||
      (field.javaType == JavaType.MESSAGE && depth >= MAX_DEPTH)
    ) {
      continue
    }
    val value = sampleValue(field, depth)
    if (field.isRepeated) addRepeatedField(field, value) else setField(field, value)
  }
}

private fun Message.Builder.sampleValue(field: FieldDescriptor, depth: Int): Any = when (requireNotNull(field.javaType)) {
  JavaType.STRING -> field.name
  JavaType.BYTE_STRING -> ByteString.copyFromUtf8(field.name)
  JavaType.BOOLEAN -> true
  JavaType.INT -> 1
  JavaType.LONG -> 1L
  JavaType.FLOAT -> 1f
  JavaType.DOUBLE -> 1.0
  JavaType.ENUM -> field.enumType.values.first()
  JavaType.MESSAGE -> newBuilderForField(field).apply { fillSample(depth + 1) }.build()
}

/** Generate a deterministic sample from a protobuf method's response prototype. */
fun <R : Message> autoResponse(method: MethodDescriptor<*, R>): R {
  val prototype = (method.responseMarshaller as? MethodDescriptor.PrototypeMarshaller<R>)?.messagePrototype
  requireNotNull(prototype) { "No full protobuf response prototype for ${method.fullMethodName}" }
  return prototype.javaClass.cast(prototype.newBuilderForType().autoFill().build())
}

suspend fun <R : Message> GrpcMockSystem.mockUnary(method: MethodDescriptor<*, R>): GrpcMockSystem =
  mockUnary(method, response = autoResponse(method))

/** One sample per call, or one per incoming message for bidirectional streams. */
suspend fun <Q : Message, R : Message> GrpcMockSystem.mockAuto(method: MethodDescriptor<Q, R>): GrpcMockSystem {
  val sample = autoResponse(method)
  return when (method.type) {
    MethodDescriptor.MethodType.UNARY -> mockUnary(method, response = sample)
    MethodDescriptor.MethodType.SERVER_STREAMING -> mockServerStream(method, responses = listOf(sample))
    MethodDescriptor.MethodType.CLIENT_STREAMING -> mockClientStream(method, response = sample)
    MethodDescriptor.MethodType.BIDI_STREAMING -> mockTypedBidiStream(method) { requests -> requests.map { sample } }
    else -> error("Unknown RPC type for ${method.fullMethodName}")
  }
}

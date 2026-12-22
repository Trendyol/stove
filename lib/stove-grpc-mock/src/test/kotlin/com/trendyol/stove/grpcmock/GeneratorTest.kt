package com.trendyol.stove.grpcmock

import com.google.protobuf.DescriptorProtos.FileDescriptorProto
import com.google.protobuf.compiler.PluginProtos.CodeGeneratorRequest
import io.kotest.core.spec.style.FunSpec
import io.kotest.matchers.string.shouldContain

class GeneratorTest :
  FunSpec({
    test("case collisions preserve service spelling only within the same Java package") {
      val request = CodeGeneratorRequest.newBuilder()
      fun service(fileName: String, pkg: String, name: String) {
        val file = FileDescriptorProto.newBuilder().setName(fileName)
        file.optionsBuilder.javaPackage = pkg
        file.addServiceBuilder().name = name
        request.addFileToGenerate(fileName).addProtoFile(file)
      }
      service("first.proto", "shared", "Foo")
      service("second.proto", "shared", "foo")
      service("third.proto", "other", "Foo")

      val files = Generator.generate(request.build()).fileList.associate { it.name to it.content }
      files.getValue("shared/FooStove.kt") shouldContain "GrpcMockServices.`Foo`()"
      files.getValue("shared/fooStove.kt") shouldContain "GrpcMockServices.`foo`()"
      files.getValue("other/FooStove.kt") shouldContain "GrpcMockServices.`foo`()"
    }
  })

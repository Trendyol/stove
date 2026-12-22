plugins {
  alias(libs.plugins.protobuf)
}

val compilerRuntime = configurations.create("compilerRuntime")

dependencies {
  api(projects.lib.stove)
  api(libs.io.grpc)
  api(libs.io.grpc.stub)
  api(libs.io.grpc.protobuf)
  api(libs.google.protobuf.util)
  api(libs.caffeine)
  api(libs.kotlinx.core)
  implementation(libs.io.grpc.services)
  implementation(libs.io.grpc.kotlin)

  testImplementation(project(":test-extensions:stove-extensions-kotest"))
  testImplementation(libs.logback.classic)
  testImplementation(libs.kotest.runner.junit6)
  testImplementation(testFixtures(projects.lib.stove))
  testImplementation(projects.lib.stoveGrpc)
  testImplementation(libs.io.grpc.netty)
  testImplementation(libs.google.protobuf.kotlin)

  compilerRuntime("com.google.protobuf:protobuf-java:${libs.versions.google.protobuf.get()}")
}

val compileGenerator = tasks.register<JavaCompile>("compileGenerator") {
  source("src/generator/java")
  classpath = compilerRuntime
  destinationDirectory.set(layout.buildDirectory.dir("classes/generator"))
  options.release.set(17)
}

dependencies {
  testImplementation(files(compileGenerator.flatMap { it.destinationDirectory }))
}

val generatorJar = tasks.register<Jar>("generatorJar") {
  archiveClassifier.set("protoc")
  manifest.attributes("Main-Class" to "com.trendyol.stove.grpcmock.Generator")
  from(compileGenerator)
  from("src/generator/LICENSE-protobuf") { into("META-INF") }
  from(compilerRuntime.map { zipTree(it) }) {
    include("com/google/protobuf/**")
  }
}

publishing.publications.withType<MavenPublication>().configureEach {
  artifact(generatorJar)
}

protobuf {
  protoc {
    artifact = libs.protoc.get().toString()
  }

  plugins {
    create("stove") {
      path = generatorJar.get().archiveFile.get().asFile.absolutePath
    }
    create("grpc").apply {
      artifact = libs.grpc.protoc.gen.java.get().toString()
    }
    create("grpckt").apply {
      artifact = "${libs.grpc.protoc.gen.kotlin.get()}:jdk8@jar"
    }
  }

  generateProtoTasks {
    ofSourceSet("test").forEach { task ->
      task.inputs.file(generatorJar.flatMap { it.archiveFile })
      task.plugins { create("stove") }
    }
    all().forEach { task ->
      task.plugins {
        create("grpc")
        create("grpckt")
      }
      task.builtins {
        create("kotlin")
      }
      // Generate descriptor set for tests
      task.generateDescriptorSet = true
      task.descriptorSetOptions.includeImports = true
    }
  }
}

tasks.named("compileTestKotlin") {
  dependsOn("generateTestProto")
}

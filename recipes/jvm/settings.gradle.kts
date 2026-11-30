@file:Suppress("UnstableApiUsage")

rootProject.name = "jvm-recipes"
pluginManagement {
  includeBuild("../../build-logic")
  includeBuild("../../build-logic/test-conventions")

  repositories {
    gradlePluginPortal()
    mavenCentral()
    maven("https://central.sonatype.com/repository/maven-snapshots")
  }
}
include(
  "kotlin-recipes",
  "kotlin-recipes:ktor-mongo-recipe",
  "kotlin-recipes:ktor-postgres-recipe",
  "kotlin-recipes:spring-showcase",
  "java-recipes",
  "java-recipes:spring-boot-postgres-recipe",
  "java-recipes:quarkus-basic-recipe",
  "java-recipes:micronaut-postgres-recipe",
  "scala-recipes",
  "scala-recipes:spring-boot-basic-recipe",
  "shared",
  "shared:domain",
  "shared:application",
)
apply(from = "../stove-checkout.settings.gradle.kts")

enableFeaturePreview("TYPESAFE_PROJECT_ACCESSORS")
dependencyResolutionManagement {
  repositories {
    mavenCentral()
    maven("https://central.sonatype.com/repository/maven-snapshots") {
      content {
        includeGroup("com.trendyol")
      }
    }
  }

  versionCatalogs {
    create("libs") {
      from(files("../../gradle/libs.versions.toml"))
    }
  }
}

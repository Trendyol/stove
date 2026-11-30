@file:Suppress("UnstableApiUsage")

import dev.aga.gradle.versioncatalogs.Generator.generate
import dev.aga.gradle.versioncatalogs.GeneratorConfig

rootProject.name = "go-showcase"
val stoveVersion = providers.gradleProperty("stoveVersion").getOrElse("0.28.0")
val useMavenLocal = providers.gradleProperty("useMavenLocal").map(String::toBoolean).getOrElse(false)
val usePublishedStove = useMavenLocal || providers.gradleProperty("stoveVersion").isPresent

pluginManagement {
  repositories {
    gradlePluginPortal()
    mavenCentral()
    maven("https://central.sonatype.com/repository/maven-snapshots")
  }
}

plugins {
  id("dev.aga.gradle.version-catalog-generator") version "4.2.3"
}

if (!usePublishedStove) {
  apply(from = "../../../stove-checkout.settings.gradle.kts")
}

dependencyResolutionManagement {
  repositories {
    if (useMavenLocal) {
      mavenLocal()
    }
    mavenCentral()
    maven("https://central.sonatype.com/repository/maven-snapshots") {
      content {
        includeGroup("com.trendyol")
      }
    }
  }

  versionCatalogs {
    create("libs") {
      from(files("../../../../gradle/libs.versions.toml"))
      version("stove", stoveVersion)
    }
    if (usePublishedStove) {
      generate("stoveLibs") {
        from("com.trendyol:stove-bom:$stoveVersion")
        using {
          aliasPrefixGenerator = GeneratorConfig.NO_PREFIX
        }
      }
    }
  }
}

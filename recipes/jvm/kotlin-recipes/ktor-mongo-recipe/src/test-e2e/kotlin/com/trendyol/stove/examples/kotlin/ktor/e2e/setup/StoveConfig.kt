package com.trendyol.stove.examples.kotlin.ktor.e2e.setup

import com.trendyol.stove.dashboard.DashboardSystemOptions
import com.trendyol.stove.dashboard.dashboard
import com.trendyol.stove.dashboard.heapDiagnostics
import com.trendyol.stove.examples.kotlin.ktor.ExampleStoveKtorApp
import com.trendyol.stove.examples.kotlin.ktor.infra.boilerplate.serialization.JacksonConfiguration
import com.trendyol.stove.examples.kotlin.ktor.infra.components.product.persistency.MongoProductRepository.Companion.PRODUCT_COLLECTION
import com.trendyol.stove.extensions.kotest.StoveKotestExtension
import com.trendyol.stove.http.*
import com.trendyol.stove.kafka.*
import com.trendyol.stove.ktor.*
import com.trendyol.stove.mongodb.*
import com.trendyol.stove.serialization.StoveSerde
import com.trendyol.stove.system.PortFinder
import com.trendyol.stove.system.Stove
import com.trendyol.stove.wiremock.*
import io.kotest.core.config.AbstractProjectConfig
import io.ktor.serialization.jackson.*
import org.koin.dsl.module

private const val DATABASE = "stove-kotlin-ktor"

class StoveConfig : AbstractProjectConfig() {
  private val appPort = PortFinder.findAvailablePort()

  override val extensions = listOf(StoveKotestExtension())

  override suspend fun beforeProject() {
    Stove()
      .with {
        dashboard { DashboardSystemOptions(appName = "ktor-mongo-recipe") }
        heapDiagnostics()
        httpClient {
          HttpClientSystemOptions(
            baseUrl = "http://localhost:$appPort",
            contentConverter = JacksonConverter(JacksonConfiguration.default)
          )
        }
        bridge()
        wiremock {
          WireMockSystemOptions(
            port = 0,
            configureExposedConfiguration = { cfg ->
              listOf("external-apis.category.url=${cfg.baseUrl}")
            }
          )
        }
        kafka {
          KafkaSystemOptions(
            serde = StoveSerde.jackson.anyByteArraySerde(JacksonConfiguration.default),
            containerOptions = KafkaContainerOptions(tag = "8.0.3"),
            configureExposedConfiguration = { cfg ->
              listOf(
                "kafka.bootstrapServers=${cfg.bootstrapServers}",
                "kafka.interceptor-classes=${cfg.interceptorClass}"
              )
            }
          )
        }
        mongodb {
          MongodbSystemOptions(
            databaseOptions = DatabaseOptions(DatabaseOptions.DefaultDatabase(DATABASE, collection = PRODUCT_COLLECTION)),
            container = MongoContainerOptions(),
            configureExposedConfiguration = { cfg ->
              listOf(
                "mongo.database=$DATABASE",
                "mongo.uri=${cfg.connectionString}/?retryWrites=true&w=majority"
              )
            }
          )
        }
        ktor(
          runner = { parameters ->
            ExampleStoveKtorApp.run(
              parameters,
              wait = false,
              module {
              }
            )
          },
          withParameters = listOf(
            "server.port=$appPort",
            "server.name=${Thread.currentThread().name}"
          )
        )
      }.run()
  }

  override suspend fun afterProject() {
    Stove.stop()
  }
}

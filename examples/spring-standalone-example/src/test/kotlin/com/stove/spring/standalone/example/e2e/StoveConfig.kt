package com.stove.spring.standalone.example.e2e

import com.trendyol.stove.dashboard.DashboardSystemOptions
import com.trendyol.stove.dashboard.dashboard
import com.trendyol.stove.dashboard.heapDiagnostics
import com.trendyol.stove.extensions.kotest.StoveKotestExtension
import com.trendyol.stove.http.*
import com.trendyol.stove.kafka.*
import com.trendyol.stove.postgres.*
import com.trendyol.stove.serialization.StoveSerde
import com.trendyol.stove.spring.*
import com.trendyol.stove.system.*
import com.trendyol.stove.tracing.tracing
import com.trendyol.stove.wiremock.*
import io.kotest.core.config.AbstractProjectConfig
import io.kotest.core.extensions.Extension
import org.slf4j.*
import stove.spring.standalone.example.infrastructure.ObjectMapperConfig
import stove.spring.standalone.example.run

class StoveConfig : AbstractProjectConfig() {
  private val logger: Logger = LoggerFactory.getLogger("WireMockMonitor")
  private val appPort = PortFinder.findAvailablePort()
  private val managementPort = PortFinder.findAvailablePort()

  init {
    stoveKafkaBridgePortDefault = PortFinder.findAvailablePortAsString()
  }

  override val extensions: List<Extension> = listOf(StoveKotestExtension())

  @Suppress("LongMethod")
  override suspend fun beforeProject(): Unit =
    Stove()
      .with {
        httpClient {
          HttpClientSystemOptions(
            baseUrl = "http://localhost:$appPort"
          )
        }
        postgresql {
          PostgresqlOptions(
            databaseName = "stove",
            configureExposedConfiguration = { cfg ->
              listOf(
                "spring.datasource.url=${cfg.jdbcUrl}",
                "spring.datasource.username=${cfg.username}",
                "spring.datasource.password=${cfg.password}"
              )
            }
          ).migrations {
            register<CreateProductsTableMigration>()
          }
        }
        kafka {
          KafkaSystemOptions(
            useEmbeddedKafka = true,
            topicSuffixes = TopicSuffixes().copy(error = listOf(".error", ".DLT", "dlt")),
            listenPublishedMessagesFromStove = true,
            serde = StoveSerde.jackson.anyByteArraySerde(ObjectMapperConfig.default),
            containerOptions = KafkaContainerOptions(tag = "8.0.3")
          ) {
            listOf(
              "kafka.bootstrapServers=${it.bootstrapServers}",
              "kafka.isSecure=false",
              "kafka.interceptorClasses=${it.interceptorClass}"
            )
          }
        }
        bridge()
        tracing { enableSpanReceiver() }
        dashboard { DashboardSystemOptions(appName = "spring-standalone-example") }
        heapDiagnostics(
          endpoint = "http://127.0.0.1:$managementPort/actuator/heapdump",
          retainedObjects = true
        )
        wiremock {
          WireMockSystemOptions(
            port = 0,
            removeStubAfterRequestMatched = true,
            afterRequest = { e, _ ->
              logger.info(e.request.toString())
            },
            configureExposedConfiguration = { cfg ->
              listOf("http-clients.supplier-http.url=${cfg.baseUrl}")
            }
          )
        }
        springBoot(
          runner = { parameters ->
            run(parameters)
          },
          withParameters = listOf(
            "server.port=$appPort",
            "management.server.port=$managementPort",
            "management.server.address=127.0.0.1",
            "management.endpoints.web.exposure.include=health,heapdump",
            "management.endpoint.heapdump.access=read-only",
            "logging.level.root=info",
            "logging.level.org.springframework.web=info",
            "spring.profiles.active=default",
            "kafka.heartbeatInSeconds=2",
            "kafka.autoCreateTopics=true",
            "kafka.offset=earliest",
            "kafka.secureKafka=false"
          )
        )
      }.run()

  override suspend fun afterProject(): Unit = Stove.stop()
}

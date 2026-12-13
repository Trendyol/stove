package example

import io.ktor.server.application.Application
import io.ktor.server.cio.CIO
import io.ktor.server.engine.embeddedServer
import io.ktor.server.response.respondText
import io.ktor.server.routing.get
import io.ktor.server.routing.routing

fun run(args: Array<String>, wait: Boolean): Application {
  val port = args.single { it.startsWith("--server.port=") }.substringAfter('=').toInt()
  return embeddedServer(CIO, port = port) {
    routing {
      get("/hello") { call.respondText("hello") }
    }
  }.start(wait = wait).application
}

// Build both the aliases and the artifacts from the checkout; no published snapshot is needed.
val checkout = buildscript.sourceFile!!.parentFile.parentFile
val stoveModules = fileTree(checkout) {
  include("lib/*/build.gradle.kts", "starters/*/stove-*/build.gradle.kts", "test-extensions/*/build.gradle.kts")
}.map { it.parentFile }.sortedBy { it.name }

dependencyResolutionManagement.versionCatalogs.create("stoveLibs") {
  for (directory in stoveModules) {
    val alias = directory.name.replace(Regex("-([a-z])")) { it.groupValues[1].uppercase() }
    library(alias, "com.trendyol", directory.name).withoutVersion()
  }
}

includeBuild(checkout) {
  dependencySubstitution {
    for (directory in stoveModules) {
      val path = directory.relativeTo(checkout).invariantSeparatorsPath.replace('/', ':')
      substitute(module("com.trendyol:${directory.name}")).using(project(":$path"))
    }
  }
}

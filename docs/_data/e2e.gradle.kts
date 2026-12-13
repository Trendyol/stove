val e2eSourceSet = sourceSets.create("test-e2e") {
    compileClasspath += sourceSets.main.get().output
    runtimeClasspath += sourceSets.main.get().output
}
configurations[e2eSourceSet.implementationConfigurationName]
    .extendsFrom(configurations.testImplementation.get())
configurations[e2eSourceSet.runtimeOnlyConfigurationName]
    .extendsFrom(configurations.testRuntimeOnly.get())

tasks.register<Test>("e2eTest") {
    testClassesDirs = e2eSourceSet.output.classesDirs
    classpath = e2eSourceSet.runtimeClasspath
    useJUnitPlatform { includeEngines("{engine}") }
}

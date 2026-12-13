// Run from the checkout after mkdocs build, then ./gradlew -p build/wizard e2eTest
const { mkdirSync, readFileSync, writeFileSync } = require('node:fs');
const { dirname, join } = require('node:path');
const wizard = require('./wizard.cjs');

function write(path, text) {
  const file = join('build/wizard', path);
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, text);
}

write('settings.gradle.kts', `
rootProject.name = "wizard"
include("kotest", "junit", "cucumber")
apply(from = "../../recipes/stove-checkout.settings.gradle.kts")
dependencyResolutionManagement {
  repositories { mavenCentral() }
  versionCatalogs { create("libs") { from(files("../../gradle/libs.versions.toml")) } }
}
`);
for (const style of ['kotest', 'junit', 'cucumber']) {
  const app = wizard(`?fw=ktor&test=${style}&pkg=example&sys=sys.http&mk=&obs=&br=0`);
  app.state.stoveVersion = 'local';
  write(`${style}/build.gradle.kts`, `
plugins { kotlin("jvm") version libs.versions.kotlin.get() }
dependencies { implementation(libs.ktor.server.cio) }
${app.renderGradle()}
`);
  write(`${style}/src/main/kotlin/Greeting.kt`, readFileSync(join(__dirname, 'Greeting.kt')));
  const src = `${style}/src/test-e2e`;
  write(`${src}/kotlin/StoveConfig.kt`, app.renderStoveConfig());
  write(`${src}/kotlin/Sample.kt`, app.renderSampleTest());
  if (style === 'kotest') write(`${src}/resources/kotest.properties`, app.renderKotestProps());
  if (style === 'cucumber') {
    write(`${src}/kotlin/CucumberSuite.kt`, app.renderCucumberFile('suite'));
    write(`${src}/resources/junit-platform.properties`, app.renderCucumberFile('properties'));
    write(`${src}/resources/features/application.feature`, app.renderCucumberFile('feature'));
  }
}

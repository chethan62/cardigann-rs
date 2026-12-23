pluginManagement {
    repositories { google(); mavenCentral(); gradlePluginPortal() }
}
dependencyResolutionManagement {
    repositories { google(); mavenCentral() }
}
rootProject.name = "cardigann-stream-sample"
include(":cardigann", ":app")
// The Kotlin wrapper is the library module at the repo's android/ directory.
project(":cardigann").projectDir = file("../../android")

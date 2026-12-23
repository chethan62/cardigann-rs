// Android library module for the Kotlin/JNI wrapper (Cardigann.kt,
// CardigannFlow.kt). Consumed by the sample app; any Android app can depend on
// it the same way (implementation(project(":cardigann"))).
plugins {
    id("com.android.library")
}

android {
    namespace = "org.chethan.cardigann"
    compileSdk = 34
    defaultConfig { minSdk = 26 }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

dependencies {
    // Only CardigannFlow.kt needs coroutines.
    api("org.jetbrains.kotlinx:kotlinx-coroutines-core:1.11.0")
}

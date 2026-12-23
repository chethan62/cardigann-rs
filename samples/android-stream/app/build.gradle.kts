plugins {
    id("com.android.application")
}

android {
    namespace = "org.chethan.cardigann.sample"
    compileSdk = 34

    defaultConfig {
        applicationId = "org.chethan.cardigann.sample"
        minSdk = 26
        targetSdk = 34
        versionCode = 1
        versionName = "1.0"
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    // libcardigann.so goes in src/main/jniLibs/arm64-v8a/ (see build-native.sh).
    sourceSets["main"].jniLibs.srcDirs("src/main/jniLibs")
}

dependencies {
    implementation(project(":cardigann"))
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.11.0")
}

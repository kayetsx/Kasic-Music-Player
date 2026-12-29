import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "app.kasic.android"
    compileSdk = 35
    defaultConfig {
        applicationId = "app.kasic.android"
        minSdk = 26
        targetSdk = 35
        versionCode = 10
        versionName = "0.5.5"
        // karaoke's model runner is native code: only what phones need
        ndk { abiFilters += listOf("arm64-v8a", "armeabi-v7a") }
    }
    compileOptions {
        // NewPipeExtractor uses java.nio APIs older Android lacks
        isCoreLibraryDesugaringEnabled = true
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildFeatures { compose = true }
    packaging { jniLibs.useLegacyPackaging = true } // packed: the download stays small
    // release key: kasic-release.jks + keystore.properties at the repo root, both kept out of git (back them up: updates need the same key)
    val keys = rootProject.file("keystore.properties").takeIf { it.exists() }?.let { f -> Properties().apply { f.inputStream().use { load(it) } } }
    if (keys != null) signingConfigs.create("release") {
        storeFile = file(keys.getProperty("storeFile")); storePassword = keys.getProperty("storePassword")
        keyAlias = keys.getProperty("keyAlias"); keyPassword = keys.getProperty("keyPassword")
    }
    buildTypes {
        release { signingConfig = signingConfigs.findByName("release") }
        debug { ndk { abiFilters += "x86_64" } } // the emulator
    }
}

// The romanizer page and its dictionary, shared with the desktop app. Renamed, because the build unpacks .gz files and the page wants them packed.
val romanizer = tasks.register<Sync>("romanizer") {
    from(rootProject.file("desktop/assets/romanizer")) { into("romanizer"); rename("(.*)\\.gz", "$1.bin") }
    into(layout.buildDirectory.dir("romanizer"))
}
android.sourceSets["main"].assets.srcDir(layout.buildDirectory.dir("romanizer"))
tasks.named("preBuild") { dependsOn(romanizer) }

dependencies {
    coreLibraryDesugaring("com.android.tools:desugar_jdk_libs_nio:2.1.4")
    implementation("com.github.TeamNewPipe:NewPipeExtractor:v0.27.2")
    implementation("com.squareup.okhttp3:okhttp:4.12.0")
    implementation("androidx.javascriptengine:javascriptengine:1.1.1")
    implementation("androidx.media3:media3-exoplayer:1.5.1")
    implementation("androidx.media3:media3-session:1.5.1")
    implementation("com.microsoft.onnxruntime:onnxruntime-android:1.26.0")
    implementation("androidx.activity:activity-compose:1.9.3")
    implementation(platform("androidx.compose:compose-bom:2024.12.01"))
    implementation("androidx.compose.material3:material3")
    implementation("io.coil-kt:coil-compose:2.7.0")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20240303") // the android.jar one is a stub in unit tests
}

kotlin { compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17); optIn.add("androidx.compose.foundation.ExperimentalFoundationApi") } }

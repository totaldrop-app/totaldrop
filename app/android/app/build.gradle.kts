// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

import java.util.Properties

plugins {
    id("com.android.application")
    // The Flutter Gradle Plugin must be applied after the Android and Kotlin Gradle plugins.
    id("dev.flutter.flutter-gradle-plugin")
}

// Release signing. In CI the release AAB is built unsigned
// (TOTALDROP_UNSIGNED_RELEASE=1) with no upload key in Gradle/Cargokit, then
// signed in an isolated jarsigner step (#772). Local release builds can still
// supply ANDROID_UPLOAD_STORE_FILE or android/key.properties (never committed).
// Without either, release builds use the debug key unless
// TOTALDROP_REQUIRE_RELEASE_KEY is set.
val unsignedRelease = System.getenv("TOTALDROP_UNSIGNED_RELEASE") == "1"
val keyProperties = Properties().apply {
    val f = rootProject.file("key.properties")
    if (f.exists()) f.inputStream().use { load(it) }
}
val envStoreFile: String? = System.getenv("ANDROID_UPLOAD_STORE_FILE")
val signingFromEnv = !unsignedRelease && !envStoreFile.isNullOrEmpty()
val hasReleaseKey = !unsignedRelease && (signingFromEnv || keyProperties.getProperty("storeFile") != null)
if (!unsignedRelease && !hasReleaseKey && !System.getenv("TOTALDROP_REQUIRE_RELEASE_KEY").isNullOrEmpty()) {
    throw GradleException("No upload key: set ANDROID_UPLOAD_STORE_FILE or android/key.properties")
}

android {
    namespace = "app.totaldrop.totaldrop"
    compileSdk = 37
    ndkVersion = flutter.ndkVersion

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    defaultConfig {
        applicationId = "app.totaldrop"
        // You can update the following values to match your application needs.
        // For more information, see: https://flutter.dev/to/review-gradle-config.
        // Android 15 and newer: only versions that still get security updates.
        minSdk = 35
        targetSdk = 37
        // Uses the version code from pubspec.yaml. When using split APKs, 1000 * ABI_VERSION
        // is added automatically by Flutter. (https://developer.android.com/studio/build/configure-apk-splits#configure-APK-versions)
        // You can force using the value of versionCode by specifying the `-P force-version-code-ignoring-abi=true`
        // flag during build.
        versionCode = flutter.versionCode
        versionName = flutter.versionName
    }

    signingConfigs {
        if (hasReleaseKey) {
            create("release") {
                if (signingFromEnv) {
                    val password = System.getenv("ANDROID_UPLOAD_PASSWORD")
                    storeFile = file(envStoreFile!!)
                    storePassword = password
                    keyAlias = System.getenv("ANDROID_UPLOAD_ALIAS") ?: "upload"
                    keyPassword = password
                } else {
                    storeFile = file(keyProperties.getProperty("storeFile"))
                    storePassword = keyProperties.getProperty("storePassword")
                    keyAlias = keyProperties.getProperty("keyAlias")
                    keyPassword = keyProperties.getProperty("keyPassword")
                }
            }
        }
    }

    buildTypes {
        release {
            signingConfig = if (unsignedRelease) {
                null
            } else {
                signingConfigs.getByName(if (hasReleaseKey) "release" else "debug")
            }
        }
    }

    // Explicit guard: keep native libraries uncompressed for Android 15+ 16 KB
    // page alignment (#632). Already AGP's default at minSdk = 35, retained so
    // a future minSdk or AGP change cannot silently re-enable compressed jniLibs.
    packaging {
        jniLibs {
            useLegacyPackaging = false
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17
    }
}

flutter {
    source = "../.."
}

dependencies {
    // Camera preview and QR decoding on the Receive screen (#29, ADR 0023):
    // Jetpack CameraX (Apache-2.0, Google AndroidX) and zxing-cpp Android
    // wrapper (Apache-2.0, zxing-cpp maintainers; no Play Services / ML Kit).
    implementation("androidx.camera:camera-core:1.7.0")
    implementation("androidx.camera:camera-camera2:1.7.0")
    implementation("androidx.camera:camera-lifecycle:1.7.0")
    implementation("androidx.camera:camera-view:1.7.0")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.8.7")
    implementation("io.github.zxing-cpp:android:3.2.2")
    // JVM unit tests of the Kotlin code (#260); test only, not shipped.
    testImplementation("junit:junit:4.13.2")
    constraints {
        implementation("com.google.guava:guava:33.7.2-android") {
            because("Fixes GHSA-xxph-c9ww-hj94 in transitive guava 33.3.1-android (#963)")
        }
    }
}

import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    compileSdk = 36
    buildToolsVersion = "35.0.0"
    namespace = "org.commonty.app"
    defaultConfig {
        applicationId = "org.commonty.app"
        minSdk = 28
        targetSdk = 36
        // from tauri.conf.json's version (app/android.nix)
        versionCode = (project.findProperty("commonty.versionCode") as String? ?: "1").toInt()
        versionName = project.findProperty("commonty.versionName") as String? ?: "0.0.0"
    }
    buildTypes {
        // unsigned here: signed offline with the release key (docs/internal/releases.md)
        getByName("release") {
            isMinifyEnabled = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro", "proguard-tauri.pro", "proguard-wry.pro")
        }
        // the release build, debuggable and signed with a key made for the
        // build, for the emulator test (tests/android): the walk starts only
        // in a debuggable build
        create("check") {
            initWith(getByName("release"))
            isDebuggable = true
            signingConfig = signingConfigs.getByName("debug")
            matchingFallbacks += listOf("release")
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    // wry's Logger reads BuildConfig.DEBUG
    buildFeatures {
        buildConfig = true
    }
    packaging {
        // the libraries are compressed, for a download half the size: the
        // installer unpacks them beside the APK, which takes more room there
        jniLibs.useLegacyPackaging = true
    }
    // no Google dependency-info block in the APK
    dependenciesInfo {
        includeInApk = false
        includeInBundle = false
    }
    lint {
        checkReleaseBuilds = false
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_17
    }
}

dependencies {
    implementation(project(":tauri-android"))
    implementation(project(":tauri-plugin-dialog"))
    implementation(project(":tauri-plugin-opener"))
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    // passkeys (Passkeys.kt): Credential Manager, through Google Play services before Android 14
    implementation("androidx.credentials:credentials:1.5.0")
    implementation("androidx.credentials:credentials-play-services-auth:1.5.0")
    // "you have mail" through the phone's push distributor (Push.kt)
    implementation("org.unifiedpush.android:connector:3.3.6")
    // the live change feed's empty wake-up ping (Fcm.kt, docs/design/feed.md)
    implementation("com.google.firebase:firebase-messaging:24.1.2")
    // the person checked before what asks again (Presence.kt)
    implementation("androidx.biometric:biometric:1.4.0")
    // the add-a-device QR code read with the camera, on the phone (Scanner.kt)
    implementation("com.journeyapps:zxing-android-embedded:4.3.0")
}

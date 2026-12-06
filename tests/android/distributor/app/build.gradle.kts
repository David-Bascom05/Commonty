plugins {
    id("com.android.application")
}

android {
    compileSdk = 36
    buildToolsVersion = "35.0.0"
    namespace = "org.commonty.testdistributor"
    defaultConfig {
        applicationId = "org.commonty.testdistributor"
        minSdk = 28
        targetSdk = 36
        versionCode = 1
        versionName = "1"
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    lint {
        checkReleaseBuilds = false
    }
}

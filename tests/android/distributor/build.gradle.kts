// A UnifiedPush distributor for the emulator test only (tests/android/walk.sh):
// it hands the app an address and passes on what the test gives it, as a
// real distributor passes on what its push server received
buildscript {
    repositories {
        google()
        mavenCentral()
    }
    dependencies {
        classpath("com.android.tools.build:gradle:8.13.0")
    }
}

allprojects {
    repositories {
        google()
        mavenCentral()
    }
}

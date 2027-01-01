// What Android does with a VPN like ours (tests/android/vpn.sh): the smallest
// app with one, in a process of its own, as Vpn.kt has it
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

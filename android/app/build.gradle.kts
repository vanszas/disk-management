plugins {
    id("com.android.application") version "8.11.1"
    id("org.jetbrains.kotlin.android") version "2.2.10"
    id("org.jetbrains.kotlin.plugin.compose") version "2.2.10"
}
android {
    namespace = "dev.diskmanagement.mobile"
    compileSdk = 36
    defaultConfig {
        applicationId = "dev.diskmanagement.mobile"
        minSdk = 26
        targetSdk = 36
        versionCode = 2
        versionName = "0.3.1"
        providers.gradleProperty("diskManagementAbi").orNull?.let { ndk.abiFilters.add(it) }
        testInstrumentationRunner = "dev.diskmanagement.mobile.StorageSmoke"
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildFeatures { compose = true }
}
kotlin { compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) } }
dependencies {
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.compose.material3:material3:1.4.0")
}

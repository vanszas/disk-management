import java.io.File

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
        versionCode = 10
        versionName = "0.4.13"
        providers.gradleProperty("diskManagementAbi").orNull?.let { ndk.abiFilters.add(it) }
        testInstrumentationRunner = "dev.diskmanagement.mobile.StorageSmoke"
    }
    signingConfigs {
        val ksPath = System.getenv("ANDROID_KEYSTORE_PATH")
            ?: rootProject.file("release.keystore").absolutePath
        val ksFile = File(ksPath)
        if (ksFile.exists()) {
            create("release") {
                storeFile = ksFile
                storePassword = System.getenv("ANDROID_KEYSTORE_PASSWORD") ?: "diskmgmt2026"
                keyAlias = System.getenv("ANDROID_KEY_ALIAS") ?: "diskmanagement"
                keyPassword = System.getenv("ANDROID_KEY_PASSWORD") ?: "diskmgmt2026"
            }
        }
    }
    buildTypes {
        getByName("release") {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
            signingConfig = signingConfigs.findByName("release") ?: signingConfigs.getByName("debug")
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildFeatures { compose = true }
}
kotlin { compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) } }
dependencies {
    implementation("net.lingala.zip4j:zip4j:2.11.5")
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.compose.material3:material3:1.4.0")
    implementation("androidx.media3:media3-exoplayer:1.5.1")
    implementation("androidx.media3:media3-ui:1.5.1")
    implementation("androidx.work:work-runtime-ktx:2.10.0")
}

val bundleChangelog by tasks.registering(Sync::class) {
    from(rootProject.file("../CHANGELOG.md"))
    into(layout.buildDirectory.dir("generated/changelog"))
}
android.sourceSets["main"].assets.srcDir(layout.buildDirectory.dir("generated/changelog"))
tasks.named("preBuild").configure { dependsOn(bundleChangelog) }

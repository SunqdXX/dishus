import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "org.dishus.app"
    compileSdk = 35

    defaultConfig {
        applicationId = "org.dishus.app"
        minSdk = 28
        targetSdk = 35
        // -Pdishus.versionCode / -Pdishus.versionName: test builds only. Test builds of 1.31 used
        // versionCode 9, so the real 1.31 must use versionCode 10 or higher.
        versionCode = (project.findProperty("dishus.versionCode") as String?)?.toInt() ?: 8
        versionName = (project.findProperty("dishus.versionName") as String?) ?: "0.69"
        // -Pdishus.updateUrl: test builds only, a local fake release list (plain http through
        // adb reverse). Empty in real builds: GitHub over https, cleartext off.
        val updateUrl = (project.findProperty("dishus.updateUrl") as String?) ?: ""
        buildConfigField("String", "UPDATE_URL", "\"$updateUrl\"")
        manifestPlaceholders["cleartext"] = if (updateUrl.isEmpty()) "false" else "true"
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
    }

    // Release signing: the key lives outside the repo. Point DISHUS_KEYSTORE_PROPERTIES at a file
    // with storeFile / storePassword / keyAlias / keyPassword. Without it, release is unsigned.
    val signing = System.getenv("DISHUS_KEYSTORE_PROPERTIES")?.let { path ->
        Properties().apply { file(path).inputStream().use { load(it) } }
    }
    signingConfigs {
        if (signing != null) create("release") {
            storeFile = file(signing.getProperty("storeFile"))
            storePassword = signing.getProperty("storePassword")
            keyAlias = signing.getProperty("keyAlias")
            keyPassword = signing.getProperty("keyPassword")
        }
    }

    buildTypes {
        release {
            if (signing != null) signingConfig = signingConfigs.getByName("release")
            // -Pdishus.idSuffix=.test installs a release build next to an existing install
            (project.findProperty("dishus.idSuffix") as String?)?.let { applicationIdSuffix = it }
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions { jvmTarget = "17" }
    buildFeatures { compose = true; buildConfig = true }
    packaging {
        jniLibs { useLegacyPackaging = false }
        // jsch and bcprov both ship these OSGi manifests; Android doesn't use it.
        resources { excludes += "META-INF/versions/*/OSGI-INF/MANIFEST.MF" }
    }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2024.12.01")
    implementation(composeBom)
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-core")
    implementation("androidx.activity:activity-compose:1.9.3")
    implementation("androidx.fragment:fragment-ktx:1.8.5")
    implementation("androidx.lifecycle:lifecycle-process:2.8.7")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.7")
    implementation("androidx.biometric:biometric:1.1.0")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
    // UniFFI's Kotlin bindings call into the Rust core through JNA.
    implementation("net.java.dev.jna:jna:5.15.0@aar")
    // SSH client for the terminal mode.
    implementation("com.github.mwiede:jsch:0.2.20")
    // JSch needs Bouncy Castle for ed25519/ed448 on Android (no JDK EdDSA there).
    implementation("org.bouncycastle:bcprov-jdk18on:1.87")
    // QR scanning (camera permission is requested only when the user taps "Scan").
    implementation("com.journeyapps:zxing-android-embedded:4.3.0")
    testImplementation("junit:junit:4.13.2")
}

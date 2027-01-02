import java.util.Properties

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.kotlin.serialization)
}

val signingProps = Properties().apply {
    val propsFile = rootProject.file("signing.properties")
    if (propsFile.isFile) {
        propsFile.inputStream().use(::load)
    }
}

fun signingValue(envName: String, propName: String): String? {
    return System.getenv(envName)?.trim()?.takeIf { it.isNotEmpty() }
        ?: signingProps.getProperty(propName)?.trim()?.takeIf { it.isNotEmpty() }
}

val configuredAbis: List<String> = (findProperty("ccccAndroidAbis") as? String)
    ?.split(",")
    ?.map { it.trim() }
    ?.filter { it.isNotEmpty() }
    ?.ifEmpty { listOf("arm64-v8a", "x86_64") }
    ?: listOf("arm64-v8a", "x86_64")

val configuredVersionName: String = (findProperty("ccccVersionName") as? String)
    ?.trim()
    ?.takeIf { it.isNotEmpty() }
    ?: "0.1.0"

val configuredVersionCode: Int = (findProperty("ccccVersionCode") as? String)
    ?.trim()
    ?.toIntOrNull()
    ?: 1

val releaseStorePath = signingValue("CCCC_ANDROID_KEYSTORE_FILE", "storeFile")
val releaseStorePassword = signingValue("CCCC_ANDROID_KEYSTORE_PASSWORD", "storePassword")
val releaseKeyAlias = signingValue("CCCC_ANDROID_KEY_ALIAS", "keyAlias")
val releaseKeyPassword = signingValue("CCCC_ANDROID_KEY_PASSWORD", "keyPassword")
val hasReleaseSigning = !releaseStorePath.isNullOrBlank() &&
    !releaseStorePassword.isNullOrBlank() &&
    !releaseKeyAlias.isNullOrBlank() &&
    !releaseKeyPassword.isNullOrBlank() &&
    file(releaseStorePath).isFile

android {
    namespace = "io.cccc.companion"
    compileSdk = 35

    defaultConfig {
        applicationId = "io.cccc.companion"
        minSdk = 26
        targetSdk = 35
        versionCode = configuredVersionCode
        versionName = configuredVersionName

        ndk {
            abiFilters.clear()
            abiFilters.addAll(configuredAbis)
        }

        vectorDrawables {
            useSupportLibrary = true
        }
    }

    if (hasReleaseSigning) {
        signingConfigs {
            create("release") {
                storeFile = file(releaseStorePath!!)
                storePassword = releaseStorePassword
                keyAlias = releaseKeyAlias
                keyPassword = releaseKeyPassword
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
            if (hasReleaseSigning) {
                signingConfig = signingConfigs.getByName("release")
            }
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    sourceSets {
        getByName("main") {
            // 直接引用主仓库 #23 crates/cccc-client-core 生成的 UniFFI Kotlin 绑定，保持单源真值
            val uniffiKotlinDir = rootProject.file("../../crates/cccc-client-core/bindings/kotlin")
            if (uniffiKotlinDir.exists()) {
                kotlin.srcDir(uniffiKotlinDir)
            }
        }
    }

    packaging {
        resources {
            excludes += "/META-INF/{AL2.0,LGPL2.1}"
        }
    }
}

dependencies {
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.lifecycle.runtime.ktx)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.lifecycle.viewmodel.compose)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.navigation.compose)
    implementation(libs.androidx.biometric)

    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.compose.ui)
    implementation(libs.androidx.compose.ui.graphics)
    implementation(libs.androidx.compose.ui.tooling.preview)
    implementation(libs.androidx.compose.material3)
    implementation(libs.androidx.compose.material.icons.extended)
    implementation(libs.androidx.compose.animation)
    debugImplementation(libs.androidx.compose.ui.tooling)

    implementation(libs.androidx.glance.appwidget)
    implementation(libs.androidx.glance.material3)

    implementation(libs.androidx.camera.core)
    implementation(libs.androidx.camera.camera2)
    implementation(libs.androidx.camera.lifecycle)
    implementation(libs.androidx.camera.view)
    implementation(libs.zxing.core)

    implementation(libs.okhttp)
    implementation("${libs.jna.android.get()}@aar")
    implementation(libs.kotlinx.serialization.json)
    implementation(libs.kotlinx.coroutines.android)

    testImplementation(libs.junit)
    testImplementation(libs.jna.android)
    testImplementation(libs.kotlinx.coroutines.test)
}

import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

val releaseTaskRequested = gradle.startParameter.taskNames.any {
    it.contains("Release", ignoreCase = true)
}

android {
    namespace = "com.kuberbassi.controlon"
    compileSdk = 36
    buildFeatures {
        buildConfig = true
    }

    defaultConfig {
        applicationId = "com.kuberbassi.controlon.next"
        minSdk = 28
        targetSdk = 36
        versionCode = 2000013
        versionName = "2.0.13"
        buildConfigField("String", "GITHUB_REPOSITORY", "\"kuberbassi/controlon\"")
    }

    signingConfigs {
        create("release") {
            val signingFile = rootProject.file("keystore.properties")
            if (signingFile.exists()) {
                val values = Properties().apply { signingFile.inputStream().use { load(it) } }
                val requiredKeys = listOf("storeFile", "storePassword", "keyAlias", "keyPassword")
                val missingKeys = requiredKeys.filter { values.getProperty(it).isNullOrBlank() }
                if (releaseTaskRequested && missingKeys.isNotEmpty()) {
                    throw GradleException(
                        "Release signing config android/keystore.properties is missing: ${missingKeys.joinToString(", ")}"
                    )
                }
                if (missingKeys.isEmpty()) {
                    val ksFile = rootProject.file(values.getProperty("storeFile"))
                    if (releaseTaskRequested && !ksFile.exists()) {
                        throw GradleException("Release keystore file not found: ${ksFile.absolutePath}")
                    }
                    storeFile = ksFile
                    storePassword = values.getProperty("storePassword")
                    keyAlias = values.getProperty("keyAlias")
                    keyPassword = values.getProperty("keyPassword")
                }
            } else if (releaseTaskRequested) {
                throw GradleException(
                    "Release signing is not configured. Provide ANDROID_KEYSTORE_BASE64, ANDROID_KEYSTORE_PASSWORD, ANDROID_KEY_ALIAS, ANDROID_KEY_PASSWORD secrets (or android/keystore.properties)."
                )
            }
        }
    }

    buildTypes {
        getByName("release") {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = signingConfigs.getByName("release")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_21
        targetCompatibility = JavaVersion.VERSION_21
    }
    kotlinOptions { jvmTarget = "21" }
}

dependencies {
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("androidx.work:work-runtime-ktx:2.10.1")
    implementation("com.google.android.material:material:1.14.0")
    implementation("com.google.android.gms:play-services-code-scanner:16.1.0")
    testImplementation("junit:junit:4.13.2")
}

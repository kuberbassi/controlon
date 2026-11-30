import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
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
        versionCode = 1
        versionName = "2.0.0"
        buildConfigField("String", "GITHUB_REPOSITORY", "\"kuberbassi/controlon\"")
    }

    signingConfigs {
        create("release") {
            val signingFile = rootProject.file("keystore.properties")
            if (signingFile.exists()) {
                val values = Properties().apply { signingFile.inputStream().use { load(it) } }
                storeFile = rootProject.file(values.getProperty("storeFile"))
                storePassword = values.getProperty("storePassword")
                keyAlias = values.getProperty("keyAlias")
                keyPassword = values.getProperty("keyPassword")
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
    implementation("com.google.android.material:material:1.14.0")
    implementation("com.google.android.gms:play-services-code-scanner:16.1.0")
}


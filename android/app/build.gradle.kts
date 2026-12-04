import java.io.File
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

// The app's version follows the main crate's Cargo.toml, so a release tag matches both.
val cargoVersion: String = File(rootDir, "../Cargo.toml").readLines()
    .first { it.startsWith("version") }
    .substringAfter('"').substringBefore('"')
val (major, minor, patch) = cargoVersion.split('.').map { it.takeWhile(Char::isDigit).toInt() }

// Which ABIs to build: phones (64- and 32-bit ARM) and x86_64 for emulators and
// Chromebooks. For a quicker local build use e.g. -Pantimony.abis=arm64-v8a
val abis: List<String> = (findProperty("antimony.abis") as String?)
    ?.split(',')?.map(String::trim)?.filter(String::isNotEmpty)
    ?: listOf("arm64-v8a", "armeabi-v7a", "x86_64")

val rustJniLibs = layout.buildDirectory.dir("rustJniLibs")

android {
    namespace = "app.antimony"
    compileSdk = 36

    defaultConfig {
        applicationId = "app.antimony"
        minSdk = 24
        targetSdk = 36
        versionCode = major * 10000 + minor * 100 + patch
        versionName = cargoVersion
    }

    // Release signing comes from the environment (see .github/workflows/release.yml).
    // Without it, release builds are signed with the debug key so they still install.
    val keystore = System.getenv("ANDROID_KEYSTORE")
    signingConfigs {
        if (!keystore.isNullOrEmpty()) {
            create("release") {
                storeFile = file(keystore)
                storePassword = System.getenv("ANDROID_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("ANDROID_KEY_ALIAS")
                keyPassword = System.getenv("ANDROID_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = signingConfigs.findByName("release") ?: signingConfigs.getByName("debug")
        }
    }

    // One APK per ABI (the bundled Python and ffmpeg are large), plus one for all.
    splits {
        abi {
            isEnable = true
            reset()
            include(*abis.toTypedArray())
            isUniversalApk = abis.size > 1
        }
    }

    // youtubedl-android runs its bundled Python and ffmpeg from the native library
    // folder, so those files must be extracted on install.
    packaging {
        jniLibs.useLegacyPackaging = true
    }

    sourceSets["main"].jniLibs.srcDir(rustJniLibs)

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildFeatures {
        compose = true
        buildConfig = true
    }
    testOptions {
        unitTests.isIncludeAndroidResources = true
    }
}

kotlin {
    compilerOptions { jvmTarget.set(JvmTarget.JVM_17) }
}

// The antimony library (settings, presets, yt-dlp arguments, progress parsing) compiled
// for Android through cargo-ndk: https://github.com/bbqsrc/cargo-ndk
val buildRust by tasks.registering(Exec::class) {
    val profile = (findProperty("antimony.rustProfile") as String?) ?: "release"
    workingDir = File(rootDir, "rust")
    val cmd = mutableListOf("cargo", "ndk", "--platform", "24")
    abis.forEach { cmd += listOf("-t", it) }
    cmd += listOf("-o", rustJniLibs.get().asFile.absolutePath, "build", "--locked")
    if (profile == "release") cmd += "--release"
    commandLine(cmd)
    inputs.dir(File(rootDir, "../src"))
    inputs.dir(File(rootDir, "rust/src"))
    inputs.files(File(rootDir, "../Cargo.toml"), File(rootDir, "rust/Cargo.toml"), File(rootDir, "rust/Cargo.lock"))
    outputs.dir(rustJniLibs)
}
tasks.named("preBuild") { dependsOn(buildRust) }

// The JVM tests (app/src/test, Robolectric) load the same library built for this computer.
val rustHostDir = File(rootDir, "rust/target/debug")
val buildRustHost by tasks.registering(Exec::class) {
    workingDir = File(rootDir, "rust")
    commandLine("cargo", "build", "--locked")
    inputs.dir(File(rootDir, "../src"))
    inputs.dir(File(rootDir, "rust/src"))
    outputs.dir(rustHostDir)
}
tasks.withType<Test>().configureEach {
    dependsOn(buildRustHost)
    systemProperty("java.library.path", rustHostDir.path)
    // Where ScreensTest saves pictures of each screen, to look at.
    systemProperty("antimony.screenshots", layout.buildDirectory.dir("screenshots").get().asFile.path)
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2025.11.01")
    implementation(composeBom)
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-tooling-preview")
    debugImplementation("androidx.compose.ui:ui-tooling")
    implementation("androidx.activity:activity-compose:1.11.0")
    implementation("androidx.core:core-ktx:1.17.0")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.9.4")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.9.4")

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.robolectric:robolectric:4.16")
    testImplementation("androidx.compose.ui:ui-test-junit4")
    debugImplementation("androidx.compose.ui:ui-test-manifest")

    // yt-dlp with its own Python, plus ffmpeg, packaged for Android.
    // https://github.com/JunkFood02/youtubedl-android
    val ytdl = "0.18.1"
    implementation("io.github.junkfood02.youtubedl-android:library:$ytdl")
    implementation("io.github.junkfood02.youtubedl-android:ffmpeg:$ytdl")
}

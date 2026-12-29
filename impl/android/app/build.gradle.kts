// The app module. Two Rust steps run before Kotlin compiles: `cargo ndk` builds
// `libligature_android.so` for each ABI into app/build/rustJniLibs, and
// `uniffi-bindgen` generates the Kotlin bindings from the arm64 library into
// app/build/generated/uniffi. Both are plain Exec tasks so nothing but cargo,
// cargo-ndk and the NDK is needed (milestone 2, LP-78).

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
    alias(libs.plugins.kotlin.compose)
    jacoco
}

val cargo: String = (project.findProperty("rust.cargo") as String?) ?: "cargo"
val rustAbis = listOf("arm64-v8a", "x86_64")
val rustJniLibs = layout.buildDirectory.dir("rustJniLibs")
val uniffiOut = layout.buildDirectory.dir("generated/uniffi")
val cargoManifest = rootProject.file("../Cargo.toml")

// The app's version is the workspace version under [workspace.package] in
// impl/Cargo.toml, shared with every crate (LP-85); the version code is
// derived from it, so each release increments it.
val workspaceVersion: String = cargoManifest.useLines { lines ->
    lines.dropWhile { it.trim() != "[workspace.package]" }
        .firstNotNullOf { Regex("^version\\s*=\\s*\"([^\"]+)\"").find(it)?.groupValues?.get(1) }
}
// major.minor.patch and a stage: 0 for -alpha, 1 for -beta, 2 for -rc, 9 for
// a release, so 0.1.1-alpha installs before 0.1.1 and both before 0.1.2.
val workspaceVersionCode: Int = run {
    val (major, minor, patch) = workspaceVersion.substringBefore('-').split('.').map { it.toInt() }
    val stage = when (workspaceVersion.substringAfter('-', "").substringBefore('.')) {
        "" -> 9
        "alpha" -> 0
        "beta" -> 1
        "rc" -> 2
        else -> 3
    }
    major * 1_000_000 + minor * 10_000 + patch * 10 + stage
}

// The release signing key, from the environment when the release workflow (or
// a developer) supplies one; otherwise the release APK is unsigned.
val releaseKeystore: String? = System.getenv("LIGATURE_ANDROID_KEYSTORE")

android {
    namespace = "org.ligatureprotocol.android"
    compileSdk = 36
    ndkVersion = "27.2.12479018"

    defaultConfig {
        applicationId = "org.ligatureprotocol.android"
        minSdk = 29
        targetSdk = 35
        versionCode = workspaceVersionCode
        versionName = workspaceVersion
        ndk {
            abiFilters += rustAbis
        }
    }

    signingConfigs {
        if (releaseKeystore != null) {
            create("release") {
                storeFile = file(releaseKeystore)
                storePassword = System.getenv("LIGATURE_ANDROID_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("LIGATURE_ANDROID_KEY_ALIAS")
                keyPassword = System.getenv("LIGATURE_ANDROID_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        debug {
            // The JVM unit tests record coverage (LP-163); `kotlinCoverage`
            // reports it.
            enableUnitTestCoverage = true
        }
        release {
            // Signed with the keystore LIGATURE_ANDROID_KEYSTORE names (the release
            // workflow), otherwise unsigned: sign afterwards with apksigner and
            // either a debug key or the ROM's platform key (README.md).
            signingConfig = signingConfigs.findByName("release")
            isMinifyEnabled = false
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    testOptions {
        // The JVM tests run against android.jar's stubs; a stub returns its
        // type's default rather than throwing, for code that touches one in
        // passing (a log line).
        unitTests.isReturnDefaultValues = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    sourceSets {
        getByName("main") {
            jniLibs.srcDir(rustJniLibs)
            kotlin.srcDir(uniffiOut)
        }
    }

    packaging {
        jniLibs {
            // One copy of the Rust library per ABI, uncompressed for direct mapping.
            useLegacyPackaging = false
        }
    }
}

kotlin {
    // Target 17 bytecode from whatever JDK runs Gradle (17 or newer), no toolchain download.
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
    }
}

// Builds the Rust library for every ABI. Release profile always: a debug
// build of the QUIC and crypto stack is slow on a phone and three times the size.
val cargoNdk by tasks.registering(Exec::class) {
    group = "rust"
    description = "Cross-builds libligature_android.so with cargo ndk"
    workingDir = projectDir
    inputs.files(cargoManifest, rootProject.file("../Cargo.lock"))
    inputs.dir(rootProject.file("../crates"))
    outputs.dir(rustJniLibs)
    doFirst {
        environment("ANDROID_NDK_HOME", android.ndkDirectory.absolutePath)
    }
    commandLine(
        listOf(cargo, "ndk", "--manifest-path", cargoManifest.absolutePath) +
            rustAbis.flatMap { listOf("-t", it) } +
            listOf("-o", rustJniLibs.get().asFile.absolutePath, "build", "-p", "ligature-android", "--release", "--locked"),
    )
}

// Generates the Kotlin bindings from the compiled arm64 library (uniffi reads
// the metadata from the ELF file; it does not load it).
val uniffiBindings by tasks.registering(Exec::class) {
    group = "rust"
    description = "Generates the Kotlin bindings with uniffi-bindgen"
    dependsOn(cargoNdk)
    workingDir = projectDir
    inputs.dir(rustJniLibs)
    outputs.dir(uniffiOut)
    commandLine(
        cargo, "run", "--locked", "--manifest-path", cargoManifest.absolutePath,
        "-p", "ligature-android", "--features", "bindgen", "--bin", "uniffi-bindgen", "--",
        "generate", "--library", rustJniLibs.get().file("arm64-v8a/libligature_android.so").asFile.absolutePath,
        "--language", "kotlin", "--no-format", "--out-dir", uniffiOut.get().asFile.absolutePath,
    )
}

tasks.named("preBuild") {
    dependsOn(uniffiBindings)
}

dependencies {
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.foundation)
    implementation(libs.compose.material3)
    implementation(libs.kotlinx.coroutines.android)
    implementation("${libs.jna.get()}@aar")
    implementation(libs.zxing.core)
    testImplementation(libs.junit)
}

// Line coverage of the app's own Kotlin by the JVM unit tests, as XML and HTML
// under build/reports/coverage/kotlin: the generated UniFFI bindings and the
// classes Compose generates are left out, since they are not the app's code.
val kotlinCoverage by tasks.registering(JacocoReport::class) {
    group = "verification"
    description = "Reports the JVM unit tests' coverage of the app's Kotlin"
    dependsOn("testDebugUnitTest")
    classDirectories.setFrom(
        fileTree(layout.buildDirectory.dir("tmp/kotlin-classes/debug")) {
            include("org/ligatureprotocol/android/**")
            exclude("**/ComposableSingletons*")
        },
    )
    sourceDirectories.setFrom(files("src/main/kotlin"))
    executionData.setFrom(
        fileTree(layout.buildDirectory) { include("outputs/unit_test_code_coverage/debugUnitTest/*.exec") },
    )
    reports {
        xml.required.set(true)
        html.required.set(true)
        html.outputLocation.set(layout.buildDirectory.dir("reports/coverage/kotlin"))
        xml.outputLocation.set(layout.buildDirectory.file("reports/coverage/kotlin/report.xml"))
    }
}

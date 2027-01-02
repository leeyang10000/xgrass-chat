import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

fun envOrNull(name: String): String? =
    System.getenv(name)?.trim()?.takeIf { it.isNotEmpty() }

fun envOr(name: String, fallback: String): String = envOrNull(name) ?: fallback

fun gradleString(value: String): String {
    require(!value.contains('\\') && !value.contains('"')) { "invalid build config value: $value" }
    return "\"$value\""
}

val productionServerUrl = envOr("XGRASS_SERVER_URL", "https://chat-server.example.com")
val relayWebOrigin = envOr("XGRASS_RELAY_WEB_ORIGIN", "https://chat.example.com")
val relayNodeHost = envOr("XGRASS_NODE_DOMAIN_SUFFIX", "chat-nodes.example.com")
val xgrassNoNative = (project.findProperty("xgrassNoNative")?.toString() ?: "false").toBoolean()
val xgrassNdkVersion = "28.2.13676358"

fun findAndroidSdkDir(): File? {
    System.getenv("ANDROID_HOME")?.trim()?.takeIf { it.isNotEmpty() }?.let { return File(it) }
    System.getenv("ANDROID_SDK_ROOT")?.trim()?.takeIf { it.isNotEmpty() }?.let { return File(it) }
    val props = rootProject.file("local.properties")
    if (props.isFile) {
        val p = Properties()
        props.inputStream().use { p.load(it) }
        p.getProperty("sdk.dir")?.trim()?.takeIf { it.isNotEmpty() }?.let { return File(it) }
    }
    val userHome = System.getProperty("user.home")
    val local = File(userHome, "AppData/Local/Android/Sdk")
    if (local.isDirectory) return local
    return null
}

// Rust embedded node (libxgrass_android.so) for the two delivered ABIs.
// Builds into build/generated (never source dirs, never a separate Cargo target dir).
fun registerCargoNdkTask(variant: String, release: Boolean) = tasks.register<Exec>("cargoBuild${variant.replaceFirstChar { it.uppercase() }}Native") {
    val repoRootDir = rootProject.projectDir.parentFile
    val outDir = layout.buildDirectory.dir("generated/xgrassJniLibs/$variant/jniLibs")
    val sdkDir = findAndroidSdkDir()
    val ndkDir = sdkDir?.let { File(it, "ndk/$xgrassNdkVersion") }
    workingDir(repoRootDir)
    onlyIf { !xgrassNoNative }
    outputs.dir(outDir)
    inputs.files(
        repoRootDir.resolve("Cargo.toml"),
        repoRootDir.resolve("Cargo.lock"),
    )
    inputs.files(
        fileTree(repoRootDir.resolve("crates")) {
            include("**/*.rs", "**/Cargo.toml")
            exclude("**/target/**")
        },
    )
    inputs.property("release", release)
    inputs.property("abis", "arm64-v8a,x86_64")
    if (ndkDir != null) environment("ANDROID_NDK_HOME", ndkDir.absolutePath)
    val cargoExe = System.getenv("CARGO")?.takeIf { it.isNotBlank() } ?: "cargo"
    val args = mutableListOf(
        cargoExe, "ndk",
        "-t", "arm64-v8a",
        "-t", "x86_64",
        "-p", "26",
        "-o", outDir.get().asFile.absolutePath,
        "build",
    )
    if (release) args += "--release"
    args += listOf("--locked", "-p", "xgrass-android", "--lib")
    commandLine(args)
    doFirst {
        if (ndkDir == null || !ndkDir.isDirectory) {
            throw GradleException("Android NDK $xgrassNdkVersion not found (SDK: ${sdkDir?.absolutePath ?: "unset"}); set ANDROID_HOME and install NDK $xgrassNdkVersion.")
        }
        outDir.get().asFile.deleteRecursively()
        outDir.get().asFile.mkdirs()
    }
}

val debugNativeTask = registerCargoNdkTask("debug", release = false)
val releaseNativeTask = registerCargoNdkTask("release", release = true)

android {
    namespace = "com.xgrass.chat"
    compileSdk = 37

    defaultConfig {
        applicationId = "com.xgrass.chat"
        minSdk = 26
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    signingConfigs {
        create("release") {
            val storePath = envOrNull("ANDROID_KEYSTORE_FILE")
            if (storePath != null) {
                storeFile = file(storePath)
                storePassword = envOrNull("ANDROID_KEYSTORE_PASSWORD")
                    ?: error("ANDROID_KEYSTORE_PASSWORD is required when ANDROID_KEYSTORE_FILE is set")
                keyAlias = envOrNull("ANDROID_KEY_ALIAS")
                    ?: error("ANDROID_KEY_ALIAS is required when ANDROID_KEYSTORE_FILE is set")
                keyPassword = envOrNull("ANDROID_KEY_PASSWORD") ?: storePassword
            }
        }
    }

    buildTypes {
        debug {
            isMinifyEnabled = false
            buildConfigField("String", "DEFAULT_SERVER_URL", "\"http://127.0.0.1:3100\"")
            buildConfigField("String", "PRODUCTION_SERVER_URL", gradleString(productionServerUrl))
            buildConfigField("boolean", "SERVER_OVERRIDE_ALLOWED", "true")
            buildConfigField("String", "RELAY_WEB_ORIGIN", gradleString(relayWebOrigin))
            buildConfigField("String", "RELAY_NODE_HOST", gradleString(relayNodeHost))
        }
        release {
            isMinifyEnabled = false
            buildConfigField("String", "DEFAULT_SERVER_URL", gradleString(productionServerUrl))
            buildConfigField("String", "PRODUCTION_SERVER_URL", gradleString(productionServerUrl))
            buildConfigField("boolean", "SERVER_OVERRIDE_ALLOWED", "false")
            buildConfigField("String", "RELAY_WEB_ORIGIN", gradleString(relayWebOrigin))
            buildConfigField("String", "RELAY_NODE_HOST", gradleString(relayNodeHost))
            // Installable APK without extra CI secrets: debug keystore.
            // Production uploads set ANDROID_KEYSTORE_FILE (+ password/alias).
            signingConfig = if (envOrNull("ANDROID_KEYSTORE_FILE") != null) {
                signingConfigs.getByName("release")
            } else {
                signingConfigs.getByName("debug")
            }
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
        }
    }

    buildFeatures {
        compose = true
        buildConfig = true
        aidl = true
    }

    sourceSets {
        getByName("debug") {
            jniLibs.srcDir(layout.buildDirectory.get().asFile.resolve("generated/xgrassJniLibs/debug/jniLibs"))
        }
        getByName("release") {
            jniLibs.srcDir(layout.buildDirectory.get().asFile.resolve("generated/xgrassJniLibs/release/jniLibs"))
        }
        getByName("test") {
            resources.srcDir(rootProject.file("../contracts/v1"))
            resources.srcDir(rootProject.file("../contracts/android-bridge/v1"))
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    testOptions {
        unitTests.isReturnDefaultValues = true
    }

    packaging {
        resources {
            excludes += setOf(
                "META-INF/DEPENDENCIES",
                "META-INF/AL2.0",
                "META-INF/LGPL2.1",
                "META-INF/INDEX.LIST",
                "META-INF/*.kotlin_module",
            )
        }
    }

    lint {
        abortOnError = true
        checkReleaseBuilds = false
    }
}

afterEvaluate {
    tasks.matching { it.name == "mergeDebugJniLibFolders" || it.name == "mergeDebugNativeLibs" || it.name == "stripDebugDebugSymbols" }
        .configureEach { dependsOn(debugNativeTask) }
    tasks.matching { it.name == "mergeReleaseJniLibFolders" || it.name == "mergeReleaseNativeLibs" || it.name == "stripReleaseDebugSymbols" }
        .configureEach { dependsOn(releaseNativeTask) }
}

kotlin {
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
    }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2025.10.00")
    implementation(composeBom)
    implementation("androidx.activity:activity-compose:1.11.0")
    implementation("androidx.core:core-ktx:1.19.1")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.10.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.10.0")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-graphics")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")
    debugImplementation("androidx.compose.ui:ui-tooling")
    debugImplementation("androidx.compose.ui:ui-test-manifest")
    androidTestImplementation(composeBom)
    androidTestImplementation("androidx.compose.ui:ui-test-junit4")
    androidTestImplementation("androidx.test.ext:junit:1.2.1")
    androidTestImplementation("androidx.test:runner:1.6.2")

    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")
    implementation("com.squareup.okhttp3:okhttp:4.12.0")
    implementation("com.google.code.gson:gson:2.11.0")
    // Bundled offline Chinese/Latin OCR model; only used after the holder
    // separately enables on-device text recognition for a timed grant.
    implementation("com.google.mlkit:text-recognition-chinese:16.0.1")
    // Shizuku API is Apache-2.0; used only as an optional background-screen channel.
    implementation("dev.rikka.shizuku:api:13.1.5")
    implementation("dev.rikka.shizuku:provider:13.1.5")
    // Local wireless debugging: TLS 1.3 pairing (SPAKE2) then TLS-wrapped ADB.
    // Pairing codes stay in RAM and are never written to logs or disk.
    implementation("com.squareup.okhttp3:okhttp-tls:4.12.0")
    implementation("io.github.dinbtechit:spake2-boringssl:0.1.0")
    implementation("androidx.security:security-crypto:1.1.0-alpha06")
    implementation("androidx.webkit:webkit:1.12.1")
    // Maintained Android WebRTC distribution used by Live Realtime / gateway.
    // Apache-2.0; ships arm64-v8a and x86_64 with 16 KB page ELF alignment.
    implementation("io.github.webrtc-sdk:android:125.6422.06")

    implementation("io.noties.markwon:core:4.6.2")
    implementation("io.noties.markwon:image:4.6.2")
    implementation("io.noties.markwon:ext-tables:4.6.2")
    implementation("io.noties.markwon:ext-strikethrough:4.6.2")
    implementation("io.noties.markwon:ext-tasklist:4.6.2")
    implementation("com.caverock:androidsvg-aar:1.4")

    implementation("androidx.media3:media3-exoplayer:1.4.1")
    implementation("androidx.media3:media3-exoplayer-hls:1.4.1")
    implementation("androidx.media3:media3-ui:1.4.1")
    implementation("androidx.media3:media3-datasource-okhttp:1.4.1")

    implementation("com.tom-roush:pdfbox-android:2.0.27.0")

    testImplementation("junit:junit:4.13.2")
    testImplementation("com.squareup.okhttp3:mockwebserver:4.12.0")
    testImplementation("org.jetbrains.kotlinx:kotlinx-coroutines-test:1.10.2")
}

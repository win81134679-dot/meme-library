import java.util.Properties

plugins {
  alias(libs.plugins.android.application)
  alias(libs.plugins.compose.compiler)
  alias(libs.plugins.serialization)
  alias(libs.plugins.ksp)
  alias(libs.plugins.roborazzi)
}

// The version lives in <repo>/VERSION, shared with the desktop build (tools/bump_version.py changes it).
// versionCode = major*1_000_000 + minor*1_000 + patch, the same formula as bump_version.py; it must only grow.
val appVersion: String = rootDir.resolve("../VERSION").readText().trim()
val appVersionCode: Int = appVersion.split(".").map(String::toInt).let { (major, minor, patch) ->
  require(minor < 1000 && patch < 1000) { "VERSION $appVersion: minor and patch must stay below 1000" }
  major * 1_000_000 + minor * 1_000 + patch
}

android {
  namespace = "app.memelib"
  compileSdk = 37
  defaultConfig {
    applicationId = "app.memelib"
    minSdk = 29
    targetSdk = 36
    versionCode = appVersionCode
    versionName = appVersion
    testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
  }
  // Release key lives in <repo>/signing/ (git-ignored). Without it, other machines still build, signed with the debug key.
  val signingDir = rootDir.resolve("../signing")
  val signingProps = Properties().apply {
    val f = signingDir.resolve("signing.properties")
    if (f.isFile) f.inputStream().use { load(it) }
  }
  signingConfigs {
    if (!signingProps.isEmpty) {
      create("release") {
        storeFile = signingDir.resolve(signingProps.getProperty("storeFile"))
        storePassword = signingProps.getProperty("storePassword")
        keyAlias = signingProps.getProperty("keyAlias")
        keyPassword = signingProps.getProperty("keyPassword")
      }
    }
  }
  // ML Kit's OCR and barcode .so files are 16 MB per ABI (tools/apk_size.py). The phone is a Pixel 9 (arm64 only);
  // debug keeps x86_64 for the emulator. A 32-bit-only phone cannot install the release APK.
  buildTypes {
    getByName("debug") {
      ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
    }
    getByName("release") {
      ndk { abiFilters += "arm64-v8a" }
      isMinifyEnabled = true
      isShrinkResources = true
      proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
      signingConfig = if (signingProps.isEmpty) {
        logger.warn("WARNING: signing/signing.properties missing, release APK is signed with the debug key and cannot upgrade a real release install")
        signingConfigs.getByName("debug")
      } else {
        signingConfigs.getByName("release")
      }
    }
  }
  // Test resources come from a classpath folder: a non-ASCII path handed to the test JVM gets mangled.
  compileOptions {
    sourceCompatibility = JavaVersion.VERSION_17
    targetCompatibility = JavaVersion.VERSION_17
  }
  buildFeatures {
    compose = true
  }
  // The shared test vectors (docs/vectors) are the contract with the desktop, so the tests read the originals, not a copy.
  sourceSets.getByName("test") {
    resources.directories.add(rootDir.resolve("../docs").path)
  }
  testOptions {
    unitTests.isIncludeAndroidResources = true
  }
}

// The editor's packed fonts: the three the phone offers that it has no system equivalent for, taken from the repo's OFL set
// (assets/fonts) with their licences. 明體 and 正黑 use the phone's CJK fonts; 楷書 and 手寫 stay desktop-only (15 MB and 9 MB).
abstract class EditorFonts : DefaultTask() {
  @get:InputFiles abstract val fonts: ConfigurableFileCollection
  @get:OutputDirectory abstract val outputDir: DirectoryProperty

  @TaskAction
  fun copy() {
    val dir = outputDir.get().asFile.resolve("fonts")
    dir.deleteRecursively()
    dir.mkdirs()
    fonts.files.forEach { it.copyTo(dir.resolve(it.name), overwrite = true) }
  }
}

val editorFonts = tasks.register<EditorFonts>("editorFonts") {
  val src = rootDir.resolve("../assets/fonts")
  fonts.from(
    listOf(
      "NotoSansTC-Black.otf", "NotoCJK-OFL.txt",
      "jf-openhuninn-2.1.ttf", "jf-openhuninn-OFL.txt",
      "CourierPrime-Bold.ttf", "CourierPrime-OFL.txt",
    ).map(src::resolve),
  )
  outputDir.set(layout.buildDirectory.dir("generated/editorFonts"))
}

androidComponents {
  beforeVariants { it.hostTests[com.android.build.api.variant.HostTestBuilder.UNIT_TEST_TYPE]?.enable = true }
  onVariants { it.sources.assets?.addGeneratedSourceDirectory(editorFonts, EditorFonts::outputDir) }
}

kotlin {
  jvmToolchain(17)
}

ksp {
  arg("room.generateKotlin", "true")
}

val shotsDir: File = layout.buildDirectory.dir("outputs/roborazzi").get().asFile
tasks.withType<Test>().configureEach { systemProperty("meme.shots", shotsDir.absolutePath) }
tasks.withType<Test>().matching { it.name == "testDebugUnitTest" }.configureEach { outputs.dir(shotsDir) }
val copyShots = tasks.register<Copy>("copyShots") {
  from(shotsDir) { include("*.png") }
  into(rootDir.resolve("../out/m6a"))
}
tasks.matching { it.name == "recordRoborazziDebug" }.configureEach { finalizedBy(copyShots) }
tasks.withType<Test>().matching { it.name == "testReleaseUnitTest" }.configureEach { exclude("app/memelib/ui/**") }
// InteropTest runs only when tools/android_interop.py passes the config file (an ASCII path; see that script).
providers.gradleProperty("meme.interop").orNull?.let { cfg ->
  tasks.withType<Test>().configureEach { systemProperty("meme.interop", cfg) }
}

dependencies {
  implementation(platform(libs.androidx.compose.bom))
  implementation(libs.androidx.core.ktx)
  implementation(libs.androidx.activity.compose)
  implementation(libs.androidx.lifecycle.runtime.compose)
  implementation(libs.androidx.lifecycle.viewmodel.compose)
  implementation(libs.androidx.compose.ui)
  implementation(libs.androidx.compose.material3)
  implementation(libs.kotlinx.coroutines.android)
  implementation(libs.kotlinx.serialization.json)
  implementation(libs.androidx.room.runtime)
  implementation(libs.androidx.room.ktx)
  ksp(libs.androidx.room.compiler)
  implementation(libs.coil.compose)
  implementation(libs.mlkit.text.chinese)
  implementation(libs.mlkit.barcode)
  implementation(libs.androidx.camera.core)
  implementation(libs.androidx.camera.camera2)
  implementation(libs.androidx.camera.lifecycle)
  implementation(libs.androidx.camera.view)
  implementation(libs.okhttp)
  testImplementation(libs.okhttp.mockwebserver)
  testImplementation(libs.junit)
  testImplementation(libs.kotlinx.coroutines.core)
  testImplementation(libs.kotlinx.coroutines.test)
  testImplementation(libs.androidx.compose.ui.test.junit4)
  testImplementation(libs.robolectric)
  testImplementation(libs.roborazzi)
  testImplementation(libs.roborazzi.compose)
  debugImplementation(libs.androidx.compose.ui.test.manifest)
  androidTestImplementation(libs.androidx.test.runner)
  androidTestImplementation(libs.androidx.test.ext.junit)
  androidTestImplementation(libs.junit)
  androidTestImplementation(libs.kotlinx.coroutines.core)
}

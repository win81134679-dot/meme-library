plugins {
  alias(libs.plugins.android.application) apply false
  alias(libs.plugins.compose.compiler) apply false
  alias(libs.plugins.serialization) apply false
  alias(libs.plugins.ksp) apply false
  alias(libs.plugins.roborazzi) apply false
}

// The JVM test launcher reads Gradle's classpath @argfile in the OS code page (MS950 here),
// so build outputs under a non-ASCII project path are unreadable to test workers.
val asciiBuildRoot: File? =
  rootDir.absolutePath
    .takeIf { path -> path.any { it.code > 127 } }
    ?.let { File(System.getProperty("user.home"), ".meme-build") }

subprojects {
  asciiBuildRoot?.let { root -> layout.buildDirectory.set(File(root, project.name)) }
}

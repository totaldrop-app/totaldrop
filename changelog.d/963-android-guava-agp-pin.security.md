- **Android:** Constrain transitive `com.google.guava:guava` to
  `33.7.2-android` (fixing `GHSA-xxph-c9ww-hj94` in release runtime
  dependencies), align `rust_builder/android/build.gradle` AGP from `7.3.0`
  to `9.5.3`, and regenerate Gradle SHA-256 verification metadata under
  Flutter `3.47.8` and Gradle `9.9.4`, dropping the legacy AGP `7.3.0`
  buildscript tree (1,089 -> 1,007 components) (#963).

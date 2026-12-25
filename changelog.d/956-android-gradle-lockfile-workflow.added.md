- **Android CI:** Added a manual artifact-only workflow
  (`android-gradle-lockfile.yml`) that generates
  `app/android/app/gradle.lockfile` under the CI-pinned Flutter `3.47.8`,
  Java `21`, and Gradle `9.9.4` toolchain with strict
  `verification-metadata.xml` checks and previews `Trivy 0.77.0` findings
  before committing the lockfile (#956, #963).

- **Android:** Verify built APKs in CI with Android SDK `zipalign -c -P 16`
  (requiring Build-Tools 35+), harden 16 KB ELF checks for duplicate or
  missing 64-bit native libraries, and validate Gradle wrapper checksums and
  `verification-metadata.xml` integrity in CI (#672).

Add Gradle SHA-256 dependency verification metadata
(`app/android/gradle/verification-metadata.xml`) generated with the
CI-pinned Flutter 3.47.8 and Gradle 9.9.4 toolchain, and enforce
`--require-metadata` plus component pins in `android.yml` (#672).
Build/supply-chain verification only; no user-facing or runtime changes.

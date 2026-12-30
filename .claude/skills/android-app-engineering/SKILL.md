---
name: android-app-engineering
description: "Use when changing the TotalDrop Android app (app/, Flutter with the Rust core through flutter_rust_bridge): Material 3 and Material You, background transfers, share and \"Send with TotalDrop\" entry points, permissions, translations, tests and Play release builds."
---

# Android (TotalDrop)

Apply `software-engineering-discipline` for process. Binding: `docs/tasarim.md`
(Android row of the table in section 1), decisions 0010 (background
transfers), 0011 (Material 3 Expressive) and 0023 (QR camera scanner) in
`docs/kararlar/`, and the rules in `app/README.md`.

## Architecture rules

- The app is a thin interface. No cryptography and no networking in Dart:
  keys, hashes, signatures and every connection go through the Rust core
  (`app/rust`, `flutter_rust_bridge`). Generated glue (`app/lib/src/rust/`,
  `frb_generated.rs`) is regenerated, never edited by hand.
- No analytics, crash reporters or advertising SDKs.
- Errors from the core arrive with a `cause` name that Dart translates and
  an English `detail` shown only under "more information"
  (`app/rust/src/api/transfer.rs`); no other raw error text reaches the UI.
- The mark's transfer motion (`Beam Pulse`) matches the Linux desktop app
  with the same values (`mark.dart`, `MarkMotion`; `linux/qml/Mark.qml`;
  `docs/tasarim.md`, "Motion"; decision 0030).
- Transfer stages are an enum. After every `await`, check that generation and
  stage are unchanged before acting; an action runs only in the stage where
  it is valid (`docs/surec.md`, "Örtük durum makinesi").

## Platform

- Minimum Android 15 (`minSdk 35`); target the newest SDK the build uses.
- Background: a user-initiated job keeps process and network alive while a
  transfer runs, with a notification, a Stop button, a `WifiLock` and a
  bounded `PARTIAL_WAKE_LOCK` (60 min max, 60 s offline wait; decision 0010,
  #340, pending API 35 screen-locked measurement).
  Permissions for it: `RUN_USER_INITIATED_JOBS`, `POST_NOTIFICATIONS` (asked
  at the first transfer; the transfer works without it),
  `ACCESS_NETWORK_STATE`, `WAKE_LOCK`; scanning QR codes on Receive adds
  optional `CAMERA` (`android:required="false"`, asked only inside
  `QrScanActivity`, decision 0023); the app as a whole also needs `INTERNET`
  (`app/android/app/src/main/AndroidManifest.xml`). `NetworkBridge` uses
  `ConnectivityManager.registerDefaultNetworkCallback` over
  `ACCESS_NETWORK_STATE` to pass the active network's unicast IPv4 gateway
  and network-change signal to `app/rust` (#406, #32; ignored in privacy
  mode).
- Material You colours (`dynamic_color`) and Material 3; Expressive parts only
  as the official `material_ui` package provides them (`material_ui` 1.14.0+
  preserves `StyleVariant.material3Expressive` in text fields and list rows).
- Shared items arrive as `content://` URIs. Only URIs served by another
  app's provider are read (never `file://` or a provider in TotalDrop's own
  process, which could expose the device key); each file is copied before
  the core reads it, and the grant is never made persistent
  (`app/android/app/src/main/kotlin/app/totaldrop/totaldrop/SharedFiles.kt`).

## Language and accessibility

- Strings in `l10n/app/` for every supported language; plurals and numbers
  through ICU and the locale, never `toStringAsFixed` or hand-made plurals.
- RTL mirrors; transfer code and comparison words stay LTR
  (`Directionality(textDirection: TextDirection.ltr)`, FSI…PDI in
  sentences); file names from the other side are direction-isolated with
  control characters made visible.
- TalkBack labels, 200 % font size without clipping, touch targets 48 dp.

## Tests and checks

- `flutter analyze`, `dart format` and `flutter test` clean (run
  `flutter pub get` in `app/` first).
- Widget tests draw every state: full list, long name, largest font, light
  and dark, Arabic and Japanese. Screenshots in the PR.

## Release

- Bump Android atomically with `node tools/version.mjs bump android` (updating
  `versions.json`, `app/pubspec.yaml` with higher `+N`, `app/lib/main.dart`,
  `app/rust/Cargo.toml`, and `Cargo.lock`; `docs/versioning.md`).
- Built only in CI (`.github/workflows/android-release.yml`): it produces the
  signed `.aab` as the `play-bundle` artifact and, when
  `GOOGLE_PLAY_SERVICE_ACCOUNT_JSON` is configured in `play-release`, uploads it
  strictly as a **`draft`** release to Google Play Console via
  `tools/play-upload.mjs` (`docs/play-release.md`); a maintainer still reviews
  the draft and presses **Publish** in Play Console.
- `key.properties` and the upload key are never read or committed. A
  debug APK is signed with another key, so it does not install over the
  Play build.
- Play release notes in every supported language.

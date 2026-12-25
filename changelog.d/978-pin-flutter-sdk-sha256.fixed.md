- **Android CI:** Replace `subosito/flutter-action` with a local
  `.github/actions/setup-flutter` action that downloads the official
  Flutter `3.47.8` Linux archive and verifies its SHA-256 digest, avoiding
  the transitive unpinned `actions/cache@v5` blocked by org SHA-pinning
  policy (#978).

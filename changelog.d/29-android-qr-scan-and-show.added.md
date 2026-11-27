- **Android, Linux, CLI:** Show a high-contrast QR code (with tap-to-enlarge
  dialog) on the Android Send waiting screen, add a CameraX + zxing-cpp QR
  scanner on Android Receive that fills in the transfer code without
  auto-connecting, and align `classify_link`/`from_link` QR prefix handling
  across Android, Linux, and CLI (#29).

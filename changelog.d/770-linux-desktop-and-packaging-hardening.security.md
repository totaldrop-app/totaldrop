- **Linux & Packaging:** Removed Flatpak's Hyprland socket mount and
  direct D-Bus notification permission (using the notification portal),
  snapshotted environment variables at startup and restricted
  `qputenv("XDG_ACTIVATION_TOKEN")` to Wayland sessions, switched
  `Transfer.describe` to JSON with plain-text Bidi-safe QML rendering,
  added T17 outgoing hidden-character notices and bounded
  theme/QR/Hyprland/settings handling, and hardened Linux packaging
  scripts and build containers (#770).

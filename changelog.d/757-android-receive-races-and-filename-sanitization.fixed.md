- **Android:** Receive now ignores duplicate Connect taps while connecting,
  guards post-await decline and Paste updates against leaving the screen,
  sanitizes picked filenames for hidden control and Bidi characters on the
  Send screen, and checks `app/lib/main.dart`'s fallback version against
  `app/pubspec.yaml` in release builds (#757).
  Pressing Stop on the notification while a receive is still connecting now
  returns to code entry instead of reopening a dead offer, a late Stop
  confirmation can no longer reset a newer session, a transfer stream that
  ends without a result now fails the transfer instead of hanging, the
  received-text cache is cleared when a transfer is reset, and storage,
  clipboard, share, and battery-settings errors no longer escape as uncaught
  exceptions (#757).

- **Android:** Keep the Send stop confirmation working when the peer
  accepts while the dialog is open, guard `MainActivity` and `SharedFiles`
  against malformed external intent extras, add `CancellationSignal` and
  queue generation invalidation to `ShareCopier`, guard `ReceiveView`
  decline pops against non-current routes, randomize the
  `Download/TotalDrop` write probe, handle notification stop cleanly during
  preparation, and pin Cargokit to `rust-toolchain.toml` with `--locked`
  and `--enforce-lockfile` (#769).

- **Core:** Add `transfer::scan_with` and `PreparedSend::new_with` to stop
  file-send scanning via `Stop` between entries, directory listings, and
  chunks, and await aborted scans through `Stop::wait_cleanup`. Existing
  `PreparedSend::new` callers (CLI, Linux, Android) now stop scanning at
  the next check if dropped, without waiting for exit (#965).

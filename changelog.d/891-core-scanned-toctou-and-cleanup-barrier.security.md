- **Core:** Bind scanned files by Unix regular-file identity and per-chunk
  BLAKE3 digests before transmitting each chunk, and track aborted receive
  teardown on `Stop::wait_cleanup` (#891).

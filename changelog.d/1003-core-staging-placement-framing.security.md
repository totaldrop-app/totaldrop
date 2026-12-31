- **Core:** Create Unix staging (`.totaldrop-*.part`), received files,
  and destination probes (`.totaldrop-check-*`) with owner-only mode
  `0o600`, restrict `place_no_clobber` fallback to hard-link-unsupported
  errors (including `EPERM` and Android SELinux `EACCES`) while
  propagating other errors and rolling back on post-link unlink failure,
  and read QUIC frame payloads in bounded 64 KiB chunks without 2× buffer
  overshoot (#1003).

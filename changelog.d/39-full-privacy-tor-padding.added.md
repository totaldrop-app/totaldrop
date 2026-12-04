- **Privacy & Tor routing:** Add opt-in SOCKS5h proxy (`--proxy` /
  `TOTALDROP_PROXY`) with strict Tor v3 `.onion` validation, `--pad` /
  `--full-privacy` CLI size padding (4 KiB offer padding and
  deterministic `64 KiB..1 MiB` power-of-two final-chunk buckets,
  detached from the app "Hide my address" toggle, with upfront hosted
  relay cap check), and self-hosted Tor hidden service deployment
  templates (#39).

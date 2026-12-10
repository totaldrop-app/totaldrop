- **Relay / Limits:** Adopt ADR 0027 for early-stage hosted relay caps: keep
  direct P2P unlimited and `32 GiB / 6 h` server code defaults with runtime
  `SESSION_BYTES` / `SESSION_TIME_MS` overrides across `relay-worker` and
  `totaldrop-relay`, add upfront `2 GiB` hosted-relay pre-flight checks with
  distinct `RelayLimitExceeded` messages across 35 languages, and stage the
  hosted `2 GiB / 2 h` `wrangler.jsonc` activation (plus Privacy Policy v11)
  until pre-flight clients ship so older clients are not cut off
  mid-transfer (#751).

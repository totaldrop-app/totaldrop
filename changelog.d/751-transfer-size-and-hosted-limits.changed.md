- **Relay & transfer limits (ADR 0027):** Keep direct peer-to-peer
  transfers unlimited, lower the default hosted relay session cap from
  32 GiB / 6 hours to 2 GiB / 2 hours (configurable via
  `RELAY_SESSION_BYTES` and `RELAY_SESSION_MS` for self-hosted relays),
  and refuse relay-only transfers over the hosted cap before connecting
  (#751).

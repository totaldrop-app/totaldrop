- **Relay & transfer limits (ADR 0027):** Keep direct peer-to-peer
  transfers unlimited and self-hosted `totaldrop-relay` at 32 GiB / 6 hours
  by default (with `RELAY_SESSION_BYTES` / `RELAY_SESSION_MS` overrides),
  lower the hosted `relay.totaldrop.app` Worker default to 2 GiB / 2 hours,
  refuse oversized hosted-relay-only transfers before connecting with a
  distinct error on CLI, Android, and Linux, and note that already-released
  clients without the pre-flight check will fail mid-transfer at 2 GiB once
  the Worker cap deploys (#751).

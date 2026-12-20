# Running `totaldrop-rendezvous` as a Tor v3 Onion Service

`totaldrop-rendezvous` listens on `127.0.0.1:4000` by default and serves
`/v0/allocate` and `/v0/mailbox/<nameplate>`. Exposing it as a Tor v3 onion
service lets clients pair over Tor without revealing their IP address to the
rendezvous operator.

Cloudflare Workers (`server/rendezvous-worker`) do not natively expose v3
`.onion` service keys; onion service deployment is for self-hosted
`totaldrop-rendezvous` instances.

## 1. Install and start `totaldrop-rendezvous`

From the repository root, install the binary to
`/usr/local/bin/totaldrop-rendezvous` and the hardened systemd unit from
`server/totaldrop-rendezvous/deploy/totaldrop-rendezvous.service` to
`/etc/systemd/system/totaldrop-rendezvous.service`:

```sh
sudo install -m 0755 target/release/totaldrop-rendezvous /usr/local/bin/totaldrop-rendezvous
sudo install -m 0644 server/totaldrop-rendezvous/deploy/totaldrop-rendezvous.service /etc/systemd/system/totaldrop-rendezvous.service
sudo systemctl daemon-reload
sudo systemctl enable --now totaldrop-rendezvous
```

Because `totaldrop-rendezvous` binds to unprivileged loopback port `4000`, it
needs no elevated capabilities (`DynamicUser=yes`, `NoNewPrivileges=yes`). It
accepts any `Host` header (including `<56-char>.onion`) and refuses browser
`Origin` headers with HTTP 403.

## 2. Configure the Tor v3 hidden service

Add the snippet from `torrc.onion.example` to `/etc/tor/torrc`, using a
**separate** `HiddenServiceDir` from `totaldrop-relay`:

```text
HiddenServiceDir /var/lib/tor/totaldrop-rendezvous/
HiddenServiceVersion 3
HiddenServicePort 80 127.0.0.1:4000
```

Reload Tor and read the generated v3 address:

```sh
sudo cat /var/lib/tor/totaldrop-rendezvous/hostname
```

## 3. Rate-limiting operational note

`totaldrop-rendezvous` enforces an in-memory per-client rate limit (60-request
burst, refilling at 1 request per second) keyed on the TCP peer address. When
connections arrive through a local Tor daemon's `HiddenServicePort`, every
client appears to originate from `127.0.0.1` and shares that single bucket.
For public or high-traffic onion rendezvous servers, enable Tor's built-in
introduction-layer proof-of-work defense (`HiddenServicePoWDefensesEnabled 1`
on Tor >= 0.4.8) to absorb floods before they reach the shared loopback bucket.

## 4. Connect with TotalDrop CLI

```sh
totaldrop --full-privacy \
  --proxy socks5h://127.0.0.1:9050 \
  --server ws://<56-char-rendezvous-v3>.onion \
  --relay ws://<56-char-relay-v3>.onion/v0/relay \
  send file.bin
```

Without `--proxy`, TotalDrop rejects all `.onion` URLs before any connection or
DNS lookup is attempted. When using SOCKS5h authentication (for example Tor
`IsolateSOCKSAuth`), pass the proxy URL via `TOTALDROP_PROXY` rather than
`--proxy user:pass@...` so credentials do not appear in process listings.

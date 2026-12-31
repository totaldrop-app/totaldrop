# Running `totaldrop-relay` as a Tor v3 Onion Service

A self-hosted `totaldrop-relay` already listens on `127.0.0.1:4100` for plain
WebSocket traffic behind a terminator. Exposing that loopback listener as a Tor
v3 onion service lets clients using `--proxy` (for example Tor's local SOCKS5h
listener) connect to the relay without revealing their IP address to the relay
operator or leaving the Tor network.

Cloudflare Workers (`server/relay-worker`) do not natively expose v3 `.onion`
service keys; onion service deployment is for self-hosted `totaldrop-relay`
instances.

## 1. Run `totaldrop-relay` on loopback

If you only want to serve Tor clients (and do not need public UDP STUN
discovery on port 443), bind both the WebSocket listener and the UDP listener
to loopback:

```sh
/usr/local/bin/totaldrop-relay 127.0.0.1:4100 127.0.0.1:4100
```

If you already run `totaldrop-relay.service` alongside Caddy for clearnet
`wss://` traffic, the WebSocket listener is already bound to `127.0.0.1:4100`
and Tor can share it directly. `totaldrop-relay` accepts any `Host` header
(including `<56-char>.onion`) and rejects browser `Origin` headers with HTTP
403.

## 2. Configure the Tor v3 hidden service

Install Tor and add the snippet from `torrc.onion.example` to `/etc/tor/torrc`:

```text
HiddenServiceDir /var/lib/tor/totaldrop-relay/
HiddenServiceVersion 3
HiddenServicePort 80 127.0.0.1:4100
```

Ensure `/var/lib/tor/totaldrop-relay/` is owned by the Tor service user with
mode `0700`, reload Tor, and read the generated v3 address:

```sh
sudo cat /var/lib/tor/totaldrop-relay/hostname
```

Keep the private key files inside `/var/lib/tor/totaldrop-relay/` secret and
never enable HTTP access logs. On Tor 0.4.8 or newer, you can optionally enable
`HiddenServicePoWDefensesEnabled 1` for introduction-layer DoS protection.

Use a **separate** `HiddenServiceDir` for `totaldrop-relay` and
`totaldrop-rendezvous` so the two services have distinct `.onion` identities.

## 3. Connect with TotalDrop CLI

Because Tor v3 onion circuits are already end-to-end encrypted and authenticated
by the 32-byte Ed25519 key encoded in the `.onion` address, TotalDrop accepts
plain `ws://` for validated v3 `.onion` hosts **only** when a SOCKS5h proxy is
configured (without `--proxy`, any `.onion` URL is refused before any DNS lookup
can happen):

```sh
totaldrop --full-privacy \
  --proxy socks5h://127.0.0.1:9050 \
  --server ws://<56-char-rendezvous-v3>.onion \
  --relay ws://<56-char-relay-v3>.onion/v0/relay \
  send file.bin
```

Both sender and receiver must configure the same `--relay` URL. When using
SOCKS5h authentication (for example Tor `IsolateSOCKSAuth`), pass the URL via
`TOTALDROP_PROXY` rather than `--proxy user:pass@...` so credentials do not
appear in process listings.

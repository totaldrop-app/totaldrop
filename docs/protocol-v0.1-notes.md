# Protocol v0.1 draft: notes from the first implementation

The v0 specification was approved on 27 October 2026. Writing the first
working transfer showed where v0 leaves a choice open. This file records how
the code decides each one. Every item is a clarification, not a change of
security design. Each one goes into the v0.1 draft for review before it is
treated as final.

For the optional account system (Ghost Ring, [decision 0013](kararlar/0013-hayalet-halka-hesap.md),
#37), the Stage 2 byte-level wire specification lives in
[ghost-ring-protocol-spec.md](ghost-ring-protocol-spec.md) and the mandatory
pre-code human cryptography review package lives in
[ghost-ring-crypto-review-brief.md](ghost-ring-crypto-review-brief.md).

## Section 5: transfer codes and rendezvous

1. **CPace roles and inputs.** The sender is always party A, the initiator,
   and the receiver is always party B. The code uses the initiator/responder
   transcript (`transcript_ir`). Associated data is empty on both sides. Each
   `pake` message body is the raw 32-byte encoded ristretto255 element.
2. **CPace implementation.** The only Rust CPace package, `cpace` 0.1.0, dates
   from 2020 and depends on `curve25519-dalek` 2. TotalDrop therefore carries
   its own CPace layer in `totaldrop-crypto/src/cpace.rs`:
   - group arithmetic comes from `curve25519-dalek` 5.0;
   - hashing is SHA-512 from RustCrypto;
   - the code is checked against the test vectors of `draft-irtf-cfrg-cpace`;
   - this layer is in scope for the external review required before 1.0.
3. **Mailbox encryption.**
   - Nonce: a direction byte (`0x00` sender to receiver, `0x01` receiver to
     sender), then an 88-bit big-endian counter.
   - The phase name (`confirm`, `hints`) is authenticated as associated data,
     so a message cannot be replayed under another phase.
   - Counters must match exactly, because the server delivers in order.
4. **Two endpoints instead of one connection.** The server can run as many
   small objects (Cloudflare Durable Objects), so allocation and mailboxes
   are separate WebSocket addresses:
   - `/v0/allocate`: the client sends `allocate` and gets `allocated` with
     key 1 = nameplate and key 2 = a random 16-byte allocator token. Then
     the connection ends.
   - `/v0/mailbox/<nameplate>`: `claim` (key 1 = nameplate, key 2 =
     allocator token, optional), then `add` (key 1 = phase, key 2 = body)
     and `close` (key 1 = mood).
   - Server messages on a mailbox: `claimed` (key 1 = mailbox ID),
     `message` (key 1 = phase, key 2 = body), `peer_closed` (key 1 = mood),
     and `error` (key 1 = reason), after which the server closes the
     connection.
   - Clients ping every 20 seconds while they wait, so idle connections are
     not dropped; every client write, the keep-alive ping included, waits at
     most 10 seconds so a server that stopped reading does not hold a waiting
     client in a full send buffer (#459). A connection must allocate or claim
     within 10 seconds of opening; pings do not extend that.
5. **Claiming.**
   - The first claim of a nameplate must carry its allocator token. Only
     the sender has it, so anyone else claiming an empty nameplate is
     refused. A nameplate that was never allocated cannot be claimed.
     Both servers compare the token without an early exit (#428).
   - A connection claims once, and only the mailbox of its address.
   - A client that disconnects without `CLOSE` counts as a `lonely` close.
   - After `CLOSE` the server ends the connection. The client waits for
     that, at most 2 seconds in all, before it hangs up itself. Against the
     Cloudflare server, a client that hung up at once sometimes lost both
     its last `add` and its `close`: the other side got a `lonely`
     `peer_closed` without the hints and gave up. That happened in 6 of
     650 exchanges, and in none of 650 with the wait (#191). The exact
     cause on the server side is not confirmed.
   - Every mailbox has its own random ID, so a connection whose nameplate
     expired can never act on the number's next owner. Only a side of the
     mailbox can close it.
   - A freed nameplate rests for 10 minutes before reuse, while other
     numbers are free.
6. **Mailbox lifetime.** Unclaimed nameplates expire after 15 minutes, as v0
   says. In addition, every mailbox is deleted after one hour at the latest.
   - Mailbox bodies are capped at 16 KiB, and each side may post 32 messages.
   - While the other side has not arrived, at most 8 messages and 32 KiB are
     buffered per mailbox.
7. **Scary closes and attack waves.**
   - A `scary` close retires a nameplate only when it comes from one of two
     sides that have both posted a message, so nobody can retire numbers at
     will.
   - A peer that leaves after the `pake` messages but before key
     confirmation is treated as a failed confirmation: the other side
     closes `scary`. Such a peer may have taken its one guess offline.
   - When 100 or more counted `scary` closes happen within 10 minutes, every
     allocation is delayed by 2 seconds.
   - The WebSocket handshake and every server write must finish within 10
     seconds.
   - Each client may open 60 connections (allocations and mailboxes
     together) at once and one more every second after that (threat model
     T9). A client is an IPv4 address or an IPv6 /64. Past its rate the
     server answers `error` with the reason `too many requests` and closes
     the connection; the refused connection is not counted. The Rust
     server then reads what the client sent for up to 2 seconds, until the
     client closes too, so that the client's unread first message does not
     turn the close into a reset, in which Windows drops the refusal
     (#442). The counters are kept in memory only, under a hash keyed at
     random when the server starts, and a client is forgotten once it is
     back at a full burst. The Rust server counts every routed connection
     when it opens, the Worker every allocation and every mailbox opening;
     a client making ordinary transfers sees no difference.
   - On the Cloudflare Worker, each `/v0/mailbox/<nameplate>` upgrade runs the
     same per-client limiter (`Directory.lookup`) before forwarding to
     `Mailbox.fetch`. Inside a mailbox, at most `MAX_UNCLAIMED = 2` open
     unclaimed connections are held (newer ones push out the oldest, so idle
     sockets cannot block a claim), and at most `MAX_LINGERING = 128` closed
     or `CLOSING` sockets may linger while a side is still unclaimed
     (`MAX_LINGERING_FULL = 8` once both sides have claimed). Keeping
     `MAX_LINGERING` above a single client's 60-request burst prevents one
     client from locking out a legitimate claim with lingering sockets, while
     leaving a distributed flood bounded per mailbox.
   - An upgrade that carries an `Origin` header, which every browser
     sends, is refused with HTTP 403 before anything is counted (#450).
     A client must not send `Origin`.
8. **Reading a typed code.** Before a code is split into its number and
   words, invisible format characters (direction marks, isolates, zero-width
   characters, the soft hyphen, the byte order mark; `INVISIBLE_FORMAT` in
   totaldrop-proto) are dropped, and Arabic-Indic (U+0660 to U+0669) and
   Extended Arabic-Indic (U+06F0 to U+06F9) digits are read as ASCII digits.
   CPace always gets the canonical ASCII form (`7-840-1499`), so another
   implementation that skips these steps stays compatible; it only rejects
   more of what people type.
9. **QR codes and receive links (#29, #445).** Senders encode their transfer
   code in a QR code as `https://totaldrop.app/r#<code>`
   (`TransferCode::qr_link`), keeping the code in the URL fragment so it
   never reaches a web server.
   - `TransferCode::from_qr` accepts only `https://totaldrop.app/r#…`,
     `https://totaldrop.app/r/#…`, and `totaldrop://r/…` (prefix matched
     ASCII-case-insensitively, up to `MAX_LINK_BYTES` = 1024 bytes, after
     dropping `INVISIBLE_FORMAT` and decoding `%XX` once) and rejects bare
     codes, `http://`, and trailing query/path text so unrelated QR codes
     in view are ignored.
   - `TransferCode::classify_link` (and `TransferCode::from_link`, which
     delegates to it) applies the same ASCII-case-insensitive prefix and
     empty-link matching (including `/r/#` and `http://` / `totaldrop:` /
     bare codes), so `from_qr` is always a strict subset of `classify_link`
     and Linux QR/link reads, the CLI, and Android camera scans agree on
     uppercase QR encodings. On Android, `MainActivity.isReceiveLink` still
     matches only path `/r` with lowercase scheme and host, so the
     upper-case and `/r/#` widening applies to Linux, the CLI, and the QR
     path rather than Android link intents.
   - Scanning a QR code fills the normalized code into the Receive screen
     without connecting automatically (threat model T19).

## Section 6: connections and the handshake

8. **Who connects.** Both sides listen and dial on the same UDP socket, so
   a firewall in front of either device still leaves one way through.
   - The receiver dials the sender's announced addresses at once and also
     accepts the sender dialling it. It keeps the first connection that
     completes and opens the control stream on it.
   - The sender accepts and, after 400 ms, also dials the receiver's
     addresses. The connection on which the receiver opens the control stream
     is the one; the sender closes the others.
   - The receiver is always the Noise initiator, whichever side opened the
     QUIC connection, so it is also the side that encapsulates to the other's
     ML-KEM key.
   - Older clients (0.1.0-beta.2 and earlier) only dial (receiver) or only
     listen (sender); they keep working with newer ones in that direction.
9. **Raw public keys.**
   - Each side presents its endpoint key as an Ed25519 SubjectPublicKeyInfo.
   - Each side accepts only the exact key announced in the other's
     authenticated `HINTS`, in both QUIC roles. Client authentication is
     mandatory.
   - Session resumption and 0-RTT are disabled.
   - The TLS server name is always `totaldrop`.
10. **`HINTS` encoding.**

    | Key | Field |
    | --- | --- |
    | 1 | Versions |
    | 2 | Endpoint key |
    | 3 | Public addresses |
    | 4 | Local addresses |
    | 5 | Relay URL (optional) |

    Each address is `[ip bytes (4 or 16), port]`. At most 8 addresses are
    accepted per list.
    - Since #403 the QUIC socket is dual-stack where the system has IPv6:
      one port for both families. Local addresses are loopback, the IPv4
      address of the default-route interface and the IPv6 address the
      system would send from; public addresses are what STUN answers over
      IPv4 and, on a dual-stack socket, over IPv6. An IPv6 address is
      announced only if another device can reach it (not loopback,
      unspecified, link-local or IPv4-mapped) and its interface part is
      not built from the network card's hardware address (modified
      EUI-64), which would stay the same on every network. The address
      is the system's own choice of source; where Linux has no temporary
      addresses (RFC 8981) it is a stable-privacy one (RFC 7217), the same
      on one network (#405). A device dials the other's addresses once
      each, in canonical form, and leaves out unspecified and IPv6
      link-local ones and IPv6 targets it would reach only from an address
      it does not announce. A side whose socket is IPv4 only fails just
      the dial to an IPv6 address; the other paths race on. IPv6 needs no
      NAT punching, but home routers usually keep a stateful firewall that
      drops a dial nobody asked for; it opens because both sides dial each
      other (note 8). On a dual-stack socket QUIC sees IPv4 addresses, the
      relay stand-in among them, as IPv4-mapped IPv6 ones.
    - Since #406 a device also asks its router for a port: the gateway of
      the default IPv4 route with the lowest metric (read from
      `/proc/net/route` on Linux, and passed in from `ConnectivityManager`'s
      active network `LinkProperties` on Android; other systems ask no one
      yet) gets a PCP
      MAP request (RFC 6887) for UDP on the QUIC socket's port, with no
      suggested external port or address (`::ffff:0.0.0.0`), and a NAT-PMP
      one (RFC 6886) if it answers "unsupported version" or has not
      answered the first PCP request within 250 ms (PCP keeps its three
      tries meanwhile; the first mapping either gives is used). Once one
      has won, the other, if its mapping request is already out, keeps
      listening for its answer within its own tries, for at most 1.6
      seconds, and releases a mapping it was given on another external
      port at once. One on the winner's port is the same mapping in a
      router that keeps one table for both; it is released under both
      protocols when the transfer ends, since such a router may now hold
      it under the loser's name. If the winner's mapping cannot be used,
      the loser's goes too. An answer that comes after the loser's tries
      is not seen; that mapping closes when its lifetime runs out (#425).
      A process that exits soon after the transfer waits for the loser
      too, at most 1.6 seconds, so the second mapping is still released
      (#461).
      The external address it grants goes into the public list, unless it is
      not reachable from the internet (private, 100.64.0.0/10 shared
      address space, loopback, link-local, reserved), which means a second
      NAT behind the router; such a mapping is released at once. The
      request asks for 120 seconds; the router may grant more or less. It
      is renewed at half of what was granted (at most every 30 minutes),
      tried again every 5 seconds after an unanswered renewal until the
      grant runs out, and released with lifetime 0 when the transfer ends
      (sent twice, 250 ms apart; the command line and the Linux window
      wait for the second copy before they exit, within the 1.6 seconds
      of their release wait, #502 and #433); a crash leaves the port open until the granted lifetime runs
      out.
      Asking starts with STUN; once STUN has answered, `HINTS` wait at most
      300 ms more for the router (longer, until the attempt ends, once the
      gateway has answered over UPnP; see below), and the whole attempt
      ends after 1.6 seconds (a mapping that comes after `HINTS` were sent
      is released).
      NAT-PMP alone may need longer than that: it starts after 250 ms and
      has up to 750 ms for the address and 750 ms for the mapping, so the
      1.6-second end can cut off a mapping request the router already
      got; that mapping is never seen and stays open until its lifetime
      runs out (#425).
      A PCP answer must carry the request's random 12-byte nonce; NAT-PMP
      has none, so only the source address (the gateway, on a connected
      socket) and the internal port are checked. The router's epoch is not
      checked yet. Privacy mode asks nothing. The mapped port leads only to
      the transfer's QUIC endpoint, which accepts only the endpoint key in
      `HINTS`.
    - The same gateway is also searched over UPnP IGD (`igd-next`) from
      the start: an SSDP search sent to the gateway's own address on port
      1900 (not to the multicast group), then its device description and
      the `WANIPConnection`/`WANPPPConnection` control URL and service
      description. These requests only read; they go to the gateway on
      every transfer outside privacy mode, also where PCP answers. SOAP
      actions follow only if neither PCP nor NAT-PMP has mapped a port 250
      ms after the first request: `GetExternalIPAddress`, a bounded sweep of
      stale mappings, then the mapping. A UPnP mapping takes about six
      requests; at home
      (miniupnpd) the search alone took about 85 ms, so a mapping that
      started only at 250 ms came a few milliseconds after `HINTS` and was
      released at once. Once the gateway has answered the search, `HINTS`
      therefore wait for UPnP until it gives a mapping or gives up, at
      most until the attempt ends. The description and control URLs must be on
      the gateway's address; an answer describing a device anywhere else
      is not used (any LAN host can send an answer, but it can only point
      at the gateway). The external address must pass the same "reachable
      from the internet" check. `AddAnyPortMapping` (or
      `AddPortMapping` with a random external port) asks for UDP to the
      QUIC socket's port for 120 seconds, described as `TotalDrop`; it is
      renewed with `AddPortMapping` on the same external port every 60
      seconds, tried again every 5 seconds until the lease would run out,
      and removed with `DeletePortMapping` when the transfer ends. A
      router that answers it offers only permanent mappings (UPnP error
      725) gets none; one that silently ignores the lease keeps the port
      until it is deleted or the router restarts, so a crash can leave it
      open. Before asking for a mapping, TotalDrop therefore reads up to 64
      existing entries with `GetGenericPortMappingEntry` (within a 500 ms
      slice of the 1.6-second attempt, stopping the scan by 350 ms once at
      least one stale entry has been found so time remains to delete it)
      and deletes any wildcard UDP rule described as `TotalDrop` whose
      internal client is our own IPv4 address and whose internal port is
      held neither by a live mapping in this process nor by another open
      local UDP socket (#462); entries of other programs, entries for other
      LAN addresses, a rule whose crashed port another local process has
      already bound, and entries beyond the first 64 (or left behind if
      TotalDrop never runs on that address again) remain until the router
      restarts. The first mapping wins; a PCP refusal ends the attempt, a
      UPnP mapping that completes after a PCP or NAT-PMP one is deleted
      at once, and a PCP or NAT-PMP mapping request already sent when UPnP
      wins sends no further retries, is listened for (at least 250 ms after
      UPnP wins, within the 1.6-second bound) and closed with lifetime 0 if
      on another port, or held until the UPnP mapping is dropped if on the
      same port (#463). The search and the HTTP requests end with
      the 1.6-second attempt; a mapping request cut off there may leave a
      mapping until its 120-second lease runs out. An HTTP response is
      read up to 1 MiB.
    - Before the process exits, the apps release what they mapped (#433,
      #527). Both the Linux window (when closed or sent `SIGTERM`, `SIGHUP`
      or `SIGINT`) and the command line (on `SIGINT`, `SIGTERM`, `SIGHUP`,
      normal completion or a panic) run the transfer as a task, stop active
      transfers and decline unanswered offers on a signal, wait at most 1.5
      seconds for that work to end (telling a silent peer can take longer),
      drop what is still running so its mapping is released (up to 0.2
      seconds to unwind), and then wait for the UPnP delete, a PCP or
      NAT-PMP race loser's release (#461, #463) and the second copy of a
      PCP or NAT-PMP release (#502), at most 1.6 seconds more: some 3.3
      seconds in all. A second Ctrl-C at a terminal exits at once. On Android
      the app process stays alive across transfers, so dropping a finished,
      stopped or declined transfer (or an unanswered offer) releases its
      mapping on the background runtime; if the system kills the process, the
      mapping stays until its 120-second lease runs out (or, on a router that
      ignores UPnP lease times, until the router restarts).
11. **Session after the hybrid step.**
    - Each direction has its own ChaCha20-Poly1305 key (`k_i2r`, `k_r2i`).
    - Nonces follow Noise: four zero bytes, then a 64-bit little-endian
      counter.
    - Key confirmation is the control message `{0: "confirm"}`, which each
      side sends first under the new keys.
12. **Verification words.** These are the first 44 bits of
    `derive_key("totaldrop TD0 sas", h || ss)`, as four big-endian 11-bit
    indices into the BIP-39 English list.

## Section 8: transfer protocol

13. **Message size.** Section 2 caps every frame at 1 MiB plus 1 KiB, but an
    `offer` may carry a manifest of up to 16 MiB (section 11). Control
    messages are therefore allowed up to 16 MiB plus 1 KiB. Data chunks keep
    the 1 MiB plus 1 KiB limit.
14. **Path characters.** Besides v0's rules, segments must not contain `:`,
    `<`, `>`, `"`, `|`, `?` or `*`. On Windows, `C:` would name another
    drive and `name:stream` an alternate data stream. The receiver also
    checks that every final path is the destination followed only by plain
    names.
15. **CBOR maps.** A map may have at most 64 keys. Duplicate keys are found
    in linear time.
16. **Entries.** A directory has size 0 and no hash, and a file must have a
    hash. The total size in the offer must equal the sum of all entries.
17. **Data stream header.** A CBOR map: key 1 is the transfer ID, key 2 the
    entry index, key 3 the first chunk.
18. **Placement.**
    - Before accepting, the receiver checks free space on the destination
      filesystem; if it reports fewer free bytes than the offer's total
      size, the receiver sends `reject` (reason `no_space`) and stops with
      a disk-full error, whereas if free space cannot be read it proceeds
      (#455).
    - The receiver never merges into or overwrites anything already on disk.
    - If a top-level item already exists, it is saved as `name (2)`,
      `name (3)` and so on. The same applies to a file that appears at its
      final path during the transfer.
    - Verified files move into place from a temporary file in the same
      folder, through a hard link that fails if the name exists. On a
      filesystem without hard links, a checked rename is used instead.
    - A receiver gives up after 60 seconds with no data at all. A sender
      waits at most 10 minutes for the receiver to accept or decline.
    - A side that stops sends `cancel` (reason `stopped`) on the control
      stream, best effort within 2 seconds (a sender sends `cancel` in
      parallel with draining active data-stream tasks, #651, #673), then
      closes the connection. The other side reports that the other device stopped; if a
      sender stops right after the secure handshake finishes, it sends
      `cancel` (reason `stopped`) in place of `offer`, and the receiver maps
      that pre-offer `cancel` to `Cancelled` (#92). A stopped receiver
      removes its partial files and the empty folders this transfer created;
      files already placed stay. A receiver whose sender cancels does the
      same; files it verified before it handled the cancel stay too.
    - A sender that stops resets every data stream still open with
      error code 1 (`RESET_STREAM`) in parallel with sending `cancel`. Data not yet sent,
      or not yet read by the receiver when the reset arrives, is dropped. A
      dropped stream would end cleanly instead and let the file complete.
      Data already on the wire ahead of the reset can still complete a
      file; it then counts as verified before the cancel. The receiver
      treats a data stream reset with code 1 like the cancel (#193). A
      stream the sender could not finish, for example because the file
      could not be read, is reset with code 2; the receiver stops and
      reports that the sender could not send a file.
    - No entry may sit beneath a file entry.
19. **Device keys in the command-line client.** Until keystore support
    arrives, the command-line client generates new device keys for every
    transfer, so it never stores an unprotected private key on disk.

## Section 6: the relay

20. **Relay wire format** (`totaldrop-proto/src/relay.rs`).
    - Both devices connect to `<relay URL>/<key A>-<key B>`: the two
      single-use endpoint keys in lowercase hex, the lower first. A relay may
      admit only those two keys there, and the Cloudflare relay does.
    - The relay sends `TDR0 || challenge` (32 random bytes); the device
      answers `TDR0 || endpoint key || Ed25519 signature over "totaldrop
      relay v0 auth" || challenge`; the relay answers `TDR0 || "ok"`.
    - Then every binary message is `key || (u16 length || datagram)+`: the
      destination key when the device sends, the source key when the relay
      delivers. Several datagrams share a message, at most 64 KiB. One
      connection per key; datagrams for a key that is not there are dropped.
    - A new sign-in with a key that already has a connection on the same
      pair replaces it: the old socket is closed and the other side stays.
      A socket can die without the relay noticing (a Wi-Fi switch, NAT
      rebinding), and only the key's holder can sign in. When a signed-in
      connection ends any other way (the device leaves, or the relay closes
      it for a limit or a bad message), the relay closes the other
      signed-in side too; both clients then connect again. Sockets still
      signing in are left alone (#190).
    - After `ok`, a relay may put a probe, `TDR0 || "probe" || 16 random
      bytes`, between the messages it delivers; the device sends it straight
      back, unchanged. The device reads the probe only after everything sent
      before it, so the answer tells the relay how much it still holds for
      that device. The Cloudflare relay cannot see its send buffer and
      bounds it this way: a probe after the first bytes it gives a device
      and then every 4 MiB, a count that survives hibernation (never low;
      4 MiB high for each wake until the next answered probe; #426), and
      datagrams for a connection with more than 32 MiB after its last
      answered probe, or for a key with more than 64 MiB over all its
      connections (a replaced one counts until it is gone), are dropped
      (#190). A relay that sends probes must:
      recognise an answer (exactly those 25 bytes) before its datagram
      check, and neither forward it nor count it against the byte limit;
      accept only a nonce it has outstanding; bound by bytes given since the
      last answered probe, not by how long an answer takes (a device with a
      congested upload answers late); and accept answers in the same
      version that starts sending probes. Devices from before 0.3.0-beta.4
      never answer, so a connection of theirs through the Cloudflare relay
      gets at most 32 MiB: a receiver loses it after 32 MiB of a file, a
      sender after 32 MiB of acknowledgements (an estimated 1 GiB of
      file), and the transfer then ends at QUIC's idle timeout.
      The self-hosted relay bounds its queue itself, sends no probes and
      closes a pair on an unexpected 25-byte message.
    - Address discovery is plain STUN (RFC 8489), Binding with
      XOR-MAPPED-ADDRESS, sent from the QUIC socket, over IPv4 and, from a
      dual-stack socket, over IPv6 at the same time (#403). IPv6 is asked
      only where a dial would go out from an address the device announces,
      so its hardware (EUI-64) address never reaches the STUN server. A
      round waits 700 ms; once one family has answered, the other gets
      150 ms more, and a second round is sent only when nothing answered.
      The default server is `stun.cloudflare.com:3478`; the self-hosted
      relay answers STUN too.
21. **Which relay.** Each side announces its relay in `HINTS` field 5.
    The relay path runs over the sender's relay. A receiver uses it only if
    it is `wss://` (or
    `ws://` on the same machine) and the same as the receiver's own relay
    setting (the case of scheme and host, a default port and a trailing `/`
    aside); otherwise the receiver tries direct paths only. When that
    leaves no path, or in privacy mode, it stops with an error at once; a
    sender that can see the mismatch in the receiver's `HINTS` does too. A
    receiver with no relay set uses none. The sender, by the same rule,
    links to its relay only when the receiver will use it too; otherwise
    it tries direct paths only and never contacts the relay (#301).
22. **Paths.** Direct addresses are tried at once; the relay path 1.2
    seconds later, or at once when no address was announced. The first
    connection whose handshake completes is used. A path that has not
    answered gets a fresh handshake attempt every 4 seconds, each allowed 10
    seconds, until the side gives up (20 seconds for the receiver): QUIC
    waits longer and longer between resending an unanswered handshake
    packet, so a path that starts working late would otherwise go unnoticed
    (#185). A relayed connection outside privacy mode also probes for a direct
    path and migrates onto it when one opens (#32):
    - Probing begins only after the Noise XXpsk3 + ML-KEM-768 handshake and
      mutual `Control::Confirm` complete, so a direct probe can never race a
      peer's initial path-selection `accept_bi()`. Both sides keep accepting
      direct QUIC handshakes on the same endpoint (pinned to the peer's
      single-use endpoint key) and periodically dial the peer's announced
      direct addresses, starting after 2 seconds and doubling the pause after
      each round up to 30 seconds (each handshake bounded to 4 seconds).
      Because the probe uses the same UDP socket, simultaneous NAT hole
      punching works and an accepting side learns the peer's live NAT-mapped
      address even when it had none in `HINTS`.
    - **Authentication chain and session binding:** A direct probe is bound to
      this exact relayed transfer (`main_conn`) by four layered checks:
      1. *Single-use Ed25519 RPK pinning:* The endpoint accepts and dials only
         the peer's single-use Ed25519 endpoint key exchanged inside
         CPace-encrypted `HINTS` (`Pinned` TLS 1.3 verifier).
      2. *Non-migratable incoming probes and non-dialable `RELAY_PEER`:*
         Incoming probes are accepted with a dedicated
         `ServerConfig::migration(false)` so an active probe can never be
         migrated onto `RELAY_PEER` or a spoofed UDP source, and `dialable` /
         `spawn_direct_sources` reject RFC 1112 `240.0.0.0/4` including
         `RELAY_PEER` (verified by
         `transport::tests::dialable_and_migration_never_dial_or_migrate_probe_onto_relay_peer`).
      3. *Dual TLS 1.3 exporter channel binding in `TDM0` and `TDA0`:* On each
         candidate probe, both sides export 32 bytes from `main_conn`
         (`EXPORTER-totaldrop-td0-migrate-main-v0`, RFC 8446 / RFC 5705) and 32
         bytes from `probe` (`EXPORTER-totaldrop-td0-migrate-probe-v0`),
         concatenate `main_exp || probe_exp` inside a `Zeroizing<[u8; 64]>`
         buffer, and derive direction-separated 32-byte tags via
         `blake3::derive_key`: `req_binding`
         (`"totaldrop TD0 migrate req binding v0"`) carried in `TDM0` and
         `ack_binding` (`"totaldrop TD0 migrate ack binding v0"`) carried in
         `TDA0`. Both tags are checked in constant time (`blake3::Hash`) before
         the responder selects the probe or the initiator sends `TDG0`. Because
         `TDG0` and `TDO0` travel on that exact same AEAD-authenticated,
         ordered, non-migratable bidirectional QUIC stream of `probe`, neither
         `TDM0`/`TDA0` nor `TDG0`/`TDO0` can be forged, reflected in the
         opposite direction, or replayed from another transfer or another probe
         (verified by
         `transport::tests::migration_rejects_mismatched_reflected_and_cross_probe_exporter_bindings`
         and
         `transport::tests::migration_rejects_cross_transfer_exporter_binding`).
      4. *Authenticated non-evicting `MainDcids` rewrite:* `PathSocket` records
         outgoing non-reset 1-RTT destination CIDs sent by our own endpoint to
         `RELAY_PEER` in a bounded non-evicting set of up to 16 DCIDs
         (filtering stateless resets via `ResetTokens::is_reset` and ignoring
         Long Header packets). `TDM0` (`TDM0 || req_binding[32] || count[1] ||
         dcids[count * 8]`) and `TDA0` (`TDA0 || ack_binding[32] || count[1] ||
         dcids[count * 8]`, `count` in `1..=16`) exchange those sets over the
         exporter-bound probe so each side learns the exact `main_conn` DCIDs
         its peer puts on the wire without trusting any untrusted relay frame,
         off-path UDP packet, or evictable ring, and stores them inline in
         `PathState` with no separate receive-path lock.
      - *Threat boundary (off-path vs. on-path forwarder):* An off-path
        attacker, untrusted relay, or UDP observer cannot complete a pinned
        probe handshake, forge `req_binding`/`ack_binding`, replay an older
        probe, or hijack an incoming probe onto `RELAY_PEER`. By contrast, an
        active *on-path* UDP forwarder sitting on the direct network path
        between the two devices can transparently forward the legitimate TLS
        1.3 probe handshake and subsequent QUIC datagrams through its own UDP
        socket, causing `PathSocket` to commit to that forwarder's UDP address.
        Even then, all `main_conn` traffic stays end-to-end encrypted under TLS
        1.3 + Noise XXpsk3 + ML-KEM-768 (zero plaintext exposure), and the
        residual impact is limited to DoS (dropping packets until the 8-second
        `Fallback` moves back to the relay) or observing the peer's public IP
        outside privacy mode; privacy mode (`relay_only`) disables direct
        probing entirely and drops all direct UDP in `PathState::RelayOnly`
        (T6). Updating the 35-locale privacy policy (`site/privacy/*.html`) for
        relay-to-direct migration and live NAT-mapped IP exposure is tracked as
        release blocker #870 before shipping #32 in the next `core` release.
    - **4-step commit exchange:** Once a direct probe completes, the receiver
      opens one bidirectional stream on its chosen probe and runs `TDM0` →
      `TDA0` → `TDG0` → `TDO0` (3 seconds per phase) so both sides pick the
      same probe even on a dual-dial race and never switch outgoing traffic
      before the other side commits. The sender first verifies `TDM0`'s
      `req_binding` and DCIDs and enters `RelayAcceptingDirect` (rewriting
      incoming `main_conn` short-header packets matching the peer's verified
      DCIDs and direct address to `RELAY_PEER` while keeping outgoing traffic
      on the relay) before sending `TDA0`; after verifying `TDA0`'s
      `ack_binding` and DCIDs, the receiver likewise enters
      `RelayAcceptingDirect`, sends `TDG0`, and waits on the reliable QUIC
      stream for `TDO0`; after reading `TDG0`, the sender disables incoming
      handshakes (`set_server_config(None)`), commits `UpgradedDirect`, parks
      and closes its relay link, and spawns a bounded cleanup task that writes
      `TDO0` + `FIN` on the reliable stream (so a dropped UDP packet is
      PTO-retransmitted while a peer with a zero stream window cannot stall
      `Fallback::watch`) until the receiver closes the probe; on reading
      `TDO0`, the receiver commits `UpgradedDirect`, parks and closes its relay
      link, disables `server_config`, and closes the probe with `"migrated"`.
      Both sides then watch the migrated path with `Fallback` so a later drop
      moves back onto the parked relay, and `set_server_config(None)` is always
      applied when migration exits.
    - QUIC continues on the exact same connection (`RELAY_PEER`), so TLS 1.3
      keys, Noise XXpsk3 + ML-KEM-768 session keys, verification words, peer
      certificates, and open streams remain unchanged. Older v0 peers stop
      accepting on the endpoint after setup, so probes time out without
      disturbing the relayed transfer (verified in both directions by
      `transport::tests::migration_to_older_v0_peer_does_not_interrupt_relayed_transfer`);
      a new sender paired with an older receiver continues dialing probes for
      the duration of the transfer, backing off to one round every 30 seconds.
      In privacy mode (`relay_only`),
      `transport::endpoint_for` initializes `PathSocket` directly in
      `PathState::RelayOnly` *before* Quinn's `EndpointDriver` starts (silently
      dropping all direct UDP sends and receives with a per-poll discard bound
      so a direct UDP flood cannot starve the driver, while keeping
      `server_config` enabled during setup solely so the incoming `RELAY_PEER`
      handshake succeeds, then calling `set_server_config(None)` once the
      relayed connection is chosen), so even pre-queued UDP packets trigger
      zero direct UDP packets—not even stateless resets—and the device neither
      probes nor answers direct handshakes.
    - The other way round is also done: a direct connection whose path goes quiet
      moves onto the relay (#185). Each side sends a QUIC keep-alive after 2
      seconds with nothing to send. A side that has received no datagram at
      all from the connection's direct address for 8 seconds opens its relay
      link and from then on sends what QUIC addresses to that direct address
      through the relay. Once a side watches its connection, datagrams from
      the relay are always handed to QUIC as if they came from that direct
      address, moved or not. QUIC therefore sees no address change and
      neither side migrates; each side moves on its own, and when only one
      direction dies, the side that stops hearing moves first and the other
      follows one wait later, both inside the 30-second idle timeout.
    - A side that moved goes back to sending directly as soon as a datagram
      arrives from the direct address again, which happens only if the other
      side still sends directly (it was paused, or never moved). Once both
      sides moved, nothing goes to the direct address, and the connection
      stays on the relay until it ends. A side whose own clock ran late by 2
      seconds or more (it was paused itself) gives the other side 2 more
      seconds before it moves. The watched address follows QUIC's remote
      address, so a peer whose NAT mapping changed is not taken for a silent
      one.
    - On going back, a side sends the last 4 datagrams it had sent through
      the relay once more, now to the direct address, with the ECN mark
      QUIC gave them, and only if that is still the connection's address
      (#435). They are QUIC packets as QUIC built them, so a copy the other
      side already has is dropped there as a duplicate (RFC 9000, section
      12.3); no new kind of message goes on the wire, only up to 4 extra
      copies. Without this, what went to the relay was lost when the other
      side was not on it, and QUIC, which doubled its wait before each
      resend while the path was gone, could leave the transfer standing
      still for 10 seconds or more. When one of them asks for an
      acknowledgement, which the last packets of a side that was sending
      usually do, its acknowledgement resets that wait and shows
      everything older as lost, which QUIC resends at once.
    - A side moves only when both use the same relay (item 21): the sender
      checks the receiver's `HINTS` field 5, and the receiver has a relay
      path only in that case. When a direct path wins, the relay link is
      parked: a connection to the relay it already has is closed at once,
      and it connects again only while the connection has moved, starting
      with the datagram that needs it; datagrams queued for the relay
      meanwhile are dropped. Back on the direct path, the link closes its
      connection after 30 seconds without sending. A side whose relay link
      has given up (refused, unreachable, or out of the limits below) does
      not move, and goes back to the direct path if it had moved. A direct
      datagram that arrives within 0.5 seconds of the move does not bring
      the side back: it may have been on its way already.
    - A relay link that sent datagrams and got nothing back pings the relay
      every 2 seconds; a pong counts as an answer. The relay drops datagrams
      while the other device is not there, so without this a link waiting
      for a side that moves later would be taken for a dead one.
    - A stream may have 8 MiB in flight and a connection 16 MiB, so a path
      with a long round trip is not held to window / RTT (#185). An honest
      client never has more than that in flight on one connection, which
      also bounds what a relay holds for it. The Cloudflare relay also
      enforces a bound of its own with probes (item 20, #190).
    - A relay link that loses its connection, or does not get one, connects
      again after 0.5 seconds, doubling up to 4 seconds, and gives up after
      10 tries in a row that ended without carrying any datagram from the
      other device (sessions the link closes itself while parked do not
      count, #460). Both the link and the relays keep the limits below across
      reconnects (#189, #190). When datagrams went out and nothing at all (no
      datagram, no pong to those pings) came back for 10 seconds, the link
      drops the connection and connects again: a dead TCP connection is
      otherwise reported only after minutes, long past QUIC's idle timeout.
      No write to the relay waits longer than those 10 seconds either,
      the keep-alive ping and the closing of the connection included: a
      relay that stopped reading would otherwise hold the link in a write
      with a full send buffer, where it cannot notice anything (#424).
    - When the operating system reports that the active default network
      changed (`ConnectivityManager` on Android, #32; decision 0018), a
      watched direct connection moves onto the relay at once without waiting
      out the 8-second silence (going back as usual if direct datagrams keep
      arriving past the 0.5-second window), and an open, dialling or
      backed-off relay link drops the socket on the old route and connects
      again at once (resetting the consecutive-refusal count at most 10
      times per transfer).
23. **Relay limits.** Per pair: 6 hours from the first sign-in, and 32 GiB
    sent per key across reconnects are the code defaults on both relays; ten
    seconds to sign in (#190). Both relays accept `SESSION_BYTES` and
    `SESSION_TIME_MS` overrides (ADR 0027), which `relay.totaldrop.app` will
    use to lower its early-stage hosted cap to 2 GiB and 2 hours once a
    client release carrying the upfront pre-flight check ships. Direct
    peer-to-peer transfers carry no byte or duration cap from TotalDrop.
    When a sender uses `--relay-only` — or neither side announces any
    dialable direct address — against the default hosted
    `relay.totaldrop.app`, the client checks the conservative estimated
    relay wire size upfront against `HOSTED_RELAY_MAX_BYTES` (2 GiB) before
    connecting; custom self-hosted `--relay` addresses and direct P2P
    transfers are never blocked by this pre-flight check. Both relays count
    each received datagram frame toward the sender's byte limit before
    checking whether the peer is connected or backpressured, so frames
    dropped by the relay for an absent or slow peer still count against that
    key's allowance. Once a pair reaches its byte or time limit, further
    sign-ins on that pair are refused until its window expires. Both relays
    refuse an upgrade that carries `Origin` with HTTP 403 (#450), accept
    only the pair path `/v0/relay/<key A>-<key B>` and forward only to the
    other key of that pair. The self-hosted relay also refuses a key that
    signed in on another pair within that window, caps each connection at
    8 MiB/s, keeps at most 100,000 pair totals in memory under a
    random-keyed hash until their window ends (evicting the oldest inactive
    pair if full, and refusing new pairs if all slots hold live pairs; OS
    and proxy connection limits are reached well before 100,000 live pairs,
    bounding full-table refusal as a denial-of-service vector), and closes a
    connection after 60 seconds without datagrams (pings do not count),
    which ends the other side too. The Cloudflare relay keeps each pair's
    start time and per-key byte counts in the `Pair` object's storage until
    its session-window alarm deletes them, and drops datagrams for a
    connection with 32 MiB unanswered (item 20). Neither logs client data or
    stores addresses; the self-hosted relay keeps nothing on disk.

## Section 8, continued: progress

24. **The receiver reports progress** (#211). Before, the sender counted a
    chunk as sent once QUIC had taken it. QUIC takes data up to the
    receiver's connection window (16 MiB) beyond what the receiver has
    read, and the receiver writes up to four chunks after reading them, so
    the sender's bar could run about 20 MiB ahead of what had arrived, and
    a small file showed as done at once.
    - A sender that understands reports sets `offer` field 7 (`true`).
      The field is outside the signed fields 1–4; like everything on the
      control stream, the session keys of section 6 (the handshake)
      protect it.
    - A receiver that sees field 7 sets `accept` field 3 (`true`) and then
      sends `{0: "received", 1: transfer ID, 2: bytes}`: the bytes it has
      decrypted and written to partial files so far, over all files,
      including a file whose hash later fails. It sends one at most every
      250 ms, and only when the number changed.
    - The sender shows only what `received` reports. A report above the
      bytes the receiver asked for, not larger than the one before, or for
      another transfer is a protocol error. When every `entry_done` has
      come, the sender shows everything as sent.
    - Older versions: an old receiver ignores field 7 and never sends
      `received`, which it would not have understood either way. An old
      sender ignores `accept` field 3, and a new receiver never sends
      `received` to it, since an old sender would stop on the unknown
      message. With an old receiver, the sender shows a lower bound:
      the files the receiver confirmed with `entry_done`, or the bytes it
      has handed to QUIC less 32 MiB (the bound above, rounded up),
      whichever is larger, checked every 250 ms. A file smaller than that
      shows no progress until it has arrived whole.
    - Absent fields 7 and 3 mean `false`. A report reveals nothing the
      other side does not see anyway: the data arriving.

## Section 8, continued: texts

25. **A text is a file marked to be shown** (#313). A person can send a
    short text, such as a link, instead of files.
    - The sender offers it as one file entry (UTF-8, at most one chunk,
      1 MiB), with the same content key, chunk encryption and hash as any
      file, and sets `offer` field 8 (`true`).
    - Like field 7, field 8 is outside the signed fields 1–4 and is
      protected by the session keys. It changes only how the receiver
      shows what the signed manifest holds, so the signed bytes of a text
      offer are those of the same file offer, and an old receiver's
      signature check is unchanged.
    - A receiver takes an offer as a text only when field 8 is set and
      the manifest holds exactly one entry: a file at the top level (a
      path of one name) of 1 byte to 1 MiB. Anything else marked as a text
      is received as files.
    - A receiver that shows texts receives it in memory and writes nothing
      to disk. It accepts entry 0, reads its one data stream, checks the
      hash and that the content is UTF-8, and reports the entry with
      `entry_done`. A hash that does not match, or content that is not
      UTF-8, is reported as failed (`ok = false`) and nothing is shown or
      saved; the sender says that one file failed.
    - A receiver may also save a text like any file (the core's default
      `accept` does): then it is placed in the destination under its name.
    - The command line checks the destination folder before it connects,
      when it does not yet know that a text will come; a text then goes to
      standard output and the folder is not used.
    - Older versions: an old receiver ignores field 8 and saves the text
      as the file it also is; every sender names it `text.txt`
      (`totaldrop_core::TEXT_FILE`). An old sender never sets it. Absent
      means `false`.
    - The receiver shows a text as data: it never opens a link on its own.
      When the entire received text is a single `http://` or `https://` web
      URL (`totaldrop_proto::single_web_url`, capped at `MAX_WEB_URL_BYTES` =
      2048 UTF-8 bytes both before and after normalization, refusing
      userinfo, backslashes, invisible marks, obfuscated IPv4, and
      IPv4-mapped IPv6, and normalizing IDNs to ASCII Punycode, #53), the
      apps may offer an "Open link" action that opens the browser only after
      an explicit confirmation showing the normalized destination address.
      The command line names control, format and separator characters
      (`U+202E`, `U+001B`, a `\r` inside a line) instead of letting a
      terminal act on them; the joiners `U+200C`/`U+200D` stay, since
      scripts need them. The apps show a text the same way, as plain
      text, and copy it as it came (#326). Look-alike letters are not
      caught.

## Section 4, continued: post-quantum hybrid device certificates (v1)

26. **Hybrid device certificates (`Ed25519 + ML-DSA-65`)** (#42). Protocol v1
    adds FIPS 204 ML-DSA-65 signatures alongside Ed25519 on device
    certificates so a future quantum computer cannot forge device identities,
    while keeping Ed25519 assurance intact if ML-DSA-65 ever weakens.
    - **Wire format (`Certificate`, `crates/totaldrop-proto/src/wire.rs`).**
      Deterministic CBOR map with small integer keys:

      | Key | Field | v0 (`version = 0`) | v1 (`version = 1`) |
      | --- | --- | --- | --- |
      | 1 | `version` | `0` | `1` |
      | 2 | `signing_key` | Ed25519 public key (32 bytes) | Ed25519 public key (32 bytes) |
      | 3 | `static_key` | X25519 Noise static key (32 bytes) | X25519 Noise static key (32 bytes) |
      | 4 | `kem_key` | ML-KEM-768 encapsulation key (1184 bytes) | ML-KEM-768 encapsulation key (1184 bytes) |
      | 5 | `created` | Unix timestamp (seconds) | Unix timestamp (seconds) |
      | 6 | `signature` | Ed25519 signature (64 bytes) | Ed25519 hybrid signature (64 bytes) |
      | 7 | `pq_signing_key` | Forbidden (`WireError::Field(7)`) | ML-DSA-65 verifying key (1952 bytes) |
      | 8 | `pq_signature` | Forbidden (`WireError::Field(8)`) | ML-DSA-65 hybrid signature (3309 bytes) |

      A v0 certificate encodes identically to earlier releases (6 fields). A v1
      certificate encodes to ~6,603 bytes (~6,619 bytes sealed with a 16-byte
      AEAD tag), fitting comfortably inside the 16 KiB `MAX_MAILBOX_BODY`
      limit without server changes. Unknown versions (`> 1`) are rejected
      with `WireError::Field(1)`, v0 certificates carrying keys 7 or 8 are
      rejected so unverified PQ material cannot be smuggled, and v1
      certificates missing key 7 or 8 fail with `WireError::Missing(7)` /
      `WireError::Missing(8)` (or `WireError::Field` on wrong type or size).
      The wire parser is fuzzed by `fuzz/fuzz_targets/hybrid_certificate.rs`
      and `fuzz/fuzz_targets/wire.rs`.
    - **Signed bytes and hybrid combiner (`crates/totaldrop-crypto/src/identity.rs`).**
      `Certificate::signed_bytes` is always recomputed canonically from the
      parsed body fields: keys 1–5 in v0, and keys 1–5 plus 7 (`pq_signing_key`)
      in v1, excluding signature keys 6 and 8. In v1, both signatures are
      domain-separated and cross-key-bound:
      - Ed25519 signs `"totaldrop-cert-v1\0ed25519\0" || ed_public (32) || pq_public (1952) || signed_bytes`
        and is verified with RFC 8032 strict checks (`verify_strict`).
      - ML-DSA-65 signs `"ml-dsa-65\0" || ed_public (32) || signed_bytes`
        using FIPS 204 deterministic `ML-DSA.Sign` (`rnd = 0^256`) with
        explicit FIPS 204 context string `HYBRID_CERT_CONTEXT = "totaldrop-cert-v1"`
        (FIPS 204 internally absorbs `tr = SHAKE256(pq_public, 64)` and the
        context string).
      - Verification (`verify_hybrid_signature`) is an AND-combiner: both
        halves are evaluated whenever input lengths match, and verification
        fails with `Error::Inauthentic` if either half fails. There is no
        single-algorithm fallback.
      - Deterministic known-answer test vectors (KATs) covering both
        primitives and full v1 CBOR certificates live in
        `crates/totaldrop-crypto/src/identity.rs`
        (`hybrid_signature_known_answer_vectors`) and
        `crates/totaldrop-core/src/pairing.rs`
        (`deterministic_v1_certificate_kat`), together with negative tests
        for single-half tampering, cross-key substitution, and cross-domain
        substitution.
    - **Compatibility rule for older devices and anti-downgrade
      (`crates/totaldrop-core/src/pairing.rs`).**
      - Deployed v0 devices exchange certificates in mailbox phase `"confirm"`
        *before* `"hints"` carries `Hints.versions`, and reject any
        certificate with `version != 0`. Accordingly, `pairing::VERSIONS`
        remains `[0]` until the complete v1 wire protocol ships (which
        negotiates versions before/alongside v1 certificate exchange and
        binds the negotiated version into the v1 Noise prologue).
      - Version negotiation (`negotiate_version`) always chooses the highest
        version supported by both peers. Because `Hints` is AEAD-authenticated
        under the CPace-derived mailbox key (`K_mailbox`), an unauthenticated
        network attacker cannot strip version `1` from `Hints.versions`.
      - When a v1-capable device talks to a v0-only device, they negotiate
        version `0` and exchange classical Ed25519 v0 certificates. If a v1
        certificate is nevertheless presented under negotiated version `0`,
        `verify_certificate_for_version` still verifies *both* Ed25519 and
        ML-DSA-65 halves and never silently ignores the post-quantum half.
      - Whenever version `1` (or higher) is negotiated, a hybrid v1
        (`Ed25519 + ML-DSA-65`) certificate is mandatory:
        `verify_certificate_for_version` rejects any `version == 0`
        certificate with `Error::WrongCode`, preventing silent downgrade to
        classical-only device authentication.

27. **Offline link URL format** (#36 — *pending ADR 0027/0028; primitives
    only in part 1/3, server and client endpoints land in follow-up parts
    2–3*). An offline link names an encrypted container on a store server and
    carries the 32-byte secret `link_key` needed to decrypt it:
    - Web form: `https://totaldrop.app/l#<b64url(container_id)>.<b64url(link_key)>`.
    - App scheme form: `totaldrop://l/<b64url(container_id)>.<b64url(link_key)>`.
    - Both fields use strict canonical unpadded RFC 4648 base64url:
      22 characters for the 16-byte random `container_id` and 43 characters
      for the 32-byte random `link_key`.
    - Parsers reject inputs longer than `MAX_LINK_BYTES` (1024 bytes) before
      allocating, strip `INVISIBLE_FORMAT` characters, trim whitespace,
      reject any `?` query string, reject `http://`, reject `=` padding,
      and reject non-canonical trailing bits.
    - On HTTPS links the secret `link_key` lives strictly in the `#`
      fragment so web servers, HTTP proxies, and CDN edge sampling never
      receive it.

28. **Offline container encryption** (#36 — *pending ADR 0027/0028*). From
    the random `link_key` (32 bytes) and `container_id` (16 bytes), both
    sides derive two domain-separated keys using BLAKE3 `derive_key`:
    - `K_manifest = derive_key("totaldrop TD0 link manifest", link_key || container_id)`
    - `K_content  = derive_key("totaldrop TD0 link content",  link_key || container_id)`
    - The manifest is a deterministic CBOR map `LinkManifest` with ascending
      integer keys (encoded/decoded with the zero-DOM streaming CBOR cursor):
      `{1: container_id (16 B), 2: entries (array of Entry), 3: total_size (u64), 4: chunk_size (u64, must be 1 MiB), 5?: text (bool)}`.
    - Each call to `seal_link_manifest` draws a fresh 24-byte random `salt`
      from the OS CSPRNG, derives a per-seal ChaCha20-Poly1305 subkey
      `K_seal = derive_key("totaldrop TD0 link manifest seal", K_manifest || container_id || salt)`,
      seals the manifest under `K_seal`, nonce `[0u8; 12]`, and
      `AAD = "totaldrop TD0 link manifest" || container_id || salt` (67 bytes),
      and prepends `salt` to the ciphertext (`salt[24] || ciphertext || tag[16]`,
      40 bytes overhead). Because every seal derives a fresh 256-bit AEAD key
      from a 192-bit random salt, retrying a seal under the same
      `(link_key, container_id)` cannot reuse a keystream or Poly1305 one-time
      key. The receiver MUST verify that the decrypted `manifest.container_id`
      equals the `container_id` parsed from the link, validate every `SafePath`
      and size/entry limit, and check each file's BLAKE3 hash before placing it
      using the same no-clobber path-confinement rules as section 8.
    - Each entry's file chunks are sealed with `EntryCipher::new(&K_content, container_id, entry_index)`
      using the same 1 MiB STREAM construction as section 8.
      **Single-use `(K_content, container_id)` invariant (MUST):** because
      `EntryCipher` derives both the per-entry ChaCha20-Poly1305 key and the
      7-byte nonce prefix deterministically from `(K_content, container_id, entry_index)`,
      one `(K_content, container_id)` pair MUST be used for at most one
      immutable upload and MUST NEVER be used to re-encrypt modified plaintext
      chunks (doing so would reuse the ChaCha20 keystream and Poly1305 one-time
      key). Any retry, resume-from-scratch, or content edit MUST generate a
      fresh random `link_key` and allocate a new `container_id`; the store
      server also enforces immutability by refusing duplicate `PUT …/manifest`
      or `PUT …/chunks/<entry>/<idx>` writes with HTTP `409 Conflict` (item 29).

29. **Store HTTP API, stateless HMAC-SHA-256 / SHA-256 PoW, expiry,
    revocation and abuse reporting** (#36 — *pending ADR 0027/0028; wire
    contract only in part 1/3*). Store server implementations share one
    HTTP/1.1 contract:
    - **Browser rejection (T9):** any request carrying an `Origin` header
      (case-insensitive) receives HTTP `403 Forbidden`
      (`text/plain; charset=utf-8`, body `"browsers are not served\n"`)
      immediately, before rate-limit accounting, PoW verification, or body
      reading. TotalDrop clients never send `Origin`.
    - **Identifiers and headers:** `<id>` in `/v0/store/<id>/...` is the
      22-character canonical unpadded base64url encoding of `container_id`.
      `<entry>` and `<idx>` are strict canonical decimal `u32` values
      (`0` or `[1-9][0-9]{0,9}`, bounded by `MAX_ENTRIES` and `MAX_CHUNKS`).
      `Authorization: Bearer <token>` carries the 43-character canonical
      unpadded base64url encoding of a 32-byte `upload_token` or
      `delete_token`. Control messages use `application/cbor`; encrypted
      manifests and chunks use `application/octet-stream`.
    - **Stateless HMAC-SHA-256 / SHA-256 proof-of-work** (native to both
      Rust `hmac`/`sha2` and Workers WebCrypto `crypto.subtle`, with zero
      hand-rolled hash implementations):
      - `GET /v0/store/challenge` returns `200 OK` with CBOR `PowChallenge`
        `{1: nonce (32 B), 2: difficulty_bits (u8, <= 32), 3: expires_at (u64), 4: mac (32 B)}`,
        where `mac = HMAC-SHA-256(server_secret, "totaldrop TD0 store challenge" || nonce || [difficulty_bits] || u64be(expires_at))`
        (70-byte input).
      - A `PowSolution` `{1: nonce, 2: difficulty_bits, 3: expires_at, 4: mac, 5: counter (u64)}`
        is valid iff `difficulty_bits <= 32` (`MAX_POW_DIFFICULTY = 32` is
        strictly a wire/parser safety ceiling, not an operational default;
        servers issue lower difficulties, typically `16..=20` leading zero
        bits), `now < expires_at`, `mac`
        verifies in constant time, `nonce` has not been spent yet (held in
        a single-use replay set until `expires_at`), and
        `leading_zero_bits(SHA-256("totaldrop TD0 store pow" || nonce || [difficulty_bits] || u64be(expires_at) || mac || u64be(counter))) >= difficulty_bits`
        (104-byte input).
    - **Allocation, write-once upload, download, revocation, and abuse reporting:**
      - `POST /v0/store/alloc` accepts CBOR `StoreAllocRequest`
        `{1: pow (PowSolution), 2: ttl_secs (3600..=604800), 3: delete_token_hash (32 B), 4: declared_bytes (<= MAX_CONTAINER_BYTES), 5: manifest_bytes (40..=MAX_ENCRYPTED_MANIFEST_BYTES)}`
        and returns `201 Created` with CBOR `StoreAllocResponse`
        `{1: container_id (16 B), 2: upload_token (32 B), 3: expires_at (u64)}`.
        Early-stage hosted defaults are `100 MiB`/container and `1 GiB`
        global cap (pending `ADR 0027` / `ADR 0028`, #751); self-hosted
        servers may configure up to `MAX_CONTAINER_BYTES` (`1 GiB`).
      - `PUT /v0/store/<id>/manifest`, `PUT /v0/store/<id>/chunks/<entry>/<idx>`,
        and `POST /v0/store/<id>/finalize` authenticate via Bearer `upload_token`.
        To keep uploads write-once server-side as well, the store server MUST
        refuse a second `PUT /v0/store/<id>/manifest` and any overwrite of an
        already-uploaded `PUT /v0/store/<id>/chunks/<entry>/<idx>` with HTTP
        `409 Conflict`.
      - `GET /v0/store/<id>/manifest` and `GET /v0/store/<id>/chunks/<entry>/<idx>`
        return `200 OK` only when finalized, not deleted, and `now < expires_at`
        (hard lifetime bounded to `1 hour..=7 days`).
      - `DELETE /v0/store/<id>` with `Authorization: Bearer <delete_token>`
        verifies `SHA-256("totaldrop TD0 store delete" || delete_token) == delete_token_hash`
        (58-byte input) in constant time and immediately deletes metadata,
        manifest, and all chunks.
      - `POST /v0/store/<id>/report` accepts CBOR `AbuseReport`
        `{1: category ("malware" | "illegal" | "harassment" | "spam" | "other"), 2?: note (<= 512 B, sanitized)}`
        carrying only the opaque `<id>` and never the `link_key`.

## Known limits, to be closed before 1.0

- The rendezvous server has no per-client rate limiting yet. Adding it
  without logging addresses needs a design: short-lived in-memory counters.
- Wire messages (including `offer` manifests up to 16 MiB and 100 000
  entries) are now encoded and decoded directly with a zero-DOM streaming
  CBOR cursor (`crates/totaldrop-proto/src/cbor.rs`, #47), without changing
  the v0 wire format or building an intermediate `ciborium::Value` tree.
  Memory use is linear in the manifest size and bounded (measured in
  `crates/totaldrop-proto/tests/manifest_memory.rs` and fuzzed by
  `fuzz/fuzz_targets/wire.rs`); only the framed ciphertext/plaintext buffer
  (up to 16 MiB) and the final `Manifest` remain in memory. A multi-frame
  streaming manifest for v0.1 can still remove even that 16 MiB buffer if
  future transfer sizes exceed v0's limits.
- Secrets inside third-party library types (snow's Noise handshake state) are
  wiped only as far as those libraries do it; `chacha20poly1305`, `ml-kem`,
  and `ml-dsa` enable their `zeroize` features (#678, #42).

## Not in this slice yet

These parts of v0 are not implemented yet:

- the parts of privacy mode beyond relay only: Tor and size padding;
- resuming a transfer (the `accept` bitmaps are always empty);
- hosted offline link store deployment (pending ADR acceptance), saved
  contacts and accounts.

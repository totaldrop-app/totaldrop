- **Servers, Cloudflare Workers:** Harden rendezvous, relay, and mail
  Workers plus the Rust servers against unclaimed lingering-socket lockout,
  pipelined socket/HELLO races, zombie mailbox resurrection, malformed relay
  datagram frames, unretried directory RPCs, `O(N)` nameplate scans,
  restricted `security@`/`privacy@` fan-out refusal, and auto-reply /
  catch-all mail loops (#768).

- **Core:** Validate incoming direct migration probe source addresses with
  a stateless QUIC Retry before allocating a handshake slot, so spoofed
  Initial packets cannot occupy probe slots (#920).

- **Core:** Enable `zeroize` on `chacha20poly1305` and `ml-kem`, wipe
  transient handshake and control-message secret buffers on drop, and add
  negative handshake tests (#678).

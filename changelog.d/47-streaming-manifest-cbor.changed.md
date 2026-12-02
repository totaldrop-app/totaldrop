- **Core:** Decode and encode wire messages, including transfer manifests up
  to 16 MiB and 100 000 entries, with a zero-DOM streaming CBOR cursor so
  manifest memory stays linear and bounded instead of spiking to ~1 GiB
  while keeping the v0 wire format unchanged (#47).

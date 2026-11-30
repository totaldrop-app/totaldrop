- **Core:** Update `curve25519-dalek` to 5.1.0 to resolve RUSTSEC-2026-0620,
  an arithmetic bug in its AVX-512 backend; TotalDrop never enabled that
  backend, so released builds were not affected (#687).

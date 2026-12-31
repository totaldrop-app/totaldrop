---
slug: 2026-12-06-hybrid-handshake-tamarin
title: Proving TotalDrop's post-quantum hybrid handshake in Tamarin
date: 2026-12-06
category: security
i18nKey: hybridHandshake
issues: 41, 42, 251
summary: formal/hybrid-handshake.spthy verifies 15 Tamarin lemmas and 7 single-fault mutants across CPace, Noise XXpsk3, ML-KEM-768, and the 4-word SAS—bringing CI to 8 models, 100 lemmas, and 44 mutants.
---

Security claims are only as strong as the evidence behind them. In `#41`, we merged [formal/hybrid-handshake.spthy](https://github.com/totaldrop-app/totaldrop/blob/main/formal/hybrid-handshake.spthy), a symbolic Tamarin Prover model of TotalDrop's Protocol v0 transfer handshake (`H1`), along with seven single-fault mutation checks in `formal/mutants.py`.

## What the H1 model proves

The v0 handshake combines four layers before a single file chunk is transmitted:

- **One-attempt PAKE:** `CPace` over `ristretto255` derives a short-lived shared secret from the canonical transfer code, authenticating the mailbox certificate exchange and burning wrong guesses immediately.
- **Classical Noise handshake:** `Noise_XXpsk3_25519_ChaChaPoly_BLAKE2b` mixes the PAKE output via `MixKeyAndHash(psk)` and establishes ephemeral and static X25519 keys.
- **Post-quantum encapsulation:** The receiver encapsulates a NIST `ML-KEM-768` shared secret and mixes it into the final transport key schedule so recorded traffic stays safe against harvest-now, decrypt-later adversaries.
- **Key confirmation and 4-word SAS:** Symmetric key confirmation finishes the handshake while both peers hash the full transcript with `BLAKE3` into four BIP-39 verification words.

Across **15 machine-checked Tamarin lemmas**, `hybrid-handshake.spthy` proves post-quantum HNDL secrecy, classical fallback secrecy, forward secrecy, mutual key and peer agreement, SAS man-in-the-middle resistance, CPace secrecy, mailbox authentication, directional domain separation, remote static pinning, and non-vacuity sanity traces.

## Catching weak proofs with mutation testing

Formal proofs can accidentally pass vacuously if a model rule is unreachable or overly constrained. Every Tamarin model in `formal/` is therefore paired with deliberate single-fault **mutants** in `formal/mutants.py`: intentionally broken protocol variants (such as dropping ML-KEM mixing, skipping key confirmation, or breaking transcript binding) where CI **requires** Tamarin to find an attack.

Alongside `H1`, our seven Ghost Ring account models (`A1` membership chain, `A2` transparency log, `A3` rotation freshness, `A3b` ring-secret confidentiality in `formal/hayalet-halka-gizlilik.spthy`, `A4a` account recovery, `A4b` strict mode, and `A4c` fork resolution in `formal/ghost-ring-fork.spthy`) plus the `A5` TLA+ timing model (`formal/GhostRingTiming.tla`) mean CI now verifies:

- **8 Tamarin models** (`formal/*.spthy`)
- **100 Tamarin lemmas** (62 universal security and helper properties plus 38 non-vacuity sanity traces) proved individually by `formal/check.sh`
- **44 single-fault mutants** verified as caught by `formal/mutants.py`

The formal workflow downloads fixed versions of **Tamarin 1.12.0** and **Maude 3.5.1** and verifies both archives against pinned SHA-256 digests before running a single proof. See [formal/README.md](https://github.com/totaldrop-app/totaldrop/blob/main/formal/README.md) for instructions to reproduce every check locally.

## Preparing Protocol v1 hybrid device certificates

In `#42`, we also added FIPS 204 **ML-DSA-65** alongside Ed25519 in `crates/totaldrop-crypto/src/identity.rs` for upcoming Protocol v1 device certificates, complete with domain-separated cross-key binding, `ZeroizeOnDrop` seed protection, and a dedicated `cargo-fuzz` harness (`fuzz/fuzz_targets/hybrid_certificate.rs`, part of TotalDrop's 9 fuzz targets at the time). Protocol v0 remains active on the wire until the full v1 handshake cutover and threat-model revision are complete.

## Verify and read more

- **Security overview:** Read the plain-language [Security overview](/#security) on the homepage.
- **Reproduce locally:** Follow [formal/README.md](https://github.com/totaldrop-app/totaldrop/blob/main/formal/README.md) to run `formal/check.sh` and `formal/mutants.py`.
- **Threat model:** Review assumptions and adversary boundaries in [docs/tehdit-modeli.md](https://github.com/totaldrop-app/totaldrop/blob/main/docs/tehdit-modeli.md).

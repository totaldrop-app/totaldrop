---
slug: 2026-12-04-hybrid-handshake-tamarin
title: Proving TotalDrop's post-quantum hybrid handshake in Tamarin
date: 2026-12-04
category: security
i18nKey: hybridHandshake
issues: 41, 42, 251
summary: formal/hybrid-handshake.spthy verifies 15 Tamarin lemmas and 7 single-fault mutants across CPace, Noise XXpsk3, ML-KEM-768, and the 4-word SAS—bringing CI to 7 models, 76 lemmas, and 34 mutants.
---

Security claims are only as strong as the evidence behind them. In commit `2796be8` (`#41`), we merged [formal/hybrid-handshake.spthy](https://github.com/totaldrop-app/totaldrop/blob/main/formal/hybrid-handshake.spthy), a symbolic Tamarin Prover model of TotalDrop's Protocol v0 transfer handshake (`H1`), along with seven single-fault mutation checks in `formal/mutants.py`.

## What the H1 model proves

The v0 handshake combines four layers before a single file chunk is transmitted:

- **One-attempt PAKE:** `CPace` over `ristretto255` derives a short-lived shared secret from the transfer code words, authenticating the mailbox certificate exchange and burning wrong guesses immediately.
- **Classical Noise handshake:** `Noise_XXpsk3_25519_ChaChaPoly_BLAKE2b` mixes the PAKE output via `MixKeyAndHash(psk)` and establishes ephemeral and static X25519 keys.
- **Post-quantum encapsulation:** The receiver encapsulates a NIST `ML-KEM-768` shared secret and mixes it into the final transport key schedule so recorded traffic stays safe against harvest-now, decrypt-later adversaries.
- **Key confirmation and 4-word SAS:** Symmetric key confirmation finishes the handshake while both peers hash the full transcript with `BLAKE3` into four BIP-39 verification words.

Across **15 machine-checked Tamarin lemmas**, `hybrid-handshake.spthy` proves post-quantum HNDL secrecy, classical fallback secrecy, forward secrecy, mutual key and peer agreement, SAS man-in-the-middle resistance, CPace secrecy, mailbox authentication, directional domain separation, remote static pinning, and non-vacuity sanity traces.

## Catching weak proofs with mutation testing

Formal proofs can accidentally pass vacuously if a model rule is unreachable or overly constrained. Every model in `formal/` is therefore paired with deliberate single-fault **mutants** in `formal/mutants.py`: intentionally broken protocol variants (such as dropping ML-KEM mixing, skipping key confirmation, or breaking transcript binding) where CI **requires** Tamarin to find an attack.

With `H1` added alongside our six Ghost Ring account models (`A1` membership chain, `A2` transparency log, `A3` rotation freshness, `A4a` account recovery, `A4b` strict verification mode, and `Privacy`), CI now checks:

- **7 Tamarin models** (`formal/*.spthy`)
- **76 security lemmas** proved individually by `formal/check.sh`
- **34 single-fault mutants** verified as caught by `formal/mutants.py`

The formal workflow downloads fixed versions of **Tamarin 1.12.0** and **Maude 3.5.1** and verifies both archives against pinned SHA-256 digests before running a single proof.

## Preparing Protocol v1 hybrid device certificates

Right after `H1` landed, commit `0c6d00a` (`#42`) added FIPS 204 **ML-DSA-65** alongside Ed25519 for upcoming Protocol v1 device certificates, complete with domain-separated cross-key binding, `ZeroizeOnDrop` seed protection, an AND-combiner verifier, anti-downgrade version negotiation, and a dedicated eighth `cargo-fuzz` target (`fuzz/fuzz_targets/hybrid_certificate.rs`). Protocol v0 remains active on the wire until the full v1 handshake cutover and threat-model update are complete.

Explore the full cryptographic stack and links to every model on the new [Security architecture](/security/) page.

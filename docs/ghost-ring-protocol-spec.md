# Ghost Ring Stage 2 Protocol Specification (Byte-Level Wire & Crypto Formats)

- **Status:** Draft Stage 2 protocol specification aligned with
  [ADR 0013](decisions/0013-ghost-ring-account.md) (superseding obsolete
  [ADR 0004](decisions/0004-mullvad-style-account.md)),
  [Ghost Ring design](account.md), formal verification suite
  [formal/](../formal/README.md) (`#251`; pieces `A1`–`A4b` on `main`,
  `A4c`/`A5` pending PR `#620`), and hybrid signing baseline (`#42`,
  pending PR `#721`).
- **Code:** none. Per ADR 0013 and `docs/account.md`, no production Rust,
  Cloudflare Worker, or app code for Ghost Ring may be written until the
  mandatory independent human cryptography review signs off on this
  specification and its companion
  [Independent Human Cryptography Review Brief](ghost-ring-crypto-review-brief.md).
- **Wording invariant:** For user-facing descriptions of Ghost Ring, state
  **"the server keeps no account"**. Never claim "a world first" or "the
  server knows nothing" (live IP addresses and traffic timing remain visible
  to servers and witnesses until OHTTP or Tor transport is added in a later
  stage).
- **Tracking issue:** `#37` (aligned with ADR 0013).

---

## 1. Cryptographic Primitives, Key Types & Hybrid Signatures

Ghost Ring combines standard primitives under explicit versioned encodings so
any algorithm can be rotated without changing ring identity semantics.

### 1.1 Key Inventory & Exact Sizes

| Symbol | Algorithm / Suite | Exact Sizes | Owner & Storage Rules | Exact Usage |
| --- | --- | --- | --- | --- |
| `IK_i` | Hybrid `Ed25519` + `FIPS 204 ML-DSA-65` | `ed_pk = 32 B`, `pq_pk = 1952 B` (combined `1984 B`); `ed_sig = 64 B`, `pq_sig = 3309 B` (combined `3373 B`) | Per device; `ML-DSA-65` `32 B` seed stored AEAD-wrapped under OS hardware key (**not** biometric-gated because `IK_i` signs on every transfer) | Signs weekly `rotate` records, contact offers, and single-use QUIC endpoint keys during Noise + ML-KEM handshakes |
| `AK_i` | Hybrid `Ed25519` + `FIPS 204 ML-DSA-65` | `pk = 1984 B`, `sig = 3373 B` | Per device; wrapping key **MUST require user verification** (biometric or PIN) in OS keystore / Secret Service | Management operations: `create`, `add`, `remove`, `rk_remove` (staying member), `reject_pending`, `policy`, `recovery_reject`, `change_phrase`, contact book append-only entries, `k_AB` re-key signatures, "Always accept" toggle |
| `KK_i` | **X-Wing** (`X25519 + ML-KEM-768`, `draft-connolly-cfrg-xwing-kem-09`) | `sk/seed = 32 B`, `pk = 1216 B` (`1184 B` ML-KEM-768 `ek` \|\| `32 B` X25519 `pk`), `enc = 1120 B` (`1088 B` ML-KEM-768 `ct` \|\| `32 B` X25519 `epk`), `ss = 32 B` | Per device, renewed periodically | Receives new ring secret `r_{e+1}` via RFC 9180 HPKE Base mode on every epoch change |
| `RK` | Hybrid `Ed25519` + `FIPS 204 ML-DSA-65` | `pk = 1984 B`, `sig = 3373 B` | Derived from 24-word BIP-39 phrase (`2048^24 = 2^264`, **256 bits** entropy after 8-bit checksum; `~2^128` post-quantum Grover security); **stored on NO device**; public key carried in chain (`create`, updated via `change_phrase`) | Strictly restricted to delayed `recovery_add`, strict-mode `rk_remove` (co-signed with a staying device's `AK`), and `resolve_fork` |
| `RKK` | **X-Wing** (`draft-connolly-cfrg-xwing-kem-09`) | `seed = 32 B`, `pk = 1216 B`, `enc = 1120 B` | Derived from same 24-word BIP-39 phrase; **stored on NO device**; public key carried in chain (`create`, updated via `change_phrase`) | Opens monthly recovery log record holding **ONLY** the latest ring head (never contact book, `k_AB`, petnames, or `r_e`) |
| `r_e` | `32 B` CSPRNG per epoch `e` | `32 B` | Held by every active device in epoch `e`; rotated on **every** chain record and distributed via 15-slot padded HPKE | Derives ring mailbox names, epoch ring X-Wing KEM key pair (`ring_kem_pk_e`), contact book encryption key, weekly rotation order, and key confirmation MAC |
| `k_AB` | `32 B` CSPRNG per contact pair `(Ring A, Ring B)` | `32 B` | Shared between two rings, synced inside encrypted contact book; **renewed on every device removal** via HPKE to peer ring's current `ring_kem_pk` + `AK` signature (**never** under old `k_AB`) | Derives directional contact mailbox names and live contact Noise pre-shared key (`psk`) |

### 1.2 OS Keystore Wrapping Rules

Because `ML-DSA-65` private keys cannot be held as non-exportable hardware keys
in Android Keystore or Linux Secret Service (and Ed25519 hardware backing is
available only on recent Android releases):

1. Every device stores its `32 B` `ML-DSA-65` seed (and Ed25519 seed where
   hardware Ed25519 is unavailable) as an AEAD-encrypted blob (`ChaCha20Poly1305`
   or OS-keystore AES-256-GCM) wrapped by a hardware-backed wrapping key.
2. For `AK_i`, the wrapping key **MUST** require explicit user verification
   (biometrics or device PIN) before unwrapping.
3. For `IK_i`, the wrapping key is hardware-bound without biometric gating so
   background transfers and weekly `rotate` operations remain usable.
4. All unwrapped secret seeds, `r_e`, `k_AB`, HPKE shared secrets, and X-Wing
   decapsulation keys MUST implement `Zeroize` / `ZeroizeOnDrop` in Rust with
   `#![forbid(unsafe_code)]`.

### 1.3 Hybrid `Ed25519 + ML-DSA-65` AND-Combiner

Ghost Ring reuses the `ml-dsa 0.1.2` (`default-features = false`,
`features = ["alloc", "zeroize"]`) + `ed25519-dalek` hybrid pattern proposed
in PR `#721` (pending `#721`; `#42`, `PQ_SIGNING_PUBLIC_SIZE = 1952`,
`PQ_SIGNATURE_SIZE = 3309`), with **distinct domain context strings** so Ghost
Ring signatures can never collide with transfer certificate signatures
(`totaldrop-cert-v1`):

- **Context strings by key role:**
  - `CTX_IK = b"totaldrop-ghost-ring-v1-ik"`
  - `CTX_AK = b"totaldrop-ghost-ring-v1-ak"`
  - `CTX_RK = b"totaldrop-ghost-ring-v1-rk"`
- **Wire encoding of a hybrid public key:** deterministic CBOR map `{ 1: ed_pk (32 B), 2: pq_pk (1952 B) }` (canonical concatenation `pk_bytes = ed_pk || pq_pk`, `1984 B`).
- **Wire encoding of a hybrid signature:** deterministic CBOR map `{ 1: ed_sig (64 B), 2: pq_sig (3309 B) }`.
- **Signing algorithm (`sign_hybrid(ctx, sk, message)`):**
  1. `ed_input = LP(ctx) || LP(b"ed25519") || ed_pk (32 B) || pq_pk (1952 B) || message`
  2. `ed_sig = Ed25519.Sign(ed_sk, ed_input)` (`64 B`).
  3. `pq_input = LP(ctx) || LP(b"ml-dsa-65") || ed_pk (32 B) || message`
  4. `pq_sig = ML-DSA-65.SignDeterministic(pq_sk, pq_input, ctx)` (`3309 B`; FIPS 204 internally absorbs `tr = SHAKE256(pq_pk, 64)` and `ctx`).
- **Verification algorithm (`verify_hybrid(ctx, pk, message, sig)`):**
  1. Enforce exact byte lengths (`ed_pk == 32`, `pq_pk == 1952`, `ed_sig == 64`, `pq_sig == 3309`). Reject immediately on mismatch.
  2. Verify `ed_sig` over `ed_input` using **strict RFC 8032 verification** (`verify_strict`, rejecting small-order and non-canonical points/scalars).
  3. Verify `pq_sig` over `pq_input` with FIPS 204 context `ctx`.
  4. Evaluate **both** halves; accept **if and only if** both return `Ok(())`. Single-algorithm fallback is strictly forbidden.

---

## 2. Length-Prefixed `HKDF-SHA-256` & Canonical Hash Registry

Per `docs/account.md`, all Ghost Ring internal key derivations and structured
hashes use **`HKDF-SHA-256`** (RFC 5869) and **`SHA-256`** with unambiguous
length-prefixed tuple framing and fixed-width numeric fields.

> **Relationship to `Purpose::Sync` (`totaldrop-crypto`):** Existing transfer
> sessions (`TD0`) use BLAKE3 `derive_key` contexts (`Purpose::SessionI2R`,
> `Purpose::Sas`, `Purpose::Inbox`, etc.). `Purpose::Sync` (`"totaldrop TD0 sync"`)
> remains reserved in `totaldrop-crypto` for legacy/non-ring v0 slots and is
> **not** used by Ghost Ring's ADR 0013 derivations. Ghost Ring uses the
> `HKDF-SHA-256` / `SHA-256` registry below exclusively, while live file
> transfer handshakes reuse TotalDrop's Noise + ML-KEM + STREAM transport layer
> fed by the derived contact `psk`.

### 2.1 Framing & Fixed-Width Encodings

- **Length-prefixed byte string `LP(x)`:** `u32_be(len(x)) || x` (4-byte unsigned
  big-endian length followed by raw bytes).
- **Protocol namespace prefix:** `NS = "totaldrop-ghost-ring-v1"`.
- **Canonical domain-separated hash `H(label, f_1, ..., f_k)` (32 B):**
  ```text
  H(label, f_1, ..., f_k) = SHA-256(LP(NS) || LP(label) || LP(f_1) || ... || LP(f_k))
  ```
- **Canonical `HKDF-SHA-256` extraction & expansion (`KDF(ikm, salt, label, f_1, ..., f_k, out_len)`):**
  ```text
  prk  = HKDF-Extract-SHA256(salt = salt, ikm = ikm)
  info = LP(NS) || LP(label) || LP(f_1) || ... || LP(f_k)
  out  = HKDF-Expand-SHA256(prk = prk, info = info, L = out_len)
  ```
- **Fixed-width integer & calendar encodings (zero locale/parsing ambiguity):**
  - `epoch`, `period_m`, `unix_secs`, `wtime`: `u64_be` (8 bytes).
  - `day`: `u64_be(floor(unix_secs / 86400))` (8 bytes, UTC day number since `1970-01-01`).
  - `month`: `u32_be(utc_year * 12 + (utc_month - 1))` (4 bytes, where `utc_month in 1..=12`).
  - `slot_index`, `leaf_index`, `op`: `u32_be` (4 bytes).

### 2.2 Complete Domain Label Registry

Every label below preserves the canonical labels from `docs/account.md` and
PR `#620` (pending `#620`) verbatim:

| Derived Object | Exact Formula | Output Size | Notes |
| --- | --- | --- | --- |
| Ring Identity `ring_id` | `H("ring", canonical_cbor(genesis_core))` | `32 B` | Immutable for ring lifetime. `genesis_core` is the deterministic CBOR map `{ 0: "gr_chain", 1: 1, 4: 0, 5: 0, 6: 1, 7: policy, 8: merkle_root_0, 10: expiry, 12: op_payload }` (explicitly excluding `ring_kem_pk`, `bound_root`, `hpke_slots`, `confirm_mac`, `signers`, and `signatures`), so `ring_id` is computed deterministically before deriving `ring_kem_pk_0`, HPKE `info`, and `confirm_mac_0`. 8-word (88-bit) fingerprint = first 11 bytes split into eight 11-bit big-endian BIP-39 English word indices (`0..2048`). |
| Record Body Digest `rec_body_digest` | `H("record body", canonical_cbor(ChainRecord keys 0..=12))` | `32 B` | Acyclic digest of `ChainRecord` body fields `0..=12` (including `ring_kem_pk`, optional `bound_root`, and `op_payload`, excluding `hpke_slots`, `confirm_mac`, `signers`, and `signatures`); bound into HPKE `aad` (Section 3.2) and `confirm_mac`. |
| HPKE Slots Digest `hpke_slots_digest` | `H("hpke slots", canonical_cbor(hpke_slots))` | `32 B` | Digest of the canonical 15-slot `ChainRecord.hpke_slots` array (key `13`); bound into `confirm_mac`. |
| Head Digest `head_digest_e` | `H("head", canonical_ring_head_bytes_e)` | `32 B` | Uniquely identifies an epoch head (canonical CBOR excluding outer transport envelope). |
| Record Digest `rec_digest` | `H("record", canonical_chain_record_bytes)` | `32 B` | Full signed `ChainRecord` (keys `0..=16`). Used for `RingHead.record_digest`, `prev_digest`, targeted `reject_pending(H(v))`, `recovery_reject(H(v))`, `resolve_fork(H(chosen))`, and out-of-band contact re-verification binding. |
| Merkle Leaf `leaf_i` (`i in 0..16`) | `H("leaf", u64_be(period_m), nonce_i (32 B), IK_i_pk (1984 B), AK_i_pk (1984 B))` | `32 B` | Active leaves re-salted with fresh 32 B `nonce_i` and randomly permuted on every membership version `period_m`; empty leaves are 32 B CSPRNG values. |
| Merkle Internal Node | `H("merkle node", left (32 B), right (32 B))` | `32 B` | Distinct `"merkle node"` label prevents leaf/internal second-preimage confusion. |
| Log Genesis Key `L_0` | `H("log first", ring_id)` | `32 B` | Transparency log key for genesis record (`e = 0`). |
| Log Epoch Key `L_{e+1}` | `H("log", head_digest_e)` | `32 B` | Transparency log key for records succeeding epoch `e`. |
| Log Monthly Recovery Key | `H("log recovery", RKK_pk (1216 B), month (4 B))` | `32 B` | Holds latest ring head encrypted via HPKE to `RKK` (Section 3.2; never contact book, `k_AB`, petnames, or `r_e`). |
| Log Default Recovery Proposal Key | `H("log recovery proposal", m_head_digest)` | `32 B` | Default-mode key for `recovery_add` against membership period `m` (where `m_head_digest` is the head digest of the latest membership record; unchanged by `rotate`). |
| Log Strict-Mode Proposal Queue Key | `H("log prop", m_head_digest)` | `32 B` | Unified strict-mode first-writer-wins queue for 1-AK `add`, 1-AK `remove`, `recovery_add`, `rk_remove`, `reject_pending`, and `recovery_reject`. |
| Log Fork Resolution Key | `H("log resolve", forked_head_digest)` | `32 B` | Dedicated key for `resolve_fork` referencing a forked head `forked_head_digest`. |
| Log Value Encryption Key | `KDF(ikm, salt, label = "log value key", L = 32)` | `32 B` | ChaCha20-Poly1305 key encrypting the log entry body (fresh 12 B random nonce, `AAD = LP("log value aad") || L_key`). Exact `(ikm, salt)` per log key: (1) `L_{e+1}`: `ikm = head_digest_e`, `salt = ring_id`; (2) `L_0`: `ikm = ring_id`, `salt = empty`; (3) `H("log recovery proposal", m_head_digest)` and `H("log prop", m_head_digest)`: `ikm = m_head_digest`, `salt = ring_id`; (4) `H("log resolve", forked_head_digest)`: `ikm = forked_head_digest`, `salt = ring_id`. Monthly recovery records under `H("log recovery", RKK_pk, month)` use RFC 9180 HPKE to `RKK` (Section 3.2), **not** this symmetric key. |
| Ring Mailbox Name (48h TTL) | `KDF(ikm = r_e, salt = ring_id, label = "mailbox ring", day, L = 16)` | `16 B` | Polled across `{day - 1, day, day + 1}` UTC (`±1 day` clock-skew tolerance). |
| Contact Mailbox Name (48h TTL) | `KDF(ikm = k_AB, salt = empty, label = "mailbox contact", target_ring_id (32 B), day, L = 16)` | `16 B` | Directional: sending to Ring A uses `target_ring_id = ring_A_id`; sending to Ring B uses `target_ring_id = ring_B_id`. Two directions never collide. |
| Catch-Up Mailbox Name (30d TTL) | `KDF(ikm = device_catchup_secret_i (32 B), salt = ring_id, label = "mailbox catchup", u64_be(e), L = 16)` | `16 B` | Used for offline devices catching up missed epochs up to 30 days. |
| Find-Again Mailbox Name (30d TTL) | `KDF(ikm = recovery_head_digest, salt = ring_id, label = "mailbox verify again", day, L = 16)` | `16 B` | Used to re-contact peers after `recovery_add` or `resolve_fork`. |
| Ring Epoch X-Wing Seed | `KDF(ikm = r_e, salt = ring_id, label = "ring kem seed", u64_be(e), L = 32)` | `32 B` | Input to X-Wing `DeriveKeyPair(seed)` yielding `(ring_kem_sk_e, ring_kem_pk_e)`. |
| Contact Book Encryption Key | `KDF(ikm = r_e, salt = ring_id, label = "contact book key", u64_be(e), L = 32)` | `32 B` | Encrypts append-only `ContactBookEntry` records synced inside the ring. |
| Key Confirmation MAC | `KDF(ikm = r_{e+1}, salt = ring_id, label = "key confirm", u64_be(epoch), rec_body_digest, H("hpke slots", canonical_cbor(hpke_slots)), L = 32)` | `32 B` | Computed before signing `ChainRecord` (with `epoch = e + 1` and `r_{e+1}` on epoch transitions, or `epoch = 0` and `r_0` on `create`), breaking any cycle with `RingHead`. Verified by every device decrypting `r_{e+1}`; mismatch MUST raise an explicit error (never silently drop). |
| Contact Handshake Noise PSK | `KDF(ikm = k_AB, salt = min(ring_A, ring_B) \|\| max(ring_A, ring_B), label = "contact noise psk", offer_id (32 B), L = 32)` | `32 B` | Feeds TotalDrop's Noise + ML-KEM live transfer handshake. |
| Recovery Key `RK` Ed25519 Seed | `KDF(ikm = bip39_seed, salt = empty, label = "recovery rk ed25519", L = 32)` | `32 B` | Derived from 24-word BIP-39 phrase (plus optional passphrase / 2nd factor). |
| Recovery Key `RK` ML-DSA-65 Seed | `KDF(ikm = bip39_seed, salt = empty, label = "recovery rk mldsa65", L = 32)` | `32 B` | Same recovery phrase; independent seed for FIPS 204 ML-DSA-65 keygen. |
| Recovery Key `RKK` X-Wing Seed | `KDF(ikm = bip39_seed, salt = empty, label = "recovery rkk xwing", L = 32)` | `32 B` | Same recovery phrase; input to X-Wing `DeriveKeyPair`. |
| Weekly Rotator Order Score | `KDF(ikm = r_e, salt = ring_id, label = "rotate order", u64_be(e), IK_i_pk (1984 B), L = 32)` | `32 B` | Devices sort ascending by score; device 0 rotates with jitter; remaining devices take over 24h before 7-day head expiry. |
| Optional Blinded FCM Wake Token | `KDF(ikm = mailbox_name (16 B), salt = device_push_secret (32 B), label = "fcm wake token", L = 32)` | `32 B` | Content-free wake token preventing any server table mapping mailboxes to devices. |

---

## 3. X-Wing KEM, RFC 9180 HPKE & Fixed 15-Slot Record Layout

### 3.1 Pinned X-Wing Specification (`draft-connolly-cfrg-xwing-kem-09`)

All Ghost Ring KEM operations are pinned to **`draft-connolly-cfrg-xwing-kem-09`**
(IETF CFRG X-Wing: hybrid `ML-KEM-768` + `X25519` + `SHA3-256` + `SHAKE256`):

- **Provisional HPKE `KEM_ID`:** `0x647a`
- **Combiner label:** `XWingLabel = 0x5c2e2f2f5e5c` (6 ASCII bytes: `\.//^\`)
- **Exact sizes:**
  - `sk` (seed): `32 B`
  - `pk`: `1216 B` = `ek_M (1184 B ML-KEM-768) || pk_X (32 B X25519)`
  - `enc` / `ct`: `1120 B` = `ct_M (1088 B ML-KEM-768) || ct_X (32 B X25519 ephemeral pk)`
  - `ss`: `32 B`
- **Key generation (`DeriveKeyPair(sk)`):**
  1. `expanded = SHAKE256(sk, 96)`
  2. `(ek_M, dk_M) = ML-KEM-768.KeyGen_internal(d = expanded[0..32], z = expanded[32..64])`
  3. `sk_X = expanded[64..96]`, `pk_X = X25519(sk_X, basepoint)`
  4. Return `(sk, ek_M || pk_X)`.
- **Combiner (`Combiner(ss_M, ss_X, ct_X, pk_X)`):**
  ```text
  ss = SHA3-256(ss_M || ss_X || ct_X || pk_X || 0x5c2e2f2f5e5c)
  ```

### 3.2 RFC 9180 HPKE Suite & Context `info` Bindings

- **Mode:** Base mode (`mode_base = 0x00`)
- **KEM:** `0x647a` (X-Wing `draft-connolly-cfrg-xwing-kem-09`)
- **KDF:** `0x0001` (`HKDF-SHA256`)
- **AEAD:** `0x0003` (`ChaCha20Poly1305`, `Nk = 32`, `Nn = 12`, `Nt = 16`)
- **Explicit HPKE `info` bindings (preventing cross-context ciphertext replay):**
  1. **Epoch secret distribution (`r_{e+1}` to device `i`'s `KK_i`):**
     ```text
     info = LP(NS) || LP("hpke ring secret") || ring_id (32 B) || u64_be(e + 1) || H("ik", IK_i_pk)
     ```
  2. **Monthly recovery head (to `RKK`):**
     ```text
     info = LP(NS) || LP("hpke recovery head") || ring_id (32 B) || month (4 B)
     ```
  3. **Contact offer (to peer ring's `ring_kem_pk_e`):**
     ```text
     info = LP(NS) || LP("hpke contact offer") || sender_ring_id (32 B) || receiver_ring_id (32 B) || receiver_head_digest (32 B)
     ```
  4. **Contact secret `k_AB` renewal after device removal:**
     ```text
     info = LP(NS) || LP("hpke contact rekey") || sender_ring_id (32 B) || receiver_ring_id (32 B) || sender_head_digest (32 B) || receiver_head_digest (32 B)
     ```
- **Associated data (`aad`):** for epoch secret distribution (`hpke_slots`),
  set to `LP("hpke aad") || rec_body_digest`, where
  `rec_body_digest = H("record body", canonical_cbor(ChainRecord keys 0..=12))`
  (Section 2.2 and Section 5.1). For monthly recovery heads, contact offers,
  and `k_AB` re-keys, `aad` is empty because `info` binds the exact ring ID(s),
  month or head digest(s), and contact offers / re-keys are additionally signed
  by `IK_i` / `AK_i`.

### 3.3 Fixed 15-Slot Padded HPKE Record Layout

A ring holds at most **16** devices. Because the writing device already holds
`r_{e+1}`, at most **15** recipient devices need an encrypted copy.

- **Slot count:** ALWAYS **15** (indices `0..15`), regardless of actual ring
  size `1..=16`.
- **Per-slot size:** ALWAYS **`1168 B`** = `enc (1120 B) || ct (48 B)`, where
  `ct` encrypts the `32 B` `r_{e+1}` plus a `16 B` Poly1305 authentication tag.
- **Total HPKE array size:** ALWAYS **`15 * 1168 = 17,520 B`** (`~17.5 KiB`).
- **Dummy slot & permutation rules:**
  1. Every unused slot (`15 - active_recipients`) is filled with `1168` bytes of
     fresh CSPRNG random bytes.
  2. All 15 slots are Fisher-Yates shuffled with CSPRNG before encoding so slot
     position leaks neither ring size nor join order.
  3. The chain record signature covers **all 15 slots** (real and dummy) plus
     the `32 B` `confirm_mac`.
  4. On receipt, a device tries HPKE Open against slots using its own `KK_i`
     and `info` until one authenticates, then MUST verify `confirm_mac` against
     the decrypted `r_{e+1}`. If no slot opens or `confirm_mac` fails, the
     device raises an explicit integrity alert (never silently drops).
- **Resulting record size & traffic budget:** `17,520 B` HPKE array + CBOR
  header/membership payload + `3,373 B` hybrid signature(s) = **~23 KB** per
  chain record (`>= 52` weekly rotations/year ~= `1.2 MB/ring/year`). Because
  ~23 KB exceeds the 16 KiB rendezvous mailbox limit, Account Mailboxes carry
  chunked messages (Section 8.1).

### 3.4 Deterministic X-Wing & HPKE Test-Vector Schema (Stage 3 KAT Gate)

Before Stage 3 Rust code lands, known-answer vectors pinned to
`draft-connolly-cfrg-xwing-kem-09` MUST be checked in under
`tests/vectors/xwing-draft-09.json` matching this schema (all byte strings
lowercase hexadecimal):

```json
{
  "spec": "draft-connolly-cfrg-xwing-kem-09",
  "kem_id": "0x647a",
  "kdf_id": "0x0001",
  "aead_id": "0x0003",
  "xwing_label_hex": "5c2e2f2f5e5c",
  "kem_vectors": [
    {
      "id": "xwing-09-kat-0",
      "seed_hex": "<64 lowercase hex chars (32 B)>",
      "pk_hex": "<2432 lowercase hex chars (1216 B)>",
      "eseed_hex": "<128 lowercase hex chars (64 B)>",
      "ct_hex": "<2240 lowercase hex chars (1120 B)>",
      "ss_hex": "<64 lowercase hex chars (32 B)>"
    }
  ],
  "hpke_base_vectors": [
    {
      "id": "hpke-xwing-chacha20poly1305-0",
      "ikm_r_hex": "<64 lowercase hex chars (32 B)>",
      "pk_r_hex": "<2432 lowercase hex chars (1216 B)>",
      "info_hex": "<hex encoded HPKE info>",
      "aad_hex": "<hex encoded HPKE aad>",
      "pt_hex": "<64 lowercase hex chars (32 B r_{e+1})>",
      "enc_hex": "<2240 lowercase hex chars (1120 B)>",
      "ct_hex": "<96 lowercase hex chars (48 B)>"
    }
  ]
}
```

---

## 4. 16-Leaf Salted Merkle Tree (`C_e`) & 128-Byte Proof Format

To hide ring size (`1..=16`) and device identities from contacts (property P6)
while allowing contacts to verify that a signer belongs to committed root `C_e`:

### 4.1 Tree Construction (Height 4, Fixed 16 Leaves)

1. For membership period `period_m` (`u64`), generate a fresh `32 B` CSPRNG
   `nonce_i` for every active member `i` (`1 <= active <= 16`).
2. Compute active leaf digest:
   ```text
   leaf_i = H("leaf", u64_be(period_m), nonce_i (32 B), IK_i_pk (1984 B), AK_i_pk (1984 B))
   ```
3. Fill the remaining `16 - active` leaf slots with `32 B` CSPRNG random bytes.
4. Fisher-Yates shuffle all 16 leaves using CSPRNG so leaf index reveals neither
   join order nor member count.
5. Build the complete binary tree bottom-up (levels `0..4`, 4 internal levels):
   ```text
   node(level + 1, j) = H("merkle node", node(level, 2*j), node(level, 2*j + 1))
   ```
6. The single node at level 4 is the `32 B` commitment root **`C_e`**.
7. On `rotate`, `period_m` and `C_e` **MUST remain byte-for-byte identical** to
   `C_{e-1}` (`C_e == C_{e-1}`). Any membership change (`add`, `remove`,
   `rk_remove`, `recovery_add`) increments `period_m`, re-salts every surviving
   member with a fresh `32 B` nonce, and re-shuffles all 16 leaves.

### 4.2 Proof Format & Verification Algorithm

- **Encoded `MerkleProof`:**
  - `leaf_index: u8` (`0..=15`; values `>= 16` rejected)
  - `nonce: [u8; 32]` (the member's `32 B` salt for `period_m`)
  - `siblings: [[u8; 32]; 4]` (exact `4 * 32 = 128 B` sibling path, ordered
    from level 0 leaf sibling up to level 3 root child sibling)
- **Verification (`verify_merkle_proof(C_e, period_m, IK_pk, AK_pk, proof)`):**
  1. Require `proof.leaf_index < 16` and `proof.siblings.len() == 4`.
  2. Set `acc = H("leaf", u64_be(period_m), proof.nonce, IK_pk, AK_pk)` and
     `idx = proof.leaf_index`.
  3. For `step` in `0..4`:
     - If `(idx & 1) == 0`: `acc = H("merkle node", acc, proof.siblings[step])`
     - Else: `acc = H("merkle node", proof.siblings[step], acc)`
     - `idx >>= 1`
  4. Accept **if and only if** `acc == C_e` (constant-time equality).

---

## 5. Deterministic CBOR Wire Schemas

All Ghost Ring CBOR objects obey TotalDrop's strict deterministic CBOR profile
(RFC 8949 Section 4.2.1, matching `crates/totaldrop-proto/src/wire.rs`):

- Unsigned integer map keys in strictly ascending numeric order (`0, 1, 2, ...`).
- Shortest integer encodings; definite-length arrays, maps, byte strings, and
  text strings only (no indefinite-length items, no floats, no tags unless
  specified).
- **Pre-parse bounds:** reject inputs exceeding object `MAX_BYTES` **before**
  invoking the CBOR decoder.
- **Decoder limits:** `MAX_MAP_KEYS = 64`, `RECURSION_LIMIT = 16`, reject
  duplicate map keys, reject non-integer keys, reject trailing bytes after the
  root value.
- **Canonical `signed_bytes`:** signature verification ALWAYS re-encodes the
  parsed body fields deterministically (omitting signature map keys) rather than
  trusting raw received bytes.

### 5.1 `ChainRecord` (Max `65,536 B`)

| CBOR Key | Field Name | Type | Constraints / Semantics |
| --- | --- | --- | --- |
| `0` | `type` | `tstr` | Literal `"gr_chain"` |
| `1` | `version` | `uint` | Literal `1` |
| `2` | `ring_id` | `bstr(32)` | Omitted on `create` (`e = 0`); required `32 B` for all `e > 0` |
| `3` | `prev_digest` | `bstr(32)` | Omitted on `create`; `H("record", prev_record)` for `e > 0` |
| `4` | `epoch` | `uint` (`u64`) | `0` on `create`; `prev_epoch + 1` on chain continuation |
| `5` | `period_m` | `uint` (`u64`) | `0` on `create`; unchanged on `rotate`/`policy`/`change_phrase`; `prev_period_m + 1` on membership change |
| `6` | `op` | `uint` | Operation code `1..=11` (Section 6) |
| `7` | `policy` | `uint` | `0 = default`, `1 = strict` |
| `8` | `merkle_root` | `bstr(32)` | New `C_e` (`C_e == C_{e-1}` on `rotate`) |
| `9` | `ring_kem_pk` | `bstr(1216)` | New epoch's X-Wing public key derived from `r_{epoch}` (`r_0` on `create`, `r_{e+1}` on `e -> e + 1`) |
| `10` | `expiry` | `uint` (`u64`) | Unix UTC seconds; `expiry <= reference_wtime + 604800` (max **7 days**), where `reference_wtime` is `bound_root.root_wtime` when `bound_root` (key `11`) is present, or `current_wtime` (the freshest verified co-signed witness root timestamp) when `bound_root` is omitted on `create` or `rotate` |
| `11` | `bound_root` | `map` (opt) | `{ 1: root_digest (32 B), 2: root_wtime (u64) }`; **mandatory** on all post-genesis `AK`-signed records (optional on `create`, omitted on `rotate`; Section 7.2) |
| `12` | `op_payload` | `map` | Operation-specific fields (e.g., new `(IK, AK, KK)`, removed `IK`, target proposal digest `H(v)`, `(RK_new, RKK_new)`, `chosen_digest`, updated member list) |
| `13` | `hpke_slots` | `array(15)` | Exactly **15** `bstr(1168)` entries (`17,520 B` total), each sealed with `aad = LP("hpke aad") || rec_body_digest` |
| `14` | `confirm_mac` | `bstr(32)` | `KDF(ikm = r_{e+1}, salt = ring_id, label = "key confirm", u64_be(epoch), rec_body_digest, H("hpke slots", canonical_cbor(hpke_slots)), L = 32)` (`r_0`, `epoch = 0` on `create`) |
| `15` | `signers` | `array(1..=2)` | Each item: `{ 1: role ("ik"\|"ak"\|"rk"), 2: hybrid_pk (1984 B map), 3: merkle_proof (opt for create/rk) }` |
| `16` | `signatures` | `array(1..=2)` | Parallel array of hybrid `Ed25519 + ML-DSA-65` signatures over canonical CBOR of keys `0..=15` |

**Acyclic Construction Order (Genesis & Epoch Transitions):**

1. **Genesis (`create`, `epoch = 0`) only:** assemble
   `genesis_core = { 0: "gr_chain", 1: 1, 4: 0, 5: 0, 6: 1, 7: policy, 8: merkle_root_0, 10: expiry, 12: op_payload }`
   (explicitly excluding `ring_kem_pk`, `bound_root`, `hpke_slots`,
   `confirm_mac`, `signers`, and `signatures`) and compute
   `ring_id = H("ring", canonical_cbor(genesis_core))`.
2. Derive `ring_kem_pk` (key `9`) from `r_{epoch}` and `ring_id` via
   `KDF(ikm = r_{epoch}, salt = ring_id, label = "ring kem seed", u64_be(epoch), L = 32)`,
   then assemble `ChainRecord` keys `0..=12`.
3. Compute `rec_body_digest = H("record body", canonical_cbor(ChainRecord keys 0..=12))`.
4. Seal the 15-slot `hpke_slots` array (key `13`) with
   `aad = LP("hpke aad") || rec_body_digest` and Fisher-Yates shuffle.
5. Compute `confirm_mac` (key `14`) as
   `KDF(ikm = r_{epoch}, salt = ring_id, label = "key confirm", u64_be(epoch), rec_body_digest, H("hpke slots", canonical_cbor(hpke_slots)), L = 32)`.
6. Populate `signers` (key `15`) and sign canonical CBOR of keys `0..=15` to
   produce `signatures` (key `16`).
7. Compute `rec_digest = H("record", canonical_chain_record_bytes)` over the
   complete signed `ChainRecord` (keys `0..=16`).
8. Construct `RingHead` (Section 5.2) embedding `record_digest = rec_digest`
   (key `10`), sign `RingHead` keys `0..=15`, and compute
   `head_digest_e = H("head", canonical_ring_head_bytes_e)`. Every dependency
   is strictly acyclic.

### 5.2 `RingHead` (Max `16,384 B`)

Published encrypted in the transparency log and sent to contacts. Never reveals
the device list, ring size, or `r_e`:

| CBOR Key | Field Name | Type | Constraints / Semantics |
| --- | --- | --- | --- |
| `0` | `type` | `tstr` | Literal `"gr_head"` |
| `1` | `version` | `uint` | Literal `1` |
| `2` | `ring_id` | `bstr(32)` | Immutable ring identity |
| `3` | `epoch` | `uint` (`u64`) | Monotonic epoch `e` |
| `4` | `period_m` | `uint` (`u64`) | Membership period `m` |
| `5` | `op` | `uint` | Operation code `1..=11` (allows contacts to apply exact rules per op) |
| `6` | `policy` | `uint` | `0 = default`, `1 = strict` |
| `7` | `merkle_root` | `bstr(32)` | 16-leaf salted commitment `C_e` |
| `8` | `ring_kem_pk` | `bstr(1216)` | Epoch `e` X-Wing public key for contact offers and `k_AB` re-keying |
| `9` | `prev_head_digest` | `bstr(32)` | Omitted on `e = 0`; `H("head", prev_head)` for `e > 0` |
| `10` | `record_digest` | `bstr(32)` | `H("record", full_chain_record)` |
| `11` | `expiry` | `uint` (`u64`) | Hard 7-day max lifetime; never extended by re-signing an old head |
| `12` | `bound_root` | `map` (opt) | `{ 1: root_digest (32 B), 2: root_wtime (u64) }` (mandatory on post-genesis `AK` ops; optional on `create`, omitted on `rotate`) |
| `13` | `rk_pk` | `map` (opt) | Hybrid `RK` public key (present on `create` and `change_phrase`) |
| `14` | `target_digest` | `bstr(32)` (opt) | Proposal digest `H(v)` for `reject_pending`/`recovery_reject`, or `H(chosen)` for `resolve_fork` |
| `15` | `signers` | `array(1..=2)` | Signer role, hybrid `pk`, and 128 B `MerkleProof` against `C_{e-1}` (or `RK` on recovery/fork) |
| `16` | `signatures` | `array(1..=2)` | Hybrid signatures over canonical CBOR of keys `0..=15` |

### 5.3 `ContactBookEntry` (Append-Only Ring Sync, Max `8,192 B`)

Encrypted inside the ring under `Contact Book Encryption Key` (derived from
`r_e`), never sent to contacts or stored plaintext on servers:

| CBOR Key | Field Name | Type | Constraints / Semantics |
| --- | --- | --- | --- |
| `0` | `type` | `tstr` | Literal `"gr_contact_entry"` |
| `1` | `version` | `uint` | Literal `1` |
| `2` | `entry_id` | `bstr(16)` | Fresh 128-bit random entry identifier |
| `3` | `hlc` | `map` | Hybrid Logical Clock `{ 1: wall_ms (u64), 2: logical (u32), 3: device_tag (bstr(8)) }` for deterministic total ordering |
| `4` | `op` | `uint` | `1 = add`, `2 = rename`, `3 = trust`, `4 = rekey`, `5 = block_tombstone` |
| `5` | `contact_ring_id` | `bstr(32)` | Target peer's immutable `ring_id` |
| `6` | `pinned_head` | `bstr` (opt) | Canonical `RingHead` bytes of the peer ring |
| `7` | `k_ab` | `bstr(32)` (opt) | Contact shared secret (omitted on `block_tombstone` where `k_AB` is erased & zeroized) |
| `8` | `petname` | `tstr` (opt) | `<= 64` UTF-8 bytes, NFC, zero control chars, zero Bidi chars (`U+202A..U+202E`, `U+2066..U+2069`, `U+200E`, `U+200F`, `U+061C`) |
| `9` | `always_accept` | `bool` (opt) | Per-contact trust tier override (reset to `false` on `recovery_add` / `resolve_fork`) |
| `10` | `pairing_digest` | `bstr(32)` (opt) | Digest of CPace + SAS pairing transcript (mandatory on security-field changes, H5) |
| `11` | `signer_ak` | `map` | Author device's hybrid `AK_pk` + `MerkleProof` |
| `12` | `ak_signature` | `map` | Hybrid `AK` signature over canonical CBOR of keys `0..=11` |

When any device is removed from the ring, every `ContactBookEntry` authored or
modified by that removed device's `AK` is locally flagged `needs_reverify = true`
(H5) until confirmed by the user.

### 5.4 `ContactOffer` & `HandshakeRingBinding` (Max `8,192 B`)

A `ContactOffer` carries **only** connection/rendezvous hints and single-use
session nonces — **NEVER** a file content key (`CK`):

- **Outer `ContactOfferEnvelope`:**
  - `0: "gr_offer"`, `1: version (1)`, `2: sender_ring_id (32 B)`,
    `3: sender_head_digest (32 B)`, `4: receiver_head_digest (32 B)`,
    `5: hpke_enc (1120 B)`, `6: hpke_ct (bstr <= 2048 B)`,
    `7: sender_ik (hybrid pk)`, `8: merkle_proof (128 B + index + salt)`,
    `9: ik_signature` (hybrid `IK` signature covering keys `0..=8`, explicitly
    binding both ring IDs, both head digests, and `hpke_enc || hpke_ct`).
- **Inner decrypted offer payload:**
  - `0: "gr_offer_inner"`, `1: offer_id (32 B single-use nonce)`,
    `2: sent_at (u64)`, `3: expires_at (u64 <= sent_at + 172800)`,
    `4: room_hint (tstr <= 128 B)`, `5: relay_url (opt tstr <= 512 B)`.
- **Live handshake binding (`HandshakeRingBinding`):**
  - During the live Noise + ML-KEM handshake (fed by `Contact Handshake Noise PSK`),
    each peer proves ring membership by signing
    `LP(NS) || LP("handshake bind") || noise_handshake_hash || role_byte || sender_ring_id || receiver_ring_id || endpoint_key`
    with its `IK_i`, accompanied by its `128 B` `MerkleProof` against its
    freshly verified `C_e`.

### 5.5 Log Value, Inclusion/Absence Proofs, Co-Signed Root & Witness Receipt

- **`LogValueEnvelope` (max `32,768 B`):**
  `{ 0: "gr_log_val", 1: version (1), 2: key_l (32 B), 3: nonce (12 B), 4: ciphertext (bstr), 5: entry_wtime (u64, assigned on log inclusion) }`.
  For `L_0`, `L_{e+1}`, `H("log recovery proposal", m_head_digest)`,
  `H("log prop", m_head_digest)`, and `H("log resolve", forked_head_digest)`,
  `ciphertext` encrypts `RingHead` (or proposal/resolution payload) under the
  symmetric `Log Value Encryption Key` (Section 2.2) with
  `AAD = LP("log value aad") || key_l`. For monthly recovery keys
  `H("log recovery", RKK_pk, month)`, `nonce` is omitted and `ciphertext`
  carries `enc (1120 B) || ct` sealed via RFC 9180 HPKE Base mode to `RKK`
  (Section 3.2).
- **`CoSignedRoot` (max `8,192 B`):**
  `{ 0: "gr_root", 1: version (1), 2: tree_size (u64), 3: root_hash (32 B), 4: wtime (u64), 5: arc_keys_digest (32 B), 6: witness_sigs (array of { 1: witness_id (32 B), 2: ed25519_sig (64 B) }) }`.
  Valid iff at least **`k` distinct witnesses** from the pinned set of **`n`**
  validly sign canonical keys `0..=5` and `wtime >= last_seen_wtime` (monotonic
  persisted witness clock).
- **`LogInclusionProof` (max `16,384 B`):**
  `{ 0: "gr_incl", 1: version (1), 2: key_l (32 B), 3: value_digest (32 B), 4: entry_wtime (u64), 5: leaf_path (array of bstr(32)), 6: root (CoSignedRoot) }`.
- **`LogAbsenceProof` (max `16,384 B`):**
  `{ 0: "gr_abs", 1: version (1), 2: key_l (32 B), 3: non_membership_path (array of bstr(32)), 4: root (CoSignedRoot) }`.
- **`WitnessReceipt` (max `1,024 B`):**
  `{ 0: "gr_wreceipt", 1: version (1), 2: witness_id (32 B), 3: key_l (32 B), 4: value_digest (32 B), 5: receipt_wtime (u64), 6: sig (64 B Ed25519 over keys 0..=5) }`.
- **`AccountMailboxChunk` (max `16,384 B` per chunk):**
  `{ 0: "gr_chunk", 1: version (1), 2: msg_id (16 B), 3: chunk_idx (u16), 4: chunk_total (u16, 1..=8), 5: payload (bstr <= 14336 B) }`. Reassembled message cap: `65,536 B`.

---

## 6. All 11 Chain Operations (`op = 1..=11`)

Every chain operation is governed by the exact rules settled in `docs/account.md`
and formally verified in `formal/` (`A1`–`A4b` on `main`; `A4c` pending PR `#620`):

| `op` | Name | Required Signer(s) | Transparency Log Key | Default Mode Semantics | Strict Mode Semantics |
| --- | --- | --- | --- | --- | --- |
| `1` | `create` | First device `AK_0` | `L_0 = H("log first", ring_id)` | Establishes genesis (`e = 0, m = 0`), sets `RK_pk`, `RKK_pk`, initial `policy`, member 0 `(IK_0, AK_0, KK_0)`. | Same (`policy = 1` may be enabled at genesis). |
| `2` | `add(IK, AK, KK)` | Existing member `AK` | `L_{e+1}` (immediate) / `H("log prop", m)` (strict pending) | `1 AK` immediate; notifies other devices; 24h one-tap undo (`remove`); max 16 devices. | `2 distinct AK`s (`signer_1 != signer_2`) -> immediate at `L_{e+1}`; `1 AK` -> pending in `H("log prop", m)` for `72h` witness time, cancellable by timely `reject_pending(H(v))`. |
| `3` | `remove(IK)` | Existing member `AK` | `L_{e+1}` (immediate) / `H("log prop", m)` (strict pending) | `1 AK` immediate emergency op; rotates `r_{e+1}` and every `k_AB` (HPKE + `AK`); flags contacts touched by removed device for re-verification. | `2 distinct AK`s -> immediate at `L_{e+1}`; `1 AK` -> pending in `H("log prop", m)` for `72h` witness time. |
| `4` | `rk_remove(IK_x)` | **Active `RK` + staying member `AK`** (`signer != x`) | `H("log prop", m)` | Unused (default mode uses immediate `remove`). | Strict-mode escape when compromised device `x` vetoes its own removal. Waits `72h` witness time in `H("log prop", m)`. **`x`'s own `reject_pending` does NOT count (and never revokes `RK`)**; any OTHER member's timely `reject_pending` voids it. `RK` alone can **never** create `rk_remove`. |
| `5` | `reject_pending(H(v))` | Any existing member `AK` | `H("log prop", m)` | Unused. | Targeted cancellation naming proposal digest `H(v)`. Counts **iff** `rejEntry < propEntry + T_SETTLE` (strict `<`, witness time). Voids **only** `v`, does **not** advance `m`, and is **distinct from `recovery_reject`** so it **never** revokes `RK`. Exempt if signer is `x` targeting `rk_remove(x)`. Independent of writer freshness. |
| `6` | `policy(strict)` | `1 AK` (`0 -> 1`); **`2 distinct AK`s** (`1 -> 0`) | `L_{e+1}` | `1 AK` immediately enables strict mode (`0 -> 1`). | Downgrading `strict -> default` (`1 -> 0`) **strictly requires `2 distinct AK`s (`signer_1 != signer_2`)** — zero single-signature downgrade path. |
| `7` | `rotate` | Existing member `IK` | `L_{e+1}` | Renews `r_{e+1}` only (`C_e == C_{e-1}`, `period_m` unchanged). Contacts follow after **`D = 4h`** witness time; ring devices (including rotator) follow after **`D_device = 6h`** witness time. Concurrent `rotate`s merge deterministically by smallest head digest. | Same (`D = 4h`, `D_device = 6h`, `m` unchanged). |
| `8` | `recovery_add(IK, AK, KK)` | Active `RK` | Default: `H("log recovery proposal", m)`; Strict: `H("log prop", m)` | Targets membership period `m`; waits **`72h`** (`>= 2` devices) or **`7d`** (`1` device) witness time. Any `AK` record from any head of period `m` beats it. Two `recovery_add`s against `m` create a real fork. Contacts require out-of-band human re-verification bound to `H(record)` with auto-accept disabled. | Joins unified first-writer-wins queue `H("log prop", m)`; waits `72h` (or `7d` if 1 device); phrase recovery additionally requires 2nd factor (YubiKey WebAuthn PRF or 2-of-3 Shamir shares); contacts require out-of-band re-verification bound to `H(record)`. |
| `9` | `recovery_reject(H(v))` | Any existing member `AK` | Default: current `L_{e+1}` (or recovery proposal key); Strict: `H("log prop", m)` | Cancels pending `recovery_add` against `m` (independent of writer freshness). **On an undisputed head, permanently revokes `RK`** (requires `change_phrase` for a new `RK`). On a disputed branch of a real fork, does **not** revoke `RK`. | Targeted by proposal digest `H(v)`; counts iff `rejEntry < propEntry + T_SETTLE`; revokes `RK` on an undisputed head. |
| `10` | `change_phrase(RK_new, RKK_new)` | Default: `1 AK`; Strict: **`2 distinct AK`s** | `L_{e+1}` | Replaces `(RK, RKK)`. Once settled, the old `RK` is permanently invalid from that head and all descendants onward. | Same, strictly requiring **`2 distinct AK`s (`signer_1 != signer_2`)**. |
| `11` | `resolve_fork(H(chosen))` | **Active `RK`** (not rotated by `change_phrase`, not revoked by undisputed `recovery_reject`) | `H("log resolve", forked_head_digest)` | Names digest `H(chosen)` of ONE validly logged member-`AK`-signed branch under the forked head; waits by witness time; at most one resolution per `(ring, forked_head, active_RK)`; overrides fork-freeze on losing branches; contacts require out-of-band human re-verification bound to `H(resolve_fork)`. | Same. |

---

## 7. Formal State Machine, Timing Inequalities & Fork Rules (Pending PR `#620`)

### 7.1 Witness Quorum Inequalities

Let `n` be the pinned witness set size, `k` the required witness signatures on
every `CoSignedRoot`, and `f` the maximum number of simultaneously colluding
Byzantine witnesses. Parameters **MUST** satisfy BOTH:

```text
2k - n > f    (single view: any two k-quorums intersect in at least f + 1 witnesses, >= 1 honest)
f < k         (no censorship: f colluding witnesses cannot forge a root without an honest witness)
```

Concrete configurations:
- **`n = 5, k = 4`:** `2(4) - 5 = 3 > f` and `f < 4` => tolerates up to **`f = 2`** Byzantine witnesses.
- **`n = 5, k = 3`:** `2(3) - 5 = 1 > f` => tolerates ONLY **`f = 0`** Byzantine witnesses (insufficient for deployment).

### 7.2 Timing & Clock Parameters (TLA+ `GhostRingTiming.tla`, Pending PR `#620`)

| Constant | Exact Value | Formal Invariant / Enforcement Rule |
| --- | --- | --- |
| `Delta` (max clock skew) | `<= 5 minutes` (`300 s`) | `abs(local_clock - real_time) <= Delta` and `abs(wtime - real_time) <= Delta`. Witness root timestamps are monotonically non-decreasing (`wtime' >= wtime`); devices persist max seen `wtime` and reject regressions. |
| `T_INCLUSION` | `1 hour` (`3600 s`) | Max real time from witness receipt to inclusion in a witnessed root. Witnesses refuse to co-sign any root omitting an `(L, value)` receipted `> 1h` earlier. Ring alerts user if a receipted record is missing `> 2h`. |
| `T_ROOT_FRESH` | `1 hour` (`3600 s`) | Max accepted root age on local clock: `local_clock - root.wtime <= 3600 s`. |
| `AK` Bound-Root Window | `<= 2 hours + 2 * Delta` (`2h 10m` = `7800 s` for `Delta <= 5m`) | Every `AK` record embeds a `<= 1h`-fresh witnessed root `(root_digest, root_wtime)`. Witnesses and readers reject any `AK` record entering a witnessed root more than `T_ROOT_FRESH + T_INCLUSION + 2 * Delta` after `bound_root.wtime`. If delayed past this window, the writer re-checks freshness and re-signs. Strictly `< D = 4h`. |
| Post-Removal Window (P3 / K2) | `<= 2 hours + 2 * Delta` (`2h 10m` for `Delta <= 5m`) | `SafetyPostRemovalWindowBounded`: upper bound from honest removal submission until no contact or ring device accepts the removed device. |
| `D` (contact `rotate` settle) | `4 hours` (`14,400 s`) witness time | Contacts wait `wtime >= rotate_entry_wtime + 4h` before following a `rotate`. Requires `D > T_INCLUSION + T_ROOT_FRESH + 2 * Delta` (`4h > 2h 10m`, 110 min safety margin). |
| `D_w` (writer freshness) | `0` | Before signing an `AK` record from the pre-rotate head, an honest device verifies a `<= 1h`-fresh witnessed root showing **no value under `L_{e+1}` yet**. Once any `rotate` appears in that root, every ring device (**including the rotator itself**) stops writing `AK` records on the pre-rotate head, waits until `D_device = 6h`, follows the `rotate`, and writes from the post-rotate head. |
| `D_device` (ring device `rotate` settle) | `6 hours` (`21,600 s`) witness time | All ring devices (including the rotating device) wait `wtime >= rotate_entry_wtime + 6h` before following a `rotate`. Requires `D_device >= D + T_ROOT_FRESH + 2 * Delta` (`6h >= 5h 10m`, 50 min margin). |
| `T_SETTLE` (proposal settling) | `72 hours` (`259,200 s`) or `7 days` (`604,800 s`) witness time | `72h` for `>= 2` devices / strict proposals / `rk_remove`; `7d` for 1-device `recovery_add`. Proposal settles at `wtime >= prop_entry_wtime + T_SETTLE`. |
| Timely Reject Cutoff | `rej_entry_wtime < prop_entry_wtime + T_SETTLE` | **Strict `<` inequality.** Late rejects (`>= prop_entry_wtime + T_SETTLE`) are ignored uniformly by every reader (`SafetyLateRejectDoesNotSplit`). Submitting a reject strictly before `prop_entry_wtime + T_SETTLE - T_INCLUSION - Delta` (`1h 05m` before deadline) guarantees timely inclusion (`SafetyTimelyRejectGuaranteed`). |
| Loosened Contact Send/Receive Freshness | `<= 1h`-fresh witnessed root | Before sending OR accepting a contact offer, verify a `<= 1h`-fresh witnessed root showing **no valid `AK` record AND no settled value** under `L_{e+1}`. An unsettled `rotate` does not stall transfers. |
| Head Lifetime | `<= 7 days` (`604,800 s`) | Maximum ring head expiry; never extended by re-signing an old head. |
| Mailbox UTC Skew Polling | `{day - 1, day, day + 1}` UTC | `±1 day` wall-clock skew tolerance; skew `> 1 day` triggers a `"clock is wrong"` user alert. |

### 7.3 Deterministic Fork Resolution & Strict-Mode Queue Rules

**Pre-filter (invalid records ignored):** Any log value under `L_{e+1}` (or
under `H("log prop", m)` / `H("log recovery proposal", m)` / `H("log resolve",
forked_head_digest)`) failing CBOR decoding, signature verification, Merkle
proof verification, policy checks, or `AK` bound-root window checks is ignored
(prevents garbage-write DoS). All valid continuations are evaluated under the
eight fork rules from `docs/account.md`:

1. **Rule 1 — Priority (`AK` beats `rotate`):** Any valid `AK`-signed record
   (`add`, `remove`, `policy`, `change_phrase`) under `L_{e+1}` takes priority
   over any `IK`-signed `rotate` under `L_{e+1}` and advances immediately (or
   via the strict-mode queue). A `rotate` written concurrently by a device
   about to be removed cannot block the removal.
2. **Rule 2 — Harmless fork (concurrent `rotate`s):** Multiple valid `rotate`
   records under `L_{e+1}` with the same member set (`C_e == C_{e-1}`) and no
   valid `AK` record merge deterministically by choosing the smallest
   `head_digest` once settled (`D = 4h` contacts / `D_device = 6h` ring
   devices).
3. **Rule 3 — Real fork (competing `AK` records, fail closed):** Two distinct
   valid `AK` records under the same `L_{e+1}` (or two `recovery_add` records
   against the same membership period `m`) constitute a real fork. Devices and
   contacts **fail closed** (halt transfers and alert the user) until resolved.
4. **Rule 4 — Pinned-Head Rule:** An observer ignores forks below the head it
   has pinned.
5. **Rule 5 — Disputed-Branch Rule (and recovery non-forking):** A **disputed
   branch** is one of the branches of an unresolved real fork formed by two
   device-signed records. A reject signed by a device that is a member only on
   a disputed branch does **not** count, and a `recovery_reject` on a disputed
   branch does **not** revoke `RK`. A `recovery_add` record does **not** open a
   real fork against a device-signed record under the same key (even a
   `rotate`): the device branch stays valid, the recovery is carried forward as
   a pending proposal, and any current ring device's `AK`-signed
   `recovery_reject` always counts.
6. **Rule 6 — Late fork is a fork too:** A competing valid `AK` record logged
   later under an earlier head is **not** ignored (otherwise a stolen unlocked
   device writing first would win permanently). Rule 4 (the Pinned-Head Rule)
   protects ring devices and contacts whose pinned head has already moved past
   the fork; a contact whose pinned head is at or before the fork sees the late
   fork and fails closed (loss of service, never silent takeover).
7. **Rule 7 — `resolve_fork` override:** Only a single valid
   `resolve_fork(H(chosen))` signed by active `RK` (not rotated by
   `change_phrase`, not revoked by an undisputed `recovery_reject`) resolves a
   real fork after waiting by witness time, at most once per
   `(ring, forked_head, active_RK)`. **`resolve_fork` overrides Rule 4 (the
   Pinned-Head Rule)** so contacts whose head moved down the losing branch also
   transition to the chosen branch. Contacts MUST complete out-of-band human
   re-verification bound to `H(resolve_fork)` before resuming transfers
   (auto-accept disabled). While the fork remains unresolved, both branches are
   disputed and a `recovery_reject` on a disputed branch does not revoke `RK`.
8. **Rule 8 — Unresolvable fork fallback (re-pair):** If a real fork cannot be
   resolved (e.g., an adversary holds both an unlocked device and the recovery
   phrase, or no recovery phrase was set), contacts re-pair out of band. The
   worst outcome is a loss of service, never silent takeover.

**Unified strict-mode proposal queue (`H("log prop", m)`):** At most **one**
pending change may win per membership period `m` (**first writer wins**): a
reader follows proposal `v` iff (a) `v` is settled
(`wtime >= v.entry_wtime + T_SETTLE`), (b) `v` has no counted timely targeted
reject (`reject_pending(H(v))` or `recovery_reject(H(v))`, exempting `x` on
`rk_remove(x)` and excluding rejects from devices that exist only on a disputed
branch per Rule 5), and (c) every earlier valid proposal against `m` with
`earlier.entry_wtime < v.entry_wtime` (breaking ties by smaller digest) was
voided by a counted timely reject. Proposals logged after the winning `v` lose
and cannot freeze late readers.

---

## 8. Network & Server HTTP/CBOR API Contracts

All four server roles share three mandatory universal invariants:

- **Universal `Origin` rejection (T9):** Any HTTP or WebSocket request carrying
  an `Origin` header **MUST** be rejected with **HTTP `403 Forbidden`** before
  rate-limit, PoW, or ARC verification.
- **Zero-account, zero-log parity:** Zero account tables, zero plaintext
  metadata, zero request/IP logs (`observability.enabled = false` on Cloudflare
  Workers). Dual-server parity between Rust (`AGPL-3.0-or-later`, linking ONLY
  `totaldrop-proto`) and Cloudflare Workers/Durable Objects.
- **Content-Type:** `application/cbor` for all CBOR request/response bodies.

### 8.1 Account Mailbox API (Separate from Rendezvous `/v0/mailbox`)

Rendezvous `/v0/mailbox/<nameplate>` (1h TTL / 32 msgs / 16 KiB) remains
unchanged. Account Mailboxes use separate Durable Objects addressed by 32
lowercase hex chars (`16 B` mailbox name):

| Method & Path | Auth / Headers | Semantics & Limits | Error Codes |
| --- | --- | --- | --- |
| `POST /v1/account-mailbox/<hex32>` | `Authorization: PrivateToken token=<arc_token>`; `X-TD-TTL-Class: short\|long` | Appends one `AccountMailboxChunk` (`<= 16 KiB`, reassembled `<= 64 KiB`). `short` = `48h` (ring/contact mailboxes); `long` = `30d` (catch-up/find-again mailboxes). | `403` (`Origin` / invalid ARC), `413` (chunk/quota exceeded), `429` (mailbox burst limit) |
| `GET /v1/account-mailbox/<hex32>?after=<seq>&limit=<1..64>` | None (unlinked polling over separate connections at jittered intervals) | Returns deterministic CBOR `{ 1: chunks, 2: next_seq }`. Expired mailboxes return empty list (`200`), indistinguishable from unused names. | `400` (bad hex/cursor), `403` (`Origin`) |

### 8.2 Anonymous Multi-Valued Verifiable Map Log API

Stores an **unbounded** append-only list of `LogValueEnvelope`s per 32-byte key
`L` (`64` lowercase hex chars). **NO per-key value cap** is permitted (a cap
would allow garbage writes to evict honest records or halt witness inclusion
enforcement). Entries are never deleted.

| Method & Path | Auth / Body | Semantics | Error Codes |
| --- | --- | --- | --- |
| `POST /v1/log/entry` | ARC token + CBOR `{ 1: key_l (32 B), 2: value (bstr <= 32 KiB) }` | Appends `(key_l, value)` to the verifiable map; returns `{ 1: value_digest (32 B), 2: accepted_at (u64) }`. | `400`, `403` (`Origin` / bad ARC), `413` |
| `GET /v1/log/key/<hex64>?cursor=<c>&limit=<1..64>&root_size=<opt>` | None | Paged read returning `{ 1: entries, 2: next_cursor, 3: proof (LogInclusionProof or LogAbsenceProof), 4: root (CoSignedRoot) }`. | `400`, `403` (`Origin`) |
| `GET /v1/log/root` | None | Returns latest `CoSignedRoot` (includes `arc_keys_digest` committing to published ARC issuer public keys, H10). | `403` (`Origin`), `503` (quorum unavailable) |
| `GET /v1/log/arc-keys` | None | Returns published ARC issuer public key set + inclusion proof under `CoSignedRoot.arc_keys_digest` (H10). | `403` (`Origin`) |

### 8.3 Independent Inclusion-Enforcing Witness Network API

| Method & Path | Auth / Body | Semantics | Error Codes |
| --- | --- | --- | --- |
| `POST /v1/witness/submit` | ARC token + CBOR `{ 1: key_l (32 B), 2: value (bstr <= 32 KiB) }` | Ring submits directly to all `n` witnesses. Witness validates framing & ARC token, forwards to log, records `(key_l, H(value), receipt_wtime)` in its pending inclusion table, and returns a signed `WitnessReceipt`. | `400`, `403` (`Origin` / bad ARC), `413` |
| `POST /v1/witness/cosign` | Log-to-witness root checkpoint + consistency & inclusion proofs | Witness verifies tree consistency, monotonic `wtime' >= wtime`, and verifies **every** pending receipted `(key_l, H(value))` older than `T_INCLUSION = 1h` is included. Refuses to sign (`409 Conflict`) if any overdue receipted record is omitted. | `403` (`Origin`), `409` (omitted overdue record or non-monotonic clock) |
| `GET /v1/witness/keys` | None | Publishes witness static Ed25519 verification key and witness ID. | `403` (`Origin`) |

### 8.4 Privacy Pass ARC Issuer & Verifier API (`draft-yun-privacypass-arc`)

| Method & Path | Auth / Body | Semantics | Error Codes |
| --- | --- | --- | --- |
| `GET /v1/arc/challenge` | None (per-IPv4 / IPv6-`/64` in-memory keyed rate limit) | Issues stateless keyed BLAKE3 PoW challenge (few-second solve time) + `expires_at`. | `403` (`Origin`), `429` |
| `POST /v1/arc/issue` | Valid PoW solution + blinded ARC `CredentialRequest` | Verifies PoW and IP bucket, returns unlinkable rate-limited ARC credential (fixed token quota) under key committed in `GET /v1/log/arc-keys` (H10). | `400`, `403` (`Origin`), `429` |
| Token Redemption | `Authorization: PrivateToken token=<arc_token>` | Unlinkable presentation verified locally by Mailbox, Log, and Witness endpoints; nullifier/tag prevents double-spend. | `403` (`Origin` / invalid or spent token) |

---

## 9. Acceptance Criteria (`K1`–`K6`), Hybrid Negative Tests & Fuzz Targets

Stage 3/4 implementations MUST satisfy every criterion below before release:

- **`K1` (Malicious server simulation):** Adversarial test server attempts to
  inject a forged device, replay an older head, serve split views to two
  contacts, or move a log ciphertext to a different key `L'`. All attempts MUST
  fail closed with explicit error codes.
- **`K2` (Post-removal cutoff):** Within `<= 2h + 2 * Delta` (`2h 10m` for
  `Delta <= 5m`), a removed device cannot decrypt new files or send offers on
  behalf of the ring — even if the server attempts to censor the removal record
  (stopped by `k`-of-`n` inclusion-enforcing witnesses).
- **`K3` (Recovery safety):** Phrase holder cannot silently add a device or read
  the contact book without waiting `72h`/`7d` witness time; tests cover
  `recovery_reject` revocation on undisputed head vs non-revocation on fork,
  monotonic witness clock regression rejection, and mandatory out-of-band
  contact re-verification bound to `H(record)`.
- **`K3b` (Strict mode):** Contact rejects 1-AK `add`/`remove` before `72h`
  witness time or after timely targeted `reject_pending(H(v))`; rejects
  `rk_remove(x)` upon timely `reject_pending` by any member `!= x` while
  ignoring `x`'s own `reject_pending`; enforces first-writer-wins single change
  per period `m` (uniformly ignoring late rejects `>= propEntry + T_SETTLE` and
  subsequent proposals); rejects single-AK `policy` downgrade (`strict ->
  default`) and single-AK `change_phrase`.
- **`K3c` (Witness inclusion enforcement):** Fabricated record reports without
  valid ARC/receipts cannot halt co-signing; a genuinely receipted record
  omitted by the log `> 1h` prevents co-signing (`409`).
- **`K4` (Leaked server database):** Inspecting a complete snapshot of mailbox
  and log storage yields zero linkability between mailbox names, zero ring
  sizes, and zero contact graph edges without `r_e` / `k_AB` / `head_digest`.
- **`K5` (Formal model):** Complete in `formal/` (`A1`–`A4c` + `A5` TLA+).
- **`K6` (Mandatory `cargo-fuzz` targets):**
  1. `fuzz_targets/gr_chain_record.rs` — `ChainRecord` CBOR decoder + round-trip.
  2. `fuzz_targets/gr_ring_head.rs` — `RingHead` + `MerkleProof` verifier.
  3. `fuzz_targets/gr_contact_offer.rs` — `ContactOfferEnvelope` + `ContactBookEntry` + petname validator.
  4. `fuzz_targets/gr_log_proof.rs` — `LogInclusionProof`, `LogAbsenceProof`, `CoSignedRoot`, `WitnessReceipt`.
  5. `fuzz_targets/gr_fork_engine.rs` — deterministic fork merger & strict-mode `H("log prop", m)` queue evaluator.
- **Hybrid negative mutation tests:** Every hybrid signature verification path
  (`IK`, `AK`, `RK`) MUST include automated tests flipping 1 bit in the
  `Ed25519` half alone AND 1 bit in the `ML-DSA-65` half alone, asserting
  unconditional rejection in both cases; every X-Wing test MUST assert
  known-answer vectors from `tests/vectors/xwing-draft-09.json` and mutate
  `ct_M` and `ct_X` independently.

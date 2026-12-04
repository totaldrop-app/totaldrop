# Ghost Ring Independent Human Cryptography Review Brief

- **Status:** Ready for external independent human cryptography review (Stage 2
  gate under [ADR 0013](kararlar/0013-hayalet-halka-hesap.md), `#37`).
- **Companion specification:**
  [Ghost Ring Stage 2 Protocol Specification](ghost-ring-protocol-spec.md)
  and [Ghost Ring Design](hesap.md).
- **Pre-code gate (verbatim mandate):**
  - `docs/kararlar/0013-hayalet-halka-hesap.md`: *"before any code is written,
    the Tamarin model and an independent human cryptography review are done.
    Then come the protocol notes, the core, the server and the apps. Each is a
    separate issue."*
  - `docs/hesap.md`: *"Code: none. This document binds the behaviour...
    Tamarin model and an independent human cryptography review. The review also
    covers the choice of libraries."*
- **Wording invariant:** Ghost Ring guarantees **"the server keeps no account"**
  (zero server-side account table, device list, or contact graph). It does
  **not** claim "a world first" or "the server knows nothing" (network IP
  addresses and request timing remain observable until OHTTP or Tor transport
  ships in a later stage).

---

## 1. Executive Summary & Review Scope

TotalDrop's optional account system ("Ghost Ring", accepted 4 November 2026 in
ADR 0013, superseding ADR 0004's 16-digit server-side Argon2id number) models a
user's up-to-16 devices as an end-to-end encrypted, cryptographically signed
membership chain backed by an anonymous multi-valued verifiable map log,
independent inclusion-enforcing witnesses, daily rotating mailboxes, and
Privacy Pass ARC abuse prevention.

Symbolic protocol verification (`#251`; pieces `A1`–`A4b` on `main`, `A4c`/`A5`
pending PR `#620`) and the byte-level Stage 2
wire specification (`docs/ghost-ring-protocol-spec.md`) are now complete. This
brief equips an independent human cryptographer to audit:

1. **Protocol security properties (`P1`–`P8`)** and the exact boundary between
   what the Tamarin / TLA+ models prove and what remains outside symbolic
   modeling.
2. **Threat-model completeness (`H1`–`H11`)** against Attackers 1, 2, 8, 9,
   and 10.
3. **Cryptographic constructions & domain separation** (`Ed25519 + ML-DSA-65`,
   `X-Wing` `draft-connolly-cfrg-xwing-kem-09` + RFC 9180 HPKE, `HKDF-SHA-256`,
   16-leaf salted Merkle tree, 15-slot padded HPKE records, Privacy Pass ARC).
4. **Rust & Worker library selection** (supply-chain maturity, `unsafe_code =
   "forbid"`, `deny.toml` license compatibility, constant-time/zeroize hygiene,
   and custom witness/map extensions).

---

## 2. Complete Formal Verification Suite Index (`formal/` + Pending PR `#620`)

### 2.1 Tamarin Prover Suite (Tamarin `1.12.0` + Maude `3.5.1`)

**Totals: 7 Tamarin models, 80 lemmas (`36` `exists-trace` sanity/reachability +
`44` `all-traces` security & reuse lemmas), 33 single-fault mutants + 6
unbroken-model controls (`formal/mutants.py`).**

| Piece | File | Repository Status | Lemmas (`exists` / `all` / `[reuse]`) | Single-Fault Mutants | Core Properties Proved |
| --- | --- | --- | --- | --- | --- |
| **A1** | `formal/hayalet-halka-zincir.spthy` | Merged (`main`) | **7** (`4` / `3` / `0`) | **6** (`accept_checks_ed_half_only`, `add_does_not_bind_previous_head`, `rotate_signature_not_checked`, `accept_checks_ml_half_only`, `accept_signer_not_member`, `remove_signature_not_checked`) | **P1:** Membership chain integrity; hybrid `AK` requires both Ed25519 and ML-DSA-65 halves. |
| **A2** | `formal/hayalet-halka-gunluk.spthy` | Merged (`main`) | **8** (`3` / `5` / `2`) | **4** (`honest_remove_not_logged`, `reader_accepts_rotate_despite_fork`, `reader_ignores_ak_fork`, `accept_from_network_not_log`) | **P2:** Log visibility, single view, H3 at removal head; surfaced the `rotate`-branch race closed by A3. |
| **A3** | `formal/hayalet-halka-tazelik.spthy` | Merged (`main`) | **5** (`4` / `1` / `0`) | **2** (`rotate_followed_before_settled`, `writer_not_fresh`) | Closed H3 `rotate`-branch gap via `D = 4h` contact settling and `D_w = 0` writer freshness. |
| **A3b** | `formal/hayalet-halka-gizlilik.spthy` | Merged (`main`) | **14** (`4` / `10` / `3`) | **5** (`contact_sends_without_freshness`, `receive_without_freshness`, `rotator_follows_own_rotate_at_once`, `send_offer_no_recheck`, `receive_signature_not_checked`) | **P3:** Post-removal secrecy of `pk(r_e)`, send/receive freshness, and rotator self-wait (`D_device = 6h`). |
| **A4a** | `formal/hayalet-halka-kurtarma.spthy` | Merged (`main`) | **13** (`7` / `6` / `1`) | **4** (`recovery_without_wait`, `recovery_beats_ak_record`, `contact_skips_words`, `recoveries_not_a_fork`) | **P7:** Recovery period `m` isolation, `AK` priority over `recovery_add`, mandatory out-of-band `!Words`, competing recoveries fork. |
| **A4b** | `formal/hayalet-halka-sikimod.spthy` | Merged (`main`) | **14** (`6` / `8` / `2`) | **6** (`strict_immediate_accept`, `proposal_without_wait`, `veto_ignored`, `rk_remove_by_phrase_alone`, `exemption_only_in_veto`, `changes_not_a_fork`) | **K3b & P7:** Unified strict queue `H("log prop", m)`, targeted `reject_pending(H(v))`, `rk_remove(x)` requires staying `AK` and exempts `x`, first-writer-wins. |
| **A4c** | `formal/ghost-ring-fork.spthy` | Pending PR `#620` (CI green) | **19** (`8` / `11` / `3`) | **6** (`resolve_without_reverify`, `old_rk_accepted_after_change_phrase`, `late_fork_overwrites_head`, `fork_allows_two_resolutions`, `resolve_unlogged_branch`, `strict_policy_downgrade_single_ak`) + **6** unbroken controls | **P1, P2, P7:** 3-device ring, mutual removal, late forks fail closed, `resolve_fork` lineage + Rule 7 override + `!Reverify`, `change_phrase` invalidates old `RK`, undisputed `recovery_reject` revokes `RK`, 2-AK strict `policy` downgrade. |
| **Total** | **7 models** | A1–A4b `main`, A4c pending `#620` | **80 lemmas** (`36` / `44` / `11` reuse) | **33 mutants** (+ 6 controls) | P1, P2, P3, P7, K3b |

### 2.2 TLA+ Exhaustive Timing Evaluation (Piece A5, Pending PR `#620`)

- **Files:** `formal/GhostRingTiming.tla` (432 lines) and `formal/GhostRingTiming.cfg` (23 lines).
- **Checker:** TLC `2.19` (`tla2tools.jar` v1.7.4, OpenJDK 17, 2 workers).
- **Exhaustive result:** **`771,732` states generated**, **`275,681` distinct states**, **max depth `20`**, **`0` errors** (6s).
- **3 Disjoint Scenarios:** `"proposal"`, `"removal"`, `"rotate"`.
- **8 Verified Invariants:**
  1. `TypeOK`
  2. `SafetyNoAcceptBeforeSettle`
  3. `SafetyRejectBeforeSettleVoids`
  4. `SafetyLateRejectDoesNotSplit`
  5. `SafetyTimelyRejectGuaranteed`
  6. `SafetyPostRemovalWindowBounded` (`<= T_INCLUSION + T_ROOT_FRESH + 2 * Delta`)
  7. `SafetyRemoveEntersBeforeRotateSettles` (`D > T_INCLUSION + T_ROOT_FRESH + 2 * Delta`)
  8. `SafetyNoStaleSendAfterDeviceFollowsRotate` (`D_device >= D + T_ROOT_FRESH + 2 * Delta`)
- **4 Tightness Mutations Verified to Produce Counterexamples:**
  - Lowering `D_ROTATE` (`7 -> 6`) violates `SafetyRemoveEntersBeforeRotateSettles`.
  - Lowering `D_ROTATE_DEVICE` (`11 -> 10`) violates `SafetyNoStaleSendAfterDeviceFollowsRotate`.
  - Tightening the P3 bound by `-1` violates `SafetyPostRemovalWindowBounded`.
  - Removing witness inclusion enforcement on rejects violates `SafetyTimelyRejectGuaranteed`.

### 2.3 Explicit Modeling Boundaries Requiring Human Review Focus

The formal suite proves symbolic state-machine and discrete-time properties
under bounded abstractions. Reviewers MUST specifically examine the following
unmodeled boundaries:

1. **Unbounded multi-epoch induction:** A1–A4c model bounded epoch transitions
   rather than induction over arbitrary chain lengths (`e -> infinity`).
2. **Computational & cryptographic composition:** Symbolic Tamarin does not
   verify HPKE `info` domain separation, X-Wing combiner indifferentiability,
   hybrid Ed25519 + ML-DSA-65 EUF-CMA binding, key-confirmation MAC
   soundness, `k_AB` re-keying confidentiality, contact-book HLC merge
   integrity, or Privacy Pass ARC unlinkability.
3. **Ring size abstraction:** Models use 2-slot (A1–A4b) and 3-slot (A4c)
   membership tuples rather than the production 16-leaf salted shuffled Merkle
   tree.
4. **Human out-of-band recognition:** Contact protection against a colluding
   server + witness quorum during `recovery_add` / `resolve_fork` relies on
   users actually verifying words/fingerprints (`!Words` / `!Reverify`).
5. **Availability & liveness attacks:** Competing `RK` records, strict-mode
   veto loops, late-fork stalling in rings without a recovery phrase, and
   garbage-value bandwidth amplification under `L_{e+1}`.

---

## 3. Threat-Model Audit Matrix (`H1`–`H11`, 100% English)

Aligned with `docs/tehdit-modeli.md` (Attackers 1 = Network observer/MITM,
2 = Malicious/compromised server, 8 = Stolen or removed ring device, 9 = Holder
of stolen recovery phrase, 10 = Malicious known contact) and pending PR `#620` deltas:

| ID | Threat | Attacker(s) | Designed Countermeasure | Residual Risk & Reviewer Audit Question |
| --- | --- | --- | --- | --- |
| **H1** | Adding a rogue device to the ring | 2, 8 | Membership changes require existing member `AK` (1-AK default; 2-AK or 72h pending in strict mode) or delayed `RK`; contacts verify op type, signatures, policy, and 128 B Merkle proof against `C_{e-1}`; `rotate` preserves `C_e` (P1). | Unlocked stolen device with `AK` before removal (mitigated by strict-mode 72h delay + veto). **Q:** Can any malformed `MerkleProof` or `period_m` reuse bypass `C_{e-1}` verification? |
| **H2** | Serving a contact an old or divergent device list (rollback, fork, freeze) | 2 + 8 | Anonymous multi-valued verifiable map log + `k`-of-`n` witnesses (`2k - n > f` and `f < k`); all valid values kept, `> 1` `AK` value = fork; `AK` beats `rotate` (`D = 4h`, `D_device = 6h`, `D_w = 0`, `2h + 2*Delta` bound-root window); `<= 1h` fresh root on send & receive (P2, P3). | Fails if `> f` witnesses collude with log; anyone knowing `L_{e+1}` can write ARC-bounded garbage (cannot lock epoch; note `docs/tehdit-modeli.md` line 153 will be synced to PR `#620`'s updated wording in a follow-up PR). **Q:** Can an adversary cause practical verification DoS via paged garbage under `L_{e+1}`? |
| **H3** | Removed device receiving new files or sending on behalf of the ring | 2 + 8 | `r_{e+1}` rotated via 15-slot HPKE; every `k_AB` re-keyed via HPKE to peer `ring_kem_pk` + `AK` sig; inclusion-enforcing witnesses (`T_INCLUSION = 1h`); freshness checks on send & receive (P3). | Cutoff bounded by `<= 2h + 2 * Delta` (`2h 10m` for `Delta <= 5m`); late fork on stale contact head causes fail-closed DoS (solved via `resolve_fork` or re-pairing); delayed roots pause sending. **Q:** Are all clock-skew edge cases covered when witness clocks drift near `Delta = 5m`? |
| **H4** | Silently adding a device or learning contacts with stolen recovery phrase | 9, 2 + 9, 8 + 9 | `72h` (`>= 2` devices) or `7d` (`1` device) witness-time wait; logged under `H("log recovery proposal", m)` (default) or `H("log prop", m)` (strict); freshness-independent `recovery_reject` voids and revokes `RK` on undisputed head; monthly recovery record holds ONLY latest head (never contact book); contacts re-verify out of band bound to `H(record)` with zero auto-accept (P7). | Does not protect if phone (unlocked `AK`) + phrase are stolen together; under total server+witness censorship, protection rests on contact out-of-band check; phrase thief can cause DoS via competing `RK` records. **Q:** Does `recovery_reject` non-revocation on a disputed fork branch open any cross-branch replay vector? |
| **H5** | Poisoning the shared contact book (swapping a contact's key) | 8 | Contact book is append-only, HLC-ordered, encrypted under `r_e`, signed by `AK`, with security-field edits bound to pairing transcript; entries touched by a removed device are flagged "verify again". | Edits made before removal persist until re-verification. **Q:** Can a removed device craft a future HLC timestamp before removal to shadow legitimate post-removal entries? (Ensure HLC wall-clock drift cap + post-removal epoch precedence!) |
| **H6** | Extracting accounts, device counts, or contact graph from server storage | 2 | Zero account tables; daily rotating 16 B mailbox names; directional contact mailboxes; log keys and values opaque without `head_digest` / `r_e` / `k_AB` (P5). | Live IP & timing correlation (devices behind same NAT, weekly rotation cadence); OHTTP/Tor deferred to later stage. **Q:** Does catch-up/find-again 30d TTL or chunk count (~23 KB) create avoidable traffic-analysis fingerprints? |
| **H7** | Contact learning device count or ring membership changes | 10, 8 | 16-leaf padded, re-salted, shuffled Merkle tree (`C_e`); single scheduled device runs weekly `rotate` (P6). | Over multiple transfers a contact can count distinct `IK_i` keys observed; any head holder (including blocked contacts or removed devices) can follow future heads in the log and observe epoch timing & op codes. **Q:** Is there any side channel in the 15-slot HPKE array or Merkle leaf padding? |
| **H8** | Impersonating a contact by display name | 10 | Local-only petnames never leave the ring; peer-suggested name shown faded and never auto-filled; validator rejects control & Bidi chars (`U+202A..U+202E`, `U+2066..U+2069`, `U+200E`, `U+200F`, `U+061C`) and flags homoglyphs; 88-bit (8-word) immutable `ring_id` fingerprint on demand. | User ignoring warnings. **Q:** Are confusable skeleton checks sufficient across mixed scripts without causing usability failures? |
| **H9** | Resource exhaustion via mailbox or log flooding | 1, 10 | Privacy Pass ARC tokens, BLAKE3 PoW, per-IPv4/IPv6-`/64` rate limits, bounded message sizes and TTLs. | Botnets; CGNAT users sharing IP buckets. **Q:** Are ARC token quotas and per-mailbox burst caps calibrated to allow legitimate `resolve_fork` / `remove` / `recovery_reject` bursts under attack? |
| **H10** | Server tagging individual clients with distinct ARC issuer keys | 2 | ARC issuer public keys committed in the transparency log (`CoSignedRoot.arc_keys_digest`, `GET /v1/log/arc-keys`). | Issuer observes client IP at issuance time (single-household NAT anonymity set). **Q:** Is key-rotation grace window small enough to prevent partitioning clients into sub-cohorts? |
| **H11** | Man-in-the-middle during new-device addition | 1 | QR or CPace code mandatory; LAN used only for discovery; interactive verification-word selection required on both screens. | User picking wrong verification words. **Q:** Does pairing transcript bind all three new-device public keys (`IK`, `AK`, `KK`) atomically? |

---

## 4. Detailed Cryptography Review Checklist

Reviewers are asked to evaluate and provide written findings on each item:

1. **Hybrid Signature Combiner (`Ed25519 + ML-DSA-65`):**
   - Confirm cross-domain separation between `totaldrop-cert-v1` (pending PR `#721`),
     `totaldrop-ghost-ring-v1-ik`, `totaldrop-ghost-ring-v1-ak`, and
     `totaldrop-ghost-ring-v1-rk`.
   - Confirm `verify_strict` on Ed25519 + deterministic FIPS 204 signing (`rnd = 0`)
     with mutual public-key binding meets strong EUF-CMA & non-separability.
2. **X-Wing (`draft-connolly-cfrg-xwing-kem-09`) & RFC 9180 HPKE Base Mode:**
   - Verify exact alignment with draft-09 (`KEM_ID = 0x647a`, `XWingLabel = 0x5c2e2f2f5e5c`,
     `SHA3-256` combiner, `SHAKE256` key expansion).
   - Audit all four HPKE `info` tuples (`hpke ring secret`, `hpke recovery head`,
     `hpke contact offer`, `hpke contact rekey`) for context-confusion or
     unknown-key-share (UKS) flaws.
3. **Fixed 15-Slot HPKE Padding & Key Confirmation MAC:**
   - Verify dummy-slot indistinguishability (1168 B CSPRNG vs `enc || ct`) —
     note X25519 `ct_X` uniform-encoding considerations (Montgomery u-coordinate
     vs uniform 32 B random bytes; assess whether `ct_X` top bit / non-quadratic-residue
     distinguishability leaks active slot count to an observer inspecting chain
     records inside the ring or if `ChainRecord` stays strictly encrypted inside
     ring mailboxes so external servers never see raw `hpke_slots`!).
   - Verify `confirm_mac` prevents silent decryption mismatch or partial-group
     key-inconsistency attacks (malicious writer sending `r'_{e+1} != r_{e+1}`
     to a subset of devices).
4. **16-Leaf Salted Merkle Tree (`C_e`):**
   - Verify leaf/internal node domain separation (`"leaf"` vs `"merkle node"`),
     re-salting on `period_m` change, and constant-time root comparison.
5. **Log Value Encryption & Key-Movement Defense:**
   - Confirm deriving `Log Value Encryption Key` from `head_digest_e` (known to
     all contacts holding head `e`) with `AAD = LP("log value aad") || L_key`
     prevents a malicious log from copying ciphertexts across keys while
     keeping values unreadable to a log server lacking `head_digest_e`.
6. **Witness Quorum (`2k - n > f`, `f < k`) & Inclusion Enforcement:**
   - Audit the inclusion-enforcement extension (refusing to co-sign roots
     omitting a receipted `(L, value)` older than `1h`): evaluate griefing /
     clock-desync / network-partition liveness risks and witness receipt storage
     bounds.
7. **Timing Boundaries (`Delta <= 5m`, `2h + 2*Delta`, `D = 4h`, `D_device = 6h`, `T_SETTLE`):**
   - Verify no subtle edge case exists at `rej_entry_wtime == prop_entry_wtime + T_SETTLE`,
     during witness clock stalls, or when a device sleeps across a 7-day head
     expiry.
8. **Strict-Mode Queue (`H("log prop", m)`) & `rk_remove(x)`:**
   - Confirm exemption of `x` on `rk_remove(x)` cannot be abused if `x`'s keys
     are simultaneously targeted by a second proposal, and verify strict 2-AK
     rules on `policy` downgrade and `change_phrase`.
9. **Contact Book HLC Ordering & Transcript Binding (H5):**
   - Audit HLC skew clamping (preventing a pre-removal compromised device from
     writing a far-future HLC entry that permanently overrides post-removal
     renames or tombstones).
10. **OS Keystore Wrapping:**
    - Confirm AEAD wrapping of `ML-DSA-65` and `X-Wing` seeds under
      biometric-gated (`AK`) vs non-biometric (`IK`) hardware keys on Android
      Keystore and Linux Secret Service / TPM2.

---

## 5. Library Selection & Supply-Chain Audit Criteria

All Rust cryptographic dependencies MUST satisfy TotalDrop's `deny.toml`
(`MIT`, `Apache-2.0`, `BSD-3-Clause`, `ISC`, `Unicode-3.0`), compile with
`#![forbid(unsafe_code)]` in TotalDrop's own crates, zeroize secrets on drop,
and avoid unnecessary transitive bloat.

| Component | Candidate / Baseline | Audit Status & Exact Criteria for Reviewer Sign-Off |
| --- | --- | --- |
| **Hybrid Signing (`Ed25519 + ML-DSA-65`)** | **Reuse pending PR `#721` (`#42`):** `ml-dsa = { version = "0.1.2", default-features = false, features = ["alloc", "zeroize"] }` + existing `ed25519-dalek = "3.0.0"` | `Apache-2.0 OR MIT`; adds **zero** new transitive crates to `Cargo.lock`; `PQ_SIGNING_PUBLIC_SIZE = 1952`, `PQ_SIGNATURE_SIZE = 3309`; FIPS 204 KAT verified in pending PR `#721`. Confirm suitability of `ml-dsa 0.1.x` pre-1.0 maturity vs ADR 0013 review condition (re-evaluate when an audited 1.0 release ships). |
| **X-Wing + RFC 9180 HPKE** | Evaluate RustCrypto `x-wing` / `hpke` vs thin audited TotalDrop composition over existing `ml-kem = "0.3.3"` (`zeroize`), `curve25519-dalek = "5.1.0"`, `sha2 = "0.11.1"`, `chacha20poly1305 = "0.11.0"`, plus `sha3` + `hkdf` | Verify exact `draft-connolly-cfrg-xwing-kem-09` KAT compliance (`tests/vectors/xwing-draft-09.json`), constant-time X25519 clamping & zero-output rejection, and `ZeroizeOnDrop` on `DecapsulationKey` + HPKE key schedule state. |
| **Privacy Pass ARC (`draft-yun-privacypass-arc`)** | Evaluate emerging Rust/JS crates vs minimal audited Ristretto255 ARC issuer/verifier shared between Rust client and Cloudflare Worker (WASM or JS) | **High maturity risk:** no audited 1.0 Rust crate exists today. Reviewer MUST assess group choice (Ristretto255 vs P-256), zero-knowledge proof soundness, Worker CPU budget, and constant-time scalar verification. |
| **Anonymous Multi-Valued Verifiable Map** | Evaluate Meta's `akd` (Parakeet, NDSS 2023) vs custom Sparse Merkle Tree map over `SHA-256` | **Critical architectural mismatch in `akd`:** `akd` assumes single-owner versioned keys, whereas Ghost Ring requires **anonymous multi-valued keys with NO per-key value cap** (`docs/hesap.md`). Reviewer MUST confirm custom verifiable multi-valued map proof format (`LogInclusionProof` / `LogAbsenceProof`) and compaction/storage bounds. |
| **Inclusion-Enforcing Witnesses** | Evaluate Sigsum / `transparency.dev` witness protocol + TotalDrop inclusion-enforcement extension | **Critical protocol delta:** standard Sigsum/`transparency.dev` witnesses verify append-only consistency ONLY; **inclusion enforcement** (holding receipted `(L, value)` tuples and returning `409` if omitted `> 1h`) is a TotalDrop extension requiring explicit protocol & operational review. |
| **BIP-39 + Shamir `t`-of-`n`** | Existing `bip39 = "3.0.0"` in `totaldrop-proto` + constant-time GF(256) Shamir secret sharing | Verify constant-time GF(256) arithmetic (no cache-timing lookup tables), explicit share verification against `RK_pk` (`docs/hesap.md`), and zeroization of reconstructed entropy. |

---

## 6. Explicit Pre-Code Sign-Off Criteria (Gate Before Stage 3)

Stage 3 Rust (`totaldrop-crypto`, `totaldrop-proto`, `totaldrop-core`) and
Server/Worker implementation issues **MUST NOT begin** until ALL of the
following conditions are recorded on GitHub (`#37` or successor Stage 3 tracking
issues):

1. **Written Independent Human Cryptography Review Report:** Delivered by an
   independent cryptographer (not an author of ADR 0013 or `docs/hesap.md`),
   explicitly addressing Sections 2.3, 3, 4, and 5 of this brief.
2. **All Critical & High Findings Resolved:** Every Critical or High finding
   resolved in `docs/ghost-ring-protocol-spec.md` (and re-verified in Tamarin /
   TLA+ if any state-machine or timing rule changes).
3. **Final Library Selection Approved:** Explicit sign-off on concrete crate
   names/versions and custom-code boundaries for X-Wing/HPKE, Privacy Pass ARC,
   verifiable multi-valued map, and inclusion-enforcing witness protocol.
4. **KAT Vector Set Frozen:** Signed-off test vector files committed for
   `draft-connolly-cfrg-xwing-kem-09`, HPKE Base mode, hybrid `Ed25519 +
   ML-DSA-65` Ghost Ring contexts, `HKDF-SHA-256` label derivations, and 16-leaf
   salted Merkle proofs.
5. **Witness Operator Plan Defined:** Minimum `n >= 5`, `k >= 4` (`2k - n > f`
   and `f < k`) independent witness operators identified prior to production
   launch.

### ADR 0013 Re-Evaluation Triggers

Per ADR 0013, re-evaluate the Ghost Ring architecture if:

1. The formal verification suite or independent human cryptography review
   refutes a security property (`P1`–`P8`) that cannot be patched cleanly.
2. MLS Virtual Clients becomes an IETF RFC and multi-ring shared spaces (such
   as family groups) become a product requirement.
3. A post-quantum Rust cryptography library reaches an audited `1.0` release
   (triggering library re-evaluation).

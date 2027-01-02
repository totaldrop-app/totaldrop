# Terms of Service & Acceptable Use (Hosted Infrastructure)

> **Operational policy baseline — not legal advice.** Have qualified counsel review these terms before enabling paid tiers, persistent storage, or general public store launches.

This document governs use of the official hosted TotalDrop coordination and relay services operated at `rendezvous.totaldrop.app` and `relay.totaldrop.app` (as well as project contact mail at `totaldrop.app`). Self-hosted instances are governed by their respective operators.

## 1. Current Service Scope (Ephemeral Zero-Knowledge Transit)

- Official hosted infrastructure provides **short-lived, end-to-end encrypted rendezvous and relay transit** (`<= 6 hours` / `32 GiB` server hard cap; current client pre-flight wire-size limit is `2 GiB`, while `HOSTED_RELAY_MAX_SECS` (`2 hours`) is defined in `crates/totaldrop-proto/src/lib.rs` and not yet enforced at runtime).
- TotalDrop servers never see the transfer code's secret words, filenames, file contents, or session keys (the rendezvous server sees the numeric nameplate prefix only to pair sockets) and do **not** offer persistent cloud file hosting, public indexing, or user accounts today.
- **Maintainers' working assumption, pending external counsel review ([#1011](https://github.com/totaldrop-app/totaldrop/issues/1011)):** because the hosted relay performs transitory digital network routing of encrypted streams at the direction of users without modifying or permanently storing content, service-provider notice obligations are evaluated under transitory-conduit principles (such as `17 U.S.C. §512(a)` in the United States).

## 2. Acceptable Use Rules

Users must not use official hosted TotalDrop infrastructure to:

1. Distribute unlawful content, malware, ransomware, or material infringing third-party intellectual property or privacy rights.
2. Attempt unauthorized access, denial-of-service, automated slot/code exhaustion, or rate-limit evasion against `rendezvous.totaldrop.app`, `relay.totaldrop.app`, or `totaldrop.app`.
3. Abuse `hello@totaldrop.app`, `security@totaldrop.app`, or `privacy@totaldrop.app` with spam, automated loops, or unsolicited bulk traffic.

Operators may block abusive IP addresses at the edge (`Cloudflare WAF` / rate limiting) or terminate active relay sessions that breach service limits without decrypting user traffic.

## 3. Mandatory Pre-Launch Hard Gate for Persistent Storage (`store.totaldrop.app`, `#36`, Draft PR `#756`)

**Status (2026-12-29):** Hosted `store.totaldrop.app` (Draft PR `#756`, `L-03`) remains **strictly parked in Draft** (only the self-hosted path in `#754`/`#755` proceeds). **Do NOT deploy or publicly enable any persistent 7-day encrypted blob storage (`store.totaldrop.app` or equivalent) until ALL of the following are completed:**

1. **U.S. DMCA `17 U.S.C. §512(c)`:** Register a designated agent online with the U.S. Copyright Office (`$6` fee, valid 3 years), publish agent contact details (including physical mailing address and phone number), maintain a repeat-infringer policy, and implement encrypted-object takedown by opaque container ID.
2. **EU Digital Services Act (DSA, Regulation `(EU) 2022/2065`):** Note that micro/small enterprise exemptions (`Arts. 15(2), 19, 29`) exempt transparency reporting and online-platform duties only — **they do NOT exempt hosting services from `Arts. 11, 12, 16, and 17`** (points of contact, electronic notice-and-action reporting, and statement-of-reasons workflows).
3. **Turkish Law No. 5651 (as amended by `Law No. 7590`, adopted 24 July 2026; published in Resmî Gazete No. 33326 on 31 July 2026, when most provisions took effect):** Complete hosting-provider (`yer sağlayıcı`) notification with the **Presidency of Cyber Security (`Siber Güvenlik Başkanlığı`)**, publish contact details, maintain takedown workflows, and resolve the statutory 1–2 year traffic-log retention tension against zero-knowledge logging.
4. **Technical, Privacy & Cost Blockers (`#756` Dec 16 review):** Resolve the pending-PUT R2 key collision race (`discardBlobKey`), disclose or remove the per-container keyed reporter-IP hash in the DO `reports` table, clear `cargo-deny` (`yanked serde 1.0.229`) and merge conflicts, and confirm donation funding covers recurring R2 / Workers Paid costs.
5. **Public ToS / Privacy Update:** Publish finalized operator details, governing law, dispute/contact addresses, and updated Privacy Policy disclosures before traffic hits any persistent store.

## 4. Warranty & Liability

TotalDrop software is provided open-source "AS IS" without warranty under its respective licenses (`LICENSING.md`). Official hosted infrastructure is offered on a best-effort basis and may be rate-limited, interrupted, or withdrawn.

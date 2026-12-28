# Terms of Service & Acceptable Use (Hosted Infrastructure)

> **Operational policy baseline — not legal advice.** Have qualified counsel review these terms before enabling paid tiers, persistent storage, or general public store launches.

This document governs use of the official hosted TotalDrop coordination and relay services operated at `rendezvous.totaldrop.app` and `relay.totaldrop.app` (as well as project contact mail at `totaldrop.app`). Self-hosted instances are governed by their respective operators.

## 1. Current Service Scope (Ephemeral Zero-Knowledge Transit)

- Official hosted infrastructure provides **short-lived, end-to-end encrypted rendezvous and relay transit** (`<= 6 hours` / `32 GiB` server hard cap; current client pre-flight wire-size limit is `2 GiB`, while `HOSTED_RELAY_MAX_SECS` (`2 hours`) is defined in `crates/totaldrop-proto/src/lib.rs` and not yet enforced at runtime).
- TotalDrop servers cannot decrypt transfer codes, filenames, file contents, or session keys and do **not** offer persistent cloud file hosting, public indexing, or user accounts today.
- Because the hosted relay performs transitory digital network routing of encrypted streams at the direction of users without modifying or permanently storing content, service-provider notice obligations are evaluated under transitory-conduit principles (such as `17 U.S.C. §512(a)` in the United States).

## 2. Acceptable Use Rules

Users must not use official hosted TotalDrop infrastructure to:

1. Distribute unlawful content, malware, ransomware, or material infringing third-party intellectual property or privacy rights.
2. Attempt unauthorized access, denial-of-service, automated slot/code exhaustion, or rate-limit evasion against `rendezvous.totaldrop.app`, `relay.totaldrop.app`, or `totaldrop.app`.
3. Abuse `hello@totaldrop.app`, `security@totaldrop.app`, or `privacy@totaldrop.app` with spam, automated loops, or unsolicited bulk traffic.

Operators may block abusive IP addresses at the edge (`Cloudflare WAF` / rate limiting) or terminate active relay sessions that breach service limits without decrypting user traffic.

## 3. Mandatory Pre-Launch Hard Gate for Persistent Storage (`store.totaldrop.app`, `#36`)

**Do NOT deploy or publicly enable any persistent 7-day encrypted blob storage (`store.totaldrop.app` or equivalent) until ALL of the following are completed and approved by counsel:**

1. **U.S. DMCA `17 U.S.C. §512(c)`:** Designate and register a DMCA agent with the U.S. Copyright Office, publish takedown instructions, and implement encrypted-object deletion by mailbox/object ID plus repeat-infringer handling.
2. **EU Digital Services Act (DSA, Regulation `(EU) 2022/2065` Art. 16):** Publish a clear electronic notice-and-action reporting mechanism, single point of contact, and statement-of-reasons workflow for unlawful content notices.
3. **Turkish Law No. 5651 (Hosting Provider Obligations):** Complete applicable hosting-provider (`yer sağlayıcı`) compliance review, contact publication, and takedown response procedures with Turkish legal counsel.
4. **Public ToS / Privacy Update:** Publish finalized legal-entity/operator details, governing law, dispute/contact addresses, and updated Privacy Policy disclosures before traffic hits the persistent store.

## 4. Warranty & Liability

TotalDrop software is provided open-source "AS IS" without warranty under its respective licenses (`LICENSING.md`). Official hosted infrastructure is offered on a best-effort basis and may be rate-limited, interrupted, or withdrawn.

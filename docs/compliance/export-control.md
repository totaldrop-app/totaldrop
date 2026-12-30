# Cryptography Export Control Record

> **Operational compliance record — not licensed legal advice.** This record is grounded in primary regulatory texts (`eCFR`, `EUR-Lex`, `IETF Datatracker`, `ANSSI`) reviewed on 2026-12-29. Re-evaluate before commercial distribution, paid tiers, or entity incorporation.

TotalDrop ships strong end-to-end encryption (`CPace`, `Noise XXpsk3`, `X25519`, `ML-KEM-768`, `ChaCha20-Poly1305`, `Ed25519`, `BLAKE3`) across open-source binaries published under `https://github.com/totaldrop-app`. FIPS 204 `ML-DSA-65` (`ml-dsa`) is also compiled in `totaldrop`, `totaldrop-core`, `totaldrop-android`, and `totaldrop-windows` (`Cargo.lock` resolves `0.1.3`), though it is inactive on the live v0 wire (`pairing::VERSIONS = [0]`).

## 1. United States — EAR (`15 CFR §742.15(b)`, `§772.1`, ECCN `5D002`)

Under the March 29, 2021 BIS rule (`86 FR 16488`), publicly available encryption source code (`15 CFR §734.3(b)(3)`) classified under `ECCN 5D002` is **not subject to the EAR**. One-time email notification to BIS (`crypt@bis.doc.gov`) and the ENC Encryption Request Coordinator (`enc@nsa.gov`) under **`15 CFR §742.15(b)(2)`** is required **only** when the source code provides or performs **`"non-standard cryptography"`**, defined in `15 CFR §772.1` as *"any implementation of 'cryptography' involving the incorporation or use of proprietary or unpublished cryptographic functionality, including encryption algorithms or protocols that have not been adopted or approved by a duly recognized international standards body (e.g., IEEE, IETF, ISO, ITU, ETSI, 3GPP, TIA, and GSMA) **and have not otherwise been published**"* (both conditions are required).

### Algorithm Classification Snapshot

| Primitive / Construction | Standard Status | EAR `§742.15(b)(2)` Assessment |
| --- | --- | --- |
| `ChaCha20-Poly1305`, `X25519`, `Ed25519`, `HMAC`, `SHA-2` | RFC 8439 / 7748 / 8032 / 2104, FIPS 180-4 / 198-1 | Standard cryptography (no notification needed by itself) |
| `ML-KEM-768` (active on v0), `ML-DSA-65` (compiled-inactive) | NIST FIPS 203 / FIPS 204 (August 2024) | Published NIST standards (not proprietary/secret) |
| `CPace` | `draft-irtf-cfrg-cpace-21` (IRTF Informational; published draft sent to RFC Editor as of Dec 2026) | Published specification; counsel confirmation pending ([#1011](https://github.com/totaldrop-app/totaldrop/issues/1011)) |
| `Noise Protocol Framework` (Rev. 34) & `BLAKE3` | Publicly published open specifications (not IEEE/IETF/ISO/ITU/ETSI/3GPP/TIA/GSMA) | Published specifications; counsel confirmation pending ([#1011](https://github.com/totaldrop-app/totaldrop/issues/1011)) |

### Notification & Recordkeeping Decision

| Item | Status | Notes |
| --- | --- | --- |
| Precautionary one-time `§742.15(b)(2)` notification (`crypt@bis.doc.gov`, `enc@nsa.gov`) | Sent on `2026-12-29` | Zero-cost precautionary notification (no approval wait) covering `https://github.com/totaldrop-app/totaldrop`, `totaldrop-core`, `totaldrop-ios-tvos`, and the `totaldrop-app` org URL; whether notification was legally required for published specifications is a question for external counsel ([#1011](https://github.com/totaldrop-app/totaldrop/issues/1011)). Updates at the same URL require no re-notification. Receipt (date, sender, and message ID) archived outside git (`>= 10 years`). |
| Annual self-classification report (`§740.17(e)`) | Not applicable for `§742.15(b)` publicly available source | Re-evaluate if proprietary/non-public binaries are shipped |
| U.S. nexus & sanctions (`EAR` / `OFAC`) | Keep default store exclusions active | GitHub, Cloudflare, Apple, Google, and Microsoft are U.S.-nexus platforms; retain default exclusions for comprehensively sanctioned jurisdictions (`Cuba`, `Iran`, `North Korea`, `Crimea`, `DPR/LNR`) and Russia/Belarus restrictions (`15 CFR §746.8`). |
| Recordkeeping (`31 CFR §501.601`) | Retain `>= 10 years` | Effective March 12, 2025 (`89 FR 74832`), OFAC transaction/compliance recordkeeping doubled from 5 to **10 years** (EAR remains 5 years under `15 CFR §762.6`). |

## 2. European Union — Dual-Use Regulation `(EU) 2021/821`

Under the consolidated EU Dual-Use Regulation `(EU) 2021/821` (consolidated through `2026-09-21`), Annex I's **General Software Note (GSN)** excludes software *"in the public domain"* (available without restriction upon further dissemination; copyright/open-source licenses do not remove public-domain status). Commission Delegated Regulation `(EU) 2025/2003` (effective 15 November 2025) added quantum computers and cryogenic hardware, **not** open-source post-quantum cryptographic software such as `ML-KEM-768` or `ML-DSA-65`. EU country-specific sanctions still apply.

## 3. France — ANSSI Cryptography Declaration (`LCEN Art. 30`)

Open-source / zero-cost distribution does **not** automatically waive France's `déclaration préalable` (`Décret n° 2007-663`) for confidentiality encryption distributed into France.

- **Maintainer decision (2026-12-29):** **Exclude France on initial Apple App Store Connect release** (zero cost, zero delay; remaining EU storefronts stay enabled). Revisit and file the free online ANSSI declaration (`cyber.gouv.fr`) before enabling France availability later.
- Direct macOS Developer ID + Homebrew Cask distribution is not gated by App Store Connect's France toggle.

## 4. EU Cyber Resilience Act (`(EU) 2024/2847`)

Vulnerability-reporting duties began **11 September 2026**, and full CE/SBOM requirements apply **11 December 2027**. **Maintainers' working assumption, pending external counsel review ([#1011](https://github.com/totaldrop-app/totaldrop/issues/1011)):** pure non-commercial open-source software supplied outside a commercial activity — including accepting voluntary donations without a profit motive — falls outside CRA manufacturer and steward obligations. Re-evaluate before launching any paid commercial tier or monetized app-store listing.

## 5. Apple `ITSAppUsesNonExemptEncryption` Checklist

| Repository / Target | Key Present | Value |
| --- | --- | --- |
| `totaldrop-ios-tvos` (`target-ios-arm64/Info.plist`, `target-tvos-arm64/Info.plist`) | Yes | `true` |
| `totaldrop-ios` (`totaldrop-ios#11`, merged 29 December 2026; `target-ios-arm64/Info.plist`) | Yes | `true` |
| `totaldrop-ipados` (`totaldrop-ipados#20`, open issue) | Pending | `true` |
| `totaldrop-tvos` (`totaldrop-tvos#19`, open issue) | Pending | `true` |
| `totaldrop-macos` (Direct Developer ID + Homebrew Cask only) | Omitted (not MAS/TestFlight) | Review before any future MAS/TestFlight submission |

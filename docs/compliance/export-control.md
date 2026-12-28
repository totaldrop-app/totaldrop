# Cryptography Export Control Record

> **Operational record only — not legal advice.** Consult qualified export-control counsel before public app-store submission or commercial distribution.

TotalDrop ships strong end-to-end encryption (`CPace`, `Noise XXpsk3`, `X25519`, `ML-KEM-768`, `ChaCha20-Poly1305`, `Ed25519`, `BLAKE3`) across open-source binaries published under `https://github.com/totaldrop-app`. FIPS 204 `ML-DSA-65` (`ml-dsa`) is also compiled in `totaldrop`, `totaldrop-core`, `totaldrop-android`, and `totaldrop-windows` (`Cargo.lock` resolves `0.1.3`), though it is inactive on the live v0 wire (`pairing::VERSIONS = [0]`).

## 1. United States — EAR (`15 CFR §742.15(b)`, ECCN `5D002`)

Publicly available encryption source code released at zero cost qualifies for self-classification under `15 CFR §742.15(b)` once the required one-time email notification containing the repository URL (or source updates when the location changes) is sent to:

- `crypt@bis.doc.gov` (U.S. Bureau of Industry and Security)
- `enc@nsa.gov` (U.S. National Security Agency)

### Notification Checklist

| Item | Status | Notes |
| --- | --- | --- |
| Primary repository URL (`https://github.com/totaldrop-app/totaldrop`) | Pending verification | Record date, sender, and message ID outside git before store release |
| Modular core URL (`https://github.com/totaldrop-app/totaldrop-core`) | Pending verification | Include alongside `totaldrop-android`, `totaldrop-android-tv`, `totaldrop-wearos`, `totaldrop-linux`, `totaldrop-windows`, `totaldrop-macos`, `totaldrop-ios`, `totaldrop-ipados`, `totaldrop-tvos`, `totaldrop-ios-tvos`, `totaldrop-cli-bsd`, and `totaldrop-formal-fuzz` as cutover completes |
| Annual self-classification report (`§740.17(e)`) | Not applicable for `§742.15(b)` publicly available source | Re-evaluate with counsel if proprietary/non-public binaries are shipped |
| U.S. nexus & sanctions screening (`EAR` / `OFAC` `E:1`/`E:2`) | Pending counsel review | Confirm platform-store country availability and U.S.-origin dependency/hosting implications prior to public release |

## 2. European Union — Dual-Use Regulation `(EU) 2021/821`

Confirm with EU export-control counsel that public open-source software exemptions under Regulation `(EU) 2021/821` Annex I Category 5 Part 2 apply to all distributed binaries and updates.

## 3. France — ANSSI Cryptography Declaration

Apple App Store distribution into France requires either a French ANSSI authorization/declaration for non-exempt cryptography or confirming exemption eligibility. Because TotalDrop includes encryption beyond operating-system defaults, retain counsel confirmation and any ANSSI receipt number before enabling France availability on the App Store.

## 4. Apple `ITSAppUsesNonExemptEncryption` Checklist

| Repository / Target | Key Present | Value |
| --- | --- | --- |
| `totaldrop-ios-tvos` (`target-ios-arm64/Info.plist`, `target-tvos-arm64/Info.plist`) | Yes | `true` |
| `totaldrop-ipados` (`target-ipados-arm64/Info.plist`) | Pending PR merge | `true` |
| `totaldrop-tvos` (`target-tvos-arm64/Info.plist`) | Pending PR merge | `true` |
| `totaldrop-ios` (pending PR `#11` merge) | Tracked in `totaldrop-ios#11` | `true` |
| `totaldrop-macos` (direct Developer ID; App Store plist review before submission) | Review prior to MAS | Verify before Mac App Store submission |

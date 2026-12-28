# GDPR & KVKK Processing Record and Store Data Safety Worksheet

> **Operational compliance record — not legal advice.** Review entity identity, postal address, international transfer safeguards, EU Art. 27 representative applicability, and Turkish KVKK VERBİS threshold status with qualified counsel prior to broad public launch.

This record complements the published user-facing Privacy Policy (`site/privacy/en.html` and localized translations).

## 1. Data Processing Activities & Legal Basis Matrix

| Activity | Data Processed | Purpose | Legal Basis (GDPR / KVKK) | Retention | Processors / Recipients |
| --- | --- | --- | --- | --- | --- |
| Ephemeral transfer rendezvous & relay (`rendezvous.totaldrop.app`, `relay.totaldrop.app`) | Transient IP address, numeric slot / encrypted packets, per-IP rate-limit counters | Route one-time E2EE file/text transfers | Legitimate interest / performance of requested service (GDPR Art. 6(1)(b)/(f); KVKK Art. 5(2)(c)/(f)) | Application logs disabled; DO SQLite/KV deleted on close/expiry (mailbox `<= 1 h`, post-transfer cooldown `10 min`, failed-code nameplate retirement tombstone `<= 24 h`, relay pair totals `<= 6 h` without IPs); keyed per-IP rate counters in memory `~2 min`; Cloudflare edge request samples `>= 31 days` | Cloudflare, Inc. (global edge / USA) |
| Direct peer NAT discovery (`stun.cloudflare.com:3478`) | Source IP & UDP port | Discover reflexive address for direct QUIC | Performance of requested service (GDPR Art. 6(1)(b); KVKK Art. 5(2)(c)) | Transient only | Cloudflare, Inc. |
| Website (`totaldrop.app`) | Zero cookies/trackers; optional `localStorage("td-lang")` UI language preference (stays on device) | Serve static localized pages and docs | Strictly necessary / client-side preference | Cloudflare edge request samples `>= 31 days` | Cloudflare, Inc. |
| Project email (`hello@totaldrop.app`, `security@totaldrop.app`, `privacy@totaldrop.app`) | Sender address, headers, message body | Maintainer support, conduct, privacy, and security reports | Legitimate interest / legal obligation (GDPR Art. 6(1)(c)/(f); KVKK Art. 5(2)(ç)/(f)) | Delete when resolved; define explicit upper cap in Privacy Policy v12. `hello@` fans out via `totaldrop-mail` Worker (`invocation_logs: false`, logging failed-destination counts only); `security@` and `privacy@` use direct single-destination rules *(review `site/privacy/en.html` wording in v12)* | Cloudflare Email Routing + maintainer mail providers |
| **Android closed-beta invitations** | Tester Google Play email sent to `hello@totaldrop.app` | Add tester email to Google Play Console closed-testing track | Consent / requested beta access (GDPR Art. 6(1)(a)/(b); KVKK Art. 5(1)/(2)(c)) | Remove upon opt-out or beta graduation | **Google LLC (Google Play Console)** — must be disclosed explicitly in Privacy Policy v12 |

## 2. Cross-Border Transfers & Data Subject Rights Open Items

Before general public launch, finalize in the published Privacy Policy (v12):

1. **Controller identity & country/address:** Publish the responsible operator name, postal/jurisdiction country (Türkiye), and contact email (`privacy@totaldrop.app`).
2. **Cross-border transfer mechanism:** Document applicable GDPR Chapter V safeguards (e.g., EU–US Data Privacy Framework / SCCs for Cloudflare and Google LLC) and Turkish KVKK Art. 9 safeguards (standard contract filing within 5 business days where required).
3. **Rights & response SLA:** List GDPR Arts. 15–22 and KVKK Art. 11 rights explicitly alongside the 30-day statutory response period and supervisory authority complaint rights.
4. **Representative / registration checks:** Record counsel determination on EU GDPR Art. 27 representative obligations and Turkish KVKK VERBİS registration exemptions.
5. **Email retention cap:** Publish a concrete upper retention limit for resolved support/conduct/privacy emails.

## 3. Google Play Data Safety & F-Droid Worksheet

| Category | Declaration | Evidence |
| --- | --- | --- |
| Account creation / login | None required | No auth flow or account database |
| Analytics / crash / ads SDKs | **None** | Zero Firebase, GMS, Crashlytics, Sentry, or ad libraries |
| Ephemeral network traffic | Encrypted in transit (`TLS 1.3` + `Noise XXpsk3` + `ML-KEM-768` + `ChaCha20-Poly1305`) | Core protocol crates |
| App backups | Disabled | Android `allowBackup="false"` + `data_extraction_rules.xml` |
| Camera permission | On-demand QR code scanning only; frames stay in memory | `QrScanActivity.kt` |
| F-Droid anti-features | None (zero proprietary GMS / binary tracking blobs) | Clean Gradle dependencies |

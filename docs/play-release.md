# Google Play Console Automated Upload (`play-release`)

Signed Android App Bundles (`TotalDrop-<version>.aab`) are built exclusively in
[`.github/workflows/android-release.yml`](../.github/workflows/android-release.yml)
inside the protected `play-release` GitHub Actions environment from an
annotated `android-v<semver>` tag on `main` ([`process.md`](process.md)).

When `GOOGLE_PLAY_SERVICE_ACCOUNT_JSON` is configured in `play-release`,
[`tools/play-upload.mjs`](../tools/play-upload.mjs) automatically uploads the
verified `.aab` as a **`draft`** release to Google Play Console through the
Google Play Android Developer API v3 (`androidpublisher`) with zero third-party
npm packages or actions. A maintainer always reviews the draft and presses
**Publish** in Play Console.

## Security & Release Invariants

1. **Draft-only automated uploads (human Publish stays mandatory):** Tag pushes
   (`android-v*`) in `.github/workflows/android-release.yml` allowlist status
   `draft` only and fail closed if `GOOGLE_PLAY_RELEASE_STATUS` is set to any
   non-`draft` value (`completed`, `inProgress`, `halted`) or if
   `GOOGLE_PLAY_USER_FRACTION` is set. No tag push can publish directly to users
   without a maintainer clicking **Publish** in Google Play Console.
2. **Key isolation:** The unsigned `.aab` is built in a secret-free `build`
   job (no `environment`), signed and attested in an isolated `sign` job
   (`needs: build`, `environment: play-release`, no repository checkout or
   Flutter/Cargo/Gradle steps), and uploaded to Google Play in a separate
   `upload` job (`needs: sign`, `environment: play-release`) that never
   receives `ANDROID_UPLOAD_KEYSTORE` or `ANDROID_UPLOAD_PASSWORD`.
3. **App Links preflight (`#445`):** Before uploading to Google Play, the
   workflow runs `node server/tools/probe.mjs site` to confirm that
   `https://totaldrop.app/.well-known/assetlinks.json` is live and declares
   `app.totaldrop` without redirects.
4. **Manifest, digest, and `versionCode` agreement:** `tools/play-upload.mjs`
   cross-checks the `android-v<semver>` tag against `versions.json` and
   `app/pubspec.yaml`, verifies the bundle against `dist/SHA256SUMS`, and
   confirms that the `versionCode` and `sha256` returned by Google Play's
   `edits.bundles.upload` endpoint match the local file before committing the
   `AppEdit`. If any step fails before commit, the tool deletes the uncommitted
   `AppEdit` on a best-effort basis (logging a warning if cleanup fails).
5. **Pinned endpoints and secret hygiene:** `tools/play-upload.mjs` reads
   credentials only from `GOOGLE_PLAY_SERVICE_ACCOUNT_JSON` (never CLI
   arguments), talks only to `https://oauth2.googleapis.com/token` and
   `https://androidpublisher.googleapis.com`, escapes control characters in
   remote error messages, and never logs private keys, JWT assertions, or
   access tokens.
6. **Single active release path (ADR 0025 Phase 0):** Do not enable
   `GOOGLE_PLAY_SERVICE_ACCOUNT_JSON` in two repositories simultaneously for the
   same `app.totaldrop` application ID. During the modular-repository transition
   (ADR 0025), keep automated upload active in at most one repository so
   concurrent tags cannot race to claim the same `versionCode` on Play Console.

## One-Time Setup (Repository Owner Only)

Credentials live only in GitHub Actions environment secrets (`docs/process.md`,
section *Gizli bilgiler*); no agent session reads or handles the key file.

1. **Enable the API and create a service account (Google Cloud Console):**
   - Select or create a dedicated Google Cloud project for TotalDrop Play
     publishing.
   - Enable the **Google Play Android Developer API**
     (`androidpublisher.googleapis.com`).
   - Under **IAM & Admin -> Service Accounts**, create a service account (for
     example, `totaldrop-play-release`) **without** granting project-wide IAM
     roles, then create one JSON key and keep it temporarily in memory or an
     access-restricted file until step 3.
2. **Grant least-privilege app release access (Google Play Console):**
   - Open **Google Play Console -> Users and permissions -> Invite new users**.
   - Enter the service account's `client_email`, select **`app.totaldrop`**
     under **App permissions**, and grant **only** the narrowest Play Console
     role needed — do **not** grant Account **Admin** or unrelated permissions.
   - For the default `internal` / `draft` workflow, grant **only** *Release to
     testing tracks* (do not enable *Release to production, exclude devices, and
     use Play App Signing* until a separate maintainer decision promotes CI
     uploads to production tracks).
   - Send/apply the invitation (service accounts activate immediately without
     an email confirmation click).
3. **Store secrets and optional variables (`GitHub -> Settings -> Environments -> play-release`):**
   - Add environment secret **`GOOGLE_PLAY_SERVICE_ACCOUNT_JSON`** containing
     the full JSON key file contents, then delete any local copy of the JSON
     file.
   - Optionally configure environment variables in `play-release` (defaults
     apply when unset):

| Environment variable (`play-release`) | Default | Allowed values / behavior |
| --- | --- | --- |
| `GOOGLE_PLAY_TRACK` | `internal` | `internal`, `alpha` (Closed testing), `beta` (Open testing), `production`, or a custom closed-testing track name |
| `GOOGLE_PLAY_RELEASE_STATUS` | `draft` | Tag-triggered workflows allowlist `draft` only (any other value fails closed so a maintainer always clicks Publish in Play Console; `tools/play-upload.mjs` still supports explicit statuses if invoked manually) |
| `GOOGLE_PLAY_USER_FRACTION` | *(unset)* | Rejected on draft-only tag uploads (reserved for future manual staged rollouts only) |
| `GOOGLE_PLAY_CHANGES_NOT_SENT_FOR_REVIEW` | *(unset)* | `true` / `1` to pass `changesNotSentForReview=true` on `edits.commit` when Play Console requires manual review submission |

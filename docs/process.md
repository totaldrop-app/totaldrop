# Working process

This document describes how a change goes from an idea to a release.
[development.md](development.md) governs repository layout and branches;
[versioning.md](versioning.md) governs version numbers.

## Workflow

1. **Issue tracking:** Every piece of work starts with a GitHub issue. The
   issue states what will be done, why, and when it counts as done. Every
   item on the roadmap is an issue; phases are milestones (Now, Next,
   Later, 1.0).
2. **Branch:** Work is done on a short-lived branch whose name identifies
   the platform (`feat/linux-…`, `fix/core-…`).
3. **Pull request:** The PR description links to the issue (`Closes #12`)
   and completes the "done" checklist in the PR template.
4. **CI:** Nothing is merged until all checks are green. A red check is
   never skipped with "we'll look at it later"; it is either fixed, or the
   reason is written on the PR and a separate issue is opened.
5. **Independent review:** Every PR is read by someone who did not write
   the code: a maintainer or a review agent running separately from the
   session that wrote the change. The agent sees only the diff and the
   relevant code, not the author's rationale. On a maintainer's own PR, a
   separate review agent (or Copilot on docs- and config-only PRs) still
   performs the independent reading; that reading does not replace the
   other maintainer's GitHub approval in step 6. Every correctness or
   security issue found is fixed before merging; for any that are not
   fixed, the rationale is written on the PR.

   On a PR that only changes documentation or configuration and contains no
   code, GitHub Copilot code review is requested instead of a review agent
   (Copilot in the PR's "Reviewers" box; Claude sessions use
   `request_copilot_review`). PRs that change code, security, cryptography,
   or the protocol (CI workflows and build recipes count as code) use a
   separate review agent. Documentation and configuration that change
   security or agent rules fall into the same class: `.github/`,
   `.claude/`, `CLAUDE.md`, `deny.toml`, `osv-scanner.toml`,
   `SECURITY.md`, `docs/threat-model.md`, and the privacy policy. Because
   Copilot draws from Ozan's monthly quota, it is not requested
   automatically or on every PR. It reads what to check from
   `.github/copilot-instructions.md`. Its findings are treated the same as
   any other reviewer's: either fixed or answered with a rationale.
   Copilot's review never replaces maintainer approval on any PR and is not
   counted by the ruleset (#467).
6. **Merge:** Changes reach `main` only through a PR, merged by rebase;
   history stays linear. Direct pushes, force pushes, and branch deletion
   are disabled. The `main` ruleset (which nobody can bypass) blocks
   merging until the `CI` check is green. The code owner of every file is
   the `@totaldrop-app/maintainers` team (`.github/CODEOWNERS`); nobody can
   bypass the `main review` ruleset either: new pushes dismiss prior
   approvals, all review threads must be resolved, and no PR can merge
   without a GitHub approval from a maintainer who did not open it (so a
   maintainer's own PR requires the other maintainer's approval; for the
   audit-logged procedure when the other maintainer cannot be reached
   during an urgent security fix or production outage, see
   [GOVERNANCE.md](../GOVERNANCE.md#branch-protection-and-scorecard)).
   Right before merging, the branch is rebased onto current `main`, `CI` is
   waited on to go green in that state, and — because rebasing dismisses
   the previous approval — the approval (or re-approval) is given on the
   commit to be merged. The `main` ruleset keeps the up-to-date branch
   requirement off (if enabled, every merge would mark all open PRs out of
   date, forcing a rebase, a new `CI` run, and refreshing the dismissed
   approval), so keeping it current is the merger's job: two individually
   green PRs merged back to back can turn `main` red (#453). To avoid
   deadlock in a two-maintainer team, `main review` keeps the required
   approval count at 1 and leaves "last-push approval" off. Lines that only
   moved in `docs/ARCHITECTURE.md` warn in CI without failing it; run
   `node tools/check-doc-refs.mjs --fix` to update the line numbers. Roles
   and Scorecard rationale:
   [GOVERNANCE.md](../GOVERNANCE.md#branch-protection-and-scorecard).
7. **Release:** Follow the [Release checklist](#release-checklist) step by
   step.

## Definition of done

A change is done only when all of the following are true:

- Tests that exercise the behaviour exist and pass. For a bug fix, a test
  that demonstrates the bug is written first.
- `cargo fmt`, `cargo clippy -- -D warnings`, and the platform's own checks
  (`flutter analyze`, `dart format`, `tsc`) are clean.
- Every new parser that reads external data has a fuzz target.
- Every decision affecting the protocol is written to
  `docs/protocol-v0.1-notes.md`, and every decision affecting architecture
  is written under `docs/decisions/`.
- The documents are up to date and in English
  ([0019](decisions/0019-english-by-default.md)); every text a user sees is
  in English and Turkish, and in the other supported languages as
  [translation.md](translation.md) describes.
- If the interface changed: screenshots in light and dark themes — on
  Linux in KDE Plasma, Hyprland, and Omarchy, and on Android — are in the
  PR.
- If what the servers see changed, the privacy policy was updated before
  the feature is released.
- It has its own entry file under `changelog.d/`
  ([changelog.d/README.md](../changelog.d/README.md)); for work with no
  user-visible change, a `.none.md` file explains why. `CHANGELOG.md` is
  edited only during a release. CI checks both.
- The [rules from reviews](#rules-from-reviews) are followed.

## Rules from reviews

Independent reviews caught the same kinds of mistakes more than once
(#398). These rules are part of the definition of done. Each category lists
the automated check that catches it; anything not listed there is checked
manually by the author and the reviewer.

### Skipping the definition of done (#304, #318, #368)

- A PR that requires manual testing stays a draft until that testing is
  done.
- Step 4 of the [Workflow](#workflow) applies to every red check, including
  non-required ones: either fix it, or write the reason on the PR and open
  a separate issue. An infrastructure failure unrelated to the code (e.g. a
  download timeout) is demonstrated by re-running the job.
- Never merge using maintainer bypass or by skipping `CI` or review.
- Check: GitHub's `main` and `main review` rulesets (neither allows a
  bypass); draft status and non-required checks manually.

### Weak tests (#316, #395)

- A test expecting an error checks the error's type (or code); "an error
  occurred" is not enough.
- Screen tests actually render every state: populated list, long name,
  largest font size.
- Timing tests wait for a condition with a deadline rather than a fixed
  `sleep`.
- A test's comment states what the test actually catches.
- Check: `tools/check-test-patterns.mjs` catches broad error matchers that
  accept any error (Dart, JS/TS) and fixed `sleep` calls before assertions
  without a justified allowlist entry (Rust, Dart, JS/TS, QML) (#399);
  unusual matchers, Rust error variant checks, screen states, and test
  comments manually.

### Implicit state machines (#342, #343, #345)

- State is a named type (enum), not a string or a pair of booleans.
- Every operation resuming from an `await` checks that the generation and
  stage are still the same.
- An operation runs only in a stage where it is valid.
- Check: on Linux, the test checking the stage names QML compares against
  (`linux/src/bridge/stage.rs`); on Android, `tools/check-state-machines.mjs`
  and `app/test/stage_test.dart`, which check that `ChangeNotifier` stages
  are enums, post-`await` generation checks, and `dispose()` invalidation
  (#399); everything else manually.

### Promise and code out of sync (#368, #393, #394)

- If the privacy policy, threat model, site, or README states a duration,
  limit, or cost, the PR shows the code and test that uphold that promise.
- A piece that would break a live promise is never left for a separate PR.
- A new error reason ships with its message in the apps, or an issue for
  the message is opened before merging.
- When a string changes, search across all language files.
- Check: `site/tools/privacy.mjs`, `site/tools/check-i18n.mjs`, and
  `site/tools/check-readmes.mjs` verify translation structure and counts;
  matching promises to code is manual.

### Security (#304, #317, #329, #378)

- Before external text is written to the terminal or UI, control characters
  are made visible.
- Errors are never silently swallowed; they are logged or written to stderr.
- Unescaping and sanitization happen in a single pass.
- Secret scanning runs in CI and cannot be bypassed
  ([Secrets](#secrets)).
- Check: CodeQL (sanitization flaws), the `Secrets` job (secrets),
  `check-i18n.mjs` and `check-readmes.mjs` (control characters in
  translations). External text written to the terminal manually.

### Version and base drift (#369, #390, #392)

- Every tool and base version has a single source of truth; a check
  compares every copy elsewhere against it.
- Build settings live in the packaging recipe itself, not only in a script.
- Major version upgrades that Dependabot does not open, and end-of-life
  dates for base images, are tracked in an issue.
- Check: `packaging/check-versions.sh` (including Node, #369),
  `tools/check-component-versions.sh`, and the weekly `eol.yml` workflow
  for end-of-life dates (`tools/check-eol.mjs`, warns 60 days ahead).

## Release checklist

1. Bump the platform's version and move `changelog.d/` entries under the
   release heading: `node tools/changelog.mjs release "[linux-0.4.0-beta.1]"`
   (for a joint release, `"[android-…] and [linux-…]"`). The command writes
   the entries into a new section in Keep a Changelog order, deletes the
   entry files, and stops without modifying anything if any file breaks the
   rules. A single-platform release (`"[linux-…]"` or `"[android-…]"`)
   takes only entries that name that platform or name no platform (such as
   Core, Site, CI); the CLI goes with Linux. An entry that names both
   platforms enters the release with the other platform's scope removed
   (unscoped areas, e.g. site, go with it too); the file remains with only
   the other platform's scope for its own release (#152). Versions are
   bumped in these files. Linux: `linux/Cargo.toml`,
   `packaging/arch/PKGBUILD`, `packaging/debian/changelog`,
   `packaging/rpm/totaldrop.spec`, and
   `packaging/linux/app.totaldrop.TotalDrop.metainfo.xml`. Android: both
   the version and the build number (`+N`) in `app/pubspec.yaml`; the build
   number must increase on every upload, and CI checks this. The same
   version, without the build number, is also written to
   `app/rust/Cargo.toml` and `Cargo.lock`. Servers:
   `server/totaldrop-{rendezvous,relay}/Cargo.toml`, both Workers'
   `package.json` and `package-lock.json` files, the CLI's dev-dependency
   versions on those two servers, and `Cargo.lock`
   (`tools/check-component-versions.sh` checks them all). CLI and core: the
   `[workspace.package]` version in the root `Cargo.toml`, the versions of
   internal dependencies (`totaldrop-core = { version = … }`), `Cargo.lock`,
   and `fuzz/Cargo.lock` outside the workspace (the checks do not see it).
   The CLI is released with the Linux packages; if CLI code has changed
   since the last Linux release and its version has not been bumped yet,
   the Linux release bumps this version too.
2. Release PR: checks and independent review, then merge.
3. Create an annotated tag on the release commit on `main` (`linux-v…`,
   `android-v…`) and push it. On Linux, CI checks that the tag is on `main`
   and that the version in all five files matches the tag
   (`packaging/check-versions.sh`; the same check runs on every PR). A
   Linux tag also checks the CLI's version
   (`packaging/check-cli-version.sh`). Each `linux-v…` and `cli-v…` tag
   preceding the tagged commit is a release of the `Cargo.toml` version at
   that tag. A version higher than the highest of those passes; a lower
   version stops the release. If the version is the same, the release stops
   if `crates/` (excluding `tests/` and `benches/`), `l10n/app/`,
   `l10n/cli/`, or `l10n/status.json` has changed since any tag that
   released that version. All versions must have the format
   `0.MINOR.PATCH-beta.N`. `Cargo.lock` and root `Cargo.toml` are not
   counted; bumping the version for a dependency update that affects the
   CLI is the releaser's decision.
   Only repository admins can create release tags (the `release tags`
   ruleset); the project lead creates the tag. Release jobs run in the
   `linux-release` and `play-release` environments with the approval of the
   project lead (the sole approver for those environments).
4. CI builds the packages from the tag. Linux: attaches signed build
   provenance to each package, includes the same provenance as a Sigstore
   bundle named `totaldrop-linux-<version>.sigstore.json` in the release
   files, and opens a draft GitHub release. Android: builds a `.aab` signed
   with the upload key in the `play-release` environment and leaves it as a
   job artifact; no GitHub release is opened. Nothing built on a personal
   machine is released.
   In a Linux release, the Flatpak bundle
   (`totaldrop-<version>-<arch>.flatpak`, `x86_64` and `aarch64`) receives
   the same provenance as the other packages; it downloads its runtime from
   Flathub. The one exception is Flathub
   ([0014](decisions/0014-steam-deck.md)): Flathub builds the Flatpak on
   its own infrastructure from the `packaging/flatpak` recipe and the
   tagged source, and signs it with its own key. The same recipe is built
   and run in its sandbox in our CI on every PR. The Flatpak recipe fetches
   Rust from `static.rust-lang.org`'s release archive with sha256; when
   upgrading Rust, both archive URLs and sha256 values are updated together
   (`check-versions.sh` checks the version). The KDE runtime
   (`runtime-version`) and the build image's `kde-…` tag
   (`flatpak.Dockerfile` and `linux.yml`, pinned by digest) are upgraded
   together; `check-versions.sh` compares them. The crate list
   (`cargo-sources.json`) is not kept in the repository; before each build
   it is written from `Cargo.lock` with
   `node tools/flatpak-cargo-sources.mjs write`.
   Compilers are pinned (Rust to the version in `rust-toolchain.toml`,
   Flutter to the version in the workflow; `check-versions.sh` checks that
   they match everywhere), base images are pinned by digest, and the source
   archive is created with the timestamp of the latest commit
   (`SOURCE_DATE_EPOCH`). Pinning the base image does not pin packages:
   distribution packages installed in the container are that day's
   versions. Dependabot updates the Arch and Flatpak image digests only in
   `arch.Dockerfile` and `flatpak.Dockerfile` (#601); in the same PR, the
   `container:` lines in `linux.yml` must also be updated manually to the
   same digest, otherwise the version check stops the PR.
   The deb and rpm images download `rustup-init` from a pinned rustup
   version and verify it with sha256. When upgrading, `RUSTUP_VERSION` and
   both `RUSTUP_SHA256_*` values are changed together in both Dockerfiles;
   the values come from
   `https://static.rust-lang.org/rustup/archive/<version>/<target>/rustup-init.sha256`
   (`check-versions.sh` verifies that both Dockerfiles carry the same
   values).
5. Downloaded packages are verified by checksum, on Linux additionally with
   `gh attestation verify <package> --repo totaldrop-app/totaldrop --bundle
   totaldrop-linux-<version>.sigstore.json`, and tested by installing in
   clean containers (`packaging/test-install.sh`). The Flatpak bundle is
   installed and opened with
   `flatpak install --user totaldrop-<version>-<arch>.flatpak`.
6. Release notes are written in 35 languages, and the draft is published.
7. Update the site and READMEs, and try every download link. On a Linux
   release, `node tools/linux-release-links.mjs write <tag> <SHA256SUMS>`
   updates the package links, the version in the download table, and the
   `gh attestation verify` command across `README.md`,
   `docs/readme/README.*.md` and `site/public/download/index.html`; the
   system requirement line (`dl.req.linux` in
   `site/public/download/index.html` and `site/public/i18n/*.json`) stays
   manual and changes only when a build base moves, alongside `dl.version`,
   `dl.date` and `dl.new.*`.
8. Update the AUR packages (`totaldrop` and `totaldrop-bin`,
   [decision 0015](decisions/0015-package-managers.md), #34) after the
   Linux GitHub release is published (so the tag archive and `SHA256SUMS`
   are public). First-time setup requires the project owner to register
   both AUR repositories with a dedicated AUR-only SSH key and add the
   co-maintainer on the AUR package pages; the SSH key never enters this
   repository. For each published `linux-v<version>` release:
   - Compute the SHA-256 of the GitHub tag archive
     (`curl -sSL https://github.com/totaldrop-app/totaldrop/archive/refs/tags/linux-v<version>.tar.gz | sha256sum`)
     and download `SHA256SUMS` from the published GitHub release.
   - Stage both AUR repositories, generate `.SRCINFO`, and lint both
     `PKGBUILD` files with `namcap`:
     `packaging/arch/prepare-aur.sh --tag linux-v<version> --source-sha256 <src-sha256> --sha256sums SHA256SUMS --out <dir>`
     (on non-Arch hosts with Docker, build `totaldrop-build-arch` first via
     `packaging/build.sh arch` or `docker build -t totaldrop-build-arch -f packaging/containers/arch.Dockerfile packaging/containers`).
   - Review the diff in the local clones of
     `ssh://aur@aur.archlinux.org/totaldrop.git` and
     `ssh://aur@aur.archlinux.org/totaldrop-bin.git` (the AUR submission
     guidelines require human review before pushing), copy `PKGBUILD` and
     `.SRCINFO` into each clone, commit, and push `master`.
9. On Android, the CI-signed package is uploaded to Google Play Console
   strictly as a `draft` release when `GOOGLE_PLAY_SERVICE_ACCOUNT_JSON` is
   configured in the `play-release` environment (`docs/play-release.md`);
   otherwise, the `play-bundle` artifact is downloaded. In either case, the
   responsible maintainer still reviews the release and clicks **Publish**
   in Play Console.
   Before that, `https://totaldrop.app/.well-known/assetlinks.json` must be
   live (the site's post-deploy check `server/tools/probe.mjs` tests this):
   Android routes `https://totaldrop.app/r` links to the app only if it can
   read this file at install time (#445). If the signing key or package
   name changes, the file changes in the same PR.
   `site/tools/test-assetlinks.mjs` only tests the package name and the
   filter in the manifest; no test verifies that the fingerprint matches
   the Play app signing key. Therefore, on a build installed from Play,
   `adb shell pm get-app-links app.totaldrop` must show `verified` for
   `totaldrop.app`.

## Node

Every job in CI that runs Node (Worker checks, unit and end-to-end tests,
site scripts, the changelog tool, Linux script tests, Wrangler deployments)
runs the same pinned Node major version: every `actions/setup-node` step
under `.github/workflows/` carries the same `node-version` value. Floating
values such as `lts/*` or `24.x` are not used; CI's Node does not change
silently when a new LTS comes out. `setup-node` chooses which exact release
within `24.x` is installed, checking the runner image cache first. The
rendezvous Worker's unit tests are type-checked with `@types/node`; its
major version is the same, otherwise type-checking would accept APIs that
do not exist in the Node running the tests. Any new job that runs Node also
gets the same `setup-node` step instead of relying on the runner image's
Node.

`packaging/check-versions.sh` checks the following on every PR (`CI`
workflow, "Component versions" job):

- every `setup-node` step has its own `node-version` line;
- every value is a fixed major version (`24`) or full version (`24.11.1`)
  and all share the same major version;
- every job running `node`, `npm`, `npx`, or a tool under
  `node_modules/.bin/` has a `setup-node` step (outside the Flatpak
  exception below);
- in every git-tracked `package.json` (or every `package.json` found if
  `.git` is absent), `@types/node` is bound to a single major version
  (`24.19.2`, `^24.19.2`; not `latest` or `>=24`), the adjacent
  `package-lock.json` installs that same major version, and it matches
  Node's major version.

`packaging/test-check-versions.sh` tests the check itself in the same job.

**Upgrading:** A Node major version upgrade is a single PR. All
`node-version` values and `@types/node` change together in the same PR.
Upgrades move only to an LTS (even-numbered) major version. Before the PR,
check:

- Whether Wrangler supports the new version: in both Workers'
  `package-lock.json`, the `engines.node` range under
  `node_modules/wrangler` and `node_modules/miniflare` must cover the new
  major version.
- What Workers require: Workers run on Cloudflare's `workerd` runtime, not
  Node; Node's version affects them only through Wrangler, local
  `wrangler dev`, and tests. Node APIs enter a Worker only via the
  `nodejs_compat` flag, which is currently off in both Workers and on the
  site. If the flag is enabled, upgrades must also be checked against the
  supported APIs in Cloudflare's "Node.js compatibility" documentation, and
  this bullet must be updated.
- On the PR, the Server, Site, Linux, and changelog checks must be green on
  the new version (because `ci.yml` changes, all areas run).

Dependabot updates the SHA of `actions/setup-node` but does not touch
`node-version`. It also does not propose major-version updates for
`@types/node` (`.github/dependabot.yml`): a standalone major bump (#200,
24 → 26) passes CI while letting type-checking accept APIs absent from Node
24. Within-major `@types/node` updates come from Dependabot.

**Exception:** The Flatpak job (`linux.yml`, `flatpak`) gets Node from
Flathub's digest-pinned build image (`flatpak.Dockerfile`, #601). That Node
changes only when the image is upgraded and is outside this check; it only
runs `tools/flatpak-cargo-sources.mjs`.

## Deployment

The site (`totaldrop.app`), the rendezvous and relay servers (the
rendezvous and relay Workers), and the mail Worker (`mail`, #415) are
deployed to Cloudflare only from CI, from `main`
(`.github/workflows/deploy.yml`). That way, what runs in production is
always a reviewed commit.

- **When:** If a commit on `main` modifies `site/public/`,
  `site/functions/`, `site/wrangler.toml`, `site/tools/build.mjs`, or
  `src/`, `wrangler.jsonc`, or `tsconfig.json` under `server/*-worker/`,
  only the changed target is deployed; if `server/tools/probe.mjs` changes,
  the site, rendezvous, and relay are deployed (not the mail Worker).
  Changes inside Workers that only touch `devDependencies` (e.g.
  `wrangler`), tests, or `README` do not trigger automatic deployment —
  because a `wrangler` update can change the bundler (`esbuild`), it takes
  effect in production with the next `src/`, `wrangler.jsonc`, or
  `tsconfig.json` change; to deploy sooner, select the target via Actions →
  Deploy → "Run workflow" (`workflow_dispatch`). Manual deployments use the
  same path; it always deploys the latest `main`.
- **Checks first:** The site or server checks (`site.yml`, `server.yml`)
  re-run on the commit to be deployed in the same run; if they do not pass,
  deployment does not start.
- **Approval:** Every deployment job waits in the `cloudflare` environment
  and does not run until approved by the repository admin. The environment
  is open only to the `main` branch. Because there is a single admin,
  "Prevent self-review" must stay off on the environment.
- **Health check:** After deployment, `server/tools/probe.mjs` runs. On the
  rendezvous server it opens and closes a WebSocket without sending any
  messages (does not allocate a nameplate) and queries an unused nameplate,
  expecting the directory (Durable Object) to reply `"unknown nameplate"`;
  on the relay server it opens and closes a WebSocket for a random pair; on
  the site it opens the home page and the download page. Each attempt takes
  at most 10 seconds, with 12 attempts, producing a result within about
  three minutes at most. The mail Worker has no HTTP address; deployment
  only checks that the `FORWARD_TO` setting is present on the Worker.
  Delivery is confirmed with a test email as described in the
  [Email forwarding](#email-forwarding) section below.
- **Rollback:** The easiest way is to open the last good Deploy run in
  Actions and re-run that job ("Re-run jobs"): re-running deploys that
  older commit and asks for approval again, without needing a local login.
  In an emergency, for a Worker, open a temporary session with
  `wrangler login`, run `npx wrangler deployments list` and
  `npx wrangler rollback <version-id>` in `server/<worker>`, and run
  `wrangler logout` afterwards. `wrangler rollback` refuses to roll back if
  a Durable Object migration (`migrations`) sits in between; no rollback
  reverts data in Durable Objects. For the site, select "Rollback to this
  deployment" on the previous deployment under Workers & Pages →
  `totaldrop` → Deployments in the Cloudflare dashboard. After rolling
  back, the commit fixing the error goes through the normal path.

**Setup (once, done by the repository admin):**

1. Create an API token in Cloudflare: Account → Workers Scripts: Edit and
   Cloudflare Pages: Edit; Zone (`totaldrop.app` only) → Workers Routes:
   Edit. Cloudflare cannot restrict a token to individual Workers; this
   account and domain are the narrowest scope. Do not add a client IP
   restriction; GitHub's runners use changing addresses.
2. In GitHub, under Settings → Environments → `cloudflare`: add yourself as
   a required reviewer and restrict deployment branches to `main`. The
   environment must exist before the workflow runs for the first time: if
   an environment does not exist, GitHub creates it automatically without
   protection.
3. Add the secret `CLOUDFLARE_API_TOKEN` (the token) and the variable
   `CLOUDFLARE_ACCOUNT_ID` (account ID) to the same environment. The token
   lives nowhere else.
4. Add the secret `MAIL_FORWARD_TO` to the same environment: the addresses
   the mail Worker forwards to, comma-separated (at most 10). These
   addresses are personal data; they are never written in the repository,
   an issue, or a PR.
5. Remove old broad-scoped tokens or leftover local sessions
   (`wrangler logout`); manual deployment is no longer needed. Any
   temporary session opened for an emergency rollback is also closed when
   finished.

### Email forwarding

Email sent to project addresses such as `hello@totaldrop.app` goes through
Cloudflare Email Routing. A routing rule can point to only a single
destination address; if a second rule is written for the same address, only
the first runs. For an address to reach multiple maintainers, the rule is
routed to the mail Worker (`server/mail-worker`, named `totaldrop-mail`).
The Worker forwards the message separately to each address in
`MAIL_FORWARD_TO`.

- The Worker does not store messages. Workers Logs contain only what the
  Worker itself writes: how many destinations failed and, if all
  destinations fail, the error message. Neither carries addresses or
  subjects; invocation logs, which would show sender and recipient, are
  disabled. Email Routing keeps its own record for each message (Activity
  log); this was true before the Worker as well and is controlled by
  Cloudflare. If the setting is missing or malformed, it forwards nowhere;
  `totaldrop.app` addresses cannot be destinations because they would form
  a loop.
- If delivery to one destination fails (e.g. not yet verified), the other
  destinations still receive it. Email Routing → Activity log then shows
  the message as "Handled"; the failure appears only in the count under
  Workers & Pages → `totaldrop-mail` → Logs. A maintainer who stops
  receiving mail checks there first. If delivery fails to all destinations,
  Activity log shows an error; what is returned to the sending server in
  that case has not yet been tested.

**Setup or a new maintainer (repository admin, in the dashboard):**

1. Cloudflare → Email Routing → Destination Addresses: add the new address.
   Cloudflare sends a verification email to that address; its owner clicks
   the "Verify email address" link. Mail is not forwarded to an unverified
   address.
2. GitHub → Settings → Environments → `cloudflare`: update the
   `MAIL_FORWARD_TO` secret with all addresses.
3. Deploy the `mail` target via Actions → Deploy → "Run workflow" and
   approve it. The secret is pushed to the Worker only on deployment;
   changing the value also requires a redeploy.
4. On initial setup, test live delivery before switching the real rules
   (the Worker itself is tested locally and in CI with `wrangler dev` and
   `POST /cdn-cgi/handler/email`, whereas real mailbox verification and
   delivery of multiple `message.forward()` calls for one message through
   Cloudflare Email Routing are seen only after deployment): under Email
   Routing → Routing Rules, add a temporary `mail-test@` rule with action
   "Send to a Worker" and destination `totaldrop-mail`. Send a test email
   from an address outside the project to `mail-test@totaldrop.app` and
   verify that it arrives in **every** inbox in `MAIL_FORWARD_TO`
   (separately to multiple recipients from the same message; check spam
   folders as well). Email Routing → Activity log shows the message status.
   Then delete the rule. Real rules are not switched until multi-recipient
   delivery is verified.
5. Real rules are not switched until the privacy policy describes how
   project email is forwarded: if #416 is not live yet, this step waits.
   Then set the action of the `hello@` rule and, if present, the catch-all
   rule to "Send to a Worker" targeting `totaldrop-mail`. Decision (10 Nov
   2026): project email sent to one maintainer goes to the other as well.
   Exception (12 Nov 2026, Ozan): the `security@` and `privacy@` rules go
   directly to the project lead and are not routed to the Worker. Someone
   who compromises the Cloudflare deploy token or deployment job could
   deploy their own `totaldrop-mail` and read mail routed to the Worker;
   `security@` carries unpublished vulnerability reports
   ([threat model](threat-model.md), "Secret leakage").
6. Send a test email from an address outside the project to
   `hello@totaldrop.app` and verify that it arrives in every inbox. If
   catch-all was also switched, send a test to an undefined address too
   (e.g. `test@totaldrop.app`).

**Rollback:** If forwarding breaks, the fastest path is to change the
action of every rule routed to the Worker (`hello@`, catch-all) back to
"Send to an email" and pick a single verified address; mail goes to one
inbox without loss. The Worker itself is rolled back like the other
Workers.

## Secrets

Signing keys, passwords, and API keys live only in GitHub Actions secrets
and on their owner's computer. No session or tool reads, prints, or adds
them to the repository.

The `Secrets` job in CI runs on every PR and every push to `main` (#378).
The `CI` check does not turn green until this job passes. It scans the
commits brought by that run: the PR's commits on a PR, the pushed commits
on `main`, and the entire history on a manual run. It performs two checks:

- **File names:** fails if the tree or any scanned commit contains a
  `key.properties`, `.jks`, `.keystore`, `.p12`, `.pfx`, `.pepk`, or
  `.gitleaksignore` file (case-insensitive). Because PRs are merged by
  rebase, every commit enters `main`; a key added in one commit of a PR and
  deleted in a later commit is still caught.
- **gitleaks:** scans the diffs of the scanned commits for secrets. The
  scanned change cannot silence the scan: settings are read from
  `.gitleaks.toml` on the base commit (or gitleaks' default if absent),
  `gitleaks:allow` comments and `.gitleaksignore` are ignored, and neither
  `.gitattributes` nor a NUL byte can make text look like a binary file.
  Findings are printed redacted. The image is pinned by version and digest
  and is upgraded together with the pre-commit hook's version (`v8.30.0`).

Any secret found by this job is treated as exposed: its value is rotated
immediately, then the commit is removed from the PR branch's history. A
false positive is added only to the root `.gitleaks.toml` file, with the
reason written next to each entry. That entry enters `main` first in a
separate PR; a PR cannot have its own change scanned with its own
configuration.

Known gap: gitleaks' default settings never scan some paths, e.g. files
with `.pdf`, `.bin`, `.exe`, `.doc(x)`, `.xls(x)` extensions and paths
containing `gitleaks.toml`. Secrets must never be written into those files;
CI will not catch them.

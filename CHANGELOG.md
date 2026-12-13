# Changelog

All notable changes to TotalDrop are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/) as described in
[docs/versioning.md](docs/versioning.md).

## [Unreleased]

Entries for the next release are in [changelog.d/](changelog.d/), one file
per change, and move here when it is released (docs/process.md).

## [android-0.4.0-beta.1] - 2026-12-14

### Added

- **Android:** Show a high-contrast QR code (with tap-to-enlarge
  dialog) on the Android Send waiting screen, add a CameraX + zxing-cpp QR
  scanner on Android Receive that fills in the transfer code without
  auto-connecting, and align `classify_link`/`from_link` QR prefix handling
  across Android, Linux, and CLI (#29).
- **Android:** Added a "Receive with TotalDrop" Quick Settings tile that
  opens the Receive screen directly (#53).
- **Formal model:** Add Tamarin model for Ghost Ring fork resolution,
  phrase rotation, policy transitions, and late forks with six mutation
  checks, add TLA+ timing-bound evaluation, and write the settled rules
  into docs/hesap.md (#251).
- **Android:** At first start TotalDrop asks you to let it run without
  battery restrictions, so that a transfer keeps going when you switch
  apps or lock the screen. It opens TotalDrop's app info, where battery
  use is set; on Xiaomi, Redmi and POCO phones it also opens Xiaomi's own
  battery saver and Autostart. The page is not shown when nothing
  restricts TotalDrop. If a transfer went to the background while Android
  still restricted it, or after "Not now", the page comes back once, when
  the transfer has ended; it is always in Settings (#338).
- **Android:** Where both devices have IPv6, a transfer also tries a
  direct IPv6 path, which needs no way through a home router's NAT.
  IPv4 works as before, also with older versions. An IPv6 address built
  from the network card's hardware address is never shown to the other
  device (#403).
- **Android:** A receive link opens Receive with the code filled in.
  When TotalDrop is installed from Google Play, a shared
  `https://totaldrop.app/r#…` link opens the app straight away (verified
  App Links); the "Open in TotalDrop" button on that page uses
  `totaldrop://r/…`. Nothing connects until you do (#445).
- **Android:** Adapt every screen for foldable devices and large screens
  (book and tabletop postures, two-pane unfolded layouts, and narrow cover
  displays) and accept files or text dragged from other apps in split-screen
  multi-window mode (#632).
- **Web:** Self-hosted IBM Plex Mono typography, Mineral precision UI
  primitives, and a zero-FOUC, zero-cookie theme switcher across all 35
  languages, with automated theme and showcase checks in CI (#774).

### Changed

- **Core:** Decode and encode wire messages, including transfer manifests up
  to 16 MiB and 100 000 entries, with a zero-DOM streaming CBOR cursor so
  manifest memory stays linear and bounded instead of spiking to ~1 GiB
  while keeping the v0 wire format unchanged (#47).
- **Site:** The privacy policy, version 10, says that the relay keeps a
  transfer's start time and how much encrypted data each of its two random
  keys has sent, without IP addresses, for at most 6 hours from the first
  connection to enforce its 32 GiB and 6-hour limits across reconnections,
  and then deletes them (#190).
- **Android:** The transfer socket asks the system for buffers of up to
  4 MiB each way, so bursts of packets on a fast local network are less
  likely to be dropped by the receiver and slow the transfer down. How
  much a device grants depends on its system (#341).
- **Android:** When the receiver connects, the sender sees the words to
  compare and that the receiver has yet to accept, as on Linux, instead
  of "Sending" before anything is sent (#342).
- **Site, README:** The download page and all 35 README files now point at
  Linux 0.3.0-beta.7 (including Fedora 44 RPMs and the updated
  `gh attestation verify` command). The Linux requirements line updates
  Fedora 43 to Fedora 44, and "What's new" lists the Linux 0.3.0-beta.7
  changes in all 35 languages (#392).
- **Android:** When the rendezvous server refuses a connection
  because of too many requests, TotalDrop now asks to wait a moment and try
  again instead of reporting that the server could not be reached (#394).
- **Android:** The privacy text in Settings says that our servers
  keep no logs of their own, but Cloudflare, which runs them, keeps a
  sample of requests with IP addresses for at least 31 days (#510).
- **Web:** The site adopts the Mineral surface and colour system (decision
  0022): neutral alabaster and obsidian grounds, crisp white and graphite
  cards, and Cobalt interactive controls keep the violet Köşe mark distinct
  in both light and dark themes. The home page adds a real-app showcase for
  Android and Linux and an interactive BIP-39 transfer-code specimen, the
  download and roadmap pages clarify that the CLI is prebuilt on Linux today
  or built from source with Cargo, the team page aligns merge and release
  responsibilities with project governance across all 35 languages, and
  all pages add OS text-scale support, zoom-safe fluid typography, coarse
  touch targets, accessible copy announcements, and cross-document view
  transitions (#481, #529).
- **Site:** Privacy policy v9 and threat model (`T19`) cover optional
  on-device Android QR camera scanning (#541).
- **Android:** Center screen columns within 560 dp on tablets and wide
  displays, and add a "Send files" / "Send text" mode switcher on the
  Send screen; switching from text to files now takes a second tap on
  "Add files" instead of opening the file picker immediately (#545).
- **Site:** First-time visitors whose browser prefers another language now
  redirect from the six English pages before the page body is painted,
  avoiding the English flash and speeding up the first translated view
  without inline scripts, while translated pages keep `lang.js` deferred
  and explicit `?lang=` links consistently take precedence over a saved
  browser choice even when storage is read-only (#554).
- **Android:** Enable Android 13+ Predictive Back transitions, match status
  and navigation bar icons to the light or dark theme edge to edge, pad
  Settings above the navigation bar, and disable Save until the server
  address changes (#590).
- **Site:** Refreshed the `/team/` page's offline GitHub snapshot and
  contributor figures through 2026-12-03 (#729).
- **Site:** Add the November 2026 ledger row (`0 USD` in / `0 USD` out,
  noting maintainer-covered top-tier Google AI Ultra and Claude
  subscriptions) to `/donate/` and `docs/bagis-dokumu.md`, update the
  `/donate/` and `/roadmap/` headers to December 2026, and refresh
  `/roadmap/` item statuses for Linux 0.3.0-beta.7 and late-November
  milestones across all 35 languages (#738).
- **Site, brand:** Adopt the Monochrome Ink (`#14161D` / `#F2F4F8`) Beam
  Drop mark, direct Phone-to-PC analytical fluid-physics hero settling to a
  motionless logo with 0% idle CPU, and the downloadable social media and
  press kit on `/brand/` (#839).
- **Android:** Adopt the Monochrome Ink Beam Drop mark (ADR 0030),
  adaptive and notification icons, unified Done badge, and upright 2.4 s
  Beam Pulse transfer motion (#840).

### Fixed

- **Android:** Stopping a receive prevents any further files from being
  placed while letting an in-progress save finish cleanly, and saving into a
  symbolic link stays in the folder it pointed to when the transfer began
  (#92).
- **Core:** Retries transient destination probe unlink and empty created
  directory removal failures briefly so Windows antivirus, indexing, or
  delete-pending locks do not abort healthy receives or leave empty
  folders behind (#92).
- **Server:** The relay, on Cloudflare and in Rust, now counts the 32 GiB
  byte limit per key and the 6-hour time limit per pair across reconnects,
  instead of starting over on each connection (#190).
- **Android:** The screens no longer run off the phone with the largest
  text size Android offers (200 %): the progress line wraps instead of
  running off with a large file, the choose-files, preparing, done,
  declined, connecting and error screens scroll when they are taller
  than the phone, and the error screen no longer runs off when More
  information is open. The error screen now sits in the middle of the
  screen instead of at the top. Decline and Accept, and Copy and Share,
  go one above the other when a label would not fit on one line beside
  the other, instead of breaking into two lines (#322).
- **Android:** Declining or accepting an offer does something only while
  the offer waits for an answer: a second tap, or a decline that comes
  back after the person moved on, no longer changes the screen or
  answers the sender again (#342).
- **Android:** Stopping a transfer finishes promptly without extra wait
  time, including over the relay or when the other device has gone quiet or
  already closed the connection (#359, #651, #654).
- **Android:** Disposing the send or receive view model while a transfer,
  file pick or clipboard read is still awaiting no longer skips declining a
  late offer or releasing a reserved code, and no longer notifies listeners
  after disposal; resetting and re-entering text mode while a clipboard
  read waits for window focus no longer lets the earlier read overwrite the
  new box (#342, #399).
- **Android:** A transfer that falls back to the relay no longer hangs
  for minutes when the network drops while the connection to the relay is
  full: the keep-alive ping and the closing of the connection now give up
  after 10 seconds, as every other write to the relay already did, and
  the app connects again (#424).
- **Android:** When a direct connection that had gone quiet comes back,
  the transfer picks up within moments of the device returning to it,
  instead of standing still for 10 seconds or more. The side that had
  moved onto the relay sends its last few packets once more on the direct
  path, which makes QUIC resend what was lost at once (#435).
- **Server:** When the Rust rendezvous server ends a mailbox connection
  itself, such as when a code expires or a side sends too many messages,
  Windows clients now receive the reason instead of "connection aborted"
  when messages or keep-alive pings are still in flight: every close the
  server starts now waits up to 2 seconds for the client to close (#447).
- **Android:** Accepting a transfer checks free disk space
  first and tells the sender when the destination has too little room,
  and creates folders on a background thread so a large folder tree stays
  responsive to stopping (#455).
- **All platforms:** A relay that accepts sign-in and then stalls is no
  longer retried for hours: the link now gives up after 10 sessions in a
  row that ended without carrying a datagram from the other device (#460).
- **Android:** The transfer percent is written the way the device's
  region writes it, as the sizes beside it already are: "%50" with a
  Turkish region, "50 %" with a German one. It is rounded down, so it no
  longer reads 100% while the last bytes are still arriving, and a screen
  reader now hears the same number (#483).
- **Android:** Byte sizes and file names keep their own character
  order and start-edge alignment in right-to-left languages (#493).
- **Android:** English safety-critical fallback strings now lay out left to
  right in right-to-left languages instead of moving trailing punctuation to
  the start of the line (#509).
- **Android:** When one side stops a transfer and its closing
  packets are delayed or lost until the QUIC connection finishes draining,
  the other side now still learns that the transfer was stopped instead of
  reporting a lost connection ("reset by peer") (#512).
- **Android:** Receive-link classification now runs strictly in
  `totaldrop-proto` instead of Dart, so opening a `https://totaldrop.app/r`
  or `totaldrop://r` link with a query string shows the invalid-code
  message on Receive instead of an empty field (#516).
- **Android:** Closing the app or aborting a receive while a
  file is arriving removes partial `.part` files and empty created folders
  right away without placing any file after the stop (#528).
- **Android:** Add in-screen Cancel and Stop actions across active
  transfer stages, preserve the typed Receive code on retry when the
  code was not spent, show a neutral icon on intentional stops, and
  say "text" when declining a text offer (#591).
- **Android:** Resolve the active user's public Downloads folder via
  Android's platform API for secondary users and Work Profiles, and
  index received files in MediaStore (#592).
- **Android:** Pass estimated transfer bytes for sends and accepted
  receives to the background transfer job and dismiss its ongoing
  notification immediately when Stop is tapped (#593).
- **Android, site:** Re-check `vm.busy` after Send back-stop confirmation,
  preserve typed Receive codes on rate-limit errors, attach English
  `LocaleStringAttribute` semantics to English safety fallbacks in RTL
  locales, and clean up and gitignore `--build` temp folders on 320 px
  layout check failures (#674).
- **Site:** Redirect `/privacy/en`, `/privacy/`, `.html`, and case variants
  such as `/privacy/pt-br` or `/privacy/zh-hans` to their canonical privacy
  policy addresses with 301 (#732).
- **Android:** Receive now ignores duplicate Connect taps while connecting,
  guards post-await decline and Paste updates against leaving the screen,
  sanitizes picked filenames for hidden control and Bidi characters on the
  Send screen, and checks `app/lib/main.dart`'s fallback version against
  `app/pubspec.yaml` in release builds (#757).
  Pressing Stop on the notification while a receive is still connecting now
  returns to code entry instead of reopening a dead offer, a late Stop
  confirmation can no longer reset a newer session, a transfer stream that
  ends without a result now fails the transfer instead of hanging, the
  received-text cache is cleared when a transfer is reset, and storage,
  clipboard, share, and battery-settings errors no longer escape as uncaught
  exceptions (#757).

### Security

- **Core:** Add post-quantum hybrid (`Ed25519 + ML-DSA-65`) device
  certificates for v1, deterministic known-answer tests, strict v0/v1 wire
  validation, and anti-downgrade verification rules (#42).
- **Android:** A device no longer dials a broadcast or multicast address
  that the other side names as one of its addresses, so a transfer
  cannot make it send to every device on the local network (#450).
- **Android:** The build now checks the Gradle download against its
  published SHA-256 checksum, so a changed or swapped Gradle cannot build
  the app (#457).
- **Android:** Update the transitive `url` crate to 2.5.9 (with
  `form_urlencoded` 1.2.3) to resolve RUSTSEC-2026-0592, a stack overflow
  in `Url::origin()` on nested `blob:` URLs (#633).
- **Android:** Verify built APKs in CI with Android SDK `zipalign -c -P 16`
  (requiring Build-Tools 35+), harden 16 KB ELF checks for duplicate or
  missing 64-bit native libraries, and validate Gradle wrapper checksums and
  `verification-metadata.xml` integrity in CI (#672).
- **Server:** Enforce pre-parse frame size and CBOR array length limits in
  the Cloudflare rendezvous Worker and count `/v0/allocate` upgrades against
  the per-client rate limit before accepting the socket (#677).
- **Core:** Enable `zeroize` on `chacha20poly1305` and `ml-kem`, wipe
  transient handshake and control-message secret buffers on drop, and add
  negative handshake tests (#678).
- **Core:** Update `curve25519-dalek` to 5.1.0 to resolve RUSTSEC-2026-0620,
  an arithmetic bug in its AVX-512 backend; TotalDrop never enabled that
  backend, so released builds were not affected (#687).
- **Core:** Update `snow` to 0.10.3 to resolve RUSTSEC-2026-0626 (handshake
  error rollback) and drop the remaining `curve25519-dalek` 4.1.3 copy;
  TotalDrop drops the handshake state on any error, so released builds were
  not affected (#691).
- **Core & crypto:** bound handshake, rendezvous, offer, and sender stream
  timeouts, cap control-frame decoding and reject directory hashes,
  separate standalone ML-DSA-65 signing context from hybrid certificates,
  zeroize secret keys/tokens in wire and allocation types, defer shared
  UPnP loser release, reject case-colliding directory prefixes and
  overlong UTF-8 disambiguated filenames, and expand crypto fuzz targets
  (#767).
- **Android:** Keep the Send stop confirmation working when the peer
  accepts while the dialog is open, guard `MainActivity` and `SharedFiles`
  against malformed external intent extras, add `CancellationSignal` and
  queue generation invalidation to `ShareCopier`, guard `ReceiveView`
  decline pops against non-current routes, randomize the
  `Download/TotalDrop` write probe, handle notification stop cleanly during
  preparation, and pin Cargokit to `rust-toolchain.toml` with `--locked`
  and `--enforce-lockfile` (#769).
- **Core, Android:** Update `serde_json` to `1.0.157` to address
  RUSTSEC-2026-0649 and RUSTSEC-2026-0650 (#812).

## [linux-0.3.0-beta.7] - 2026-11-28

### Added

- **CI:** The version check also checks that every Linux package recipe
  and the Flatpak keep build times out of the Qt resources with the same
  options, and that the metainfo, the RPM spec and the PKGBUILD name the
  same license (#266).
- **CI:** Every Linux package build checks that the Dolphin, Nautilus and
  Nemo menus are in the package and that Nautilus's Python bindings are
  only suggested, not required; the Flatpak build checks that it carries
  no menus (#319).
- **Linux:** While a send or a receive is under way, TotalDrop asks the
  system not to suspend, so that a transfer is not cut when the computer
  would go to sleep on idle. The screen may still dim and lock. A suspend
  you ask for yourself may be refused or ask for confirmation while a
  transfer runs. It uses systemd-logind in the system packages and the
  desktop portal in the Flatpak, where on Hyprland and Omarchy the portal
  may not hold sleep (#340).
- **Site:** The team page lists a new developer, Zafer Can (#363).
- **Process:** Contributors can install pre-commit hooks that check every
  commit for conflict markers, broken YAML or TOML, large files, private
  keys, secrets, signing keys and whitespace, with no toolchain needed. A
  second, optional configuration runs the CI checks locally (#376).
- **CI:** Every pull request and every push to main is scanned for
  secrets with gitleaks, and fails when a signing key or a
  `key.properties` file is committed (#378).
- **All platforms:** Where both devices have IPv6, a transfer also tries
  a direct IPv6 path, which needs no way through a home router's NAT.
  IPv4 works as before, also with older versions. An IPv6 address built
  from the network card's hardware address is never shown to the other
  device (#403).
- **Linux:** During a transfer, TotalDrop asks the home router to open a
  port for it, using PCP or NAT-PMP where the router offers them, so the
  other device can connect directly more often instead of through the
  relay. It asks for two minutes at a time, renews the port while the
  transfer runs and closes it when the transfer ends; if TotalDrop stops
  unexpectedly, the router closes it once the time it granted runs out.
  Privacy mode asks the router nothing (#406).
- **Linux:** Routers that offer UPnP but not PCP or NAT-PMP are now also
  asked to open a port during a transfer. As with the other two, the port
  is asked for two minutes at a time, renewed while the transfer runs and
  closed when it ends; a router that says it only opens ports permanently
  is not used. Privacy mode still asks the router nothing (#406).
- **Site:** totaldrop.app/.well-known/security.txt (RFC 9116) names where
  to report a security problem: security@totaldrop.app or GitHub's
  private vulnerability reporting (#450).
- **Site:** The project lead's card on the team page has a round coffee
  button, beside the GitHub and web ones, that opens their personal Buy Me
  a Coffee page, buymeacoffee.com/ozdil. It is a second way to donate,
  and what comes in there is published in the same ledger (#486).
- **Site:** The home, download, roadmap, donation, team and brand pages
  now have an address in each of the 35 languages (totaldrop.app/tr/,
  totaldrop.app/ar/roadmap/, download.totaldrop.app/ja/), so the site
  can be found by a search in your language and a shared link opens in
  the language it was shared in, also without JavaScript. Link previews
  are in that language too. The English addresses stay where they were;
  if your browser prefers another language they now take you to that
  language's address instead of changing the text in place (#513).
- **Site:** Every page with its own address now lists all 35 languages at
  the bottom, linked from the header, so you can switch languages without
  JavaScript too. A language you choose on totaldrop.app is carried over
  to download.totaldrop.app and back, and `/en/` or supported language
  tags in another case redirect to the page's canonical address (#513,
  #554).

### Changed

- **CI:** cargo-deny and OSV-Scanner no longer ignore any advisory, since
  the zbus 5 crates left the dependency tree, and the check that their
  lists agree now reads every form cargo-deny accepts (#49).
- **Site, README:** The download page and the README point at Linux
  0.3.0-beta.6 and offer its Flatpak for x86-64 and ARM64. "What's new"
  lists the Android 0.3.0-beta.7 and the Linux 0.3.0-beta.6 changes under
  their own headings, in all 35 languages, worded as in the release notes;
  the download page also says how to install a Flatpak (#330).
- **Site, README:** The download page and the README point at Android
  0.3.0-beta.7 and list what is new: sharing files to TotalDrop from any
  app, sending and receiving a text, a verification heading that fits on
  narrow screens, and no connection to a relay the other device will not
  use (#336).
- **All platforms:** The transfer socket asks the system for buffers of up
  to 4 MiB each way, so bursts of packets on a fast local network are less
  likely to be dropped by the receiver and slow the transfer down. How
  much a device grants depends on its system (#341).
- **Linux:** The Flatpak and the .pkg, .deb or .rpm package share one
  name, so only one of them runs at a time. Starting the other one still
  brings the open window forward, and now says in a notification which
  package's window that is. The download page, the README and the
  software-centre description say to use one Linux package at a time
  (#351).
- **Process:** Every file is owned by the maintainers team
  (.github/CODEOWNERS), so a pull request from outside it needs a
  maintainer's approval; GOVERNANCE.md names the project lead, the
  maintainers, the developers and the testers (#365).
- **Site:** The team page now shows Sadık Kuzu as principal engineer,
  in all 35 languages (#367).
- **CI:** Every workflow runs the same fixed Node major (24) instead of
  following the newest LTS, `@types/node` keeps that major, and a check
  fails a pull request where they disagree. Dependabot no longer proposes
  `@types/node` majors on their own; a Node upgrade is one pull request
  (#369).
- **Site:** The privacy policy, version 7, says that the rendezvous server
  counts each IP address's connections in memory for a short time, under a
  randomly keyed code rather than the address, to limit abuse, and forgets
  each count within about two minutes (#383, #46).
- **Linux:** The .rpm package is built on Fedora 44 instead of Fedora 43,
  which reaches its end of life in December 2026. It installs on Fedora
  44 and newer; Fedora 43 is no longer supported (#392).
- **Linux, CLI:** When the rendezvous server refuses a connection
  because of too many requests, TotalDrop now asks to wait a moment and try
  again instead of reporting that the server could not be reached (#394).
- **Process:** The process document lists the kinds of bugs that reviews
  found, with a rule and a check for each, and the pull request template
  asks for them (#398).
- **Site:** The team page introduces the project lead in one short line
  about TotalDrop, "Leads product, design and releases.", in all 35
  languages, in place of the GitHub profile text. Any listed person can
  now have such a line in `site/team/team.json` (#408).
- **Process:** AI sessions also run the securitymaxxing review commands
  on security work, never check a leaked key with a live call, and attack
  the live site or servers only with the project lead's approval (#422).
- **Site:** On a phone, every page's header keeps a round Download button
  beside the language picker, the comparison on the home page fits in
  about one screen with each answer under its column, and the turning
  mark above the transfer code is smaller (#477).
- **Site:** The donations page lists the AI assistant the two maintainers
  use, two premium seats on Anthropic's Claude Team plan (2,400 USD a year
  billed yearly, 3,000 USD billed monthly), and says the seats count in the
  money spent once donations pay for them. The Windows code signing
  certificate leaves the list, because the Microsoft Store signs the Windows
  app ([decision 0016](docs/decisions/0016-windows-microsoft-store.md)). The
  yearly total and goal rise from about 250 to about 2,575 USD (#478).
- **Site:** The donation page says that donations go through the project
  lead's personal GitHub Sponsors and Buy Me a Coffee pages for now and
  will move to an account in TotalDrop's name when the project grows, in
  all 35 languages; decision 0017 records why and when that happens (#487).
- **Process:** The repository is written in English: the contributing
  guide, the pull request and issue templates and the agent instructions
  say so, and the remaining Turkish documents follow (#490).
- **Site:** The roadmap page says the order we work in (stability, then the
  optional account, then more platforms), what each item in progress has
  finished and what comes next, links items to their issues, and lists
  what we decided not to do. The Windows app now follows the account and
  comes from the Microsoft Store, on the roadmap and on the download page.
  Receiving in the browser is no longer planned, for the same reason as
  sending (#30, #221), so the download page drops its browser card.
  In all 35 languages (#500).
- **Site:** The privacy policy, version 8, says what Cloudflare, which runs
  the website and both servers, keeps on its own: a sample of requests with
  the IP address, country, network, time, URL and program name, for at
  least 31 days, and every connection the relay's limit turns away. The
  home page, the README and its translations no longer say that the
  servers keep no logs at all (#510).
- **Linux:** The privacy text in Settings says that our servers
  keep no logs of their own, but Cloudflare, which runs them, keeps a
  sample of requests with IP addresses for at least 31 days (#510).
- **Site:** Remove Mustafa Yardımcı from the team page and GOVERNANCE.md
  (#567).
- **Site:** The team page now lists Antigravity (Gemini) alongside Claude
  and Dependabot under "AI and automation", in all 35 languages (#598).
- **Site:** Restructure `/donate/` to remove the funding goal, progress
  bar, and yearly total across all 35 languages, switching to a
  spend-only-what-comes-in layout with priority-ordered reference costs and
  a flexible AI development tools item (#636).
- **Site:** Removed the cancelled browser-receive cards from `/download/`,
  `/roadmap/`, and the home page across all 35 languages, and published
  `/social-preview.png` with Open Graph and `twitter:card` metadata on all
  public pages (#656, #30, #221).

### Fixed

- **Core:** Receiving into a symbolic link writes to the folder it pointed
  to when the transfer began even if the link changes midway, stopping
  prevents any new file placement from starting and waits for in-flight
  placements to finish, and the destination check fails if its test file
  cannot be removed (#92).
- **Linux:** Enter and Return open the focused Send or Receive card on the
  home screen under KDE Plasma too, where only Space did. On every
  desktop the card now opens when the key goes down, as the app's other
  buttons do, and once while the key is held (#182).
- **Linux:** The Debian, RPM and Arch recipes keep build times out of the
  desktop app's Qt resources themselves, so a package built straight from
  `dpkg-buildpackage`, `rpmbuild` or `makepkg` is reproducible too, not
  only one built by `packaging/build.sh` (#252, #266).
- **Linux:** The AppStream metainfo names the same license as the
  packages, GPL-3.0-or-later AND (MIT OR Apache-2.0) (#249, #266).
- **Linux:** Screen readers such as Orca now read out the headline of each
  step of a send (preparing, waiting for the receiver, comparing the words,
  sending, sent, declined, failed) and of a receive (connecting, incoming
  files or text, receiving, received, declined, failed) (#273).
- **Linux (Flatpak):** `totaldrop receive` without `-o` saved into the
  sandbox's memory-only home folder and said "Saved", and the file was
  gone when the command ended. It now saves into `~/Downloads/TotalDrop`,
  the same folder as the window, and refuses a folder that Flatpak would
  not keep before the code is used up (#350).
- **Linux:** Closing the window during a transfer now finishes telling the
  other device before the app exits, even if the window tears down its
  transfer view first, so the other side shows that the transfer was
  stopped rather than a connection error (#359).
- **Linux, CLI:** Stopping a transfer no longer waits extra
  seconds after the other device has already closed the connection (#359).
- **All platforms:** A transfer that falls back to the relay no longer
  hangs for minutes when the network drops while the connection to the
  relay is full: the keep-alive ping and the closing of the connection
  now give up after 10 seconds, as every other write to the relay
  already did, and the app connects again (#424).
- **Linux:** When a router answers both PCP and NAT-PMP, the second port
  it opens is now closed as soon as the router answers, and a port the
  two share is released under both protocols when the transfer ends,
  instead of staying open, unused, for up to two minutes (#425).
- **Server:** The Cloudflare relay no longer counts too little of what a
  device has not read yet after it wakes from hibernation, once or many
  times, so its 32 MiB and 64 MiB limits on unread data hold there too
  (#426).
- **Linux:** Open folder, after a transfer, opens the folder the files
  went to even when its name has `#`, `?` or `%` in it; before, it could
  open a different folder (#427).
- **Core:** Finding the device's public address via STUN no longer stops
  waiting when an unreachable STUN address triggers a socket reset on
  Windows, so a working IPv4 or IPv6 STUN reply on the other family is
  still kept (#428).
- **Linux, CLI:** closing the window during a transfer now stops the
  transfer and asks the router to close the port it opened before the app
  exits, in at most a few seconds; the command line does the same after
  an internal error. Before, the port stayed open until the router's
  lease ran out (two minutes asked) (#433).
- **Transfers:** When a direct connection that had gone quiet comes back,
  the transfer picks up within moments of the device returning to it,
  instead of standing still for 10 seconds or more. The side that had
  moved onto the relay sends its last few packets once more on the direct
  path, which makes QUIC resend what was lost at once (#435).
- **Linux:** The default folder for received files is now an absolute
  path, made against the current folder. When no download folder was set
  and the home folder was missing or given as a relative path, it was
  relative, and "Open folder" asked for a wrong place (#441).
- **Server:** A client over its connection rate is told "too many
  requests" on Windows too. The Rust rendezvous server closed a refused
  connection with the client's first message unread, which reset the
  connection, and Windows dropped the refusal before the client read it
  ("connection aborted"). The server now waits up to 2 seconds for the
  client to close (#442).
- **Linux, CLI:** Accepting a transfer checks free disk space
  first and tells the sender when the destination has too little room,
  and creates folders on a background thread so a large folder tree stays
  responsive to stopping (#455).
- **Command line:** A transfer that ends within moments of starting no
  longer leaves the router's second port open when the command exits;
  the command now waits briefly for it to close (#461).
- **Core:** Before opening a UPnP port on the router, TotalDrop checks up
  to 64 existing mappings and removes leftover `TotalDrop` UDP rules for
  this device's address whose local UDP port is no longer in use, leaving
  other programs' rules, other devices' rules, and any live transfer
  untouched (#462).
- **Core:** Release any in-flight PCP or NAT-PMP port mapping that
  answers after UPnP has already won, and avoid spawning a background
  task when port mapping is turned off or has no gateway (#463).
- **Site:** Headings, long-form privacy pages, and team discipline card
  headers no longer cause horizontal page scrolling at 320 px in any of the
  35 languages. The download page's Requirements table wrapper is now a
  keyboard-focusable named scroll region, and CI checks all 9 pages across
  all 35 languages at 320 px (#481).
- **Command line:** When the command exits right after a transfer, the
  request asking the router to close the port now goes out twice, as it
  does while the app keeps running, so one lost packet no longer leaves
  the port open until the router's lease runs out (#502).
- **Core:** Prioritize the QUIC control stream over bulk file streams,
  overlap sender stream resets with stop cancellation, halt abandoned
  receive streams before `fsync`, and close cancelled connections before
  local disk cleanup so stopped relay transfers stay within the 1.5 s
  window-close budget (#651).
- **Core:** Cap the post-stop QUIC endpoint drain wait after
  `Error::Stopped` so a silent or stalled peer does not stack another
  2 s–5 s timeout on top of `STOP_NOTICE` (#654).

### Security

- **Server:** The rendezvous server, on Cloudflare and in Rust, now limits
  each client (an IPv4 address or an IPv6 /64) to 60 new codes and
  mailboxes at once and one more every second. A client over the limit is
  told "too many requests". The counts are kept in memory only, under a
  randomly keyed hash rather than the address, and are never written to
  disk or a log (#46).
- **Server:** The self-hosted rendezvous server in Rust compares the
  token that lets a code's sender claim its mailbox in constant time, as
  the one on Cloudflare already did (#428).
- **Core:** A device no longer dials a broadcast or multicast address
  that the other side names as one of its addresses, so a transfer
  cannot make it send to every device on the local network (#450).
- **Server:** The rendezvous server and the relay, on Cloudflare and in
  Rust, refuse a WebSocket that a web page opens (one that carries an
  `Origin` header). The apps and the command line never send one, so a
  page can no longer open connections from its visitors' browsers, which
  counted against their limits on the rendezvous server (#450).
- **Server:** The relay at relay.totaldrop.app turns away an IP address
  that opens more than 30 connections within 10 seconds, for 10 seconds,
  with HTTP 429. A device holds one relay connection per transfer at a
  time, but everyone behind one address (a large office, carrier-grade
  NAT) shares the limit; a blocked device tries again a few times before
  the transfer gives up (#510).
- **Core:** Update the transitive `url` crate to 2.5.9 (with
  `form_urlencoded` 1.2.3) to resolve RUSTSEC-2026-0592, a stack overflow in
  `Url::origin()` on nested `blob:` URLs (#633).

## [linux-0.3.0-beta.6] - 2026-11-07

### Added

- **Linux:** The release now also has a Flatpak package for x86_64 and
  ARM64, which installs without touching the system, also where the
  system is read-only. It takes the KDE runtime from Flathub and reaches
  the network, `~/Downloads/TotalDrop`, the files you pick, desktop
  notifications, Hyprland's socket and your desktop's theme files (read
  only), and nothing else of your home folder (#297).
- **Linux:** "Send with TotalDrop" in the right-click menu of Dolphin,
  Files (Nautilus, once nautilus-python is installed) and Nemo, for any
  selection of local files and folders; "Send files" and "Receive files"
  when you right-click TotalDrop in the taskbar or app launcher; and the
  app's description and search words in every language of the app (#303).
- **Linux:** Settings says, in every language, that codes and
  verification words stay in English so that two devices set to different
  languages show the same words (#305, #52).
- **Command line:** Send a text instead of files, such as a link:
  `totaldrop send --text "…"`, or `totaldrop send -` for the text on
  standard input (at most 1 MiB). The receiver prints it instead of
  saving it; an older receiver saves it as `text.txt` (#313).
- **Linux:** Software centres such as Discover, GNOME Software and
  Flathub describe TotalDrop in all 35 languages of the app, not only in
  English and Turkish (#324).
- **Linux:** Send a text instead of files: "Send text" on the Send
  screen, or "Send clipboard" in the app's launcher menu, which opens Send
  with the clipboard's text filled in. A pasted text is sent exactly as
  it was copied. A text that arrives is shown, not saved, with any hidden
  characters named, and "Copy text" copies it exactly as it came. A very
  long text shows only its beginning; all of it is sent and copied
  (#326).

### Fixed

- **Linux:** The right-click menu of text fields (Undo, Cut, Copy, Paste,
  Select All) is in the app's language where Qt draws it (Qt 6.11 and
  later), and Qt's own windows follow right-to-left languages. KDE's style
  keeps its own translation where it has one (#307, #52).

### Security

- **Command line:** When a send or receive fails, the detail of the error
  names control and formatting characters (`<U+001B>`) instead of passing
  them to the terminal. A reason the other device gives for cancelling or
  for closing the connection, or a message from a server, could otherwise
  move the cursor, rewrite earlier lines or set the window title
  (GHSA-c6jh-7p7q-8gg4).
- **Linux, CLI:** A sending device no longer connects to its relay
  when the receiving device uses a different relay or none, so that relay
  no longer sees the sender's IP address for a transfer it could never
  carry. A receiver on 0.1 set to another relay, which used to fall back
  to the sender's relay anyway, now needs a direct path (#301).

## [android-0.3.0-beta.7] - 2026-11-07

### Added

- **Site, README:** TotalDrop is on X as @totaldropapp. The site's page
  footers (all but the privacy policy's short one) and every README link
  to it, and the brand page lists the project's official accounts on the
  web and social media so that impostors are easier to spot (#284).
- **Site, README:** TotalDrop is on Instagram and Threads as
  @totaldropapp. The site's page footers (all but the privacy policy's
  short one), every README and the brand page's list of official
  accounts link to them (#286).
- **Site:** A team page at totaldrop.app/team shows who builds TotalDrop
  and, discipline by discipline, who worked on which part, with profile
  pictures and figures taken from the project's public history on GitHub.
  The AI assistant that writes much of the code is named openly. The page
  loads nothing from GitHub; the site's page footers (all but the privacy
  policy's short one) link to it (#288).
- **Android:** Settings says, in every language, that codes and
  verification words stay in English so that two devices set to different
  languages show the same words (#305, #52).
- **Android:** Share files to TotalDrop from any app, such as Gallery or
  Files: one or many, of any type. TotalDrop opens Send with them listed.
  Holding the app icon offers Send and Receive (#308).
- **Site:** The team page lists QA specialists too, with the platforms they
  test, starting with one for iOS and macOS (#309).
- **Android:** Send a text instead of files: "Send text" on the Send
  screen, a text shared from another app, "Send with TotalDrop" in the
  menu of text selected in any app, or "Send clipboard" when the app icon
  is held. The text opens in Send to be looked at first, with any hidden
  characters pointed out, and is sent as it is. A text that arrives is
  shown, not saved, with any hidden characters named, and "Copy text"
  copies it exactly as it came. Very long texts are best pasted: another
  app can hand over less than the 1 MiB limit (#326).

### Changed

- **Site, README:** The download page and the README point at Android
  0.3.0-beta.6 and list what is new: the send screen says at once that it
  is preparing a large file, says when the chosen files cannot be added,
  and TalkBack reads out each new step. The Linux app stays at 0.3.0-beta.5
  (#277).
- **Site:** The team page is easier to read: key figures at the top, people
  as cards with icon links to GitHub and their own sites, AI and automation
  in their own section, and a bar showing each discipline's share of work.
  Pages now ask for the stylesheet and scripts by version, so a browser
  never shows a new page with an old stylesheet after an update (#291).

### Fixed

- **Relay (Cloudflare):** The relay now bounds what it holds for a device
  that does not read: before, a modified client could make it keep any
  amount in memory. Devices from before 0.3.0-beta.4 lose a transfer
  through this relay after 32 MiB reaches them: a receiver after 32 MiB
  of the file, a sender later (an estimated 1 GiB of file, since only
  acknowledgements reach it). Update both devices (#190).
- **Site:** The language menu is readable in the dark theme. Its list
  opened on a white background with light text, so most languages could
  not be read (#293).
- **Android:** The heading above the verification words wraps onto a
  second line instead of running off a narrow screen, with larger text or
  in a language with a long heading (#315).

### Security

- **Android:** A sending device no longer connects to its relay
  when the receiving device uses a different relay or none, so that relay
  no longer sees the sender's IP address for a transfer it could never
  carry. A receiver on 0.1 set to another relay, which used to fall back
  to the sender's relay anyway, now needs a direct path (#301).
- **Android:** A share reads only files that another app serves
  (`content://`). Addresses served by TotalDrop itself, `file://`
  addresses and addresses with a user prefix are refused, so another app
  cannot make TotalDrop send its private data, such as its device key.
  Copies of shared files are kept out of backups and deleted when the
  selection is cleared, or at the latest when the app starts again
  (#308).

## [android-0.3.0-beta.6] - 2026-11-05

### Changed

- **Site, README:** The download page and the README point at Android and
  Linux 0.3.0-beta.5 and list what is new: on Android, transfers that
  survive a short network drop, Material 3 Expressive icon buttons and a
  smaller mark on the home screen icon; on Linux, packages that are easier
  to check. The brand page describes the smaller mark and the Expressive
  icon buttons (#267).

### Fixed

- **Android:** After you choose a large file, the send screen now says
  at once that it is preparing your files, instead of standing still for
  a few seconds while the app copies the file it was given (#269).
- **Android:** When the file picker cannot hand over the files you chose,
  for example because there is not enough free space for its copy, the
  send screen now says so instead of quietly going back to an empty
  selection. TalkBack now also reads out the main headline of each step
  of a send (preparing, waiting, sending, sent, failed) and of a receive
  (connecting, incoming files, receiving, received, declined, failed),
  and the selection once the picker has copied the files (#271).

## [android-0.3.0-beta.5] and [linux-0.3.0-beta.5] - 2026-11-05

### Added

- **Licensing:** Every file states its copyright and license, following
  REUSE 3.3: source files carry two SPDX lines, everything else
  (documents, build and configuration files, images, translations,
  generated and copied files) is covered by `REUSE.toml`, and CI checks
  both (#249).
- **CI:** A workflow builds each Linux package twice, from two clean
  checkouts, and fails if the two differ. It runs weekly, by hand, and on
  pull requests that change the packaging. The one known difference, the
  order cxx-qt links the Qt libraries, is reported as a warning
  (#252, #256).

### Changed

- **Licensing:** The translations in `l10n/` are now MIT OR Apache-2.0,
  like `totaldrop-l10n`, which compiles them into itself (#249).
- **Site, README:** The download page and the README point at Android and
  Linux 0.3.0-beta.4 and list what is new: the move to the relay when a
  direct connection goes quiet, relay transfers that reconnect, sender
  progress that shows what has arrived, and failure reasons in your
  language (#254).
- **Android:** Icon buttons (Settings, Paste, Remove and Back) follow
  Material 3 Expressive, like Android 16's own interface on Pixel: they
  turn into a rounded square while you press them. With "Remove
  animations" on, the change happens at once (#257).
- **Android:** The mark on the home screen icon is smaller, so its corner
  no longer seems to touch the edge of the icon's shape (#261).

### Fixed

- **Linux:** The Debian package's copyright file lists `totaldrop-l10n`
  and the fuzz targets under MIT OR Apache-2.0 and no longer repeats its
  license paragraphs (#231, #249).
- **Linux:** The desktop app's embedded Qt resources no longer carry the
  build time of the files cxx-qt generates, so they are the same on every
  build of the same source. One difference remains, the order in which
  cxx-qt links the Qt libraries (#252, #256).
- **Android:** A transfer no longer ends at once when the phone loses its
  network, for example in airplane mode or a tunnel: if the network comes
  back within about half a minute, the transfer carries on (#260).

## [android-0.3.0-beta.4] and [linux-0.3.0-beta.4] - 2026-11-04

### Added

- **Site:** The privacy policy is now in all 35 languages of the site, each
  at its own address (`/privacy/de`, `/privacy/ja`…). Every translation says
  that the English text is the authoritative one, and the site's Privacy
  links open the policy in the language you chose (#207).
- **Site:** A brand page at totaldrop.app/brand shows the mark and how it
  turns, the logo and app icon, the colours, type, buttons and other
  components, spacing, icons and voice, with what not to do, and offers
  the logo files to download, in all 35 languages (#220).
- **CI:** The OpenSSF Scorecard rates the repository's supply-chain
  practices on main and every week and publishes the result; the README
  shows its badge in every language. CodeQL code scanning, on in GitHub's
  default setup, reads the Rust, C++, JavaScript and TypeScript code and
  the workflows (#225).
- **README:** The README shows the OpenSSF Best Practices badge, at the
  passing level, in every language (#232).
- **Site:** The brand page at totaldrop.app/brand says how others may use
  the TotalDrop name and mark: writing about it, packaging it unchanged,
  building compatible software and publishing a changed version under its
  own name, with what is not allowed, in all 35 languages (#234).
- **Site:** The footer of the site's main pages links to the project's
  OpenSSF Best Practices page (#236).
- **Linux:** Each release also carries its signed build provenance as a
  `.sigstore.json` file, so the packages can be checked without GitHub's
  attestation API (#238).
- **Security:** A `SECURITY-INSIGHTS.yml` file describes, in a form tools
  can read, how to report a vulnerability, how releases are built and
  which security checks run (#238).
- **Docs:** GOVERNANCE.md describes how decisions are made, who holds
  which role and what is still missing for the project to carry on
  without its single maintainer (#241).
- **Docs:** CONTRIBUTING.md names the coding standard for each language
  and the tool that enforces it, the code review checklist, and where new
  contributors can start (#241).
- **Docs:** SECURITY.md describes how a vulnerability report is handled,
  step by step, and what TotalDrop does and does not protect (#241).
- **Docs:** docs/architecture-overview.md describes the architecture, and the threat
  model gains an assurance case: why the security requirements hold
  (#241).
- **CI:** Line coverage of the protocol crates, the command line and the
  Rust servers is measured with cargo-llvm-cov, and CI fails below 90%.
  New tests run the `totaldrop` program itself: sending a folder,
  answering the question, declining, and its error exits (#245).

### Changed

- **Site:** The turning mark on the home page now has a desktop, a phone,
  a laptop and a tablet around it, and the one its corner points at
  lights up: every device to every device. With reduced motion everything
  stays still (#209).
- **Android, Linux, CLI:** When a transfer fails, the reason is now given in
  the device's language for many failures, for example that the connection
  stopped responding or that the disk is full; on Android and Linux it is
  under Details. The technical message stays in English for problem
  reports, and on Android and Linux it is labelled as such (#212).
- **Site, README:** The download page and the README point at Android and
  Linux 0.3.0-beta.3 and list what is new: one window on Linux, relay
  transfers that connect and reconnect, transfers that no longer stop right
  after the code, Stop that ends the transfer at once, and Android
  transfers that keep going in the background (#213).
- **Linux:** The licence texts moved to `LICENSES/`, named by their SPDX
  identifiers. The Arch and Fedora packages install them as
  `GPL-3.0-or-later.txt`, `MIT.txt` and `Apache-2.0.txt` under
  `/usr/share/licenses/totaldrop/` (#229).
- **Build:** The Linux build images check rustup-init against a fixed
  sha256 before running it, instead of piping an install script to the
  shell (#238).
- **CI:** OSV-Scanner, which OpenSSF Scorecard uses, ignores the same
  three unmaintained-crate advisories as cargo-deny, and CI checks that
  the two lists agree (#238).
- **Site:** The roadmap now describes the planned optional account as one
  the server never keeps, held by your own devices, instead of a random
  number (#243).

### Fixed

- **Android, Linux, CLI:** A transfer that started on a direct connection
  no longer stops with "timed out" when that path goes quiet, for example
  when a phone's Wi-Fi drops: after 8 seconds without anything from the
  other device, it moves onto the relay and goes on. It goes back to the
  direct connection only if the other device is still sending over it;
  otherwise it stays on the relay until it ends. Both devices must use
  the same relay (#185).
- **Android, Linux, CLI, relay:** A transfer through the relay survives a
  connection that dies without either end noticing, for example after
  switching Wi-Fi networks: the device notices within 10 seconds and
  connects again, and the relay now accepts the new connection at once
  instead of refusing it until the transfer times out. Both relays now end
  the other side in the same cases (#190).
- **Android, Linux, CLI:** The sending device's progress bar shows what has
  reached the other device, instead of running ahead and showing a file as
  sent while it is still on the way. When the other device runs an older
  version, the bar shows only what has surely arrived, so it may stay
  still until a file has arrived whole (#211).
- **Site:** totaldrop.app now has a site icon that search engines and
  older browsers can read, `/favicon.ico` beside the SVG, and an icon for
  the iPhone and iPad home screen. Google showed a plain globe next to the
  site in its results (#227).

## [android-0.3.0-beta.3] and [linux-0.3.0-beta.3] - 2026-11-04

### Changed

- **Site, README:** The download page and the README point at Android and
  Linux 0.3.0-beta.2 and list what is new: the GTK theme on GNOME and on
  Hyprland without a Qt theme, clearer code and server messages, pasted
  share messages and keyboard use on Linux (#187).

### Fixed

- **Linux:** Opening files with TotalDrop while it is already open, for
  example with "Open with" in a file manager, adds them to the open
  window instead of starting a second one; a link or `--screen` does the
  same, and the window comes to the front. During a transfer, or while
  its result is shown, the request waits until the window is back to
  idle; a screen with files listed, a code typed or a server address not
  saved stays under the new one. The window owns the D-Bus name
  `app.totaldrop.TotalDrop` and serves `org.freedesktop.Application`. A
  relative path given on the command line now opens too (#178).
- **Android, Linux, CLI:** A transfer through the relay connects even when
  the relay is slow to get going, instead of failing after 20 seconds, and
  the connection to the relay is made again when the relay closes it. It
  is also faster when the round trip to the relay is long, because more
  data may be on the way at once (#185).
- **Android, Linux, CLI:** A transfer no longer sometimes stops right after
  the code is entered, with "the other side left" on the sending device
  while the receiving device waits. The device that finished the code
  exchange first left the server too quickly, and its last message was
  sometimes lost (#191).
- **Android, Linux, CLI:** Stop on the sending device now cuts the transfer
  at once. Before, files whose data was already on the way could still
  arrive in full and be kept on the receiving device (#193).
- **Android:** A send or receive now keeps going when you switch to
  another app, for example to share the code. Before, Android cut the
  connection and the code stopped working. While a transfer runs, a
  notification shows it, with a Stop button (#194).

## [android-0.3.0-beta.2] and [linux-0.3.0-beta.2] - 2026-11-03

### Added

- **CI:** The site and the rendezvous and relay Workers deploy from CI, from
  main only. The commit's checks run again, then the owner approves the run
  in the `cloudflare` environment. Only what changed is deployed. A probe
  then opens a real WebSocket to each Worker, reaches the rendezvous
  directory without taking a number, and loads the site's pages.
  docs/process.md describes the one-time setup and how to roll back (#94).

### Changed

- **Build:** A Linux release now checks the version of the command line it
  ships against every earlier Linux or `cli-v*` release. A version higher
  than all of them passes and a lower one stops the release. The same
  version stops it if the CLI's code has changed since a release that
  shipped it: `crates/` without its `tests/` and `benches/` directories,
  and the strings and translation status the CLI compiles in. `Cargo.lock`
  and the root `Cargo.toml` are not counted. The check is
  `packaging/check-cli-version.sh`, run by `check-versions.sh` on a
  release tag and tested in CI under bash and dash (#115).
- **Android, Linux:** The note in Settings for a language that is still a
  draft asks for help on GitHub instead of Weblate, which is not set up yet.
  The note is updated in all 37 language files (#131).
- **Site, README:** The download page and the README point at Android and
  Linux 0.3.0-beta.1 and list what is new: the Köşe mark and icon, 35
  languages, right-to-left screens and steadier QR reading on Linux. The
  apps are no longer described as English and Turkish only, and the
  roadmap adds "In your language" to Done (#132, #137).
- **Server:** The self-hosted rendezvous and relay servers carry their own
  version, starting at 0.1.0-beta.1, instead of the command line's; raising
  the command line's version no longer renames them (#146).
- **Android, Linux:** While connecting, the receive screen shows the code
  as it was read, so the code that is used can be seen even when the
  pasted text looks different, for example with a direction mark (#149).
- **CLI:** `totaldrop receive` says which code it connects with, for
  example "Connecting with 7-harbor-rocket…", so a code pasted with
  direction marks that show it in another order can be checked before it
  is used (#149).
- **Process:** Every pull request records its change in a file of its own
  in `changelog.d/` instead of editing CHANGELOG.md, so pull requests no
  longer conflict with each other there. `tools/changelog.mjs release`
  moves the files into CHANGELOG.md when a release is made, and CI checks
  every file and fails a pull request that adds none (#150).
- **Process:** A release of one platform takes only the changelog entries
  that name it or no platform; an entry for both platforms is split, so
  nothing has to be moved by hand before a Linux-only or Android-only
  release (#152).
- **Android (CI):** CI checks that the app's hand-written Dart code is
  formatted with `dart format` (#155).
- **Linux:** Photos, videos, music, archives and documents in the Send
  list get an icon for their kind instead of a generic one (#169).

### Fixed

- **Core, command line:** `totaldrop --version` printed 0.1.0-beta.2 in
  the Linux 0.2.0-beta.1 and 0.3.0-beta.1 packages, although the command
  line had since gained the relay, privacy mode (`--relay-only`),
  translations and a clean stop with Ctrl-C. The command line and the core
  libraries are now 0.2.0-beta.1; the self-hosted servers and the Android
  app's Rust library share that version and move with it (#115, #146).
- **Core, CLI (tests):** Two tests failed now and then on slow CI runners.
  The end-to-end test of a receiver stopped while it connects now stops it
  before any reply from the server can arrive, so it always ends in
  "stopped" and no longer sometimes reads the departed sender's mailbox
  and ends in "wrong code". The privacy-mode test now runs on a paused
  clock and checks that the relay connection comes up before the sender's
  own dial would start, instead of timing the connection on the wall clock
  (#126).
- **CLI, translations:** The translation check rejected only the English
  no-words (n, no, not) among a language's yes answers (`cliYes`), so a
  draft could make a word for no, such as нет, nein or لا, mean yes. Each
  language now lists its words for no in `l10n/status.json` (`noWords`),
  and the check rejects a yes answer that is one of them, or the answer
  for no in a save prompt it can be shown with (`[д/Н]`, `[ن/ل]`). A save
  prompt must show ASCII `[yes/no]` answers, and its answer for yes must
  be in `cliYes` or be y or yes. Answers are compared exactly as the
  command line compares them: `fold_answer`, `is_yes` and `ALWAYS_YES` are
  now public in `totaldrop-l10n`, and the command line uses them (#129).
- **Android, Linux, CLI:** In a right-to-left language the shared message
  could show the code out of order, with its number on the wrong side of
  its words; the code is now isolated, as the version and the save folder
  are. Both apps drop direction marks and other invisible characters, such
  as a zero-width space, from a pasted code, and Linux also from a
  totaldrop:// link; the command line does the same with a code given to
  it, so a code copied with them still connects (#130).
- **Android, Linux, CLI:** A code typed or pasted with the digits of an
  Arabic, Persian or Urdu keyboard, such as ٧ or ۷, was rejected as
  invalid; these digits are now read as their ASCII counterparts (#147).
- **Android, Linux:** Pasting the whole share message, such as "Get my
  files with TotalDrop. Code: 7-abandon-ability", into the receive field
  gave "invalid code" on Linux, and on Android when it was pasted with the
  system menu instead of the paste button; both apps now find the code in
  the message, in every language (#148).
- **Linux:** The connecting, preparing and empty send screens are
  centred in the window instead of sitting in a narrow column on the
  left (#159).
- **Android, Linux:** A code that no sender is using (mistyped, expired
  or already used) now says so, as the command line does, instead of
  telling the person to check their internet connection (#160).
- **Linux:** Escape goes back on Send, Receive and Settings, and on the
  result screen it is Done; it does not drop files not yet sent or skip
  past an unsaved server address. Enter presses the focused button on the
  result screen, Details included, and holding it presses only once.
  Going back from a finished or failed transfer no longer shows the same
  result the next time Send or Receive is opened (#162).
- **CLI:** When the answer to "save?" comes from a pipe or a file, the
  question ends its own line, so the progress no longer follows it on the
  same line (#163).
- **Android, Linux, CLI:** When nobody comes for a code before it
  expires, the sender is told so and asked to send again, instead of
  being told to check the internet connection or to ask the sender for a
  new code (#164).
- **Android, Linux:** A server address that is not valid is named as
  such, as the command line does, instead of "could not reach the
  server" (#164).
- **Linux:** In a wide window the home screen, Settings and the Send list
  no longer stretch across the whole width but stay centred like the other
  screens; the waiting screen's code card is centred too (#169).
- **Linux:** Settings shows its scroll bar while the page is taller than
  the window and scrolls to the control reached with Tab; the
  totaldrop.app link and "Add files" in the Send list can be reached with
  Tab, and a result screen puts the keyboard on Done (#169).
- **Linux:** Opening Details on a result no longer moves the button, the
  stop question dims the window behind it under the Fusion style, and it
  closes by itself when the transfer ends meanwhile (#169).
- **Linux:** With some Mesa drivers, seen on Intel graphics, the window
  was drawn with 16-bit colour, so the background and accent were a shade
  off from the desktop theme; the window now asks for full 24-bit colour
  (#170).
- **CLI:** `totaldrop --help` is now in the system language, like every
  other message of the command line (#171).
- **Linux:** `totaldrop-desktop --help` and `--version` print the usage or
  the version and exit instead of opening the window (#171).
- **Linux:** On GNOME and on Hyprland without a Qt theme, the window takes
  the GTK theme's colours (Adwaita, your GTK theme, or your own `gtk.css`)
  instead of TotalDrop's lavender, and follows a theme change without a
  restart. Outside Plasma (GNOME, Hyprland, Omarchy) buttons, fields and
  switches take GTK's shape and rounding, and icons stay visible in a dark
  theme. Omarchy keeps its own theme's colours (#174).
- **Linux:** In a short window the Send code screen shows its scroll bar
  and Tab brings Cancel into view. Under Fusion, "Add files" shows
  keyboard focus. Under Plasma, Accept is marked as the default button
  (#175).

## [android-0.3.0-beta.1] and [linux-0.3.0-beta.1] - 2026-10-30

### Added

- **GitHub:** The README is rewritten around the new mark, with a light and
  dark lockup, current screenshots and a section on languages, and it is
  translated into the site's 35 languages (docs/readme/), each listed under
  its own name. CI checks every translation's links and language list and
  reports translations older than the English. A code of conduct and a
  support page complete the community files (#135).
- **Android, Linux, CLI, site:** Draft translations in 31 more languages, 33
  with the Portuguese and Chinese variants (ADR 0008): Arabic, Bengali,
  Chinese (Simplified and Traditional), Czech, Danish, Dutch, Finnish,
  French, German, Greek, Hebrew, Hindi, Hungarian, Indonesian, Italian,
  Japanese, Korean, Malay, Norwegian Bokmål, Persian, Polish, Portuguese
  (Brazil and Portugal), Romanian, Russian, Spanish, Swahili, Swedish, Thai,
  Ukrainian, Urdu and Vietnamese. They are made with Claude and not yet
  checked by native speakers, so the apps say so in Settings and keep the
  security texts in English until a language is reviewed: verification,
  wrong code, invalid offer, accept and decline, and the command line's save
  prompt and yes answer. The site shows a short note at the top of the page
  in a draft language, lists every language under its own name, and picks
  Portuguese from Portugal outside Brazil, as the apps do; the picker is as
  wide as the chosen language. The comparison table now says no copy is
  stored on a company's server, instead of "files stay off company servers",
  which the relay made too broad (#127).

### Changed

- **Android, Linux, site:** New mark, "Köşe" (corner), replacing "Ağ" on
  Android and "Dalga" on Linux: a circle with one square corner. The circle is the
  whole file and the corner makes it a drop, pointing the way it goes. While
  a file is on its way the mark turns a quarter at a time, 3.2 s a loop, the
  same on the site, Android and Linux, and it stays still when the system
  asks for less motion. The app icons are the paper mark on violet; the done
  screen shows a check inside the mark (#133).
- **Site (download page, roadmap, home), README:** The download page and
  the README point at Linux 0.2.0-beta.1, with the ARM64 .deb and .rpm,
  and the page lists what is new in Android 0.2.0-beta.2 and Linux
  0.2.0-beta.1. The roadmap moves privacy mode in the apps and Linux on
  ARM to Done, and the home page's summary shows privacy mode in the apps
  as done (#122).
- **Site:** Privacy policy version 4, for Android and Linux 0.2.0-beta.1
  and later: devices contact the relay only when no direct connection is
  chosen about 1.2 seconds after they start connecting, or at once when
  there is no direct path to try; a receiver no longer uses a relay only
  the sender chose; privacy mode is in the apps' Settings, skips STUN and
  never connects directly; the apps also store the privacy mode setting,
  and Android keeps the files you pick in its cache until the send
  is closed or stopped. Android 0.1.0-beta.5 and Linux 0.1.0-beta.4, the
  first versions with the relay, are still described, with the advice to
  update (#124).
- **Linux, Android:** Dependencies: zbus 6.1, toml 1.1, dirs 7 and rqrr
  0.11 (QR codes with mixed block sizes now decode) in the Linux app; the
  Android Gradle plugin 9.5.

### Fixed

- **Android:** In right-to-left languages the home screen's mark, the
  "Add files" and "Use the default" buttons stayed on the left, the
  version showed as "beta.2-0.2.0", and the server address ran right to
  left. They now follow the language's direction, and the version and the
  save folder keep their own (#127).
- **Rendezvous (Cloudflare):** About 1 in 15 new codes failed with HTTP 500
  when Cloudflare returned a transient error on a new mailbox's first
  request. Opening a mailbox and looking up a code are now tried again on a
  fresh stub, and if every try fails the client gets a readable error
  instead of a 500 (#119).

## [android-0.2.0-beta.2] - 2026-10-29

### Changed

- **Android, Linux, site:** New mark, "Ağ" (network): three equal devices,
  each joined to the other two, and a drop on the way between them. While
  a transfer runs the drop visits each device in turn; with reduced motion
  it stays still. It replaces "Dalga", whose waves spread from one centre
  and did not show that every device sends to every other (#116). The
  Linux app gets it with its next release.

## [android-0.2.0-beta.1] and [linux-0.2.0-beta.1] - 2026-10-29

### Added

- **Android, Linux:** Privacy mode in Settings ("Hide my address from the
  other device"): every transfer goes through the relay, so the other device
  never learns your IP address. It is slower, and the app asks before
  turning it on. The command line has had it as `--relay-only` (#39).

- **Linux:** .deb and .rpm packages for ARM64 (Snapdragon X, NVIDIA RTX
  Spark). The command line is now also tested on ARM64 Linux and Windows
  (#86).

- **Command line:** Speaks the system's language (`LANGUAGE`, `LC_ALL`,
  `LC_MESSAGES`, `LANG`) and writes numbers and sizes in the region's format
  (`LC_NUMERIC`), for example "1,5 MB". English and Turkish today; more
  languages follow. Right-to-left languages stay English in the terminal,
  and `--help` and detailed error messages are still English.
- **Command line:** File names from the other side show hidden characters
  (controls, direction and other format characters) as `<U+202E>`, so a
  name cannot disguise its extension.
- **Linux:** The app takes its text from `l10n/app`, the same strings as
  Android, in the desktop's language, with sizes and counts in the region's
  format. The layout is ready for right-to-left languages (it mirrors, and
  the code and the verification words stay left to right); tested with a
  pseudo-locale until the first such translation lands. File names and
  cancel reasons from the other side show hidden direction characters.
  Settings says when a translation is still a draft. Packages recommend the
  Noto fonts for scripts beyond Latin.
- **Linux:** Sizes now read like on Android: one decimal below 10 and SI
  "kB" ("12 kB", "1.5 MB"), where they had one decimal below 100 and "KB".
- **Android:** Chooses the language like the Linux app and the command line
  (once those languages exist, `zh-HK` will get Traditional Chinese and
  `pt-AO` European Portuguese), and
  lists the app's languages in Android 13+ per-app language settings. Sizes
  follow the device's region ("1,5 MB"), counts the app language
  ("1.234 öğe"). The code and the
  verification words stay left to right and are read by screen readers with
  an English voice. Names from the other side show hidden direction
  characters. Safety-critical text stays English while its translation is
  an unreviewed draft, and Settings says when a translation is a draft.
- **Site:** A language picker replaces the EN/TR button; the language
  follows the browser (`navigator.languages`, with likely scripts, so
  `zh-HK` would find Traditional Chinese) and translations load from
  `/i18n/<lang>.json` on the same domain. Pages are ready for right-to-left
  translations (CSS logical properties; the direction comes from the
  language's script), with codes and commands kept left to right; tested
  with a temporary Arabic file until a real one lands. English text shown
  inside another language keeps its own language and direction. Receive links accept Turkish İ/ı and
  Arabic-Indic digits in the code.
- **Core:** `totaldrop-l10n`, the shared interface text for the Rust
  programs: all strings live in `l10n/`, one source with Android.

### Fixed

- **Relay (Cloudflare):** The 32 GiB limit per connection no longer starts
  again from zero when the relay object sleeps; the count is kept with the
  connection, losing at most 1 MiB each time the object wakes (#110).

- **Command line:** Failures are explained in the system's language, in the
  same words as the apps, with the technical detail on a second line. A
  code that is not in use and a bad server address get their own message
  instead of "check your internet connection" (#106).

- **Linux:** Adding a large folder no longer freezes the window: its size
  is added up in the background and shows "Counting…" until then (#103).

- **Android, Linux:** Stop works at every stage: while the files are
  prepared, while waiting for the receiver, while connecting and during the
  transfer. Before, stopping before the transfer began did nothing and the
  other side later saw a stale offer or a connection error; now it is told
  that the transfer was stopped, and leaving an unanswered offer declines
  it (#87).

- **Command line:** Ctrl-C stops a transfer cleanly: once connected, the
  other side is told and unfinished files are removed; a second Ctrl-C quits
  at once and may leave them. Ctrl-C at the "Save?" question declines.
  `receive` checks that the destination exists, is a folder and can be
  written before it uses up the code (#87).

- **Core:** Stopping a transfer now tells the other device, which reports
  that the other side stopped instead of a connection error. A stopped or
  failed receive no longer keeps writing in the background: unfinished
  files are removed with the empty folders the transfer created, and no
  file is placed afterwards. A sender waits at most 10 minutes for the
  receiver's answer (#87).

- **Relay (self-hosted):** The Caddy configuration now passes
  `/v0/relay/<keys>` to the relay; it matched only the exact path
  `/v0/relay`, so no relay connection could open. The server's name is now
  an argument of `install.sh` instead of `relay.totaldrop.app` (#84).
- **Relay:** A device signing in no longer pushes back the sign-in
  timeout of the other socket in the same pair, and a finished pair leaves
  no alarm behind (#75).
- **Core:** The apps now connect to the relay only when it is needed: when
  a device has no direct connection 1.2 seconds after pairing, or at once
  in privacy mode. A transfer whose direct path is up within that time no
  longer reaches the relay at all, so the relay no longer sees the IP
  addresses of devices it does not carry; when a direct path comes up later
  and wins, the relay connection is closed as soon as the direct path is
  chosen (#63).
- **Core, CLI:** A receiver now uses the relay the sender names only when
  it is also the receiver's own relay setting, so a sender running its own
  relay can no longer learn the receiver's IP address that way. An empty
  `--relay` turns the relay off when receiving too. When different relays
  leave no path (or in privacy mode), the receiver stops at once with an
  error that says so, and so does the sender when it can tell, instead of
  timing out. A sender with this version no longer pairs with an older
  receiver that would have used a relay it does not use itself (#68).
- **Site:** The privacy policy (version 3) now says that the apps connect
  to the relay at the start of every transfer, not only when no direct path
  works, as version 2 said, and that in privacy mode a receiver still uses
  the relay the sender names. The android-0.1.0-beta.5 notes above said the
  relay sees "only single-use keys, sizes and timing"; it also sees both IP
  addresses. A coming version will connect only when needed (#63, #68).
- **Android:** The privacy text in Settings said files always go directly
  between the devices and only the rendezvous server sees your IP address;
  it now names the relay, STUN and the other device too (#63).

### Security

- **Rendezvous (Cloudflare):** A connection to a mailbox that has not
  claimed a side within 10 seconds is closed, and at most two such
  connections wait at once (a newer one replaces the oldest); before,
  anyone who knew a nameplate in use could hold idle connections on it until
  it expired. The directory hands out
  nameplates from a pool instead of reading every nameplate on each request
  (GHSA-r9gc-m8c8-2xqw).

- **Servers (self-hosted):** The Rust relay accepts only the pair path and
  forwards datagrams only to the other key of the pair, as the Cloudflare
  relay does; a ping-only connection is closed after 60 seconds without
  datagrams. The Rust rendezvous server closes a connection that does not
  allocate or claim within 10 seconds, pings or not, and counts a failed
  code once instead of twice toward the attack-wave threshold
  (GHSA-57x6-rcg9-m954).

- **Core, command line:** In privacy mode (`--relay-only`, and the apps'
  new setting) a device refuses a direct connection even from the paired
  device, which could only dial an address it learned some other way; the
  transfer stays on the relay (#39).

- **Build:** A Linux release starts only from a tag on `main` whose version
  matches `linux/Cargo.toml`, the PKGBUILD, the RPM spec, the Debian
  changelog and the AppStream metainfo; every PR checks that the files
  agree. All packages are built with the pinned Rust (the Arch package used
  Arch's own), the Android bundle with a pinned Flutter, from base images
  pinned by digest, and the source archive carries the last commit's time
  (#90).

- **Build:** Linux packages are built only in CI from a release tag and
  carry signed build provenance, so anyone can check that a package came
  from this repository: `gh attestation verify <file> --repo
  totaldrop-app/totaldrop`. The signing workflow is
  `.github/workflows/linux-release.yml`. The Android Play bundle is also built and
  signed with the upload key in CI; Google Play re-signs it, so for
  Android the provenance is for the project's own records.
- **Build:** Every GitHub Action in CI is pinned to a full commit SHA, so
  a moved action tag cannot change which action code runs. Dependabot proposes the
  updates, which are reviewed like any other change. `actions/checkout`
  moved to v7 and `actions/setup-java` to v6.
- **Build:** One `CI` check now runs on every pull request and is required
  to merge into `main`. It runs the workflows of the areas that changed and
  fails if any of them fails. Releases build from their own workflows,
  which run the same checks first.

## [android-0.1.0-beta.5] and [linux-0.1.0-beta.4] - 2026-10-28

### Added

- **Core:** transfers across the internet. Each device asks a STUN server
  (Cloudflare's by default) for its public address and both try to reach
  each other directly (NAT traversal); when no direct path opens, the
  encrypted QUIC packets go through the sender's relay over WebSocket on TCP
  443, several to a message. The relay sees only single-use keys, sizes and
  timing, and logs nothing.
- **Core, command line:** privacy mode, `--relay-only`: no IP address is
  announced and everything goes through the relay.
- **Server:** the relay on Cloudflare Workers (`relay.totaldrop.app`), one
  Durable Object per transfer that admits only its two keys; and
  `totaldrop-relay`, the same relay for self-hosting, with a STUN responder.

## [linux-0.1.0-beta.3] - 2026-10-28

### Fixed

- **Site:** The Turkish download page showed last release's version numbers;
  CI now checks that versions in a translation match English.

- **Linux:** sending no longer fails when this computer's firewall blocks
  incoming connections (as Omarchy's ufw does by default). Built on the core
  fix released in android-0.1.0-beta.4.

## [android-0.1.0-beta.4] - 2026-10-28

### Fixed

- **Core:** a transfer no longer fails when a firewall blocks incoming
  connections on the sending device (as Omarchy's ufw does by default). Both
  sides now listen and dial; the first connection that comes up is used.

## [android-0.1.0-beta.3] - 2026-10-27

### Changed

- **Android:** while sending, the mark plays the website's animation: the
  file travels the channel and a ring spreads from the drop.

## [linux-0.1.0-beta.2] - 2026-10-27

### Added

- **Linux:** first desktop app, Qt 6 and QML, native Wayland. Send with the
  desktop's file chooser or by drag and drop, a code and a QR code; receive
  by typing the code with word completion, pasting it, reading a QR code from
  an image or opening a TotalDrop link. Desktop notifications when a
  transfer ends in the background.
- **Linux:** follows the desktop's look: the Omarchy theme (live), the
  portal's colour scheme and accent, the Plasma palette with Breeze controls
  and icons, and Hyprland's corner rounding.
- **Linux:** separate packages for Arch, Debian/Ubuntu (.deb) and
  Fedora (.rpm).
- **Site:** `totaldrop.app/r#code`, the page TotalDrop QR codes and links
  open: it shows the code and opens the app with it. The code stays in the
  browser. The download page offers the Linux packages.

## [0.1.0-beta.2] - 2026-10-27

### Changed

- New mark, "Dalga": a drop at the centre, waves spreading from it, and the
  file leaving through a channel in the waves. It replaces the orbit mark in
  the app, the launcher icon and the site. While sending, the file travels
  the channel; with reduced motion the mark stays still.

## [0.1.0-beta.1] - 2026-10-27

First beta. Protocol v0 with the clarifications in
[docs/protocol-v0.1-notes.md](docs/protocol-v0.1-notes.md).

### Added

- Transfer by code between two devices that can reach each other directly
  (same machine or same network), end to end encrypted:
  CPace over ristretto255, Noise XXpsk3 with an ML-KEM-768 hybrid step,
  QUIC pinned to single-use raw public keys, STREAM-encrypted chunks
  verified with BLAKE3.
- Command-line client `totaldrop send` / `totaldrop receive`.
- Rendezvous server in Rust (self-hosting) and on Cloudflare Workers,
  serving `rendezvous.totaldrop.app`.
- Android app (Flutter, Material 3, follows the system colours), in English
  and Turkish.

### Security

- Issues found by the first internal security review were fixed before
  this release; see the commit "Fix issues from the security review".

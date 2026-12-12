<!--
SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
SPDX-License-Identifier: GPL-3.0-or-later
-->

# Community Packaging Recipes

This directory contains distribution recipes maintained for community package
managers and independent Linux distributions:

- **Void Linux (`void-linux/template`):** `xbps-src` template for building native Void Linux packages.
- **Gentoo (`gentoo/net-misc/totaldrop/`):** Portage ebuild with USE flags for desktop file-manager integration.
- **Solus (`solus/package.yml`):** Solus `ypkg` build manifest.
- **GNU Guix (`guix/totaldrop.scm`):** Guix Scheme package definition.
- **Slackware (`slackware/totaldrop.SlackBuild`):** SlackBuild script and package description (`slack-desc`).
- **Homebrew (`homebrew/totaldrop-cli.rb`):** Standalone formula template for `totaldrop-cli`.

Per Requirement R3 and [ADR 0015](../../docs/kararlar/0015-paket-yoneticileri.md),
these recipes are maintained and stored locally in the source tree as canonical
references without requiring automatic publishing to third-party remote stores.

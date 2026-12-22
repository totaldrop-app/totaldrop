# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Build container for the Flatpak job (.github/workflows/linux.yml).
# Dependabot's github-actions ecosystem does not update container.image
# digests in workflows, so this file sits in packaging/containers/ for
# weekly Dependabot docker updates (#601). packaging/check-versions.sh
# requires .github/workflows/linux.yml to use this exact image and digest,
# and requires the kde-<version> tag to match runtime-version in
# packaging/flatpak/app.totaldrop.TotalDrop.yml.
FROM ghcr.io/flathub-infra/flatpak-github-actions:kde-6.11@sha256:4552f8a14e9d2fe8f2d3c5f8c5c963ae87ed9f0b243140a462010d3693771df3

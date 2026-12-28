# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Build environment for native openSUSE Tumbleweed (Qt 6.12) .rpm packages
# (x86_64, aarch64; #758).
FROM opensuse/tumbleweed:latest@sha256:733d0aa60a8495a4e68c3e67dd0384a762d852b5a00812714dd1f187efed8dd4
RUN set -eu; \
    zypper --non-interactive mr -d repo-openh264 repo-non-oss || true; \
    sed -i 's|^baseurl=http://download\.opensuse\.org/|baseurl=https://download.opensuse.org/|' \
      /etc/zypp/repos.d/repo-oss.repo /etc/zypp/repos.d/repo-update.repo; \
    for attempt in 1 2 3; do \
      zypper --non-interactive refresh && \
      zypper --non-interactive dup --no-recommends && \
      zypper --non-interactive install --no-recommends -y \
        rpm-build cpio gcc-c++ lld pkgconf pkgconf-pkg-config curl git tar gzip findutils \
        ca-certificates ca-certificates-mozilla \
        qt6-macros qt6-base-devel qt6-core-private-devel qt6-gui-private-devel \
        qt6-declarative-devel qt6-quickcontrols2-devel qt6-declarative-tools \
        wayland-devel wayland-protocols-devel desktop-file-utils appstream-glib && break; \
      [ "$attempt" -lt 3 ] || exit 1; \
      sleep 5; \
    done; \
    zypper clean --all
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
# rustup-init from a fixed rustup release, checked against its sha256
# before it runs (no curl | sh).
ARG RUSTUP_VERSION=1.29.3
ARG RUSTUP_SHA256_X86_64=b1c8cb14e30889e7e2999e6b69e62d9e9b9ffc0f4df8180564d306d9680e6c55
ARG RUSTUP_SHA256_AARCH64=9f608c142e0e38a78957d0661ba1dfaf0b6fb37184cfaa4b9a0aa57af6184282
RUN set -eu; arch=$(uname -m); \
    case "$arch" in \
      x86_64) sum=$RUSTUP_SHA256_X86_64 ;; \
      aarch64) sum=$RUSTUP_SHA256_AARCH64 ;; \
      *) echo "no rustup-init checksum for $arch" >&2; exit 1 ;; \
    esac; \
    curl -sSfo /tmp/rustup-init --proto '=https' --tlsv1.2 --connect-timeout 30 --max-time 120 \
      "https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/$arch-unknown-linux-gnu/rustup-init"; \
    echo "$sum  /tmp/rustup-init" | sha256sum -c -; \
    chmod +x /tmp/rustup-init; \
    /tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain 1.99.1; \
    rm /tmp/rustup-init; \
    chmod -R a+rX,go-w /opt/rustup /opt/cargo
ENV CARGO_HOME=/tmp/cargo

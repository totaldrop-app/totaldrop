# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Native build environment for Alpine Linux 3.23 (musl + Qt 6.10) .apk
# packages on x86_64 and aarch64 (#783, #726).
FROM alpine:3.23@sha256:469c9ea410b9215eaee7976ba6c0639039b444be8e5d638f7abbada189971eb2
RUN apk add --no-cache \
      abuild alpine-sdk bash ca-certificates clang curl dbus file git \
      hicolor-icon-theme libarchive-tools libxcb-dev lld llvm pkgconf \
      qt6-qtbase-dev qt6-qtbase-private-dev qt6-qtdeclarative-dev qt6-qtsvg-dev qt6-qtwayland-dev \
      wayland-dev wayland-protocols xdg-desktop-portal
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
# rustup-init from a fixed rustup release, checked against its sha256
# before it runs (no curl | sh).
ARG RUSTUP_VERSION=1.29.3
ARG RUSTUP_SHA256_X86_64=1552169aba2836777136ccff7a381e95c17233b5d8250cd5e10ae3cb971bfcfc
ARG RUSTUP_SHA256_AARCH64=956deacdc27ab82ae7ac821d5d3e9e95e4795d476d17efe99743bb8531ca1031
RUN set -eu; arch=$(uname -m); \
    case "$arch" in \
      x86_64) sum=$RUSTUP_SHA256_X86_64 ;; \
      aarch64) sum=$RUSTUP_SHA256_AARCH64 ;; \
      *) echo "no rustup-init checksum for $arch" >&2; exit 1 ;; \
    esac; \
    curl -sSfL --proto '=https' --tlsv1.2 --connect-timeout 30 --max-time 120 -o /tmp/rustup-init \
      "https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/$arch-unknown-linux-musl/rustup-init"; \
    echo "$sum  /tmp/rustup-init" | sha256sum -c -; \
    chmod +x /tmp/rustup-init; \
    /tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain 1.99.1; \
    rm /tmp/rustup-init; \
    chmod -R a+rX,go-w /opt/rustup /opt/cargo
ENV CARGO_HOME=/tmp/cargo
RUN adduser -D -G abuild builder

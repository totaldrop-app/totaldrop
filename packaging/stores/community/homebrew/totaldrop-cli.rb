# typed: false
# frozen_string_literal: true

# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Homebrew formula template for totaldrop-cli (ADR 0015).
class TotaldropCli < Formula
  desc "Send files straight to another device, end-to-end encrypted (CLI)"
  homepage "https://totaldrop.app"
  version "0.2.0-beta.6"
  license any_of: ["GPL-3.0-or-later", "MIT", "Apache-2.0"]

  on_linux do
    if Hardware::CPU.intel?
      url "https://github.com/totaldrop-app/totaldrop/releases/download/cli-v0.2.0-beta.6/totaldrop-cli-0.2.0-beta.6-x86_64-unknown-linux-musl.tar.gz"
      sha256 "0000000000000000000000000000000000000000000000000000000000000000"
    elsif Hardware::CPU.arm?
      url "https://github.com/totaldrop-app/totaldrop/releases/download/cli-v0.2.0-beta.6/totaldrop-cli-0.2.0-beta.6-aarch64-unknown-linux-musl.tar.gz"
      sha256 "0000000000000000000000000000000000000000000000000000000000000000"
    end
  end

  def install
    bin.install "totaldrop"
  end

  test do
    assert_match "totaldrop #{version}", shell_output("#{bin}/totaldrop --version")
  end
end

# Copyright 2026 The TotalDrop Contributors
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

EAPI=8

CRATES="
"

inherit cargo desktop xdg

DESCRIPTION="Send files straight to another device, end-to-end encrypted"
HOMEPAGE="https://totaldrop.app"
SRC_URI="https://github.com/totaldrop-app/totaldrop/archive/refs/tags/linux-v0.3.0-beta.7.tar.gz -> ${P}.tar.gz"
S="${WORKDIR}/totaldrop-linux-v0.3.0-beta.7"

LICENSE="GPL-3.0-or-later MIT Apache-2.0"
SLOT="0"
KEYWORDS="~amd64 ~arm64 ~riscv"
IUSE="nautilus caja"

RDEPEND="
	dev-libs/wayland
	dev-qt/qtbase:6[gui,widgets,network]
	dev-qt/qtdeclarative:6
	dev-qt/qtsvg:6
	dev-qt/qtwayland:6
	x11-libs/libxcb
	nautilus? ( dev-python/nautilus-python )
	caja? ( dev-python/caja-python )
"
DEPEND="${RDEPEND}"
BDEPEND="
	dev-libs/wayland-protocols
	virtual/pkgconfig
	dev-qt/qttools:6
"

src_compile() {
	export CXX_QT_AUTORCC_OPTIONS="--format-version:1:--no-zstd"
	cargo_src_compile -p totaldrop-linux -p totaldrop-cli
}

src_install() {
	sh packaging/linux/install.sh "${ED}" /usr "$(cargo_target_dir)" || die
	dodoc README.md
}

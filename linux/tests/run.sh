#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Canonical runner for the headless QML test suite.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
exec sh "$here/qml/run.sh" "$@"

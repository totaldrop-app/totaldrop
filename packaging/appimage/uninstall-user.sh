#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Remove user-level desktop integration installed by install-user.sh (#761).
set -eu

DATA_HOME=${XDG_DATA_HOME:-$HOME/.local/share}
BIN_HOME=${TOTALDROP_BIN_DIR:-$HOME/.local/bin}
ID=app.totaldrop.TotalDrop

rm -f -- \
  "$BIN_HOME/totaldrop-desktop" \
  "$BIN_HOME/totaldrop" \
  "$DATA_HOME/applications/$ID.desktop" \
  "$DATA_HOME/icons/hicolor/scalable/apps/$ID.svg" \
  "$DATA_HOME/icons/hicolor/symbolic/apps/$ID-symbolic.svg" \
  "$DATA_HOME/kio/servicemenus/$ID.send.desktop" \
  "$DATA_HOME/nemo/actions/$ID.nemo_action" \
  "$DATA_HOME/nautilus-python/extensions/totaldrop_nautilus.py" \
  "$DATA_HOME/Thunar/sendto/$ID.thunar-sendto.desktop" \
  "$DATA_HOME/file-manager/actions/$ID.pcmanfm-action.desktop" \
  "$DATA_HOME/contractor/$ID.contract" \
  "$DATA_HOME/caja-python/extensions/totaldrop_caja.py"

case "$DATA_HOME" in
  -*) cache_data_home="./$DATA_HOME" ;;
  *)  cache_data_home="$DATA_HOME" ;;
esac
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$cache_data_home/applications" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t -f "$cache_data_home/icons/hicolor" >/dev/null 2>&1 || true
fi

echo "Removed TotalDrop user shortcuts from $DATA_HOME and $BIN_HOME."
